//! Private per-profile runtime receipts and a bounded local outbox.
use crate::{dialogue::Dialogues, Reply};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

const RETAIN_RECEIPTS: i64 = 256;
const SHARE_TTL: i64 = 24 * 3600;

pub fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS life_clock(id INTEGER PRIMARY KEY CHECK(id=1), seen INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS life_reflection(session TEXT PRIMARY KEY, started INTEGER NOT NULL, finished INTEGER, outcome TEXT) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS life_share(
           seq INTEGER PRIMARY KEY, session TEXT NOT NULL, id TEXT NOT NULL UNIQUE,
           dedup TEXT NOT NULL UNIQUE, created INTEGER NOT NULL, body TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS life_share_session ON life_share(session, seq);",
    )
}

fn db<T>(r: rusqlite::Result<T>) -> Result<T, &'static str> {
    r.map_err(|_| "life_storage_error")
}

pub struct BootObservation {
    started: i64,
    previous: Option<i64>,
}

impl BootObservation {
    pub fn open(d: &Dialogues, at: i64) -> Result<Self, &'static str> {
        if !db(d.0.table_exists(None, "life_clock"))? {
            return Ok(Self {
                started: at,
                previous: None,
            });
        }
        let previous = db(d
            .0
            .query_row("SELECT seen FROM life_clock WHERE id=1", [], |r| r.get(0))
            .optional())?;

        Ok(Self {
            started: at,
            previous,
        })
    }

    pub fn observed_idle(&self,at:i64,now:i64)->bool{
        at>=self.started && (0..90).contains(&(now-at))
    }
    pub fn resume_rest(&self, d: &Dialogues) -> Result<(), &'static str> {
        let Some(last) = self.previous.filter(|last| *last < self.started) else {
            return Ok(());
        };
        let policy = d.policy()?;
        if !policy.sleeping {
            return Ok(());
        }
        let tx = db(d.0.unchecked_transaction())?;
        let split=db(tx.execute("UPDATE routine SET ended=?2 WHERE session=?1 AND kind='rest' AND started<=?2 AND ended IS NULL",params![policy.session,last]))?;
        if split > 0 {
            db(tx.execute(
                "INSERT INTO routine VALUES(?1,'unobserved',?2,?3)",
                params![policy.session, last, self.started],
            ))?;
            db(crate::routine::rest(
                &tx,
                &policy.session,
                true,
                self.started,
            ))?;
            observe(&tx, self.started)?;
        }
        db(tx.commit())
    }
    pub fn facts(&self, d: &Dialogues, session: &str) -> Reply {
        if !db(d.0.table_exists(None, "life_clock"))? {
            return Ok(
                json!({"sessionOpenedAtUnix":self.started,"previousObservationAtUnix":null,
                "unobservedSecondsBeforeOpen":null,"lastBackgroundAttempt":null,"lastShareQueuedAtUnix":null}),
            );
        }
        let reflection = db(d.0.query_row(
            "SELECT started,finished,outcome FROM life_reflection WHERE session=?1",
            [session], |r| Ok(json!({"startedAtUnix":r.get::<_,i64>(0)?,
                "finishedAtUnix":r.get::<_,Option<i64>>(1)?,"outcome":r.get::<_,Option<String>>(2)?})),
        ).optional())?;
        let last_share = db(d
            .0
            .query_row(
                "SELECT created FROM life_share WHERE session=?1 ORDER BY seq DESC LIMIT 1",
                [session],
                |r| r.get::<_, i64>(0),
            )
            .optional())?;
        Ok(json!({
            "sessionOpenedAtUnix":self.started,
            "previousObservationAtUnix":self.previous,
            "unobservedSecondsBeforeOpen":self.previous.and_then(|t| self.started.checked_sub(t)).filter(|s| *s >= 0),
            "lastActivity":db(d.0.query_row(
                "SELECT kind,started,ended FROM routine WHERE session=?1 ORDER BY started DESC,rowid DESC LIMIT 1",[session],
                |r|Ok(json!({"activity":r.get::<_,String>(0)?,"startedAtUnix":r.get::<_,i64>(1)?,"endedAtUnix":r.get::<_,Option<i64>>(2)?}))).optional())?,
            "timeBasis":"local runtime observations only; unobserved time is not evidence of activity or rest",
            "lastBackgroundAttempt":reflection,
            "lastShareQueuedAtUnix":last_share,
        }))
    }
}

pub fn observe(conn: &Connection, at: i64) -> Result<(), &'static str> {
    if !db(conn.table_exists(None, "life_clock"))? {
        db(init(conn))?;
    }
    db(conn.execute(
            "INSERT INTO life_clock VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET seen=max(seen,excluded.seen)",
            [at],
        ))?;
    Ok(())
}

