//! Single source of truth for all SQLite schemas in aka-core.
//!
//! Two databases exist per profile:
//! - Memory database (`store.rs`): versioned documents and snapshot trust metadata.
//! - Dialogue database (`dialogue.rs`): runtime sessions, policies, activity logs,
//!   commitments, and proactive outbox.

use rusqlite::Connection;

/// Initializes core tables for a brand-new Memory database.
pub fn init_memory_core(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
         INSERT INTO state VALUES(1,0);
         CREATE TABLE documents(key TEXT PRIMARY KEY, body TEXT NOT NULL) WITHOUT ROWID;",
    )
}

/// Ensures optional/auxiliary tables on the Memory database exist (idempotent).
pub fn init_memory_auxiliary(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS snapshot_identity(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            profile TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS snapshot_checks(
            name TEXT PRIMARY KEY,
            profile TEXT NOT NULL,
            digest TEXT NOT NULL
         );",
    )
}

/// Initializes the paired-snapshot metadata table inside a snapshot copy.
pub fn init_paired_snapshot(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "DROP TABLE IF EXISTS paired_snapshot;
         CREATE TABLE paired_snapshot(digest TEXT NOT NULL, alarms BLOB);",
    )
}

/// Initializes the base `sessions` table for a brand-new Dialogue database.
pub fn init_dialogue_core(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE sessions(
            id TEXT PRIMARY KEY,
            revision INTEGER NOT NULL,
            turns TEXT NOT NULL
         ) WITHOUT ROWID;",
    )
}

/// Initializes the `transcript` table and its pagination index.
/// Called during Dialogue open before optional legacy backfill from `sessions`.
pub fn init_transcript_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS transcript(
            seq INTEGER PRIMARY KEY,
            session TEXT NOT NULL,
            key TEXT NOT NULL,
            role TEXT NOT NULL,
            ts TEXT,
            text TEXT NOT NULL,
            images INTEGER NOT NULL,
            refs TEXT NOT NULL,
            UNIQUE(session,key)
         );
         CREATE INDEX IF NOT EXISTS transcript_page ON transcript(session,seq);",
    )
}

/// Ensures all runtime tables on the Dialogue database exist (idempotent).
/// Replaces scattered `CREATE TABLE IF NOT EXISTS` calls previously spread across
/// dialogue, routine, life, daily, and commitments modules.
pub fn init_dialogue_runtime(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS open_topics(
            session TEXT PRIMARY KEY,
            revision INTEGER NOT NULL,
            body TEXT NOT NULL
         ) WITHOUT ROWID;

         CREATE TABLE IF NOT EXISTS companion(
            session TEXT PRIMARY KEY,
            body TEXT NOT NULL
         );

         CREATE TABLE IF NOT EXISTS unfinished(
            session TEXT NOT NULL,
            key TEXT NOT NULL,
            owner INTEGER NOT NULL,
            step TEXT,
            PRIMARY KEY(session,key)
         );

         CREATE TABLE IF NOT EXISTS paused_turns(
            session TEXT NOT NULL,
            body TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS paused_session ON paused_turns(session);

         CREATE TABLE IF NOT EXISTS autonomy(
            id INTEGER PRIMARY KEY CHECK(id=1),
            body TEXT NOT NULL
         );

         CREATE TABLE IF NOT EXISTS routine(
            session TEXT NOT NULL,
            kind TEXT NOT NULL,
            started INTEGER NOT NULL,
            ended INTEGER CHECK(ended >= started OR (ended IS NULL AND kind='rest'))
         );
         CREATE INDEX IF NOT EXISTS routine_by_time ON routine(session,started);
         CREATE INDEX IF NOT EXISTS routine_by_kind ON routine(session,kind,ended);
         CREATE UNIQUE INDEX IF NOT EXISTS routine_open ON routine(session) WHERE ended IS NULL;

         CREATE TABLE IF NOT EXISTS life_span(
            seq INTEGER PRIMARY KEY,
            session TEXT NOT NULL,
            kind TEXT NOT NULL,
            first INTEGER NOT NULL,
            last INTEGER NOT NULL,
            samples INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS span_session ON life_span(session,seq);

         CREATE TABLE IF NOT EXISTS life_episode(
            seq INTEGER PRIMARY KEY,
            session TEXT NOT NULL,
            occurred INTEGER NOT NULL,
            link TEXT UNIQUE,
            body TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS episode_session ON life_episode(session,seq);

         CREATE TABLE IF NOT EXISTS life_choices(
            seq INTEGER PRIMARY KEY,
            session TEXT NOT NULL,
            started INTEGER NOT NULL,
            finished INTEGER,
            outcome TEXT
         );
         CREATE INDEX IF NOT EXISTS choice_session ON life_choices(session,seq);

         CREATE TABLE IF NOT EXISTS life_clock(
            id INTEGER PRIMARY KEY CHECK(id=1),
            seen INTEGER NOT NULL
         );

         CREATE TABLE IF NOT EXISTS life_reflection(
            session TEXT PRIMARY KEY,
            started INTEGER NOT NULL,
            finished INTEGER,
            outcome TEXT
         ) WITHOUT ROWID;

         CREATE TABLE IF NOT EXISTS life_share(
            seq INTEGER PRIMARY KEY,
            session TEXT NOT NULL,
            id TEXT NOT NULL UNIQUE,
            dedup TEXT NOT NULL UNIQUE,
            created INTEGER NOT NULL,
            body TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS life_share_session ON life_share(session, seq);

         CREATE TABLE IF NOT EXISTS daily_preferences(
            session TEXT PRIMARY KEY,
            body TEXT NOT NULL
         );

         CREATE TABLE IF NOT EXISTS commitments(
            id TEXT PRIMARY KEY,
            body TEXT NOT NULL
         );

         CREATE TABLE IF NOT EXISTS presence(
            seq INTEGER PRIMARY KEY,
            kind TEXT NOT NULL,
            at INTEGER NOT NULL
         );",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_schema_initializes_cleanly_and_is_idempotent() {
        let conn = Connection::open_in_memory().unwrap();
        init_memory_core(&conn).unwrap();
        init_memory_auxiliary(&conn).unwrap();
        init_memory_auxiliary(&conn).unwrap();

        for table in ["state", "documents", "snapshot_identity", "snapshot_checks"] {
            assert!(
                conn.table_exists(None, table).unwrap(),
                "missing memory table: {table}"
            );
        }
    }

    #[test]
    fn dialogue_schema_initializes_all_runtime_tables_idempotently() {
        let conn = Connection::open_in_memory().unwrap();
        init_dialogue_core(&conn).unwrap();
        init_transcript_table(&conn).unwrap();
        init_dialogue_runtime(&conn).unwrap();
        init_dialogue_runtime(&conn).unwrap();

        for table in [
            "sessions",
            "open_topics",
            "transcript",
            "companion",
            "unfinished",
            "paused_turns",
            "autonomy",
            "routine",
            "life_span",
            "life_episode",
            "life_choices",
            "life_clock",
            "life_reflection",
            "life_share",
            "daily_preferences",
            "commitments",
            "presence",
        ] {
            assert!(
                conn.table_exists(None, table).unwrap(),
                "missing dialogue table: {table}"
            );
        }
    }
}
