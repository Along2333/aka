//! Host-only snapshots. The profile authenticates Memory, which binds its dialogue sidecar.
use crate::{mind::Mind, store::Store, Reply};
use rusqlite::{params, OptionalExtension};
use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;

const UNTRUSTED: &str = "snapshot_untrusted";
fn digest(file: &Path) -> Result<String, &'static str> {
    if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(UNTRUSTED);
    }
    let mut input = fs::File::open(file).map_err(|_| ERR)?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = input.read(&mut buf).map_err(|_| ERR)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

// Trust originates in the active profile, never in the candidate file or its filename.
fn profile(store: &Store) -> Result<String, &'static str> {
    store.0.execute_batch("CREATE TABLE IF NOT EXISTS snapshot_identity(singleton INTEGER PRIMARY KEY CHECK(singleton=1), profile TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS snapshot_checks(name TEXT PRIMARY KEY,profile TEXT NOT NULL,digest TEXT NOT NULL);").map_err(|_|ERR)?;
    store
        .0
        .execute(
            "INSERT OR IGNORE INTO snapshot_identity VALUES(1,?1)",
            [uuid::Uuid::new_v4().to_string()],
        )
        .map_err(|_| ERR)?;
    store
        .0
        .query_row(
            "SELECT profile FROM snapshot_identity WHERE singleton=1",
            [],
            |r| r.get(0),
        )
        .map_err(|_| ERR)
}

fn trusted(store: &Store, name: &str, file: &Path) -> Result<(), &'static str> {
    verify(file)?;
    let identity = profile(store)?;
    let expected: Option<String> = store
        .0
        .query_row(
            "SELECT digest FROM snapshot_checks WHERE name=?1 AND profile=?2",
            params![name, identity],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| ERR)?;
    if expected.ok_or(UNTRUSTED)? != digest(file)? {
        return Err(UNTRUSTED);
    }
    let source =
        Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| ERR)?;
    let actual: String = source
        .query_row(
            "SELECT profile FROM snapshot_identity WHERE singleton=1",
            [],
            |r| r.get(0),
        )
        .map_err(|_| UNTRUSTED)?;
    if actual != identity {
        return Err(UNTRUSTED);
    }
    Ok(())
}
use std::path::{Path, PathBuf};

