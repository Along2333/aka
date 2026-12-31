//! The local transcript outlives the model's recent window. Coop is always opened read-only.
use crate::{
    archive,
    dialogue::{check_session, Dialogues, Source, Turn},
    journal::Visibility,
    Reply,
};
use chrono::NaiveDate;
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

pub struct Message {
    pub id: String,
    pub role: &'static str,
    pub ts: Option<String>,
    pub text: String,
    pub images: u64,
}

pub fn init(db: &Connection) -> rusqlite::Result<()> {
    if db.table_exists(None, "transcript")? {
        return Ok(());
    }
    crate::storage::schema::init_transcript_table(db)?;
    let mut stmt = db.prepare("SELECT id,turns FROM sessions")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (session, body) = row?;
        let turns: Vec<Turn> =
            serde_json::from_str(&body).map_err(|_| rusqlite::Error::InvalidQuery)?;
        for t in turns {
            let id = t
                .memory_id
                .clone()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let mut batch = Vec::new();
            if matches!(t.source, Source::User) {
                batch.push(Message {
                    id: format!("aka:{id}"),
                    role: "user",
                    ts: None,
                    text: t.text.clone(),
                    images: 0,
                });
            }
            batch.push(Message {
                id: format!("reply:{id}"),
                role: "assistant",
                ts: None,
                text: t.reply.clone(),
                images: 0,
            });
            write(db, false, &session, &batch, Some(&t))?;
        }
    }
    Ok(())
}

impl Dialogues {
    pub fn exchange(&self, input: &str, view: &Visibility) -> Reply {
        let Some(id) = input.strip_prefix("aka:") else { return Ok(Value::Null) };
        let mut stmt = self.0.prepare_cached("SELECT key, role, ts, text, refs FROM transcript
            WHERE session='desktop' AND key IN (?1,?2) ORDER BY seq").map_err(|_| "transcript_read")?;
        let mut rows = stmt.query(params![input,format!("reply:{id}")]).map_err(|_| "transcript_read")?;
        let mut exchange = json!({});
        while let Some(row) = rows.next().map_err(|_| "transcript_read")? {
            let key: String = row.get(0).map_err(|_| "transcript_read")?;
            let role: String = row.get(1).map_err(|_| "transcript_read")?;
            let at: Option<String> = row.get(2).map_err(|_| "transcript_read")?;
            let text: String = row.get(3).map_err(|_| "transcript_read")?;
            let refs: String = row.get(4).map_err(|_| "transcript_read")?;
            let refs: Vec<String> = serde_json::from_str(&refs).map_err(|_| "transcript_read")?;
            if view.hidden_messages.contains(&key) || !view.line(&text)
                || refs.iter().any(|r| !view.active.contains(r)) { continue; }
            exchange[role] = json!({"at":at,"excerpt":text.chars().take(140).collect::<String>()});
        }
        Ok(exchange)
    }

    // A tool may commit a memory before generation completes.
    pub fn capture_input(
        &self,
        session: &str,
        id: &str,
        ts: &str,
        text: &str,
        images: usize,
    ) -> Result<(), &'static str> {
        let tx=self.0.unchecked_transaction().map_err(|_|ERR)?;
        let inserted = self
            .0
            .execute(
                "INSERT INTO transcript(session,key,role,ts,text,images,refs)
            VALUES(?1,?2,'user',?3,?4,?5,'[]') ON CONFLICT(session,key) DO NOTHING",
                params![session, id, ts, text, images as i64],
            )
            .map_err(|_| ERR)?;
        if inserted == 0 {
            let same:bool=self.0.query_row("SELECT role='user' AND text=?3 AND images=?4 FROM transcript WHERE session=?1 AND key=?2",
                params![session,id,text,images as i64],|r|r.get(0)).map_err(|_|ERR)?;
            if !same {
                return Err("source_already_recorded");
            }
        }
        tx.execute("INSERT INTO unfinished(session,key,owner) VALUES(?1,?2,?3) ON CONFLICT(session,key) DO UPDATE SET owner=excluded.owner,step=NULL",
            params![session,id,std::process::id()]).map_err(|_|ERR)?;
        tx.commit().map_err(|_|ERR)
    }
}

pub fn interrupted_quote<'a>(hits: &'a [Value], quote: &str) -> Result<&'a Value, &'static str> {
    let mut matches = hits.iter().filter(|m| {
        m["interrupted"] == true && m["text"].as_str().is_some_and(|s| s.contains(quote))
    });
    let message = matches.next().ok_or("invalid_memory_evidence")?;
    if matches.next().is_some() {
        return Err("ambiguous_memory_evidence");
    }
    Ok(message)
}

