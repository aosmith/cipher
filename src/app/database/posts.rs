use chrono::Utc;
use rusqlite::{params, OptionalExtension, Result as SqliteResult};

use super::authored::{sign_as_local_author, verify_known_author};
use crate::app::crypto::{now_millis, Authored, Authorship};
use crate::app::types::{Post, PostComment, PostReaction, SqliteUuid};
use crate::app::Database;

impl Database {
    /// The author's posted_at (unix ms) of the most recent post we hold from
    /// `author_id`, or None if we have none. The watermark for friend-content
    /// backfill: we ask a friend for posts they posted after this.
    pub fn newest_post_time_from_author(&self, author_id: SqliteUuid) -> SqliteResult<Option<i64>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT MAX(posted_at) FROM posts WHERE user_id = ?1",
            params![author_id],
            |row| row.get::<_, Option<i64>>(0),
        )
    }

    /// The newest posted_at (unix ms) of anything `author_id` wrote that this
    /// device holds - posts, comments, reactions or direct messages - or None.
    /// A device asks friends to hand back its user's own content posted after
    /// this, so a device restored from the recovery phrase (None -> 0) gets
    /// everything back, and every device converges on the same content.
    pub fn newest_own_authored_at(&self, author_id: SqliteUuid) -> SqliteResult<Option<i64>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT MAX(t) FROM (
                SELECT MAX(posted_at) AS t FROM posts WHERE user_id = ?1
                UNION ALL SELECT MAX(posted_at) FROM post_comments WHERE user_id = ?1
                UNION ALL SELECT MAX(posted_at) FROM post_reactions WHERE user_id = ?1
                UNION ALL SELECT MAX(posted_at) FROM messages WHERE sender_id = ?1
             )",
            params![author_id],
            |row| row.get::<_, Option<i64>>(0),
        )
    }

    /// Posts by `author_id` posted after `since_ms`, newest first, capped at
    /// `limit`, each with the authorship it was stored with. Re-sending
    /// carries the original signature, so the receiver verifies the author
    /// and sees the original posted_at whoever sends it.
    pub fn get_authored_posts_since(
        &self,
        author_id: SqliteUuid,
        since_ms: i64,
        limit: i64,
    ) -> SqliteResult<Vec<(SqliteUuid, String, Authorship)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT p.id, p.content, u.public_key, p.posted_at, p.author_signature
             FROM posts p JOIN users u ON u.id = p.user_id
             WHERE p.user_id = ?1 AND p.posted_at > ?2 AND p.author_signature IS NOT NULL
             ORDER BY p.posted_at DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![author_id, since_ms, limit], |row| {
            Ok((row.get(0)?, row.get(1)?, authorship_from_row(row, 2)?))
        })?;
        rows.collect()
    }

    /// Comments by `author_id` posted after `since_ms`, newest first, capped
    /// at `limit`, with their stored authorship. Re-sent alongside posts.
    /// Returns (comment_id, post_id, content, parent_comment_id, authorship).
    #[allow(clippy::type_complexity)]
    pub fn get_authored_comments_since(
        &self,
        author_id: SqliteUuid,
        since_ms: i64,
        limit: i64,
    ) -> SqliteResult<
        Vec<(
            SqliteUuid,
            SqliteUuid,
            String,
            Option<SqliteUuid>,
            Authorship,
        )>,
    > {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT c.id, c.post_id, c.content, c.parent_comment_id, u.public_key, c.posted_at, c.author_signature
             FROM post_comments c JOIN users u ON u.id = c.user_id
             WHERE c.user_id = ?1 AND c.posted_at > ?2 AND c.author_signature IS NOT NULL
             ORDER BY c.posted_at DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![author_id, since_ms, limit], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                authorship_from_row(row, 4)?,
            ))
        })?;
        rows.collect()
    }

    /// Reactions by `author_id` posted after `since_ms`, newest first, capped
    /// at `limit`, with their stored authorship. Returns (post_id, emoji,
    /// authorship); every stored reaction is an "add".
    pub fn get_authored_reactions_since(
        &self,
        author_id: SqliteUuid,
        since_ms: i64,
        limit: i64,
    ) -> SqliteResult<Vec<(SqliteUuid, String, Authorship)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT r.post_id, r.emoji, u.public_key, r.posted_at, r.author_signature
             FROM post_reactions r JOIN users u ON u.id = r.user_id
             WHERE r.user_id = ?1 AND r.posted_at > ?2 AND r.author_signature IS NOT NULL
             ORDER BY r.posted_at DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![author_id, since_ms, limit], |row| {
            Ok((row.get(0)?, row.get(1)?, authorship_from_row(row, 2)?))
        })?;
        rows.collect()
    }

    pub fn get_posts(&self, current_user_id: SqliteUuid) -> SqliteResult<Vec<Post>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT p.id, p.user_id, u.display_name, p.content, p.encrypted, p.pinned, p.shared_post_id, p.share_comment, p.posted_at, p.author_signature, p.created_at, p.updated_at
             FROM posts p
             INNER JOIN users u ON p.user_id = u.id
             LEFT JOIN p2p_connections f1 ON p.user_id = f1.user_id AND f1.friend_user_id = ?1
             LEFT JOIN p2p_connections f2 ON p.user_id = f2.friend_user_id AND f2.user_id = ?1
             WHERE p.user_id = ?1 OR f1.friend_user_id = ?1 OR f2.user_id = ?1
             ORDER BY p.pinned DESC, p.posted_at DESC"
        )?;

        let post_iter = stmt.query_map([current_user_id], |row| {
            Ok(Post {
                id: row.get("id")?,
                user_id: row.get("user_id")?,
                display_name: row.get("display_name")?,
                content: row.get("content")?,
                encrypted: row.get("encrypted")?,
                pinned: row.get("pinned")?,
                shared_post_id: row.get("shared_post_id")?,
                share_comment: row.get("share_comment")?,
                posted_at: row.get("posted_at")?,
                author_signature: row.get("author_signature")?,
                created_at: row.get("created_at")?,
                updated_at: row.get("updated_at")?,
            })
        })?;

        let mut posts = Vec::new();
        for post in post_iter {
            posts.push(post?);
        }
        Ok(posts)
    }

    pub fn create_post(
        &self,
        user_id: SqliteUuid,
        content: &str,
        encrypted: bool,
    ) -> SqliteResult<Post> {
        let conn = self.conn.lock().unwrap();
        let now = Utc::now().to_rfc3339();
        let post_id = SqliteUuid::new();
        let authorship = sign_as_local_author(
            &conn,
            user_id,
            now_millis(),
            &Authored::Post {
                post_id: &post_id.to_string(),
                content,
            },
        )?;

        conn.execute(
            "INSERT INTO posts (id, user_id, content, encrypted, pinned, posted_at, author_signature, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![post_id, user_id, content, encrypted, false, authorship.posted_at, &authorship.signature, &now, &now],
        )?;

        // Get display name for the post author
        let display_name: Option<String> = conn
            .query_row(
                "SELECT display_name FROM users WHERE id = ?1",
                [user_id],
                |row| row.get(0),
            )
            .ok();

        Ok(Post {
            id: post_id,
            user_id,
            display_name,
            content: content.to_string(),
            encrypted,
            pinned: false,
            shared_post_id: None,
            share_comment: None,
            posted_at: authorship.posted_at,
            author_signature: Some(authorship.signature),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Store a post someone else wrote (received from a friend, or our own
    /// handed back during a restore). Rejected unless `authorship` verifies
    /// against the identity key we already hold for its author; the author's
    /// signed posted_at is kept. INSERT OR IGNORE: redelivery is a no-op.
    pub fn create_post_with_id(
        &self,
        post_id: SqliteUuid,
        content: &str,
        encrypted: bool,
        authorship: &Authorship,
    ) -> SqliteResult<Post> {
        let conn = self.conn.lock().unwrap();
        let now = Utc::now().to_rfc3339();
        let user_id = verify_known_author(
            &conn,
            authorship,
            &Authored::Post {
                post_id: &post_id.to_string(),
                content,
            },
        )?;

        conn.execute(
            "INSERT OR IGNORE INTO posts (id, user_id, content, encrypted, pinned, posted_at, author_signature, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![post_id, user_id, content, encrypted, false, authorship.posted_at, &authorship.signature, &now, &now],
        )?;

        // Get display name for the post author
        let display_name: Option<String> = conn
            .query_row(
                "SELECT display_name FROM users WHERE id = ?1",
                [user_id],
                |row| row.get(0),
            )
            .ok();

        Ok(Post {
            id: post_id,
            user_id,
            display_name,
            content: content.to_string(),
            encrypted,
            pinned: false,
            shared_post_id: None,
            share_comment: None,
            posted_at: authorship.posted_at,
            author_signature: Some(authorship.signature.clone()),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Share/repost an existing post
    pub fn share_post(
        &self,
        user_id: SqliteUuid,
        original_post_id: SqliteUuid,
        share_comment: Option<String>,
    ) -> SqliteResult<Post> {
        let conn = self.conn.lock().unwrap();
        let now = Utc::now().to_rfc3339();
        let post_id = SqliteUuid::new();

        // Get the original post to check if it exists
        let original_content: String = conn.query_row(
            "SELECT content FROM posts WHERE id = ?1",
            [original_post_id],
            |row| row.get("content"),
        )?;

        let authorship = sign_as_local_author(
            &conn,
            user_id,
            now_millis(),
            &Authored::Post {
                post_id: &post_id.to_string(),
                content: &original_content,
            },
        )?;

        conn.execute(
            "INSERT INTO posts (id, user_id, content, encrypted, pinned, shared_post_id, share_comment, posted_at, author_signature, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![post_id, user_id, &original_content, false, false, original_post_id, share_comment, authorship.posted_at, &authorship.signature, &now, &now],
        )?;

        // Get display name for the post author
        let display_name: Option<String> = conn
            .query_row(
                "SELECT display_name FROM users WHERE id = ?1",
                [user_id],
                |row| row.get(0),
            )
            .ok();

        Ok(Post {
            id: post_id,
            user_id,
            display_name,
            content: original_content,
            encrypted: false,
            pinned: false,
            shared_post_id: Some(original_post_id),
            share_comment,
            posted_at: authorship.posted_at,
            author_signature: Some(authorship.signature),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Get the original post that was shared
    pub fn get_shared_post(&self, post_id: SqliteUuid) -> SqliteResult<Option<Post>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT p.id, p.user_id, u.display_name, p.content, p.encrypted, p.pinned, p.shared_post_id, p.share_comment, p.posted_at, p.author_signature, p.created_at, p.updated_at
             FROM posts p
             INNER JOIN users u ON p.user_id = u.id
             WHERE p.id = ?1"
        )?;

        let result = stmt.query_row([post_id], |row| {
            Ok(Post {
                id: row.get("id")?,
                user_id: row.get("user_id")?,
                display_name: row.get("display_name")?,
                content: row.get("content")?,
                encrypted: row.get("encrypted")?,
                pinned: row.get("pinned")?,
                shared_post_id: row.get("shared_post_id")?,
                share_comment: row.get("share_comment")?,
                posted_at: row.get("posted_at")?,
                author_signature: row.get("author_signature")?,
                created_at: row.get("created_at")?,
                updated_at: row.get("updated_at")?,
            })
        });

        match result {
            Ok(post) => Ok(Some(post)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Get all shares of a specific post
    pub fn get_post_shares(&self, original_post_id: SqliteUuid) -> SqliteResult<Vec<Post>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT p.id, p.user_id, u.display_name, p.content, p.encrypted, p.pinned, p.shared_post_id, p.share_comment, p.posted_at, p.author_signature, p.created_at, p.updated_at
             FROM posts p
             INNER JOIN users u ON p.user_id = u.id
             WHERE p.shared_post_id = ?1 ORDER BY p.posted_at DESC"
        )?;

        let post_iter = stmt.query_map([original_post_id], |row| {
            Ok(Post {
                id: row.get("id")?,
                user_id: row.get("user_id")?,
                display_name: row.get("display_name")?,
                content: row.get("content")?,
                encrypted: row.get("encrypted")?,
                pinned: row.get("pinned")?,
                shared_post_id: row.get("shared_post_id")?,
                share_comment: row.get("share_comment")?,
                posted_at: row.get("posted_at")?,
                author_signature: row.get("author_signature")?,
                created_at: row.get("created_at")?,
                updated_at: row.get("updated_at")?,
            })
        })?;

        let mut posts = Vec::new();
        for post in post_iter {
            posts.push(post?);
        }
        Ok(posts)
    }

    /// Add a reaction to a post
    pub fn add_post_reaction(
        &self,
        post_id: SqliteUuid,
        user_id: SqliteUuid,
        emoji: &str,
    ) -> SqliteResult<PostReaction> {
        let conn = self.conn.lock().unwrap();
        let authorship = sign_as_local_author(
            &conn,
            user_id,
            now_millis(),
            &Authored::Reaction {
                post_id: &post_id.to_string(),
                emoji,
                action: "add",
            },
        )?;
        insert_reaction(&conn, post_id, user_id, emoji, &authorship)
    }

    /// Store or retract a reaction someone else made, as received. Rejected
    /// unless `authorship` verifies against the key we hold for its author -
    /// that covers removals too, so nobody can retract another's reaction.
    /// `action` is "add" or "remove". Returns true only when this added a
    /// reaction this device did not already have (re-deliveries and
    /// backfilled duplicates return false), so callers alert once.
    pub fn apply_authored_reaction(
        &self,
        post_id: SqliteUuid,
        emoji: &str,
        action: &str,
        authorship: &Authorship,
    ) -> SqliteResult<bool> {
        let conn = self.conn.lock().unwrap();
        let user_id = verify_known_author(
            &conn,
            authorship,
            &Authored::Reaction {
                post_id: &post_id.to_string(),
                emoji,
                action,
            },
        )?;
        match action {
            "add" => {
                let already: bool = conn
                    .query_row(
                        "SELECT 1 FROM post_reactions WHERE post_id = ?1 AND user_id = ?2 AND emoji = ?3",
                        params![post_id, user_id, emoji],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some();
                insert_reaction(&conn, post_id, user_id, emoji, authorship)?;
                Ok(!already)
            }
            "remove" => {
                conn.execute(
                    "DELETE FROM post_reactions WHERE post_id = ?1 AND user_id = ?2 AND emoji = ?3",
                    params![post_id, user_id, emoji],
                )?;
                Ok(false)
            }
            other => Err(super::authored::authorship_error(format!(
                "unknown reaction action '{}'",
                other
            ))),
        }
    }

    /// Remove a reaction from a post
    pub fn remove_post_reaction(
        &self,
        post_id: SqliteUuid,
        user_id: SqliteUuid,
        emoji: &str,
    ) -> SqliteResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM post_reactions WHERE post_id = ?1 AND user_id = ?2 AND emoji = ?3",
            params![post_id, user_id, emoji],
        )?;
        Ok(())
    }

    /// Get all reactions for a post
    pub fn get_post_reactions(&self, post_id: SqliteUuid) -> SqliteResult<Vec<PostReaction>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT r.id, r.post_id, r.user_id, u.display_name, r.emoji, r.posted_at, r.author_signature, r.created_at
             FROM post_reactions r
             LEFT JOIN users u ON r.user_id = u.id
             WHERE r.post_id = ?1 ORDER BY r.posted_at DESC",
        )?;

        let reaction_iter = stmt.query_map([post_id], |row| {
            Ok(PostReaction {
                id: row.get("id")?,
                post_id: row.get("post_id")?,
                user_id: row.get("user_id")?,
                display_name: row.get("display_name")?,
                emoji: row.get("emoji")?,
                posted_at: row.get("posted_at")?,
                author_signature: row.get("author_signature")?,
                created_at: row.get("created_at")?,
            })
        })?;

        let mut reactions = Vec::new();
        for reaction in reaction_iter {
            reactions.push(reaction?);
        }
        Ok(reactions)
    }

    /// Get reaction summary for a post (emoji with counts)
    pub fn get_post_reaction_summary(
        &self,
        post_id: SqliteUuid,
    ) -> SqliteResult<Vec<(String, i32)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT emoji, COUNT(*) as count FROM post_reactions WHERE post_id = ?1 GROUP BY emoji ORDER BY count DESC"
        )?;

        let summary_iter = stmt.query_map([post_id], |row| {
            Ok((row.get::<_, String>("emoji")?, row.get::<_, i32>("count")?))
        })?;

        let mut summary = Vec::new();
        for item in summary_iter {
            summary.push(item?);
        }
        Ok(summary)
    }

    /// Check if a user has reacted to a post with a specific emoji
    #[allow(dead_code)]
    pub fn has_user_reacted(
        &self,
        post_id: SqliteUuid,
        user_id: SqliteUuid,
        emoji: &str,
    ) -> SqliteResult<bool> {
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM post_reactions WHERE post_id = ?1 AND user_id = ?2 AND emoji = ?3",
            params![post_id, user_id, emoji],
            |row| row.get("COUNT(*)")
        )?;
        Ok(count > 0)
    }

    /// Add a comment to a post
    pub fn add_post_comment(
        &self,
        post_id: SqliteUuid,
        user_id: SqliteUuid,
        content: &str,
        parent_comment_id: Option<SqliteUuid>,
    ) -> SqliteResult<PostComment> {
        let conn = self.conn.lock().unwrap();
        let comment_id = SqliteUuid::new();
        let parent = parent_comment_id.map(|id| id.to_string());
        let authorship = sign_as_local_author(
            &conn,
            user_id,
            now_millis(),
            &Authored::Comment {
                comment_id: &comment_id.to_string(),
                post_id: &post_id.to_string(),
                parent_comment_id: parent.as_deref(),
                content,
            },
        )?;
        insert_comment(
            &conn,
            comment_id,
            post_id,
            user_id,
            content,
            parent_comment_id,
            &authorship,
        )?;

        Ok(PostComment {
            id: comment_id,
            post_id,
            user_id,
            display_name: None, // Will be populated when fetching
            public_key: None,   // Will be populated when fetching
            content: content.to_string(),
            parent_comment_id,
            posted_at: authorship.posted_at,
            author_signature: Some(authorship.signature),
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
        })
    }

    /// Store a comment someone else wrote, as received. Rejected unless
    /// `authorship` verifies against the key we hold for its author. Returns
    /// true if newly stored (redelivery is a no-op).
    pub fn store_authored_comment(
        &self,
        comment_id: SqliteUuid,
        post_id: SqliteUuid,
        content: &str,
        parent_comment_id: Option<SqliteUuid>,
        authorship: &Authorship,
    ) -> SqliteResult<bool> {
        let conn = self.conn.lock().unwrap();
        let parent = parent_comment_id.map(|id| id.to_string());
        let user_id = verify_known_author(
            &conn,
            authorship,
            &Authored::Comment {
                comment_id: &comment_id.to_string(),
                post_id: &post_id.to_string(),
                parent_comment_id: parent.as_deref(),
                content,
            },
        )?;
        insert_comment(
            &conn,
            comment_id,
            post_id,
            user_id,
            content,
            parent_comment_id,
            authorship,
        )
    }

    /// Get all comments for a post (top-level only, for threading support)
    pub fn get_post_comments(&self, post_id: SqliteUuid) -> SqliteResult<Vec<PostComment>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT c.id, c.post_id, c.user_id, u.display_name, u.public_key, c.content, c.parent_comment_id, c.posted_at, c.author_signature, c.created_at, c.updated_at
             FROM post_comments c
             LEFT JOIN users u ON c.user_id = u.id
             WHERE c.post_id = ?1 AND c.parent_comment_id IS NULL
             ORDER BY c.posted_at ASC",
        )?;

        let comment_iter = stmt.query_map([post_id], |row| {
            Ok(PostComment {
                id: row.get("id")?,
                post_id: row.get("post_id")?,
                user_id: row.get("user_id")?,
                display_name: row.get("display_name")?,
                public_key: row.get("public_key")?,
                content: row.get("content")?,
                parent_comment_id: row.get("parent_comment_id")?,
                posted_at: row.get("posted_at")?,
                author_signature: row.get("author_signature")?,
                created_at: row.get("created_at")?,
                updated_at: row.get("updated_at")?,
            })
        })?;

        let mut comments = Vec::new();
        for comment in comment_iter {
            comments.push(comment?);
        }
        Ok(comments)
    }

    /// Get replies to a specific comment
    pub fn get_comment_replies(
        &self,
        parent_comment_id: SqliteUuid,
    ) -> SqliteResult<Vec<PostComment>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT c.id, c.post_id, c.user_id, u.display_name, u.public_key, c.content, c.parent_comment_id, c.posted_at, c.author_signature, c.created_at, c.updated_at
             FROM post_comments c
             LEFT JOIN users u ON c.user_id = u.id
             WHERE c.parent_comment_id = ?1
             ORDER BY c.posted_at ASC",
        )?;

        let comment_iter = stmt.query_map([parent_comment_id], |row| {
            Ok(PostComment {
                id: row.get("id")?,
                post_id: row.get("post_id")?,
                user_id: row.get("user_id")?,
                display_name: row.get("display_name")?,
                public_key: row.get("public_key")?,
                content: row.get("content")?,
                parent_comment_id: row.get("parent_comment_id")?,
                posted_at: row.get("posted_at")?,
                author_signature: row.get("author_signature")?,
                created_at: row.get("created_at")?,
                updated_at: row.get("updated_at")?,
            })
        })?;

        let mut comments = Vec::new();
        for comment in comment_iter {
            comments.push(comment?);
        }
        Ok(comments)
    }

    /// Delete a comment
    pub fn delete_post_comment(
        &self,
        comment_id: SqliteUuid,
        user_id: SqliteUuid,
    ) -> SqliteResult<()> {
        let conn = self.conn.lock().unwrap();

        // Verify ownership
        let owner_id: SqliteUuid = conn.query_row(
            "SELECT user_id FROM post_comments WHERE id = ?1",
            [comment_id],
            |row| row.get("user_id"),
        )?;

        if owner_id != user_id {
            return Err(rusqlite::Error::InvalidQuery);
        }

        conn.execute("DELETE FROM post_comments WHERE id = ?1", [comment_id])?;
        Ok(())
    }

    /// Get comment count for a post
    pub fn get_post_comment_count(&self, post_id: SqliteUuid) -> SqliteResult<i32> {
        let conn = self.conn.lock().unwrap();
        let count: i32 = conn.query_row(
            "SELECT COUNT(*) FROM post_comments WHERE post_id = ?1",
            [post_id],
            |row| row.get("COUNT(*)"),
        )?;
        Ok(count)
    }

    /// posted_at of a stored comment, for publishing it with the same
    /// authorship it was signed with at creation.
    pub fn comment_posted_at(&self, comment_id: SqliteUuid) -> SqliteResult<Option<i64>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT posted_at FROM post_comments WHERE id = ?1",
            [comment_id],
            |row| row.get(0),
        )
        .optional()
    }

    /// posted_at of a stored reaction, for publishing it with the same
    /// authorship it was signed with at creation.
    pub fn reaction_posted_at(
        &self,
        post_id: SqliteUuid,
        user_id: SqliteUuid,
        emoji: &str,
    ) -> SqliteResult<Option<i64>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT posted_at FROM post_reactions WHERE post_id = ?1 AND user_id = ?2 AND emoji = ?3",
            params![post_id, user_id, emoji],
            |row| row.get(0),
        )
        .optional()
    }

    /// Edit a post (only owner can edit)
    pub fn edit_post(
        &self,
        post_id: SqliteUuid,
        user_id: SqliteUuid,
        new_content: &str,
    ) -> SqliteResult<Post> {
        let conn = self.conn.lock().unwrap();

        // Verify ownership
        let owner_id: SqliteUuid = conn.query_row(
            "SELECT user_id FROM posts WHERE id = ?1",
            [post_id],
            |row| row.get("user_id"),
        )?;

        if owner_id != user_id {
            return Err(rusqlite::Error::InvalidQuery);
        }

        // The edit is the author's statement too: re-sign the new content.
        // posted_at stays the original posting time.
        let posted_at: i64 = conn.query_row(
            "SELECT posted_at FROM posts WHERE id = ?1",
            [post_id],
            |row| row.get(0),
        )?;
        let authorship = sign_as_local_author(
            &conn,
            user_id,
            posted_at,
            &Authored::Post {
                post_id: &post_id.to_string(),
                content: new_content,
            },
        )?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE posts SET content = ?1, author_signature = ?2, updated_at = ?3 WHERE id = ?4",
            params![new_content, &authorship.signature, &now, post_id],
        )?;

        // Return updated post
        let mut stmt = conn.prepare(
            "SELECT p.id, p.user_id, u.display_name, p.content, p.encrypted, p.pinned, p.shared_post_id, p.share_comment, p.posted_at, p.author_signature, p.created_at, p.updated_at
             FROM posts p
             INNER JOIN users u ON p.user_id = u.id
             WHERE p.id = ?1"
        )?;

        stmt.query_row([post_id], |row| {
            Ok(Post {
                id: row.get("id")?,
                user_id: row.get("user_id")?,
                display_name: row.get("display_name")?,
                content: row.get("content")?,
                encrypted: row.get("encrypted")?,
                pinned: row.get("pinned")?,
                shared_post_id: row.get("shared_post_id")?,
                share_comment: row.get("share_comment")?,
                posted_at: row.get("posted_at")?,
                author_signature: row.get("author_signature")?,
                created_at: row.get("created_at")?,
                updated_at: row.get("updated_at")?,
            })
        })
    }

    /// Delete a post (only owner can delete, cascade deletes handled by database)
    pub fn delete_post(&self, post_id: SqliteUuid, user_id: SqliteUuid) -> SqliteResult<()> {
        let conn = self.conn.lock().unwrap();

        // Verify ownership
        let owner_id: SqliteUuid = conn.query_row(
            "SELECT user_id FROM posts WHERE id = ?1",
            [post_id],
            |row| row.get("user_id"),
        )?;

        if owner_id != user_id {
            return Err(rusqlite::Error::InvalidQuery);
        }

        // Delete the post (cascade deletes will handle reactions, comments, and media)
        conn.execute("DELETE FROM posts WHERE id = ?1", [post_id])?;
        Ok(())
    }
}

