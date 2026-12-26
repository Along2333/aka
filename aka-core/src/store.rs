//! Hosts own document semantics. SQLite publishes each batch under one global revision.
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

const APP_ID: u32 = 0x41594B41;
const SCHEMA: u32 = 1;
const PAGE_SIZE: usize = 128;
const PAGE_BYTES: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub key: String,
    pub text: String,
}

impl Document {
    fn valid(&self) -> bool {
        if self.key.len() > 512 || self.text.contains('\0') {
            return false;
        }
        let name = self.key.to_ascii_lowercase();
        if !(self.key == "intentions.json"
            || self.key.starts_with("workspace/")
            || self.key.starts_with("prompts/"))
        {
            return false;
        }
        if name.starts_with("workspace/ueca/reports/")
            || name.split('/').any(|part| {
                matches!(
                    part,
                    "" | "." | ".." | ".git" | ".env" | "attachments" | "blobs" | "media"
                ) || part.starts_with(".env.")
                    || part.contains(".tmp-")
                    || part.ends_with(['.', ' '])
                    || part
                        .chars()
                        .any(|c| c.is_control() || r#"\:*?"<>|"#.contains(c))
            })
        {
            return false;
        }
        let text = self.text.trim_start_matches('\u{feff}');
        let json = |s: &str| serde_json::from_str::<Value>(s).is_ok();
        match name.rsplit_once('.').map(|(_, ext)| ext) {
            Some("json") => json(text),
            Some("jsonl") => text.lines().all(|s| s.trim().is_empty() || json(s)),
            Some("md" | "txt" | "gitignore" | "gitattributes") => true,
            _ => false,
        }
    }
}

pub struct Store(pub(crate) Connection);

fn db<T>(result: rusqlite::Result<T>) -> Result<T, &'static str> {
    result.map_err(|e| {
        eprintln!("[aka-core] storage_error: {e}");
        "storage_error"
    })
}

