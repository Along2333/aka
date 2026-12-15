//! Blocking client for a native host worker. Only serde_json and the standard library are required.
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
};

pub struct Client {
    child: Child,
    reader: BufReader<ChildStdout>,
    id: u32,
    activities: Vec<Value>,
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
            .arg("--data-dir")
            .arg(directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| "core_unavailable")?;
        let reader = BufReader::new(child.stdout.take().unwrap());
        Ok(Self {
            child,
            reader,
            id: 0,
            activities: vec![],
        })
    }

    pub fn take_activities(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.activities)
    }

    pub fn call(&mut self, command: Value) -> Result<Value, String> {
        self.call_with_deltas(command, |_| {})
    }

    pub fn call_with_deltas(
        &mut self,
        command: Value,
        mut on_delta: impl FnMut(&str),
    ) -> Result<Value, String> {
        self.id = self.id.wrapping_add(1);
        let line = json!({"v":1,"id":self.id,"command":command}).to_string() + "\n";
        if line.len() > 8 * 1024 * 1024 {
            return Err("line_too_long".into());
        }
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(line.as_bytes())
            .map_err(|_| "pipe_closed")?;
        loop {
            let mut response = String::new();
            if self
                .reader
                .read_line(&mut response)
                .map_err(|_| "pipe_closed")?
                == 0
            {
                return Err("pipe_closed".into());
            }
            let mut reply: Value =
                serde_json::from_str(&response).map_err(|_| "invalid_response")?;
            if reply["v"] == 1 && reply["event"] == "reflection" {
                self.activities.push(reply);
                continue;
            }
            if reply["v"] != 1 || reply["id"] != self.id {
                return Err("invalid_response".into());
            }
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
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.wait();
    }
}
