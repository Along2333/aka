use crate::{
    dialogue::{check_session, Dialogues},
    journal::Visibility,
    Reply,
};
use rusqlite::params;
use serde_json::{json, Value};

#[cfg(windows)]
fn gone(pid: u32) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, id: u32) -> isize;
        fn WaitForSingleObject(handle: isize, ms: u32) -> u32;
        fn CloseHandle(handle: isize) -> i32;
        fn GetLastError() -> u32;
    }
    unsafe {
        let h = OpenProcess(0x100000, 0, pid);
        if h == 0 {
            return GetLastError() == 87;
        }
        let done = WaitForSingleObject(h, 0) == 0;
        CloseHandle(h);
        done
    }
}
#[cfg(not(windows))]
fn gone(pid: u32) -> bool {
    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    unsafe { kill(pid as i32, 0) != 0 && std::io::Error::last_os_error().raw_os_error() == Some(3) }
}
const ERR: &str = "unfinished_storage";
impl Dialogues {
    pub fn track_step(
        &self,
        session: &str,
        id: &str,
        tool: &str,
        ok: Option<bool>,
    ) -> Result<(), &'static str> {
        let step = json!({"tool":tool.chars().take(80).collect::<String>(),"ok":ok});
        let n = self
            .0
            .execute(
                "UPDATE unfinished SET step=?3 WHERE session=?1 AND key=?2 AND owner=?4",
                params![
                    session,
                    format!("aka:{id}"),
                    step.to_string(),
                    std::process::id()
                ],
            )
            .map_err(|_| ERR)?;
        if n == 0 {
            return Err("session_conflict");
        }
        Ok(())
    }
    pub fn finish_input(&self, session: &str, id: &str) -> Result<(), &'static str> {
        self.0
            .execute(
                "DELETE FROM unfinished WHERE session=?1 AND key=?2 AND owner=?3",
                params![session, format!("aka:{id}"), std::process::id()],
            )
            .map_err(|_| ERR)?;
        Ok(())
    }
    pub fn unfinished(&self, session: &str, dismiss: Option<&str>, view: &Visibility) -> Reply {
        check_session(session)?;
        let tx = self.0.unchecked_transaction().map_err(|_| ERR)?;
        let mut items = vec![];
        {
            let mut q=tx.prepare("SELECT u.key,u.owner,u.step,t.text,t.ts,t.images FROM unfinished u JOIN transcript t ON t.session=u.session AND t.key=u.key WHERE u.session=?1 ORDER BY u.rowid DESC").map_err(|_|ERR)?;
            let rows = q
                .query_map([session], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, u32>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                })
                .map_err(|_| ERR)?;
            for row in rows {
                let (id, pid, step, text, at, count) = row.map_err(|_| ERR)?;
                if !gone(pid) || view.hidden_messages.contains(&id) || !view.line(&text) {
                    continue;
                }
                let last: Option<Value> = step.and_then(|s| serde_json::from_str(&s).ok());
                items.push(json!({"id":id,"text":text,"at":at,"attachments":count,"step":last}));
                if items.len() == 8 {
                    break;
                }
            }
        }
        if let Some(id) = dismiss {
            if !items.iter().any(|x| x["id"] == id) {
                return Err("stale_request");
            }
            tx.execute(
                "DELETE FROM unfinished WHERE session=?1 AND key=?2",
                params![session, id],
            )
            .map_err(|_| ERR)?;
            items.retain(|x| x["id"] != id);
        }
        tx.commit().map_err(|_| ERR)?;
        Ok(json!(items))
    }
}