const ERR: &str = "snapshot_failed";
fn folder(root: &Path) -> Result<PathBuf, &'static str> {
    let dir = root.join("memory-snapshots");
    fs::create_dir_all(&dir).map_err(|_| ERR)?;
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err(ERR);
    }
    Ok(dir)
}
fn verify(file: &Path) -> Result<(), &'static str> {
    if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(ERR);
    }
    let conn =
        Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| ERR)?;
    let result: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(|_| ERR)?;
    if result != "ok" {
        return Err(ERR);
    }
    Ok(())
}
pub fn list(root: &Path) -> Reply {
    let mut names = Vec::new();
    for item in fs::read_dir(folder(root)?).map_err(|_| ERR)? {
        let file = item.map_err(|_| ERR)?;
        let name = file.file_name().to_string_lossy().into_owned();
        if file.file_type().is_ok_and(|t| t.is_file())
            && name.starts_with("memory-")
            && name.ends_with(".sqlite3")
        {
            names.push(name);
        }
    }
    names.sort_unstable_by(|a, b| b.cmp(a));
    Ok(json!(names))
}
fn readonly(file: &Path) -> Result<Connection, &'static str> {
    Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| ERR)
}
fn counts(db: &Connection) -> Reply {
    db.query_row("SELECT (SELECT count(*) FROM transcript),
        (SELECT coalesce(sum(json_array_length(body,'$.rows')),0) FROM companion),
        (SELECT coalesce(sum(json_array_length(body,'$.relations')),0) FROM daily_preferences),
        (SELECT count(*) FROM unfinished),
        (SELECT coalesce(sum(json_array_length(body,'$.notes')),0) FROM companion)",[],|r|
        Ok(json!({"messages":r.get::<_,i64>(0)?,"growth":r.get::<_,i64>(1)?,"relations":r.get::<_,i64>(2)?,"tasks":r.get::<_,i64>(3)?,"notes":r.get::<_,i64>(4)?}))
    ).map_err(|_|ERR)
}
fn pair(file: &Path, chat: &Path) -> Reply {
    let db = readonly(file)?;
    let docs: i64 = db
        .query_row("SELECT count(*) FROM documents", [], |r| r.get(0))
        .map_err(|_| ERR)?;
    if !db.table_exists(None, "paired_snapshot").map_err(|_| ERR)? {
        return Ok(json!({"full":false,"documents":docs}));
    }
    let (hash, alarms): (String, bool) = db
        .query_row(
            "SELECT digest,alarms IS NOT NULL FROM paired_snapshot",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| ERR)?;
    if digest(chat)? != hash {
        return Err(UNTRUSTED);
    }
    verify(chat)?;
    let mut out = counts(&readonly(chat)?)?;
    out["full"] = json!(true);
    out["documents"] = json!(docs);
    out["alarms"] = json!(alarms);
    Ok(out)
}
pub fn preview(store: &Store, root: &Path, name: &str) -> Reply {
    if !list(root)?.as_array().unwrap().iter().any(|v| v == name) {
        return Err("unknown_snapshot");
    }
    let file = folder(root)?.join(name);
    trusted(store, name, &file)?;
    let mut out = pair(&file, &file.with_extension("dialogue"))?;
    out["current"] = counts(&readonly(&root.join("dialogue.sqlite3"))?)?;
    Ok(out)
}
fn versions(db: &Connection) -> Result<(i64, i64), &'static str> {
    Ok((
        db.query_row("PRAGMA main.data_version", [], |r| r.get(0))
            .map_err(|_| ERR)?,
        db.query_row("PRAGMA recent.data_version", [], |r| r.get(0))
            .map_err(|_| ERR)?,
    ))
}
pub fn snapshot(store: &Store, root: &Path, auto: bool) -> Reply {
    let rev = store.revision()?;
    if auto && rev == 0 && !store.0.query_row("SELECT EXISTS(SELECT 1 FROM recent.sessions UNION ALL SELECT 1 FROM recent.companion UNION ALL SELECT 1 FROM recent.daily_preferences)",[],|r|r.get::<_,bool>(0)).map_err(|_|ERR)? {
        return Err("empty_memory");
    }
    let now = store.local_time(chrono::Utc::now())?;
    let path = folder(root)?;
    let name = if auto {
        format!("memory-{}-full-daily.sqlite3", now.date_naive())
    } else {
        format!(
            "memory-{}-r{rev}-{}.sqlite3",
            now.format("%Y-%m-%d-%H%M%S"),
            uuid::Uuid::new_v4()
        )
    };
    let dest = path.join(&name);
    if auto && dest.exists() && !dest.with_extension("dialogue").is_file() {
        return Err(UNTRUSTED);
    }
    if !dest.exists() {
        let identity = profile(store)?;
        let temp = path.join(format!("{}.part", uuid::Uuid::new_v4()));
        let chat = temp.with_extension("dialogue");
        let side = dest.with_extension("dialogue");
        let result = (|| {
            let before = versions(&store.0)?;
            store
                .0
                .execute("VACUUM recent INTO ?1", [chat.to_str().ok_or(ERR)?])
                .map_err(|_| ERR)?;
            let alarms = match fs::read(root.join("alarms.json")) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => return Err(ERR),
            };
            store
                .0
                .execute("VACUUM main INTO ?1", [temp.to_str().ok_or(ERR)?])
                .map_err(|_| ERR)?;
            if before != versions(&store.0)? {
                return Err("revision_conflict");
            }
            {
                let copy = Connection::open(&temp).map_err(|_| ERR)?;
                copy.execute_batch("DROP TABLE IF EXISTS paired_snapshot; CREATE TABLE paired_snapshot(digest TEXT NOT NULL,alarms BLOB)").map_err(|_|ERR)?;
                copy.execute(
                    "INSERT INTO paired_snapshot VALUES(?1,?2)",
                    params![digest(&chat)?, alarms],
                )
                .map_err(|_| ERR)?;
            }
            verify(&temp)?;
            pair(&temp, &chat)?;
            let hash = digest(&temp)?;
            fs::rename(&chat, &side).map_err(|_| ERR)?;
            if fs::rename(&temp, &dest).is_err() {
                let _ = fs::remove_file(&side);
                return Err(ERR);
            }
            store
                .0
                .execute(
                    "INSERT OR REPLACE INTO snapshot_checks VALUES(?1,?2,?3)",
                    params![name, identity, hash],
                )
                .map_err(|_| ERR)?;
            Ok::<_, &'static str>(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
            let _ = fs::remove_file(&chat);
        }
        result?;
    } else if !auto {
        trusted(store, &name, &dest)?;
        pair(&dest, &dest.with_extension("dialogue"))?;
    }
    Ok(json!({"name":name}))
}

