//! Requests share a pipe. A single reader routes out-of-order controls and chat replies by id.
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
};

type Waiters = HashMap<u32, mpsc::Sender<Value>>;
#[derive(Clone)]
pub struct Port {
    writer: Arc<Mutex<(u32, Option<ChildStdin>)>>,
    waiters: Arc<Mutex<Option<Waiters>>>,
}

pub struct Pending(mpsc::Receiver<Value>);

impl Port {
    pub fn start(&self, command: Value) -> Result<Pending, String> {
        let mut writer = self.writer.lock().unwrap();
        writer.0 = writer.0.wrapping_add(1);
        let id = writer.0;
        let line = json!({"v":1,"id":id,"command":command}).to_string() + "\n";
        if line.len() > 8 * 1024 * 1024 {
            return Err("line_too_long".into());
        }
        let stdin = writer.1.as_mut().ok_or("pipe_closed")?;
        let (tx, rx) = mpsc::channel();
        self.waiters
            .lock()
            .unwrap()
            .as_mut()
            .ok_or("pipe_closed")?
            .insert(id, tx);
        if stdin.write_all(line.as_bytes()).is_err() {
            if let Some(map) = self.waiters.lock().unwrap().as_mut() {
                map.remove(&id);
            }
            return Err("pipe_closed".into());
        }
        Ok(Pending(rx))
    }
}

impl Pending {
    pub fn finish(self, mut on_delta: impl FnMut(&str)) -> Result<Value, String> {
        for mut reply in self.0 {
            if let Some(part) = reply["delta"].as_str() {
                on_delta(part);
                continue;
            }
            if let Some(code) = reply["error"].as_str() {
                return Err(code.into());
            }
            return reply
                .get_mut("result")
                .map(Value::take)
                .ok_or_else(|| "invalid_response".into());
        }
        Err("pipe_closed".into())
    }
}

pub struct Client {
    child: Child,
    pub port: Port,
    activities: Arc<Mutex<Vec<Value>>>,
}

impl Client {
    pub fn open(executable: &Path, directory: &Path) -> Result<Self, String> {
        if !executable.is_absolute() || !directory.is_absolute() {
            return Err("absolute_paths_required".into());
        }
        let mut command = Command::new(executable);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = command
            .env("AKA_MANAGED_HOST","1")
            .arg("--data-dir")
            .arg(directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| "core_unavailable")?;
        let reader = BufReader::new(child.stdout.take().unwrap());
        let waiters = Arc::new(Mutex::new(Some(Waiters::new())));
        let activities = Arc::new(Mutex::new(Vec::new()));
        let port = Port {
            writer: Arc::new(Mutex::new((0, child.stdin.take()))),
            waiters: waiters.clone(),
        };
        let events = activities.clone();
        std::thread::spawn(move || {
            for line in reader.lines() {
                let Ok(line) = line else { break };
                let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                    break;
                };
                if reply["v"] != 1 {
                    break;
                }
                if reply["event"] == "reflection" {
                    events.lock().unwrap().push(reply);
                    continue;
                }
                let Some(id) = reply["id"].as_u64().and_then(|i| u32::try_from(i).ok()) else {
                    break;
                };
                let mut guard = waiters.lock().unwrap();
                let map = guard.as_mut().unwrap();
                if let Some(tx) = map.get(&id) {
                    let done = reply.get("delta").is_none();
                    if tx.send(reply).is_err() || done {
                        map.remove(&id);
                    }
                }
            }
            waiters.lock().unwrap().take();
        });
        Ok(Self {
            child,
            port,
            activities,
        })
    }

    pub fn exited(&mut self)->bool { matches!(self.child.try_wait(),Ok(Some(_))) }

    pub fn take_activities(&mut self) -> Vec<Value> {
        std::mem::take(&mut *self.activities.lock().unwrap())
    }

    pub fn call(&mut self, command: Value) -> Result<Value, String> {
        self.call_with_deltas(command, |_| {})
    }

    pub fn call_with_deltas(
        &mut self,
        command: Value,
        on_delta: impl FnMut(&str),
    ) -> Result<Value, String> {
        self.port.start(command)?.finish(on_delta)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.port.writer.lock().unwrap().1.take();
        let _ = self.child.wait();
    }
}
