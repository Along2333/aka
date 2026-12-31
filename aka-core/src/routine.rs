//! Per-session observed intervals. No message bodies, tool arguments or planned times.
use crate::{
    dialogue::{check_session, Dialogues},
    Reply,
};
use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

pub fn rest(db: &Connection, session: &str, sleeping: bool, at: i64) -> rusqlite::Result<()> {
    if sleeping {
        db.execute(
            "INSERT OR IGNORE INTO routine VALUES(?1,'rest',?2,NULL)",
            params![session, at],
        )?;
    } else {
        db.execute(
            "UPDATE routine SET ended=max(started,?2) WHERE session=?1 AND ended IS NULL",
            params![session, at],
        )?;
    }
    Ok(())
}

pub fn tool_kind(name: &str) -> Option<&'static str> {
    Some(match name {
        "pet_look_screen" | "pet_capture_window" | "cua_zoom" => "screen",
        "cua_terminal" => "terminal",
        "memory_search" => "recall",
        "memory_remember" | "self_model_update" | "lesson_record" | "lesson_revise"
        => "notes",
        "project_update" | "curiosity_seed" => "project",
        "pet_ask" => "asking",
        n if n.starts_with("browser_") || n == "web_fetch" => "browser",
        n if n.starts_with("cua_") => "desktop",
        n if n.starts_with("phone_") => "phone",
        _ => return None,
    })
}

impl Dialogues {
    pub fn record_interval(&self, session: &str, kind: &str, start: i64, end: i64) {
        if end >= start
            && self
                .0
                .execute(
                    "INSERT INTO routine VALUES(?1,?2,?3,?4)",
                    params![session, kind, start, end],
                )
                .is_err()
        {
            eprintln!("[aka-core] routine_write_error");
        }
    }

    pub fn routine(&self, session: &str, day: Option<&str>, offset: u32, limit: usize) -> Reply {
        check_session(session)?;
        let date = day
            .map(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| "invalid_day"))
            .transpose()?;
        let mut stmt=self.0.prepare("SELECT kind,datetime(started,'unixepoch','localtime'),datetime(ended,'unixepoch','localtime')
            FROM routine WHERE session=?1 AND (?2 IS NULL OR
              (started<unixepoch(?2,'+1 day','utc') AND coalesce(ended,unixepoch())>=unixepoch(?2,'utc')))
            ORDER BY started DESC,rowid DESC LIMIT ?3 OFFSET ?4").map_err(|_|"routine_read_error")?;
        let mut rows=stmt.query_map(params![session,date.map(|d|d.to_string()),limit as i64+1,offset],|r|{
            Ok(json!({"activity":r.get::<_,String>(0)?,"start":r.get::<_,String>(1)?,"end":r.get::<_,Option<String>>(2)?}))
        }).and_then(|rows|rows.collect::<rusqlite::Result<Vec<Value>>>()).map_err(|_|"routine_read_error")?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        Ok(json!({"intervals":rows,"more":more}))
    }

    // Raw intervals preserve gaps and outliers. Only the model interprets a pattern.
    pub fn rest_history(&self, session: &str, at: i64) -> Reply {
        let mut stmt = self.0.prepare(
            "SELECT kind,datetime(started,'unixepoch','localtime'),datetime(ended,'unixepoch','localtime')
             FROM routine WHERE session=?1 AND kind IN ('rest','unobserved')
             AND started BETWEEN ?2 AND ?3 ORDER BY started DESC,rowid DESC LIMIT 14"
        ).map_err(|_| "routine_read_error")?;
        let rows = stmt.query_map(params![session,at-28*86400,at], |r| {
            Ok(json!({"kind":r.get::<_,String>(0)?, "start":r.get::<_,String>(1)?,
                "end":r.get::<_,Option<String>>(2)?}))
        }).and_then(|rows|rows.collect::<rusqlite::Result<Vec<_>>>())
          .map_err(|_| "routine_read_error")?;
        Ok(json!(rows))
    }

    pub fn rhythm(&self, session: &str, at: i64, user_input: bool) -> Reply {
        let mut data = self.routine(session, None, 0, 12)?;
        let last:Option<i64>=self.0.query_row("SELECT ended FROM routine WHERE session=?1 AND kind='chat' ORDER BY ended DESC LIMIT 1",[session],|r|r.get(0)).optional().map_err(|_|"routine_read_error")?;
        if let Some(end) = last.filter(|&t| t <= at) {
            data["secondsSinceLastDirectReply"] = json!(at - end);
            data["newUserMessage"] = json!(user_input);
        }
        data["lastRestMode"]=self.0.query_row("SELECT datetime(started,'unixepoch','localtime'),datetime(ended,'unixepoch','localtime') FROM routine WHERE session=?1 AND kind='rest' ORDER BY started DESC,rowid DESC LIMIT 1",[session],|r|Ok(json!({"start":r.get::<_,String>(0)?,"end":r.get::<_,Option<String>>(1)?}))).optional().map_err(|_|"routine_read_error")?.unwrap_or(Value::Null);
        Ok(data)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use std::path::Path;
    #[test]
    fn parallel_intervals_and_reply_gap_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dialogue.sqlite3");
        let db = Dialogues::open(&path).unwrap();
        let t = Utc::now().timestamp() - 10000;
        db.record_interval("desktop", "chat", t, t + 12);
        db.record_interval("desktop", "browser", t + 2, t + 8);
        db.record_interval("desktop", "reflection", t + 900, t + 908);
        db.record_interval("other", "chat", t + 1000, t + 1002);
        rest(&db.0, "desktop", true, t + 100).unwrap();
        rest(&db.0, "desktop", true, t + 200).unwrap();
        drop(db);
        let db = Dialogues::open(&path).unwrap();
        let v = db.rhythm("desktop", t + 7212, true).unwrap();
        assert_eq!(v["secondsSinceLastDirectReply"], 7200);
        assert_eq!(v["intervals"].as_array().unwrap().len(), 4);
        assert!(v["lastRestMode"]["end"].is_null());
        rest(&db.0, "desktop", false, t + 7300).unwrap();
        assert!(db.rhythm("desktop", t + 7400, false).unwrap()["lastRestMode"]["end"].is_string());
        assert!(db
            .rhythm("new", t, true)
            .unwrap()
            .get("secondsSinceLastDirectReply")
            .is_none());
    }

    #[test]
    fn local_days_include_cross_midnight_activity() {
        let db = Dialogues::open(Path::new(":memory:")).unwrap();
        let midnight: i64 =
            db.0.query_row("SELECT unixepoch('2026-12-17','utc')", [], |r| r.get(0))
                .unwrap();
        db.record_interval("desktop", "rest", midnight - 60, midnight + 60);
        for day in ["2026-12-16", "2026-12-17"] {
            assert_eq!(
                db.routine("desktop", Some(day), 0, 10).unwrap()["intervals"][0]["activity"],
                "rest"
            );
        }
        assert!(
            db.routine("desktop", Some("2026-12-18"), 0, 10).unwrap()["intervals"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}
