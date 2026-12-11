//! Author signatures for content.
//!
//! Every post, comment, reaction and direct message carries `posted_at` (the
//! AUTHOR's clock, unix milliseconds) and the author's Ed25519 signature over
//! the item's identifying fields, its content and that timestamp.
//!
//! The sealed envelope's signature only proves who SENT a message. That is
//! enough while authors deliver their own content, but content also travels
//! second-hand: a friend re-sends what they hold when we restore from the
//! recovery phrase, and our own devices sync each other. The author signature
//! travels with the item and is stored with it, so whoever passes it along,
//! the receiver can check who wrote it, that it is unaltered, and when it was
//! posted. `posted_at` is therefore what the UI shows and sorts by; the local
//! `created_at` column only records when this device saved the row.

use serde::{Deserialize, Serialize};

use crate::app::Database;

/// Domain separation: these signatures can never be confused with envelope,
/// profile or pre-key signatures made by the same identity key.
const DOMAIN: &str = "cipher-social authored-content v1";

/// The fields of an item that its author signs. Ids are part of the signed
/// bytes so a signature cannot be lifted onto a different item.
#[derive(Debug, Clone, Copy)]
pub enum Authored<'a> {
    Post {
        post_id: &'a str,
        content: &'a str,
    },
    Comment {
        comment_id: &'a str,
        post_id: &'a str,
        parent_comment_id: Option<&'a str>,
        content: &'a str,
    },
    Reaction {
        post_id: &'a str,
        emoji: &'a str,
        /// "add" or "remove"
        action: &'a str,
    },
    DirectMessage {
        message_id: &'a str,
        recipient_public_key: &'a str,
        content: &'a str,
    },
    /// The author's own profile picture (a data:image URL; empty = removed).
    /// posted_at orders updates, so an older picture can't replace a newer one.
    ProfilePicture {
        data_url: &'a str,
    },
}

impl Authored<'_> {
    fn kind(&self) -> &'static str {
        match self {
            Authored::Post { .. } => "post",
            Authored::Comment { .. } => "comment",
            Authored::Reaction { .. } => "reaction",
            Authored::DirectMessage { .. } => "direct_message",
            Authored::ProfilePicture { .. } => "profile_picture",
        }
    }

    fn fields(&self) -> Vec<&str> {
        match *self {
            Authored::Post { post_id, content } => vec![post_id, content],
            Authored::Comment {
                comment_id,
                post_id,
                parent_comment_id,
                content,
            } => vec![
                comment_id,
                post_id,
                parent_comment_id.unwrap_or(""),
                content,
            ],
            Authored::Reaction {
                post_id,
                emoji,
                action,
            } => vec![post_id, emoji, action],
            Authored::DirectMessage {
                message_id,
                recipient_public_key,
                content,
            } => vec![message_id, recipient_public_key, content],
            Authored::ProfilePicture { data_url } => vec![data_url],
        }
    }
}

/// The exact text that is signed. Every field is length-prefixed so no two
/// different items can produce the same text (e.g. by moving characters
/// between adjacent fields).
fn signing_text(author_public_key: &str, posted_at: i64, item: &Authored) -> String {
    let posted_at = posted_at.to_string();
    let mut parts = vec![DOMAIN, item.kind(), author_public_key, posted_at.as_str()];
    parts.extend(item.fields());
    parts
        .iter()
        .map(|p| format!("{}:{}", p.len(), p))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Sign `item` as written by `author_public_key` at `posted_at` (unix ms).
pub fn sign_authored(
    signing_private_key: &str,
    author_public_key: &str,
    posted_at: i64,
    item: &Authored,
) -> Result<String, String> {
    Database::sign_message(
        &signing_text(author_public_key, posted_at, item),
        signing_private_key,
    )
}

/// True only if `signature` is `author_public_key`'s signature over exactly
/// this item and `posted_at`.
pub fn verify_authored(
    author_public_key: &str,
    posted_at: i64,
    item: &Authored,
    signature: &str,
) -> bool {
    Database::verify_signature(
        &signing_text(author_public_key, posted_at, item),
        signature,
        author_public_key,
    )
}

/// An item's proof of authorship, carried on the wire with the item and
/// stored next to it, so it survives any number of hand-offs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Authorship {
    /// The author's Ed25519 identity key (base64)
    pub author_public_key: String,
    /// When the author posted it: the author's clock, unix milliseconds
    pub posted_at: i64,
    /// The author's signature over the item and `posted_at` (base64)
    pub signature: String,
}

impl Authorship {
    pub fn sign(
        signing_private_key: &str,
        author_public_key: &str,
        posted_at: i64,
        item: &Authored,
    ) -> Result<Self, String> {
        Ok(Authorship {
            author_public_key: author_public_key.to_string(),
            posted_at,
            signature: sign_authored(signing_private_key, author_public_key, posted_at, item)?,
        })
    }

    /// True only if this is the author's valid signature over `item`.
    pub fn verifies(&self, item: &Authored) -> bool {
        verify_authored(
            &self.author_public_key,
            self.posted_at,
            item,
            &self.signature,
        )
    }
}

/// The author's clock, in the unit `posted_at` uses.
pub fn now_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