impl Dialogues {
    pub fn observe_life(&self, at: i64) -> Result<(), &'static str> {
        observe(&self.0, at)
    }

    pub fn start_background(&self, session: &str, at: i64) -> Result<(), &'static str> {
        db(self.0.execute(
            "INSERT INTO life_reflection VALUES(?1,?2,NULL,NULL) ON CONFLICT(session)
             DO UPDATE SET started=excluded.started,finished=NULL,outcome=NULL",
            params![session, at],
        ))?;
        Ok(())
    }

    pub fn finish_background(
        &self,
        session: &str,
        at: i64,
        when: i64,
        outcome: &str,
    ) -> Result<(), &'static str> {
        db(self.0.execute(
            "UPDATE life_reflection SET finished=max(started,?3), outcome=?4 WHERE session=?1 AND started=?2 AND finished IS NULL",
            params![session,at,when,outcome],
        ))?;
        Ok(())
    }

    pub fn latest_share(&self, session: &str, now: i64) -> Result<Option<Value>, &'static str> {
        let item = db(self
            .0
            .query_row(
                "SELECT created,body FROM life_share WHERE session=?1 ORDER BY seq DESC LIMIT 1",
                [session],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional())?;
        item.map(|(created, body)| {
            let value: Value = serde_json::from_str(&body).map_err(|_| "invalid_share_receipt")?;
            Ok(
                if value["pending"] != true
                    || created > now
                    || now.saturating_sub(created) > SHARE_TTL
                {
                    Value::Null
                } else {
                    value
                },
            )
        })
        .transpose()
    }

    pub fn reserve_share(
        &self,
        session: &str,
        now: i64,
        receipt: &Value,
        manual: Option<&crate::dialogue::History>,
    ) -> Result<Option<i64>, &'static str> {
        let tx = db(self.0.unchecked_transaction())?;
        let id = receipt["id"].as_str().ok_or("invalid_share_receipt")?;
        let dedup = format!(
            "{session}:{}",
            receipt["key"].as_str().ok_or("invalid_share_receipt")?
        );
        let text = text_key(receipt["reply"].as_str().unwrap_or_default());
        let added=db(tx.execute("INSERT INTO life_share(session,id,dedup,created,body)
            SELECT ?1,?2,?3,?4,?5 WHERE NOT EXISTS(SELECT 1 FROM life_share WHERE session=?1 AND json_extract(body,'$.textKey')=?6)
            ON CONFLICT(dedup) DO NOTHING",params![session,id,dedup,now,receipt.to_string(),text]))?;
        if added == 0 {
            return Ok(None);
        }
        let revision = match manual {
            Some(h) => crate::dialogue::save(&tx, session, h, false)?,
            None => 0,
        };
        db(tx.execute(
            "DELETE FROM life_share WHERE seq <= (SELECT max(seq)-?1 FROM life_share)",
            [RETAIN_RECEIPTS],
        ))?;
        db(tx.commit())?;
        Ok(Some(revision))
    }

    pub fn confirm_share(&mut self, pending: &Value, now: &str) -> Result<(), &'static str> {
        use crate::dialogue::{Source, Turn};
        let session = pending["session"].as_str().ok_or("invalid_share_receipt")?;
        let id = pending["id"].as_str().ok_or("invalid_share_receipt")?;
        let mut h = self.load(session)?;
        let time=now.parse::<crate::notes::LocalTime>().map_err(|_|"invalid_share_receipt")?;
        let mut state=crate::companion::State::load(self,session,time)?;
        state.sent(time.timestamp());
        let updated=serde_json::to_string(&state).map_err(|_|"companion_storage")?;
        let reply = pending["reply"]
            .as_str()
            .ok_or("invalid_share_receipt")?
            .to_owned();
        let tx = db(self.0.transaction())?;
        let changed = db(tx.execute(
            "UPDATE life_share SET body=json_set(body,'$.pending',0,'$.deliveredAt',?2)
            WHERE id=?1 AND json_extract(body,'$.pending')=1",
            params![id, now],
        ))?;
        if changed == 0 {
            return Err("unknown_delivery");
        }
        h.messages.push(crate::transcript::Message {
            id: format!("share:{id}"),
            role: "assistant",
            ts: Some(now.into()),
            text: reply.clone(),
            images: 0,
        });
        h.append(Turn {
            delivery_id: None,
            references: serde_json::from_value(pending["references"].clone())
                .map_err(|_| "invalid_share_receipt")?,
            memory_id: None,
            source: Source::Reflection,
            text: String::new(),
            reply,
        });
        crate::dialogue::save(&tx, session, &h, false)?;
        db(tx.execute("INSERT OR REPLACE INTO companion(session,body) VALUES(?1,?2)",params![session,updated]))?;
        db(tx.execute(
            "UPDATE autonomy SET body=json_set(body,'$.ack',?1) WHERE id=1",
            [id],
        ))?;
        db(tx.commit())
    }

    pub fn shared_keys(&self, session: &str) -> Result<Vec<String>, &'static str> {
        let mut stmt = db(self.0.prepare(
            "SELECT json_extract(body,'$.key') FROM life_share WHERE session=?1 ORDER BY seq DESC",
        ))?;
        let rows = db(stmt.query_map([session], |r| r.get::<_, String>(0)))?;
        db(rows.collect())
    }
}

