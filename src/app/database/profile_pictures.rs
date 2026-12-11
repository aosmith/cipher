//! Profile pictures, author-signed like posts: the owner signs the picture
//! (a small data:image URL, or "" for "removed") together with when they set
//! it. Friends store a picture only if it verifies against the identity key
//! they already hold for that person and is newer than the one they have.

use rusqlite::{params, OptionalExtension, Result as SqliteResult};

use super::authored::{authorship_error, sign_as_local_author, verify_known_author};
use crate::app::crypto::{now_millis, Authored, Authorship};
use crate::app::types::SqliteUuid;
use crate::app::Database;

/// Largest picture accepted, as a data URL (the app sends ~256px JPEGs,
/// typically 20-40 KB) - comfortably inside one gossip message.
pub const MAX_PROFILE_PICTURE_LEN: usize = 96 * 1024;

/// A displayable picture: a base64 JPEG/PNG/WebP data URL within the size cap.
/// The empty string means "no picture".
pub fn is_valid_profile_picture(data_url: &str) -> bool {
    if data_url.is_empty() {
        return true;
    }
    if data_url.len() > MAX_PROFILE_PICTURE_LEN {
        return false;
    }
    let Some(payload) = [
        "data:image/jpeg;base64,",
        "data:image/png;base64,",
        "data:image/webp;base64,",
    ]
    .iter()
    .find_map(|prefix| data_url.strip_prefix(prefix)) else {
        return false;
    };
    !payload.is_empty()
        && payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
}

impl Database {
    /// Set (or, with "", remove) the local user's picture, signed now.
    pub fn set_own_profile_picture(
        &self,
        user_id: SqliteUuid,
        data_url: &str,
    ) -> SqliteResult<Authorship> {
        if !is_valid_profile_picture(data_url) {
            return Err(authorship_error("not a supported image, or too large"));
        }
        let conn = self.conn.lock().unwrap();
        let authorship = sign_as_local_author(
            &conn,
            user_id,
            now_millis(),
            &Authored::ProfilePicture { data_url },
        )?;
        store_picture(&conn, user_id, data_url, &authorship)?;
        Ok(authorship)
    }

    /// The local user's signed picture for sending to friends: (data_url,
    /// authorship), or None if they never set one.
    pub fn own_profile_picture(
        &self,
        user_id: SqliteUuid,
    ) -> SqliteResult<Option<(String, Authorship)>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COALESCE(profile_picture, ''), public_key, profile_picture_updated_at, profile_picture_signature
             FROM users WHERE id = ?1 AND profile_picture_signature IS NOT NULL",
            params![user_id],
            |row| {
                Ok((
                    row.get(0)?,
                    Authorship {
                        author_public_key: row.get(1)?,
                        posted_at: row.get(2)?,
                        signature: row.get(3)?,
                    },
                ))
            },
        )
        .optional()
    }

    /// Store a friend's picture as received. Rejected unless it is a valid
    /// picture signed by the identity key we hold for its owner. Returns true
    /// if it replaced what we had; an older or equal one is ignored (false).
    pub fn apply_profile_picture(
        &self,
        data_url: &str,
        authorship: &Authorship,
    ) -> SqliteResult<bool> {
        if !is_valid_profile_picture(data_url) {
            return Err(authorship_error("not a supported image, or too large"));
        }
        let conn = self.conn.lock().unwrap();
        let owner = verify_known_author(&conn, authorship, &Authored::ProfilePicture { data_url })?;
        let stored_at: Option<i64> = conn
            .query_row(
                "SELECT profile_picture_updated_at FROM users WHERE id = ?1",
                params![owner],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if stored_at.is_some_and(|t| t >= authorship.posted_at) {
            return Ok(false);
        }
        store_picture(&conn, owner, data_url, authorship)?;
        Ok(true)
    }
}

fn store_picture(
    conn: &rusqlite::Connection,
    user_id: SqliteUuid,
    data_url: &str,
    authorship: &Authorship,
) -> SqliteResult<()> {
    let picture = (!data_url.is_empty()).then_some(data_url);
    conn.execute(
        "UPDATE users SET profile_picture = ?1, profile_picture_updated_at = ?2,
                profile_picture_signature = ?3, updated_at = ?4
         WHERE id = ?5",
        params![
            picture,
            authorship.posted_at,
            &authorship.signature,
            chrono::Utc::now().to_rfc3339(),
            user_id
        ],
    )?;
    Ok(())
}