/// Authorship stored alongside a row: (author public_key, posted_at,
/// author_signature) starting at column `first`.
fn authorship_from_row(row: &rusqlite::Row, first: usize) -> SqliteResult<Authorship> {
    Ok(Authorship {
        author_public_key: row.get(first)?,
        posted_at: row.get(first + 1)?,
        signature: row.get(first + 2)?,
    })
}

fn insert_reaction(
    conn: &rusqlite::Connection,
    post_id: SqliteUuid,
    user_id: SqliteUuid,
    emoji: &str,
    authorship: &Authorship,
) -> SqliteResult<PostReaction> {
    let now = Utc::now().to_rfc3339();
    let reaction_id = SqliteUuid::new();
    conn.execute(
        "INSERT OR REPLACE INTO post_reactions (id, post_id, user_id, emoji, posted_at, author_signature, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![reaction_id, post_id, user_id, emoji, authorship.posted_at, &authorship.signature, &now],
    )?;
    Ok(PostReaction {
        id: reaction_id,
        post_id,
        user_id,
        display_name: None, // Populated when fetching
        emoji: emoji.to_string(),
        posted_at: authorship.posted_at,
        author_signature: Some(authorship.signature.clone()),
        created_at: now,
    })
}

/// Returns true if the comment was newly stored.
fn insert_comment(
    conn: &rusqlite::Connection,
    comment_id: SqliteUuid,
    post_id: SqliteUuid,
    user_id: SqliteUuid,
    content: &str,
    parent_comment_id: Option<SqliteUuid>,
    authorship: &Authorship,
) -> SqliteResult<bool> {
    let now = Utc::now().to_rfc3339();
    let inserted = conn.execute(
        "INSERT OR IGNORE INTO post_comments (id, post_id, user_id, content, parent_comment_id, posted_at, author_signature, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        params![comment_id, post_id, user_id, content, parent_comment_id, authorship.posted_at, &authorship.signature, &now],
    )?;
    Ok(inserted > 0)
}