pub fn write(
    db: &Connection,
    attached: bool,
    session: &str,
    items: &[Message],
    turn: Option<&Turn>,
) -> rusqlite::Result<()> {
    let table = if attached {
        "recent.transcript"
    } else {
        "transcript"
    };
    let Some(turn) = turn else {
        db.execute(&format!("DELETE FROM {table} WHERE session=?1"), [session])?;
        return Ok(());
    };
    let refs: Vec<_> = turn
        .references
        .iter()
        .chain(turn.memory_id.iter())
        .collect();
    let mut stmt = db.prepare(&format!(
        "INSERT INTO {table}(session,key,role,ts,text,images,refs) VALUES(?1,?2,?3,?4,?5,?6,?7)
        ON CONFLICT(session,key) DO NOTHING"
    ))?;
    for m in items {
        stmt.execute(params![
            session,
            m.id,
            m.role,
            m.ts,
            m.text,
            i64::try_from(m.images).map_err(|_| rusqlite::Error::InvalidQuery)?,
            if m.role == "user" {
                "[]".to_string()
            } else {
                json!(refs).to_string()
            }
        ])?;
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    pub source: Option<String>,
    query: String,
    role: Option<String>,
    since: Option<String>,
    until: Option<String>,
    id: Option<String>,
    cursor: Option<i64>,
    offset: u32,
}

const ERR: &str = "history_unavailable";
impl Dialogues {
    pub fn transcript(
        &self,
        dir: &Path,
        session: &str,
        q: &Query,
        source: &str,
        view: Option<&Visibility>,
    ) -> Reply {
        check_session(session)?;
        if q.query.len() > 1024
            || q.role
                .as_deref()
                .is_some_and(|s| !matches!(s, "user" | "assistant"))
            || q.since
                .iter()
                .chain(q.until.iter())
                .any(|s| s.parse::<NaiveDate>().is_err())
            || matches!((&q.since,&q.until),(Some(a),Some(b)) if a>b)
        {
            return Err("invalid_history_query");
        }
        let coop;
        let (db, fields, table, ordering) = match source {
            "coop" if session == "desktop" => {
                coop = archive::connect(dir)?;
                (
                    &coop,
                    "key,role,ts,text,images,cursor,'[]'",
                    "messages",
                    "julianday(ts) DESC,seq DESC",
                )
            }
            "aka" => (
                &self.0,
                "key,role,ts,text,images,NULL,refs",
                "transcript",
                "seq DESC",
            ),
            _ => return Err("invalid_history_source"),
        };
        let scope = if source == "coop" {
            "(?1 IS NOT NULL) AND (?7 IS NULL OR cursor=?7)"
        } else {
            "session=?1 AND ?7 IS NULL"
        };
        let sql = format!(
            "SELECT {fields} FROM {table} WHERE {scope}
            AND (?2 IS NULL OR role=?2) AND (?3 IS NULL OR substr(ts,1,10)>=?3)
            AND (?4 IS NULL OR substr(ts,1,10)<=?4) AND (?5 IS NULL OR key=?5)
            AND instr(lower(text),lower(?6))>0 ORDER BY {ordering} LIMIT ?8 OFFSET ?9"
        );
        let size = if view.is_some() { 6 } else { 25 };
        let mut stmt = db.prepare(&sql).map_err(|_| ERR)?;
        let mut rows = stmt
            .query(params![
                session,
                q.role,
                q.since,
                q.until,
                q.id,
                q.query.trim(),
                q.cursor,
                size + 1,
                q.offset
            ])
            .map_err(|_| ERR)?;
        let mut messages = Vec::new();
        let mut count = 0;
        let mut next = None;
        while let Some(row) = rows.next().map_err(|_| ERR)? {
            if count == size {
                next = Some(q.offset as u64 + size as u64);
                break;
            }
            count += 1;
            let text: String = row.get(3).map_err(|_| ERR)?;
            if let Some(view) = view {
                let refs: Vec<String> =
                    serde_json::from_str(&row.get::<_, String>(6).map_err(|_| ERR)?)
                        .map_err(|_| ERR)?;
                let id: String = row.get(0).map_err(|_| ERR)?;
                let role: String = row.get(1).map_err(|_| ERR)?;
                if !view.allows(&text)
                    || view.hidden_messages.contains(&id)
                    || (role != "user" && refs.iter().any(|id| !view.active.contains(id)))
                {
                    continue;
                }
            }
            let excerpt = if view.is_some() {
                let hit = text
                    .to_ascii_lowercase()
                    .find(&q.query.trim().to_ascii_lowercase())
                    .unwrap_or(0);
                let start = text[..hit]
                    .char_indices()
                    .rev()
                    .nth(199)
                    .map_or(0, |(i, _)| i);
                text[start..].chars().take(800).collect::<String>()
            } else {
                text.clone()
            };
            messages.push(json!({"source":source,"id":row.get::<_,String>(0).map_err(|_|ERR)?,
                "role":row.get::<_,String>(1).map_err(|_|ERR)?,"ts":row.get::<_,Option<String>>(2).map_err(|_|ERR)?,
                "text":excerpt,"truncated":excerpt.len()!=text.len(),"images":row.get::<_,i64>(4).map_err(|_|ERR)?,
                "cursor":row.get::<_,Option<i64>>(5).map_err(|_|ERR)?}));
        }
        Ok(json!({"messages":messages,"nextOffset":next}))
    }

    pub fn search_history(
        &self,
        dir: &Path,
        session: &str,
        args: Value,
        view: &Visibility,
        seen: &mut Vec<Value>,
    ) -> Reply {
        let q: Query = serde_json::from_value(args).map_err(|_| "invalid_history_query")?;
        let mut out = json!({});
        let sources: &[&str] = match q.source.as_deref() {
            None | Some("both") if session == "desktop" => &["aka", "coop"],
            None | Some("both" | "aka") => &["aka"],
            Some("coop") => &["coop"],
            _ => return Err("invalid_history_source"),
        };
        for &s in sources {
            let page = self
                .transcript(dir, session, &q, s, Some(view))
                .unwrap_or_else(|error| json!({"error":error}));
            if let Some(items) = page["messages"].as_array() {
                seen.extend(items.iter().cloned());
            }
            out[s] = page;
        }
        Ok(out)
    }
}

pub fn evidence(message: &Value, quote: &str) -> Reply {
    if quote.trim().is_empty()
        || quote.chars().count() > 180
        || !message["text"].as_str().is_some_and(|s| s.contains(quote))
    {
        return Err("invalid_memory_evidence");
    }
    Ok(
        json!({"type":"aka.chat","origin":message["source"],"messageId":message["id"],
        "cursor":message["cursor"],"occurredAt":message["ts"],"role":message["role"],"quote":quote,
        "evidence":if message["role"]=="user" {"user_quote"} else {"assistant_quote"}}),
    )
}