pub fn restore(store: &Store, root: &Path, name: &str) -> Reply {
    if !list(root)?.as_array().unwrap().iter().any(|v| v == name) {
        return Err("unknown_snapshot");
    }
    let src = folder(root)?.join(name);
    if !src.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(UNTRUSTED);
    }
    let id = uuid::Uuid::new_v4();
    let stage = folder(root)?.join(format!("{id}.part"));
    let dest = folder(root)?.join(format!("restored-{id}"));
    fs::create_dir(&stage).map_err(|_| ERR)?;
    let target = stage.join("aka.sqlite3");
    let _guard = Stage(stage.clone());
    fs::copy(&src, &target).map_err(|_| ERR)?;
    if let Err(code) = trusted(store, name, &target) {
        let _ = fs::remove_file(&target);
        let _ = fs::remove_dir(&stage);
        return Err(code);
    }
    let chat = stage.join("dialogue.sqlite3");
    if readonly(&target)?
        .table_exists(None, "paired_snapshot")
        .map_err(|_| ERR)?
    {
        let side = src.with_extension("dialogue");
        if !side.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(UNTRUSTED);
        }
        fs::copy(side, &chat).map_err(|_| ERR)?;
        pair(&target, &chat)?;
        let copy = Connection::open(&target).map_err(|_| ERR)?;
        let alarms: Option<Vec<u8>> = copy
            .query_row("SELECT alarms FROM paired_snapshot", [], |r| r.get(0))
            .map_err(|_| ERR)?;
        if let Some(bytes) = alarms {
            fs::write(stage.join("alarms.json"), bytes).map_err(|_| ERR)?;
        }
        copy.execute_batch("DROP TABLE paired_snapshot")
            .map_err(|_| ERR)?;
        reconcile(&root.join("dialogue.sqlite3"), &chat)?;
        verify(&chat)?;
    }
    let mut restored = Store::open(&target)?;
    let rev = store.revision()?;
    // Retain the current event chain, including its tombstones and corrections.
    let mut stmt=store.0.prepare("SELECT key,body FROM documents WHERE key GLOB 'workspace/ueca/events/*.json' OR key IN ('workspace/ueca/schema-version.json','workspace/ueca/frontier.json')").map_err(|_|ERR)?;
    let docs = stmt
        .query_map([], |r| {
            Ok(crate::store::Document {
                key: r.get(0)?,
                text: r.get(1)?,
            })
        })
        .map_err(|_| ERR)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| ERR)?;
    if !docs.is_empty() {
        restored.write(restored.revision()?, docs)?;
    }
    Mind::default().refresh(&mut restored)?;
    drop(restored);
    verify(&target)?;
    if store.revision()? != rev {
        return Err("revision_conflict");
    }
    fs::rename(&stage, &dest).map_err(|_| ERR)?;
    Ok(json!({"directory":dest}))
}

struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        for file in ["aka.sqlite3", "dialogue.sqlite3", "alarms.json"] {
            let _ = fs::remove_file(self.0.join(file));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

// Keep later withdrawals and explicit corrections when opening an older profile.
fn reconcile(current: &Path, chat: &Path) -> Result<(), &'static str> {
    let live = readonly(current)?;
    let dest = Connection::open(chat).map_err(|_| ERR)?;
    for (table, field, blocked, key) in [
        ("companion", "rows", "muted", "key"),
        ("daily_preferences", "relations", "stopped", "id"),
    ] {
        let mut q = live
            .prepare(&format!("SELECT session,body FROM {table}"))
            .map_err(|_| ERR)?;
        let rows = q
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|_| ERR)?;
        for row in rows {
            let (session, raw) = row.map_err(|_| ERR)?;
            let latest: serde_json::Value = serde_json::from_str(&raw).map_err(|_| ERR)?;
            let old: Option<String> = dest
                .query_row(
                    &format!("SELECT body FROM {table} WHERE session=?1"),
                    [&session],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|_| ERR)?;
            let Some(old) = old else { continue };
            let mut data: serde_json::Value = serde_json::from_str(&old).map_err(|_| ERR)?;
            let denied = latest[blocked].as_array().cloned().unwrap_or_default();
            if let Some(items) = data[field].as_array_mut() {
                items.retain(|r| !denied.contains(&r[key]));
                for r in items {
                    if let Some(new) = latest[field].as_array().into_iter().flatten().find(|n| {
                        n[key] == r[key] && (n["explicit"] == true || n["edited"] == true)
                    }) {
                        *r = new.clone();
                    }
                }
            }
            data[blocked] = json!(denied);
            if table == "companion" {
                for k in [
                    "withdrawn",
                    "config",
                    "skipped",
                    "notes",
                    "readingQueue",
                    "pages",
                    "quietUntil",
                ] {
                    if let Some(x) = latest.get(k) {
                        data[k] = x.clone()
                    }
                }
            } else {
                for k in ["capture", "hosts", "interests", "muted", "posts"] {
                    if let Some(x) = latest.get(k) {
                        data[k] = x.clone()
                    }
                }
            }
            dest.execute(
                &format!("UPDATE {table} SET body=?1 WHERE session=?2"),
                params![data.to_string(), session],
            )
            .map_err(|_| ERR)?;
        }
    }
    Ok(())
}
