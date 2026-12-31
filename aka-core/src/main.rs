mod agency;
mod agent;
mod agenda;
mod outreach;
mod alarms;
mod archive;
mod autonomy;
mod bedtime;
mod commitments;
mod continuity;
mod conversation;
mod workspace;
mod work;
mod daily;
mod companion;
mod reading;
mod sources;
mod dialogue;
mod frontier;
mod growth;
mod intentions;
mod journal;
mod life;
mod llm;
mod recovery;
mod mind;
mod model;
#[path = "model-text.rs"]
mod model_text;
mod notes;
mod routine;
mod runtime;
mod storage;
mod store;
mod topics;
mod transcript;

use runtime::{Inbox, Runtime};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    process::ExitCode,
};
use tokio::sync::mpsc;

const VERSION: u32 = 1;
const MAX_LINE: u64 = 8 * 1024 * 1024;
type Reply = Result<Value, &'static str>;

fn send(value: Value) -> Result<(), &'static str> {
    let mut output = io::stdout().lock();
    writeln!(output, "{value}")
        .and_then(|_| output.flush())
        .map_err(|_| "pipe_closed")
}

#[derive(Clone, Copy)]
struct Output {
    terminal: bool,
}

impl Output {
    fn activity(&self, session: &str, result: Reply) -> Result<(), &'static str> {
        if self.terminal {
            if result.as_ref().is_ok_and(|v| v["action"] == "silent") {
                return Ok(());
            }
            return self.reply(None, result);
        }
        send(match result {
            Ok(result) => {
                json!({"v":VERSION,"event":"reflection","session":session,"result":result})
            }
            Err(error) => json!({"v":VERSION,"event":"reflection","session":session,"error":error}),
        })
    }

    fn reply(&self, id: Option<u32>, result: Reply) -> Result<(), &'static str> {
        if self.terminal {
            match result {
                Ok(value) => {
                    let formatted;
                    let text = match value["reply"].as_str() {
                        Some(text) => text,
                        None => {
                            formatted = value.to_string();
                            &formatted
                        }
                    };
                    let safe: String = text
                        .chars()
                        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
                        .collect();
                    writeln!(io::stdout().lock(), "{safe}").map_err(|_| "pipe_closed")?;
                }
                Err(code) => eprintln!("{code}"),
            }
            return Ok(());
        }
        send(match result {
            Ok(value) => json!({"v":VERSION,"id":id,"result":value}),
            Err(code) => json!({"v":VERSION,"id":id,"error":code}),
        })
    }
}

fn terminal_command(line: &str) -> Value {
    let (command, arg) = line.split_once(' ').unwrap_or((line, ""));
    let arg = arg.trim();
    match command {
        "/persona" | "/remember" | "/plan" => {
            json!({"op":"memory","action":&command[1..],"text":arg})
        }
        "/correct" => {
            let (id, text) = arg.split_once(' ').unwrap_or(("", ""));
            json!({"op":"memory","action":"remember","supersedes":id,"text":text})
        }
        "/archive" => {
            if arg.parse::<chrono::NaiveDate>().is_ok() {
                json!({"op":"archive","since":arg,"until":arg})
            } else {
                json!({"op":"archive","query":arg})
            }
        }
        "/with-history" => {
            let (ids, text) = arg.split_once(' ').unwrap_or(("", ""));
            json!({"op":"chat","session":"terminal","archiveIds":ids.split(',').collect::<Vec<_>>(),"text":text})
        }
        "/recall" => json!({"op":"memory","action":"recall","query":arg}),
        "/forget" => json!({"op":"memory","action":"forget","id":arg}),
        "/plans" => json!({"op":"memory","action":"plans"}),
        "/pause" | "/resume" | "/done" | "/drop" => {
            let status = match command {
                "/pause" => "paused",
                "/resume" => "active",
                "/done" => "done",
                _ => "dropped",
            };
            json!({"op":"memory","action":"update","status":status,"id":arg})
        }
        "/think" => json!({"op":"think","session":"terminal"}),
        "/auto" => json!({"op":"autonomy","session":"terminal","seconds":arg.parse::<u64>().ok()}),
        _ => json!({"op":"chat","session":"terminal","text":line}),
    }
}

fn input(sender: mpsc::Sender<Inbox>, terminal: bool) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut id: u32 = 0;
    loop {
        let mut line = Vec::new();
        let n = input
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        if n as u64 > MAX_LINE {
            let _ = sender.blocking_send(Err("line_too_long"));
            return Ok(());
        }
        if !terminal && line.last() != Some(&b'\n') {
            return Ok(());
        }
        let request = if terminal {
            let text = std::str::from_utf8(&line)
                .map_err(io::Error::other)?
                .trim_end_matches(['\r', '\n']);
            if text.trim().is_empty() {
                continue;
            }
            id = id.wrapping_add(1);
            Ok(runtime::Request {
                v: VERSION,
                id,
                command: terminal_command(text),
            })
        } else {
            serde_json::from_slice(&line).map_err(|_| "invalid_request")
        };
        if sender.blocking_send(request).is_err() {
            return Ok(());
        }
    }
}

async fn run() -> Result<(), &'static str> {
    let mut args = env::args_os().skip(1);
    let usage = "usage: aka-core --data-dir <absolute directory> [--chat]";
    if args.next().as_deref() != Some("--data-dir".as_ref()) {
        return Err(usage);
    }
    let dir = PathBuf::from(args.next().ok_or(usage)?);
    let terminal = match args.next() {
        None => false,
        Some(flag) if flag == "--chat" => true,
        _ => return Err(usage),
    };
    if !dir.is_absolute() || args.next().is_some() {
        return Err(usage);
    }
    fs::create_dir_all(&dir).map_err(|_| "data_directory_unavailable")?;
    let mut runtime = Runtime::open(&dir, Output { terminal })?;
    let (tx, rx) = mpsc::channel(2);
    let (closed,disconnected)=tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        if input(tx.clone(), terminal).is_err() {
            let _ = tx.blocking_send(Err("input_error"));
        }
        let _=closed.send(());
    });
    if !terminal && env::var_os("AKA_MANAGED_HOST").is_some(){
        tokio::select!{
            biased;
            _=disconnected=>Ok(()),
            result=runtime.serve(rx)=>result,
        }
    }else{runtime.serve(rx).await}
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => {
            eprintln!("{code}");
            ExitCode::FAILURE
        }
    }
}
