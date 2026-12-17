//! A session advances only after a complete assistant reply. History stays outside Memory exports.
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::path::Path;

const APP_ID: u32 = 0x41594B44;
const MAX_TURNS: usize = 24;
const MAX_HISTORY_BYTES: usize = 256 * 1024;

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    User,
    Desktop,
    Reflection,
}

#[derive(Serialize, Deserialize)]
pub struct Turn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    pub source: Source,
    pub text: String,
    pub reply: String,
}

#[derive(Default, Serialize)]
pub struct History {
    pub revision: i64,
    pub turns: Vec<Turn>,
}

impl History {
    pub fn append(&mut self, turn: Turn) {
        self.turns.push(turn);
        let mut bytes = 0;
        let keep = self
            .turns
            .iter()
            .rev()
            .take(MAX_TURNS)
            .take_while(|t| {
                bytes += t.text.len() + t.reply.len();
                bytes <= MAX_HISTORY_BYTES
            })
            .count();
        self.turns.drain(..self.turns.len() - keep);
    }
}

pub struct Dialogues(Connection);

pub fn check_session(session: &str) -> Result<(), &'static str> {
    if session.trim().is_empty() || session.len() > 128 || session.chars().any(char::is_control) {
        return Err("invalid_session");
    }
    Ok(())
}

fn db<T>(result: rusqlite::Result<T>) -> Result<T, &'static str> {
    result.map_err(|_| "dialogue_storage_error")
}

impl Dialogues {
    pub fn open(path: &Path) -> Result<Self, &'static str> {
        let mut conn = db(Connection::open(path))?;
        let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
        let _ = conn.pragma_update(None, "temp_store", "MEMORY");
        let tx = db(conn.transaction_with_behavior(TransactionBehavior::Immediate))?;
        let app: u32 = db(tx.query_row("PRAGMA application_id", [], |r| r.get(0)))?;
        let version: u32 = db(tx.query_row("PRAGMA user_version", [], |r| r.get(0)))?;
        if (app, version) == (0, 0)
            && db(tx.query_row("SELECT count(*) FROM sqlite_schema", [], |r| {
                r.get::<_, i64>(0)
            }))? == 0
        {
            db(tx.execute_batch("CREATE TABLE sessions(id TEXT PRIMARY KEY, revision INTEGER NOT NULL, turns TEXT NOT NULL) WITHOUT ROWID;"))?;
            db(tx.pragma_update(None, "application_id", APP_ID))?;
            db(tx.pragma_update(None, "user_version", 1))?;
        } else if (app, version) != (APP_ID, 1) {
            return Err("unsupported_dialogue_database");
        }
        db(tx.commit())?;
        Ok(Self(conn))
    }

    pub fn policy(&self) -> Result<crate::autonomy::Policy, &'static str> {
        if !db(self.0.table_exists(None, "autonomy"))? {
            return Ok(Default::default());
        }
        let text: String = db(self
            .0
            .query_row("SELECT body FROM autonomy WHERE id=1", [], |r| r.get(0)))?;
        serde_json::from_str(&text).map_err(|_| "invalid_autonomy")
    }
    pub fn update_policy(
        &mut self,
        change: impl FnOnce(&mut crate::autonomy::Policy) -> Result<(), &'static str>,
    ) -> Result<crate::autonomy::Policy, &'static str> {
        let tx = db(self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate))?;
        db(tx.execute_batch("CREATE TABLE IF NOT EXISTS autonomy(id INTEGER PRIMARY KEY CHECK(id=1),body TEXT NOT NULL)"))?;
        let prev: Option<String> = db(tx
            .query_row("SELECT body FROM autonomy WHERE id=1", [], |r| r.get(0))
            .optional())?;
        let mut policy = match prev {
            None => Default::default(),
            Some(s) => serde_json::from_str(&s).map_err(|_| "invalid_autonomy")?,
        };
        change(&mut policy)?;
        db(tx.execute(
            "INSERT OR REPLACE INTO autonomy VALUES(1,?1)",
            [serde_json::to_string(&policy).unwrap()],
        ))?;
        db(tx.commit())?;
        Ok(policy)
    }

    pub fn load(&self, session: &str) -> Result<History, &'static str> {
        check_session(session)?;
        let row: Option<(i64, String)> = db(self
            .0
            .query_row(
                "SELECT revision,turns FROM sessions WHERE id=?1",
                [session],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional())?;
        match row {
            None => Ok(History::default()),
            Some((revision, text)) => Ok(History {
                revision,
                turns: serde_json::from_str(&text).map_err(|_| "invalid_history")?,
            }),
        }
    }

    pub fn save(&self, session: &str, history: &History) -> Result<i64, &'static str> {
        save(&self.0, session, history, false)
    }
}

pub fn save(
    conn: &Connection,
    session: &str,
    history: &History,
    attached: bool,
) -> Result<i64, &'static str> {
    check_session(session)?;
    let table = if attached {
        "recent.sessions"
    } else {
        "sessions"
    };
    let turns = serde_json::to_string(&history.turns).map_err(|_| "invalid_history")?;
    let changed = if history.revision == 0 {
        db(conn.execute(
            &format!("INSERT INTO {table} VALUES(?1,1,?2) ON CONFLICT(id) DO NOTHING"),
            params![session, turns],
        ))?
    } else {
        db(conn.execute(
            &format!(
                "UPDATE {table} SET revision=revision+1, turns=?2 WHERE id=?1 AND revision=?3"
            ),
            params![session, turns, history.revision],
        ))?
    };
    if changed == 0 {
        return Err("session_conflict");
    }
    Ok(history.revision + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_drop_oldest_whole_turns_under_both_limits() {
        let mut history = History::default();
        for i in 0..MAX_TURNS + 1 {
            history.append(Turn {
                delivery_id: None,
                memory_id: None,
                references: vec![],
                source: Source::User,
                text: i.to_string(),
                reply: "ok".into(),
            });
        }
        assert_eq!(history.turns.len(), MAX_TURNS);
        assert_eq!(history.turns[0].text, "1");
        for _ in 0..5 {
            history.append(Turn {
                delivery_id: None,
                memory_id: None,
                references: vec![],
                source: Source::Desktop,
                text: "a".into(),
                reply: "b".repeat(MAX_HISTORY_BYTES / 4 - 1),
            });
        }
        assert_eq!(history.turns.len(), 4);
        assert!(history.turns.iter().all(|t| t.text == "a"));
    }
}