fn revision(conn: &Connection) -> Result<i64, &'static str> {
    db(conn.query_row("SELECT revision FROM state WHERE id=1", [], |r| r.get(0)))
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, &'static str> {
        let mut conn = db(Connection::open(path))?;
        let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
        let _ = conn.pragma_update(None, "temp_store", "MEMORY");
        let tx = db(conn.transaction_with_behavior(TransactionBehavior::Immediate))?;
        let app: u32 = db(tx.query_row("PRAGMA application_id", [], |r| r.get(0)))?;
        let schema: u32 = db(tx.query_row("PRAGMA user_version", [], |r| r.get(0)))?;
        if (app, schema) == (0, 0)
            && db(tx.query_row("SELECT COUNT(*) FROM sqlite_schema", [], |r| {
                r.get::<_, i64>(0)
            }))? == 0
        {
            db(tx.execute_batch(
                "CREATE TABLE state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
                INSERT INTO state VALUES(1,0);
                CREATE TABLE documents(key TEXT PRIMARY KEY, body TEXT NOT NULL) WITHOUT ROWID;",
            ))?;
            db(tx.pragma_update(None, "application_id", APP_ID))?;
            db(tx.pragma_update(None, "user_version", SCHEMA))?;
        } else if (app, schema) != (APP_ID, SCHEMA) {
            return Err("unsupported_database");
        }
        revision(&tx)?;
        db(tx.commit())?;
        Ok(Self(conn))
    }

    pub fn revision(&self) -> Result<i64, &'static str> {
        revision(&self.0)
    }

    pub fn local_time(
        &self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<chrono::DateTime<chrono::FixedOffset>, &'static str> {
        let seconds: i32 = db(self.0.query_row(
            "SELECT unixepoch(?1,'unixepoch','localtime') - ?1",
            [now.timestamp()],
            |r| r.get(0),
        ))?;
        Ok(now.with_timezone(&chrono::FixedOffset::east_opt(seconds).ok_or("invalid_timezone")?))
    }

    // Read one consistent snapshot. Operational state and reports are not personal notes.
    pub fn context_documents(
        &mut self,
        cached: Option<i64>,
    ) -> Result<Option<(i64, Vec<Document>)>, &'static str> {
        let tx = db(self.0.transaction())?;
        let current = revision(&tx)?;
        if cached == Some(current) {
            return Ok(None);
        }
        let mut stmt = db(tx.prepare("SELECT key, body FROM documents
            WHERE key IN ('workspace/CONSTITUTION.md','workspace/PARTNER.md','prompts/ORIENTATION.md',
                           'intentions.json','workspace/ueca/schema-version.json','workspace/ueca/frontier.json')
            OR key GLOB 'workspace/ueca/events/*.json'
            OR key GLOB 'workspace/ueca/personality/version-*.json'
            OR key GLOB 'workspace/ueca/personality/proposal-*.json'
            OR key GLOB 'workspace/ueca/knowledge/*.json'
            OR key GLOB 'workspace/ueca/skills/*.json'
            OR key IN ('workspace/ueca/review.json','workspace/ueca/agency/continuity.json')
            OR (key GLOB 'workspace/*' AND lower(key) NOT GLOB 'workspace/ueca/*'
                AND key NOT GLOB '*/.*' AND (lower(key) GLOB '*.md' OR lower(key) GLOB '*.txt'))
            ORDER BY key"))?;
        let rows = db(stmt.query_map([], |r| {
            Ok(Document {
                key: r.get(0)?,
                text: r.get(1)?,
            })
        }))?;
        Ok(Some((current, db(rows.collect())?)))
    }

    pub fn get_document(&self, key: &str) -> Result<(i64, Option<String>), &'static str> {
        let rev = revision(&self.0)?;
        let body = match self
            .0
            .query_row("SELECT body FROM documents WHERE key=?1", [key], |r| {
                r.get::<_, String>(0)
            }) {
            Ok(text) => Some(text),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(_) => return Err("storage_error"),
        };
        Ok((rev, body))
    }

    pub fn personas(&self)->crate::Reply{
        let mut stmt=db(self.0.prepare("SELECT body FROM documents WHERE key GLOB 'workspace/ueca/persona-history/*.json' ORDER BY key DESC LIMIT 20"))?;
        let rows=db(stmt.query_map([],|r|r.get::<_,String>(0)))?;
        let mut out=Vec::new();
        for body in rows {out.push(serde_json::from_str::<Value>(&db(body)?).map_err(|_|"invalid_persona")?);}
        Ok(json!(out))
    }

    pub fn status(&self) -> Result<Value, &'static str> {
        let (rev, count): (i64, i64) = db(self.0.query_row(
            "SELECT revision, (SELECT COUNT(*) FROM documents) FROM state WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ))?;
        Ok(json!({"revision":rev,"count":count,"schema":SCHEMA}))
    }

    pub fn read(&mut self, expected: i64, after: &str) -> Result<Value, &'static str> {
        let tx = db(self.0.transaction())?;
        if revision(&tx)? != expected {
            return Err("revision_conflict");
        }
        let mut query =
            db(tx.prepare("SELECT key,body FROM documents WHERE key>?1 ORDER BY key LIMIT ?2"))?;
        let rows = db(query.query_map(params![after, PAGE_SIZE as i64 + 1], |r| {
            Ok(Document {
                key: r.get(0)?,
                text: r.get(1)?,
            })
        }))?;
        let mut documents: Vec<Document> = Vec::new();
        let mut bytes = 0;
        let mut next = None;
        for row in rows {
            let doc = db(row)?;
            bytes += doc.key.len() + doc.text.len();
            if !documents.is_empty() && (documents.len() == PAGE_SIZE || bytes > PAGE_BYTES) {
                next = documents.last().map(|d| d.key.clone());
                break;
            }
            documents.push(doc);
        }
        Ok(json!({"revision":expected,"documents":documents,"next":next}))
    }

    pub fn attach_dialogues(&self, path: &Path) -> Result<(), &'static str> {
        db(self.0.execute(
            "ATTACH DATABASE ?1 AS recent",
            [path.to_str().ok_or("invalid_data_directory")?],
        ))?;
        // SQLite commits attached databases together with rollback journals.
        for name in ["main", "recent"] {
            let mode: String =
                db(self
                    .0
                    .query_row(&format!("PRAGMA {name}.journal_mode"), [], |row| row.get(0)))?;
            if !matches!(mode.as_str(), "delete" | "persist" | "truncate") {
                return Err("unsupported_journal_mode");
            }
        }
        Ok(())
    }

    pub fn write(
        &mut self,
        expected: i64,
        documents: Vec<Document>,
    ) -> Result<Value, &'static str> {
        self.commit(expected, documents, None)
    }

    pub fn commit(
        &mut self,
        expected: i64,
        documents: Vec<Document>,
        turn: Option<(&str, &crate::dialogue::History)>,
    ) -> Result<Value, &'static str> {
        self.commit_with_activity(expected, documents, turn, None)
    }

    pub fn commit_with_activity(
        &mut self,
        expected: i64,
        documents: Vec<Document>,
        turn: Option<(&str, &crate::dialogue::History)>,
        activity: Option<&crate::commitments::Plan>,
    ) -> Result<Value, &'static str> {
        let mut keys = HashSet::new();
        if documents.is_empty()
            || documents
                .iter()
                .any(|doc| !doc.valid() || !keys.insert(&doc.key))
        {
            return Err("invalid_document");
        }
        let tx = db(self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate))?;
        if revision(&tx)? != expected {
            return Err("revision_conflict");
        }
        {
            let mut upsert = db(tx.prepare(
                "INSERT INTO documents(key, body) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET body=excluded.body"))?;
            for doc in &documents {
                db(upsert.execute(params![doc.key, doc.text]))?;
            }
        }
        db(tx.execute("UPDATE state SET revision=revision+1 WHERE id=1", []))?;
        let session_revision = turn
            .map(|(session, history)| crate::dialogue::save(&tx, session, history, true))
            .transpose()?;
        if let Some(plan) = activity {
            plan.save_to(&tx, true)?;
        }
        db(tx.commit())?;
        let mut result = json!({"revision":expected+1,"written":documents.len()});
        if let Some(rev) = session_revision {
            result["sessionRevision"] = json!(rev);
        }
        Ok(result)
    }
}
