use rusqlite::{Connection, Result as SqliteResult};
use std::sync::{Arc, Mutex};

use crate::app::types::NotificationServer;

// Database wrapper
#[derive(Clone)]
pub struct Database {
    pub conn: Arc<Mutex<Connection>>,
    pub notification_server: Arc<NotificationServer>,
}

impl Database {
    pub fn new(db_path: &str) -> SqliteResult<Self> {
        let conn = Connection::open(db_path)?;

        // Enable WAL mode for better concurrency
        // WAL allows readers to not block writers and vice versa
        // This prevents deadlocks between frontend queries and network handler writes
        // foreign_keys is OFF by default per-connection in SQLite, which silently
        // turns every ON DELETE CASCADE in the schema into a no-op (deleting a post
        // would leave its comments, reactions and media BLOBs on disk forever).
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;",
        )?;

        // Create all tables
        schema::create_tables(&conn)?;

        // Run migrations
        schema::run_migrations(&conn)?;

        // Clean up rows stranded while FK enforcement was off
        schema::cleanup_orphans(&conn)?;

        // Initialize notification server
        let notification_server = Arc::new(NotificationServer::new());

        Ok(Database {
            conn: Arc::new(Mutex::new(conn)),
            notification_server,
        })
    }

    /// Delete every row from every table (sign-out wipe). The connection stays
    /// open so the app can create a fresh identity without a restart.
    ///
    /// Foreign keys are switched off for the delete pass: every table is
    /// emptied anyway, and clearing in arbitrary order would trip constraints.
    /// VACUUM then rewrites the file (resetting AUTOINCREMENT) and the WAL is
    /// truncated so nothing from the old session survives on disk.
    pub fn clear_all_data(&self) -> SqliteResult<()> {
        let conn = self.conn.lock().unwrap();

        let mut tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master \
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            )?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        let cleared = tables.len();

        conn.execute_batch("PRAGMA foreign_keys=OFF;")?;
        while let Some(table) = tables.pop() {
            // Table names come from sqlite_master, but quote-escape anyway.
            let quoted = table.replace('"', "\"\"");
            conn.execute(&format!("DELETE FROM \"{}\"", quoted), [])?;
        }
        // app_settings is wiped like every other table, but the app assumes
        // its rows (storage limits, device_id) always exist - re-seed them.
        schema::ensure_default_settings(&conn)?;
        conn.execute_batch(
            "PRAGMA foreign_keys=ON; \
             VACUUM; \
             PRAGMA wal_checkpoint(TRUNCATE);",
        )?;

        println!("[DB] All local data cleared ({} tables emptied)", cleared);
        Ok(())
    }

    /// Checkpoint the WAL file to ensure all data is written to the main database
    /// Call this before app goes to background or quits to prevent data loss
    pub fn checkpoint(&self) -> SqliteResult<()> {
        let conn = self.conn.lock().unwrap();
        // TRUNCATE mode: checkpoint and truncate the WAL file to zero bytes
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        println!("[DB] WAL checkpoint completed");
        Ok(())
    }
}

// Module declarations
mod authored;
pub use authored::is_authorship_rejection;
mod communities;
pub mod crypto;
mod devices;
mod friends;
pub use friends::{FriendHandshakeOutcome, FriendHandshakePeer};
mod media;
mod messaging;
mod notifications;
mod pending_messages;
mod posts;
pub mod prekeys;
mod profile_pictures;
mod safety;
mod schema;
pub mod settings;
pub mod sync;
mod users;
mod utils;
