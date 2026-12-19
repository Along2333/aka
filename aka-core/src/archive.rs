//! Local, read-only chat history. The desktop session can request excerpts through transcript.rs.
use crate::Reply;
use chrono::NaiveDate;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

const FILE: &str = "coop-history.sqlite3";
const ERROR: &str = "archive_unavailable";
const FIELDS: &str = "key,run,session,line,cursor,ts,role,kind,text,images,delivered";

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    query: String,
    since: Option<String>,
    until: Option<String>,
    offset: u32,
    limit: Option<u32>,
}

pub(crate) fn connect(dir: &Path) -> Result<Connection, &'static str> {
    let path = dir.join(FILE);
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(ERROR);
    }
    let db =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| ERROR)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .map_err(|_| ERROR)?;
    let complete: bool = db
        .query_row("SELECT complete FROM batch", [], |r| r.get(0))
        .map_err(|_| ERROR)?;
    if !complete {
        return Err("archive_incomplete");
    }
    Ok(db)
}

fn message(row: &Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id":row.get::<_,String>(0)?, "run":row.get::<_,String>(1)?,
        "session":row.get::<_,String>(2)?, "line":row.get::<_,i64>(3)?,
        "cursor":row.get::<_,Option<i64>>(4)?, "ts":row.get::<_,String>(5)?,
        "role":row.get::<_,String>(6)?, "kind":row.get::<_,String>(7)?,
        "text":row.get::<_,String>(8)?, "images":row.get::<_,i64>(9)?,
        "delivered":row.get::<_,Option<i64>>(10)?
    }))
}

pub fn search(dir: &Path, q: Query) -> Reply {
    let limit = q.limit.unwrap_or(20);
    let date = |v: &str| v.parse::<NaiveDate>().map_err(|_| "invalid_date");
    let start = q.since.as_deref().map(date).transpose()?;
    let end = q.until.as_deref().map(date).transpose()?;
    if !(1..=100).contains(&limit)
        || q.query.len() > 1024
        || matches!((start,end),(Some(a),Some(b)) if a>b)
    {
        return Err("invalid_archive_query");
    }
    let db = connect(dir)?;
    let sql = format!(
        "SELECT {FIELDS} FROM messages
        WHERE (?1 IS NULL OR substr(ts,1,10)>=?1) AND (?2 IS NULL OR substr(ts,1,10)<=?2)
        AND instr(lower(text),lower(?3))>0 ORDER BY julianday(ts) DESC,seq DESC LIMIT ?4 OFFSET ?5"
    );
    let mut stmt = db.prepare(&sql).map_err(|_| ERROR)?;
    let mut items = stmt
        .query_map(
            params![
                start.map(|d| d.to_string()),
                end.map(|d| d.to_string()),
                q.query.trim(),
                limit + 1,
                q.offset
            ],
            message,
        )
        .map_err(|_| ERROR)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| ERROR)?;
    let next = (items.len() > limit as usize).then_some(u64::from(q.offset) + u64::from(limit));
    items.truncate(limit as usize);
    Ok(json!({"messages":items,"nextOffset":next,"visibility":"local"}))
}

pub fn selected(dir: &Path, ids: &[String]) -> Reply {
    if ids.len() > 8 || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err("invalid_archive_selection");
    }
    let db = connect(dir)?;
    let mut stmt = db
        .prepare(&format!("SELECT {FIELDS} FROM messages WHERE key=?1"))
        .map_err(|_| ERROR)?;
    let mut items = Vec::new();
    let mut size = 0;
    for key in ids {
        let entry = stmt
            .query_row([key], message)
            .optional()
            .map_err(|_| ERROR)?
            .ok_or("missing_archive_message")?;
        let text = entry["text"].as_str().unwrap();
        size += text.len();
        if text.trim().is_empty() || size > 16384 {
            return Err("invalid_archive_selection");
        }
        items.push(json!({"ts":entry["ts"],"role":entry["role"],"text":text}));
    }
    Ok(Value::Array(items))
}
