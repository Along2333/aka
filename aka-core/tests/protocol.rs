#[path = "../hosts/rust.rs"]
mod host;
use host::Client;
use serde_json::{json, Value};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::tempdir;

const EXE: &str = env!("CARGO_BIN_EXE_aka-core");

fn start(dir: &Path) -> Client {
    Client::open(Path::new(EXE), dir).unwrap()
}

#[test]
fn native_port_routes_controls_even_when_replies_are_consumed_in_reverse() {
    let dir = tempdir().unwrap();
    let client = start(dir.path());
    let a = client.port.start(json!({"op":"status"})).unwrap();
    let b = client.port.start(json!({"op":"pause","session":"desktop"})).unwrap();
    assert_eq!(b.finish(|_| {}).unwrap()["paused"], false);
    assert_eq!(a.finish(|_| {}).unwrap()["revision"], 0);
}

fn write(rev: i64, docs: Value) -> Value {
    json!({"op":"write","revision":rev,"documents":docs})
}

fn raw(dir: &Path, bytes: &[u8]) -> Vec<Value> {
    let mut child = Command::new(EXE)
        .arg("--data-dir")
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

#[test]
fn exact_summary_wins_and_repeated_imports_share_one_recall_slot() {
    let dir = tempdir().unwrap();
    let mut client = start(dir.path());
    assert!(!client.exited());
    let docs: Vec<_> = (0..9)
        .map(|i| {
            let row = json!({
                "id": i.to_string(),
                "summary": if i == 0 { "春日散步" } else { "春日散步经过湖边" },
                "recordedAt": format!("2020-01-0{}T00:00:00Z", i + 1)
            });
            json!({"key":format!("workspace/ueca/events/{i}.json"),"text":row.to_string()})
        })
        .collect();
    client.call(write(0, json!(docs))).unwrap();
    let result = client
        .call(json!({"op":"memory","action":"recall","query":"春日散步"}))
        .unwrap();
    let hits = result["memories"].as_array().unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0]["id"], "0");
    assert_eq!(hits[1]["id"], "8");
    assert_eq!(client.call(json!({"op":"status"})).unwrap()["count"], 9);
}

#[test]
fn two_hosts_cannot_overwrite_or_page_through_a_new_revision() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("工作区 1");
    let mut a = start(&dir);
    let mut b = start(&dir);
    let status = json!({"op":"status"});
    let rev = b.call(status.clone()).unwrap()["revision"]
        .as_i64()
        .unwrap();
    let docs: Vec<_> = (0..3000)
        .map(|i| {
            json!({
                "key":format!("workspace/ueca/events/{i:04}.json"),
                "text":format!(r#"{{"id":{i}}}"#)
            })
        })
        .collect();
    let initial = a.call(write(rev, json!(docs))).unwrap();
    assert!(a.take_activities().is_empty());
    let mut all = Vec::<Value>::new();
    let mut cursor = json!("");
    loop {
        let page = b
            .call(json!({"op":"read","revision":initial["revision"],"after":cursor}))
            .unwrap();
        all.extend(page["documents"].as_array().unwrap().iter().cloned());
        cursor = page["next"].clone();
        if cursor.is_null() {
            break;
        }
    }
    assert_eq!(all, docs);
    let change = json!([{"key":"workspace/CONSTITUTION.md","text":"一\r\n二 🌙"}]);
    assert_eq!(
        b.call(write(rev, change.clone())).unwrap_err(),
        "revision_conflict"
    );
    let updated = a
        .call(write(initial["revision"].as_i64().unwrap(), change.clone()))
        .unwrap();
    assert_eq!(
        b.call(json!({"op":"read","revision":initial["revision"],"after":docs[0]["key"]}))
            .unwrap_err(),
        "revision_conflict"
    );
    drop((a, b));
    let mut reopened = start(&dir);
    assert_eq!(reopened.call(status).unwrap()["count"], docs.len() + 1);
    assert_eq!(
        reopened
            .call(json!({"op":"read","revision":updated["revision"]}))
            .unwrap()["documents"][0],
        change[0]
    );
}

#[test]
fn sqlite_failure_rolls_back_earlier_documents_and_the_revision() {
    let dir = tempdir().unwrap();
    let mut client = start(dir.path());
    let before = client.call(json!({"op":"status"})).unwrap();
    let conn = rusqlite::Connection::open(dir.path().join("aka.sqlite3")).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_second BEFORE INSERT ON documents
        WHEN NEW.key='workspace/b.md' BEGIN SELECT RAISE(ABORT,'fixture'); END;",
    )
    .unwrap();
    let docs = json!([
        {"key":"workspace/a.md","text":"first"},
        {"key":"workspace/b.md","text":"second"}
    ]);
    assert_eq!(
        client.call(write(0, docs.clone())).unwrap_err(),
        "storage_error"
    );
    assert_eq!(client.call(json!({"op":"status"})).unwrap(), before);
    conn.execute_batch("DROP TRIGGER fail_second").unwrap();
    client.call(write(0, docs.clone())).unwrap();
    assert_eq!(
        client.call(json!({"op":"read","revision":1})).unwrap()["documents"],
        docs
    );
}