pub fn candidates(data: &Value, seen: &[String], view: &crate::journal::Visibility) -> Vec<Value> {
    let mut out = Vec::new();
    let mut add = |id: &str, kind: &str, body: &str, row: &Value| {
        if body.trim().is_empty() || !view.allows(body) {
            return;
        }
        let key = if kind == "project" {
            format!("{kind}:{id}:{}", text_key(body))
        } else {
            format!("{kind}:{id}")
        };
        if !seen.contains(&key) && !out.iter().any(|v: &Value| v["key"] == key) {
            let role = match kind {
                "topic" => json!("user"),
                "memory" => row["source"]["role"].clone(),
                "intention" => json!("shared"),
                _ => json!("assistant"),
            };
            let time = ["at", "time", "updatedAt", "createdAt"]
                .iter()
                .find_map(|key| row[*key].as_str());
            out.push(json!({"key":key,"kind":kind,"id":id,"excerpt":body.chars().take(320).collect::<String>(),
                "speaker":role,"time":time,"verification":row["verification"],"verbatim":row["source"]["quote"]}));
        }
    };
    for field in ["memories", "handoffs"] {
        for v in data[field].as_array().into_iter().flatten() {
            if let Some(id) = v["id"].as_str().filter(|id| view.active.contains(*id)) {
                add(id, "memory", v["summary"].as_str().unwrap_or_default(), v);
            }
        }
    }
    for v in data["intentions"].as_array().into_iter().flatten() {
        if let Some(id) = v["id"].as_str().filter(|_| v["kind"] == "shared") {
            add(
                id,
                "intention",
                v["summary"].as_str().unwrap_or_default(),
                v,
            );
        }
    }
    for v in data["openTopics"].as_array().into_iter().flatten() {
        if let Some(id) = v["id"].as_str() {
            add(
                id,
                "topic",
                v["quotes"]["user"].as_str().unwrap_or_default(),
                v,
            );
        }
    }
    for (field, kind) in [
        ("projects", "project"),
        ("completedProjects", "project"),
        ("unsharedDiscoveries", "discovery"),
    ] {
        for v in data["frontier"][field].as_array().into_iter().flatten() {
            if let Some(id) = v["id"].as_str() {
                let body = if kind == "project" {
                    v["progressNotes"]
                        .as_array()
                        .and_then(|a| a.last())
                        .and_then(Value::as_str)
                } else {
                    v["summary"].as_str()
                };
                if let Some(s) = body {
                    add(id, kind, s, v)
                }
            }
        }
    }
    out
}
/// Local duplicate fingerprint; not a cryptographic identifier.
pub fn text_key(text: &str) -> String {
    let text = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("plain:{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boot_gaps_are_observations_and_interrupted_attempts_are_not_completed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dialogue.sqlite3");
        let first = Dialogues::open(&path).unwrap();
        assert!(BootObservation::open(&first, 100)
            .unwrap()
            .facts(&first, "desktop")
            .unwrap()["unobservedSecondsBeforeOpen"]
            .is_null());
        first.observe_life(100).unwrap();
        first.start_background("desktop", 115).unwrap();
        first.observe_life(120).unwrap();
        drop(first);
        let resumed = Dialogues::open(&path).unwrap();
        let after = BootObservation::open(&resumed, 259320).unwrap();
        let ctx = after.facts(&resumed, "desktop").unwrap();
        assert_eq!(ctx["unobservedSecondsBeforeOpen"], 259200);
        assert_eq!(ctx["lastBackgroundAttempt"]["startedAtUnix"], 115);
        assert!(ctx["lastBackgroundAttempt"]["finishedAtUnix"].is_null());
        let earlier = BootObservation::open(&resumed, 80).unwrap();
        assert!(
            earlier.facts(&resumed, "desktop").unwrap()["unobservedSecondsBeforeOpen"].is_null()
        );
    }
}
