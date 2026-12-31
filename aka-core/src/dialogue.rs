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
    pub replied_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_id: Option<String>,
    // None is legacy or outside desktop chat. An empty list means no task was committed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_ids: Option<Vec<String>>,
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
    #[serde(skip)]
    pub topics: crate::topics::Topics,
    #[serde(skip)]
    pub messages: Vec<crate::transcript::Message>,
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

pub struct Dialogues(pub(crate) Connection);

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
            db(crate::storage::schema::init_dialogue_core(&tx))?;
            db(tx.pragma_update(None, "application_id", APP_ID))?;
            db(tx.pragma_update(None, "user_version", 1))?;
        } else if (app, version) != (APP_ID, 1) {
            return Err("unsupported_dialogue_database");
        }
        db(crate::transcript::init(&tx))?;
        db(crate::storage::schema::init_dialogue_runtime(&tx))?;
        db(tx.commit())?;
        Ok(Self(conn))
    }

    pub fn pause(&self, session: &str, body: &serde_json::Value) -> Result<(), &'static str> {
        db(self.0.execute("INSERT INTO paused_turns VALUES(?1,?2)", params![session, body.to_string()]))?;
        Ok(())
    }

    pub fn paused(&self, session: &str) -> Result<Vec<serde_json::Value>, &'static str> {
        let mut stmt = db(self.0.prepare("SELECT body FROM paused_turns WHERE session=?1 ORDER BY rowid DESC LIMIT 8"))?;
        let rows = db(stmt.query_map([session], |r| r.get::<_, String>(0)))?;
        let mut items = Vec::new();
        for row in rows {
            items.push(serde_json::from_str(&db(row)?).map_err(|_| "invalid_paused_turn")?);
        }
        items.reverse();
        Ok(items)
    }

    pub fn policy(&self) -> Result<crate::autonomy::Policy, &'static str> {
        let text: Option<String> = db(self
            .0
            .query_row("SELECT body FROM autonomy WHERE id=1", [], |r| r.get(0))
            .optional())?;
        match text {
            None => Ok(Default::default()),
            Some(s) => serde_json::from_str(&s).map_err(|_| "invalid_autonomy"),
        }
    }
    pub fn update_policy(
        &mut self,
        change: impl FnOnce(&mut crate::autonomy::Policy) -> Result<(), &'static str>,
    ) -> Result<crate::autonomy::Policy, &'static str> {
        self.update_policy_from("policy", chrono::Utc::now().timestamp(), change)
    }

    pub(crate) fn update_policy_from(
        &mut self,
        origin: &'static str,
        now: i64,
        change: impl FnOnce(&mut crate::autonomy::Policy) -> Result<(), &'static str>,
    ) -> Result<crate::autonomy::Policy, &'static str> {
        let tx = db(self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate))?;
        let prev: Option<String> = db(tx
            .query_row("SELECT body FROM autonomy WHERE id=1", [], |r| r.get(0))
            .optional())?;
        let mut policy: crate::autonomy::Policy = match prev {
            None => Default::default(),
            Some(s) => serde_json::from_str(&s).map_err(|_| "invalid_autonomy")?,
        };
        let before = policy.clone();
        let was_sleeping = policy.sleeping;
        let previous = policy.session.clone();
        change(&mut policy)?;
        if (!policy.sharing || policy.session != previous) && db(tx.table_exists(None, "life_share"))? {
            db(tx.execute("DELETE FROM life_share WHERE session=?1 AND json_extract(body,'$.pending')=1", [&previous]))?;
        }
        crate::bedtime::record_transition(&tx, &before, &policy, now, origin)?;
        if was_sleeping && (!policy.sleeping || previous != policy.session) {
            db(crate::routine::rest(&tx, &previous, false, now))?;
        }
        if policy.sleeping && (!was_sleeping || previous != policy.session) {
            db(crate::routine::rest(&tx, &policy.session, true, now))?;
            crate::life::observe(&tx, now)?;
        }
        db(tx.execute(
            "INSERT OR REPLACE INTO autonomy VALUES(1,?1)",
            [serde_json::to_string(&policy).unwrap()],
        ))?;
        db(tx.commit())?;
        Ok(policy)
    }

    pub fn load(&self, session: &str) -> Result<History, &'static str> {
        check_session(session)?;
        let row: Option<(i64, String, Option<String>)> = db(self
            .0
            .query_row(
                "SELECT s.revision,s.turns,t.body FROM sessions s
                 LEFT JOIN open_topics t ON t.session=s.id AND t.revision=s.revision WHERE s.id=?1",
                [session],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional())?;
        match row {
            None => Ok(History::default()),
            Some((revision, text, topics)) => Ok(History {
                messages: vec![],
                topics: serde_json::from_str(topics.as_deref().unwrap_or("[]"))
                    .map_err(|_| "invalid_topics")?,
                revision,
                turns: serde_json::from_str(&text).map_err(|_| "invalid_history")?,
            }),
        }
    }

    pub fn save(&self, session: &str, history: &History) -> Result<i64, &'static str> {
        let tx = db(self.0.unchecked_transaction())?;
        let revision = save(&tx, session, history, false)?;
        db(tx.commit())?;
        Ok(revision)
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
    let unfinished = if attached { "recent.unfinished" } else { "unfinished" };
    if history.turns.is_empty() {
        db(conn.execute(if attached{"DELETE FROM recent.life_episode WHERE session=?1"}else{"DELETE FROM life_episode WHERE session=?1"},[session]))?;
        db(conn.execute(if attached{"DELETE FROM recent.life_choices WHERE session=?1"}else{"DELETE FROM life_choices WHERE session=?1"},[session]))?;
        if session=="desktop"{
            db(conn.execute(if attached{"DELETE FROM recent.life_span WHERE session=?1"}else{"DELETE FROM life_span WHERE session=?1"},[session]))?;
            db(conn.execute(if attached{"DELETE FROM recent.commitments"}else{"DELETE FROM commitments"},[]))?;
        }
        db(conn.execute(&format!("DELETE FROM {unfinished} WHERE session=?1"),[session]))?;
        let coach=if attached {"recent.companion"}else{"companion"};
        db(conn.execute(&format!("UPDATE {coach} SET body=json_remove(json_set(body,'$.rows',json('[]')),'$.wonder','$.later') WHERE session=?1"),[session]))?;
        let prefs=if attached {"recent.daily_preferences"}else{"daily_preferences"};
        db(conn.execute(&format!("UPDATE {prefs} SET body=json_set(body,'$.relations',json(coalesce((SELECT json_group_array(json(value)) FROM json_each(body,'$.relations') WHERE json_array_length(value,'$.proof')=0),'[]'))) WHERE session=?1"),[session]))?;
    } else {
        for m in history.messages.iter().filter(|m|m.role=="user") {
            db(conn.execute(&format!("DELETE FROM {unfinished} WHERE session=?1 AND key=?2"),params![session,m.id]))?;
        }
    }
    db(crate::transcript::write(conn, attached, session, &history.messages, history.turns.last()))?;
    if history.turns.is_empty() && db(conn.table_exists(None,"life_share"))? {
        db(conn.execute("DELETE FROM life_share WHERE session=?1", [session]))?;
        db(conn.execute("DELETE FROM life_reflection WHERE session=?1", [session]))?;
    }
    let topics = if attached { "recent.open_topics" } else { "open_topics" };
    let body = serde_json::to_string(&history.topics).map_err(|_| "invalid_topics")?;
    db(conn.execute(
        &format!("INSERT OR REPLACE INTO {topics}(session,revision,body) VALUES(?1,?2,?3)"),
        params![session, history.revision + 1, body],
    ))?;
    if history.turns.last().is_none_or(|t| matches!(t.source, Source::User)) {
        let paused = if attached { "recent.paused_turns" } else { "paused_turns" };
        db(conn.execute(&format!("DELETE FROM {paused} WHERE session=?1"), [session]))?;
    }
    Ok(history.revision + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_dialogue_schema_commits_once_and_reopens_without_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dialogue.sqlite3");
        for _ in 0..2 {
            let d = Dialogues::open(&path).unwrap();
            assert!(d.0.table_exists(None, "presence").unwrap());
            drop(d);
            // SQLite's rollback-journal file change counter is big-endian at offset 24.
            let header = std::fs::read(&path).unwrap();
            assert_eq!(u32::from_be_bytes(header[24..28].try_into().unwrap()), 1);
        }
    }

    #[test]
    fn failed_runtime_index_creation_rolls_back_the_entire_schema_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dialogue.sqlite3");
        let d = Dialogues::open(&path).unwrap();
        d.0.execute_batch(
            "INSERT INTO sessions VALUES ('desktop', 7, '[]');
             DROP TABLE open_topics;
             DROP INDEX span_session;
             ALTER TABLE life_span RENAME COLUMN session TO legacy_session;",
        ).unwrap();
        drop(d);

        assert!(matches!(Dialogues::open(&path), Err("dialogue_storage_error")));
        let db = Connection::open(&path).unwrap();
        assert!(!db.table_exists(None, "open_topics").unwrap());
        db.execute_batch("ALTER TABLE life_span RENAME COLUMN legacy_session TO session;").unwrap();
        drop(db);
        let reopened = Dialogues::open(&path).unwrap();
        assert!(reopened.0.table_exists(None, "open_topics").unwrap());
        let revision: i64 = reopened.0.query_row(
            "SELECT revision FROM sessions WHERE id='desktop'", [], |row| row.get(0),
        ).unwrap();
        assert_eq!(revision, 7);
    }

    #[test]
    fn sessions_drop_oldest_whole_turns_under_both_limits() {
        let mut history = History::default();
        for i in 0..MAX_TURNS + 1 {
            history.append(Turn { replied_at: None,
                delivery_id: None, task_ids: None,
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
            history.append(Turn { replied_at: None,
                delivery_id: None, task_ids: None,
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