#[test]
fn invalid_batch_cannot_partially_commit() {
    let dir = tempdir().unwrap();
    let mut client = start(dir.path());
    let good = json!({"key":"prompts/ORIENTATION.md","text":"sample"});
    for key in [
        "data/session-main.jsonl",
        "workspace/../secret.md",
        "workspace/.git/config.txt",
        "workspace/.env.local.json",
        "workspace/media/photo.txt",
        "workspace/Attachments/file.md",
        "workspace/ueca/reports/run.json",
        "workspace/x\\y.md",
        "workspace/a.png",
        "prompts/ORIENTATION.md",
    ] {
        let bad = json!({"key":key,"text":"{}"});
        assert_eq!(
            client.call(write(0, json!([good, bad]))).unwrap_err(),
            "invalid_document"
        );
    }
    for key in ["intentions.json", "workspace/a.jsonl"] {
        let bad = json!({"key":key,"text":"{"});
        assert_eq!(
            client.call(write(0, json!([good, bad]))).unwrap_err(),
            "invalid_document"
        );
    }
    assert_eq!(client.call(json!({"op":"status"})).unwrap()["count"], 0);
    client.call(write(0, json!([good]))).unwrap();
}

#[test]
fn malformed_requests_are_isolated_and_eof_does_not_commit() {
    let dir = tempdir().unwrap();
    let messages = concat!(
        "bad\n",
        "{\"id\":3,\"v\":2,\"command\":{}}\n",
        "{\"id\":4,\"v\":1,\"command\":{\"op\":\"unknown\"}}\n",
        "{\"id\":5,\"v\":1,\"command\":{\"op\":\"status\"}}\n",
        r#"{"id":6,"v":1,"command":{"op":"write","revision":0,"documents":[{"key":"workspace/test.md","text":"test"}]}}"#
    );
    let r = raw(dir.path(), messages.as_bytes());
    assert_eq!(r.len(), 4);
    assert_eq!(r[0]["error"], "invalid_request");
    assert_eq!(r[1]["error"], "unsupported_version");
    assert_eq!(r[2]["error"], "invalid_command");
    assert_eq!(r[3]["id"], 5);
    assert_eq!(
        start(dir.path()).call(json!({"op":"status"})).unwrap(),
        r[3]["result"]
    );
}

#[test]
fn oversized_line_ends_session_without_parsing_the_tail() {
    let dir = tempdir().unwrap();
    assert_eq!(
        raw(dir.path(), &vec![b'x'; 8 * 1024 * 1024 + 1])[0]["error"],
        "line_too_long"
    );
}

#[test]
fn unrelated_databases_and_relative_paths_are_refused() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("aka.sqlite3");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE unrelated(x TEXT);")
        .unwrap();
    drop(conn);
    let before = std::fs::read(&path).unwrap();
    for location in [dir.path(), Path::new(".")] {
        let output = Command::new(EXE)
            .arg("--data-dir")
            .arg(location)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(!output.status.success());
    }
    assert_eq!(std::fs::read(path).unwrap(), before);
}

#[test]
fn frontier_protocol_persists_affect_consolidates_and_enforces_permissions() {
    let dir = tempdir().unwrap();
    {
        let mut core = start(dir.path());
        let p = core
            .call(json!({"op":"permissions","browser":true,"screen_view":false,"cua":false}))
            .unwrap();
        assert_eq!(p["browser"], true);
        assert_eq!(p["cua"], false);

        let updated = core
            .call(json!({
                "op": "frontier",
                "action": "update_affect",
                "valence": 0.65,
                "arousal": 0.5,
                "energy": 0.8,
                "moodLabel": "轻快好奇",
                "currentFocus": "研究摄影构图"
            }))
            .unwrap();
        assert_eq!(updated["ok"], true);
        assert_eq!(updated["affect"]["moodLabel"], "轻快好奇");

        let cons = core
            .call(json!({"op": "frontier", "action": "consolidate"}))
            .unwrap();
        assert_eq!(cons["ok"], true);
        assert!(cons["lastConsolidatedAt"].as_str().is_some());
    }

    // Restart aka-core against the same SQLite directory and confirm state persists cleanly
    let mut restarted = start(dir.path());
    let state = restarted
        .call(json!({"op": "frontier", "action": "get"}))
        .unwrap();
    assert_eq!(state["affect"]["moodLabel"], "轻快好奇");
    assert_eq!(state["affect"]["currentFocus"], "研究摄影构图");
    assert!(state["lastConsolidatedAt"].as_str().is_some());
}
