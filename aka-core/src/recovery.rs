//! Host-only snapshots. Only the Memory database is copied.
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
pub fn snapshot(store: &Store, root: &Path, auto: bool) -> Reply {
    let rev = store.revision()?;
    if rev == 0 {
        return Err("empty_memory");
    }
    let now = store.local_time(chrono::Utc::now())?;
    let path = folder(root)?;
    let name = if auto {
        format!("memory-{}-daily.sqlite3", now.date_naive())
    } else {
        format!("memory-{}-r{rev}.sqlite3", now.format("%Y-%m-%d-%H%M%S"))
    };
    let dest = path.join(&name);
    if !dest.exists() {
        let identity = profile(store)?;
        let temp = path.join(format!("{}.part", uuid::Uuid::new_v4()));
        let result = (|| {
            store
                .0
                .execute("VACUUM main INTO ?1", [temp.to_str().ok_or(ERR)?])
                .map_err(|_| ERR)?;
            verify(&temp)?;
            let hash = digest(&temp)?;
            fs::rename(&temp, &dest).map_err(|_| ERR)?;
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
        }
        result?;
    } else if !auto {
        trusted(store, &name, &dest)?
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
    fs::copy(&src, &target).map_err(|_| ERR)?;
    if let Err(code) = trusted(store, name, &target) {
        let _ = fs::remove_file(&target);
        let _ = fs::remove_dir(&stage);
        return Err(code);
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
