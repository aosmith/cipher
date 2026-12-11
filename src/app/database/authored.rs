//! Signing and verifying authored content (posts, comments, reactions, direct
//! messages) against the identity keys this database already holds.
//!
//! Local content is signed with the local user's Ed25519 identity key when it
//! is created. Received content is accepted only if its author signature
//! verifies against the identity key WE already hold for the claimed author
//! (learned from their invite / handshake), never against a key the message
//! supplies: the key on the wire only names which known user wrote it.

use rusqlite::{params, Connection, OptionalExtension, Result as SqliteResult};

use crate::app::crypto::{Authored, Authorship};
use crate::app::types::SqliteUuid;

/// A storage-layer error for content whose authorship is missing or invalid.
pub(crate) fn authorship_error(message: impl Into<String>) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message.into(),
    )))
}

/// True if `err` means the content was REJECTED (missing, invalid or unknown
/// authorship) rather than a storage failure. Rejected content must be
/// dropped, not retried: no amount of redelivery makes a bad signature valid.
pub fn is_authorship_rejection(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::ToSqlConversionFailure(inner)
            if inner
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::InvalidData)
    )
}

/// Sign `item` as `author_id`, a local identity whose private key we hold.
pub(crate) fn sign_as_local_author(
    conn: &Connection,
    author_id: SqliteUuid,
    posted_at: i64,
    item: &Authored,
) -> SqliteResult<Authorship> {
    let (public_key, private_key): (Option<String>, Option<String>) = conn.query_row(
        "SELECT public_key, private_key FROM users WHERE id = ?1",
        params![author_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    match (public_key, private_key) {
        (Some(public_key), Some(private_key)) => {
            Authorship::sign(&private_key, &public_key, posted_at, item).map_err(authorship_error)
        }
        _ => Err(authorship_error(format!(
            "cannot sign as {}: not a local identity",
            author_id
        ))),
    }
}

/// The identity key we already hold for `user_id`, if any.
pub(crate) fn known_public_key(
    conn: &Connection,
    user_id: SqliteUuid,
) -> SqliteResult<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT public_key FROM users WHERE id = ?1",
            params![user_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// Accept `authorship` for `item` only if it verifies against the identity key
/// we already hold for the claimed author. Returns the author's user id.
pub(crate) fn verify_known_author(
    conn: &Connection,
    authorship: &Authorship,
    item: &Authored,
) -> SqliteResult<SqliteUuid> {
    let author_id = SqliteUuid::from_public_key(&authorship.author_public_key);
    let known = known_public_key(conn, author_id)?
        .ok_or_else(|| authorship_error("author is not a known user"))?;
    if known != authorship.author_public_key {
        return Err(authorship_error(
            "author key does not match the key we hold",
        ));
    }
    if !authorship.verifies(item) {
        return Err(authorship_error("invalid author signature"));
    }
    Ok(author_id)
}
