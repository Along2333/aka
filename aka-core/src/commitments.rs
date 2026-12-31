//! Profile-local commitments. Only observed state or a typed result advances a step.
use crate::{
    dialogue::{Dialogues, History},
    journal::Visibility,
    Reply,
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
const ERR: &str = "commitment_storage";
type Result<T> = std::result::Result<T, &'static str>;
fn db<T>(r: rusqlite::Result<T>) -> Result<T> {
    r.map_err(|_| ERR)
}
pub fn event(d: &Dialogues, kind: &str, now: i64) -> Result<()> {
    let tx = db(d.0.unchecked_transaction())?;
    let (last,at):(String,i64)=db(tx.query_row("SELECT coalesce((SELECT kind FROM presence ORDER BY seq DESC LIMIT 1),''),coalesce(max(at),0) FROM presence",[],|r|Ok((r.get(0)?,r.get(1)?))))?;
    let add = |k: &str, t: i64| {
        db(tx.execute("INSERT INTO presence(kind,at) VALUES(?1,?2)", params![k, t]))
    };
    if kind == "online" && !last.is_empty() && last != "offline" {
        add("interrupted", at)?;
    }
    if kind == "pulse" && now - at > 100 && !last.is_empty() {
        add("resumed", now)?;
    }
    if kind != "pulse" || now - at >= 30 {
        if kind == "pulse" && last == "pulse" && now - at <= 100 {
            db(tx.execute(
                "UPDATE presence SET at=?1 WHERE seq=(SELECT max(seq) FROM presence)",
                [now],
            ))?;
        } else if kind != last || kind == "online" || kind == "pulse" {
            add(kind, now)?;
        }
        db(tx.execute(
            "DELETE FROM presence WHERE seq<=(SELECT max(seq)-64 FROM presence)",
            [],
        ))?;
    }
    db(tx.commit())
}
fn connection_seq(c: &Connection, schema: &str) -> Result<i64> {
    db(c.query_row(
        &format!("SELECT coalesce(max(seq),0) FROM {schema}.presence WHERE kind IN ('online','resumed')"),
        [],
        |r| r.get(0),
    ))
}
pub fn presence(d: &Dialogues) -> Reply {
    let mut q = db(d.0.prepare(
        "SELECT seq,kind,at FROM presence WHERE kind!='pulse' ORDER BY seq DESC LIMIT 8",
    ))?;
    let rows = db(q.query_map([], |r| {
        Ok(json!({"seq":r.get::<_,i64>(0)?,"kind":r.get::<_,String>(1)?,"at":r.get::<_,i64>(2)?}))
    }))?;
    Ok(Value::Array(db(rows.collect())?))
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub kind: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub until: Option<String>,
    #[serde(default)]
    pub when: String,
    #[serde(
        default,
        rename = "durationSeconds",
        skip_serializing_if = "Option::is_none"
    )]
    pub duration: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flexible: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub format: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reading: String,
}
fn time(s: &Option<String>) -> Result<i64> {
    match s {
        None => Ok(0),
        Some(s) => chrono::DateTime::parse_from_rfc3339(s)
            .map(|d| d.timestamp())
            .map_err(|_| "invalid_step_time"),
    }
}
fn parse_steps(mut raw: Value) -> Result<Vec<Step>> {
    for step in raw.as_array_mut().into_iter().flatten() {
        // Stable storage names are also used by authorized replans.
        match step["kind"].as_str() {
            Some("workspace_lookup") => step["kind"] = json!("lookup"),
            Some("chat_history") => step["kind"] = json!("history"),
            _ => {}
        }
        if step["kind"] == "think" {
            for alias in ["instruction", "instructions"] {
                if let Some(value) = step.as_object_mut().and_then(|obj| obj.remove(alias)) {
                    if !value.is_string() { return Err("invalid_steps"); }
                    if step.get("value").is_none() { step["value"] = value; }
                }
            }
        }
        if matches!(step["kind"].as_str(), Some("lookup" | "history")) && step.get("value").is_none() {
            if let Some(query) = step.as_object_mut().and_then(|obj| obj.remove("query")) {
                step["value"] = query;
            }
        }
    }
    serde_json::from_value(raw).map_err(|_| "invalid_steps")
}

fn bind_delivery(steps: &mut [Step], quote: &str) {
    for i in 1..steps.len() {
        if steps[i - 1].kind == "think" && steps[i].kind == "tell"
            && !quote.contains(&steps[i].value)
        {
            steps[i].value = "$result".into();
        }
    }
}

pub(crate) const POSES: &[&str] = &[
    "sleep", "stand", "browse-read", "ponder", "look", "jot-note",
    "sip-tea", "write-diary", "browse-forum", "watch-video", "music-sway", "scroll-phone",
];

impl Step {
    fn writes(&self) -> bool {
        self.kind == "pose" && matches!(self.value.as_str(), "write-diary" | "jot-note")
    }
}
fn validate(steps: &[Step], now: i64) -> Result<()> {
    if steps.is_empty() || steps.len() > 16 {
        return Err("invalid_steps");
    }
    let mut earliest = now;
    for s in steps {
        if (!s.alternatives.is_empty() && !matches!(s.kind.as_str(), "lookup" | "history"))
            || s.flexible && s.alternatives.is_empty()
            || s.alternatives.len() > 2 || s.required.len() > 8
            || (!s.required.is_empty() || !s.format.is_empty() || !s.reading.is_empty()) && s.kind != "think"
            || !matches!(s.format.as_str(), "" | "json")
            || s.reading.chars().count() > 80
            || s.alternatives.iter().chain(&s.required).any(|v| v.trim().is_empty() || v.chars().count() > 120)
        {
            return Err("invalid_steps");
        }
        let at = time(&s.at)?;
        if let Some(seconds) = s.duration {
            if seconds == 0
                || s.until.is_some()
                || !matches!(s.kind.as_str(), "pose" | "move" | "wait")
            {
                return Err("invalid_step_time");
            }
        }
        let end = time(&s.until)?;
        if at != 0 && at < earliest - 120
            || end != 0 && (end <= earliest.max(at) || !matches!(s.kind.as_str(), "pose" | "move"))
            || !matches!(s.when.as_str(), "" | "idle" | "online" | "awake")
        {
            return Err("invalid_step_time");
        }
        earliest = earliest.max(at).max(end);
        let valid = match s.kind.as_str() {
            "pose" => POSES.contains(&s.value.as_str()),
            "move" => matches!(s.value.as_str(), "left" | "center" | "right"),
            "wait" => at > 0 || s.duration.is_some() || !s.when.is_empty(),
            "elapsed_on_say" => steps.len() == 1 && s.value.is_empty() && s.when.is_empty()
                && s.at.is_none() && s.until.is_none(),
            "lookup" | "think" | "tell" | "ask" | "history" => !s.value.trim().is_empty(),
            _ => false,
        };
        if !valid || s.value.chars().count() > 600 || s.value.contains('\0') {
            return Err("unsupported_step");
        }
    }
    Ok(())
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    source: String,
    #[serde(default)]
    autonomous: bool,
    #[serde(default)]
    intention: Option<String>,
    #[serde(default)]
    diary_receipt: Option<String>,
    #[serde(default)]
    first_observed: Option<i64>,
    #[serde(default)]
    last_observed: Option<i64>,
    quote: String,
    goal: String,
    pub steps: Vec<Step>,
    pub index: usize,
    pub state: String,
    pub next: i64,
    pub attempts: u32,
    pub revision: u32,
    pub log: Vec<Value>,
    pub result: String,
    pub reason: String,
    #[serde(default)]
    pub last_seen: i64,
    #[serde(default)]
    release_after_gap: bool,
    #[serde(default)]
    incomplete: bool,
    pub held: bool,
    pub token: String,
    pub lease: i64,
    pub replans: u32,
    #[serde(default)]
    pub connection: i64,
    pub updated: i64,
    pub since: i64,
    pub priority: u8,
    pub reported: bool,
}
impl Plan {
    pub fn link_writing(&mut self, diary:Option<String>)->Result<()>{
        if self.diary_receipt.is_none() && (self.autonomous || self.steps.iter().any(Step::writes)) {
            self.diary_receipt=diary;
            if self.diary_receipt.is_none() && self.steps.iter().any(Step::writes){
                return Err("writing_receipt_required")
            }
        }
        Ok(())
    }
    pub(crate) fn visible(&self, v: &Visibility) -> bool {
        !v.hidden_messages.contains(&self.source)
            && v.allows(&self.reason)
            && v.allows(&self.quote)
            && v.allows(&self.goal)
            && v.allows(&self.result)
            && v.allows(&json!(self.steps).to_string())
            && v.allows(&json!(self.log).to_string())
    }
    fn active(&self) -> bool {
        matches!(self.state.as_str(), "ready" | "review" | "running")
    }
    pub fn save(&self, c: &Connection) -> Result<()> {
        self.save_to(c, false)
    }
    pub(crate) fn save_to(&self, c: &Connection, attached: bool) -> Result<()> {
        let schema = if attached { "recent" } else { "main" };
        let mut body = json!(self);
        if self.connection == 0 {
            body["connection"] = json!(connection_seq(c, schema)?);
        }
        db(c.execute(
            &format!("INSERT OR REPLACE INTO {schema}.commitments VALUES(?1,?2)"),
            params![self.id, body.to_string()],
        ))?;
        db(c.execute(&format!("DELETE FROM {schema}.commitments WHERE id IN (SELECT id FROM {schema}.commitments WHERE json_extract(body,'$.state') IN ('done','cancelled') ORDER BY rowid DESC LIMIT -1 OFFSET 24)"),[]))?;
        Ok(())
    }
    fn record(&mut self, t: i64, status: &str, detail: &str) {
        self.updated = t;
        self.revision += 1;
        self.log.push(json!({"at":t,"step":self.index+1,"status":status,"detail":detail.chars().take(700).collect::<String>()}));
        // Keep the start of the current plan even when repeated interruptions fill the event tail.
        if self.log.len() > 128 {
            self.log.remove(0);
        }
    }
    pub fn advance(&mut self, t: i64, result: &str) {
        self.record(t, "verified", result);
        if self.release_after_gap {
            self.release_after_gap = false;
            self.held = false;
            self.attempts = 0;
            self.stop(
                t,
                if self.autonomous {
                    "cancelled"
                } else {
                    "blocked"
                },
                "已核对收尾动作，离线期间的执行情况无法确认。请核对后调整或取消安排",
            );
            return;
        }
        self.replans = 0;
        self.reported = false;
        self.connection = 0;
        self.last_seen = 0;
        self.index += 1;
        self.next = t;
        self.since = t;
        self.attempts = 0;
        self.held = false;
        self.lease = 0;
        self.token.clear();
        self.reason.clear();
        self.state = if self.index == self.steps.len() {
            "done"
        } else {
            "ready"
        }
        .into();
    }
    pub fn stop(&mut self, t: i64, state: &str, why: &str) {
        self.record(t, state, why);
        self.state = state.into();
        self.reason = why.into();
        self.lease = 0;
        self.token.clear();
        self.reported = false;
    }
    pub fn fail(&mut self, t: i64, error: &str) {
        self.attempts += 1;
        self.stop(t, "ready", error);
        if self.attempts >= 3 {
            self.stop(
                t,
                if self.autonomous {
                    "cancelled"
                } else if self.replans < 2 {
                    "review"
                } else {
                    "blocked"
                },
                error,
            );
            self.attempts = 0;
        }
        self.next = t + 5 * (1 << self.attempts);
    }
    fn evidence_types(&self) -> Vec<&'static str> {
        let mut kinds = Vec::new();
        if self.diary_receipt.is_some() { kinds.push("writingReceipt"); }
        for e in self.log.iter().rev().take_while(|e| e["status"] != "replace") {
            let kind = match e["status"].as_str() {
                Some("observed") => "desktopSample",
                Some("verified") => {
                    let Some(step) = e["step"].as_u64().and_then(|i| i.checked_sub(1))
                        .and_then(|i| self.steps.get(i as usize)) else { continue };
                    match step.kind.as_str() {
                        "pose" | "move" => "desktopSample",
                        "lookup" | "history" => "retrieval",
                        "think" => "modelResult",
                        "tell" | "elapsed_on_say" => "windowReceipt",
                        _ => continue,
                    }
                }
                _ => continue,
            };
            if !kinds.contains(&kind) { kinds.push(kind); }
        }
        kinds
    }

    // A lookup also writes result. Only a subsequent successful think replaces
    // those excerpts with an answer, which can be longer than the timeline preview.
    fn completed_answer(&self) -> Option<&str> {
        if self.state != "done" || self.result.trim().is_empty() {
            return None;
        }
        if self.is_elapsed_report() {
            return Some(&self.result);
        }
        let writer = self.steps.iter().rev()
            .find(|s| matches!(s.kind.as_str(), "think" | "lookup" | "history"))?;
        (writer.kind == "think").then_some(self.result.as_str())
    }

    fn is_elapsed_report(&self) -> bool {
        matches!(self.steps.as_slice(), [s] if s.kind == "elapsed_on_say")
    }

    fn summary(&self) -> Value {
        let evidence = self
            .log
            .iter()
            .rev()
            .take_while(|e| e["status"] != "replace")
            .filter(|e| {
                matches!(
                    e["status"].as_str(),
                    Some(
                        "observed"
                            | "interrupted"
                            | "lost"
                            | "unverified"
                            | "verified"
                            | "cancelled"
                            | "blocked"
                    )
                )
            })
            .map(|e| {
                let mut item = e.clone();
                if let Some(detail) = item["detail"].as_str() {
                    item["detail"] = json!(detail.chars().take(100).collect::<String>());
                }
                item
            })
            .collect::<Vec<_>>();
        let earliest = evidence
            .iter()
            .rev()
            .find(|e| e["status"] == "observed")
            .and_then(|e| e["at"].as_i64());
        let complete = self.revision as usize == self.log.len();
        let first = self
            .first_observed
            .or(if complete { earliest } else { None });
        let last = self
            .last_observed
            .or((self.last_seen > 0).then_some(self.last_seen));
        json!({"verifiedEvidence":self.evidence_types(),"diaryReceipt":self.diary_receipt,"writingRequested":self.steps.iter().any(|s|matches!(s.value.as_str(),"write-diary"|"jot-note")),"origin":if self.autonomous {"self"} else {"user"},"intentionId":self.intention,"createdAt":self.log.first().filter(|_|complete).map(|e|&e["at"]),"firstObservedAt":first,"lastObservedAt":last,"historyTruncated":!complete,"evidenceNewestFirst":evidence,"id":self.id,"goal":self.goal,"state":self.state,"next":self.next,"step":(self.index+1).min(self.steps.len()),"total":self.steps.len(),"remaining":self.steps.iter().skip(self.index).collect::<Vec<_>>(),"reason":self.reason,"last":self.log.last(),"result":self.result.chars().take(700).collect::<String>()})
    }
}
fn all(d: &Dialogues) -> Result<Vec<Plan>> {
    let mut q =
        db(d.0.prepare("SELECT body FROM commitments ORDER BY rowid DESC"))?;
    let rows = db(q.query_map([], |r| r.get::<_, String>(0)))?;
    rows.map(|r| serde_json::from_str(&db(r)?).map_err(|_| ERR))
        .collect()
}
pub fn context(d: &Dialogues, v: &Visibility) -> Reply {
    let rows = all(d)?;
    let mut tasks = Vec::new();
    let mut linked = serde_json::Map::new();
    for p in rows.iter().filter(|p| p.visible(v)) {
        if let Some(id) = &p.intention {
            linked.entry(id.clone()).or_insert_with(||json!({"activity":p.id,"state":p.state,"step":p.index.min(p.steps.len()),"total":p.steps.len()}));
        }
    }
    for p in rows
        .iter()
        .filter(|p| p.visible(v) && !matches!(p.state.as_str(), "done" | "cancelled"))
    {
        tasks.push(p.summary())
    }
    for p in rows
        .iter()
        .filter(|p| p.visible(v) && matches!(p.state.as_str(), "done" | "cancelled"))
        .take(6)
    {
        tasks.push(p.summary())
    }
    Ok(json!({"events":presence(d)?,"tasks":tasks,"linkedActivities":linked}))
}
pub fn activity_record(
    d: &Dialogues,
    v: &Visibility,
    id: &str,
    offset: &chrono::FixedOffset,
) -> Result<String> {
    activity_report(d, v, id, offset, true).map(|(record, _)| record)
}

pub fn activity_report(
    d: &Dialogues, v: &Visibility, id: &str, offset: &chrono::FixedOffset,
    timeline: bool,
) -> Result<(String, bool)> {
    let p = all(d)?
        .into_iter()
        .find(|p| p.id == id && p.visible(v))
        .ok_or("unknown_task")?;
    let mut answer = p.completed_answer().map(|text| format!("当时的结果是『{text}』"));
    if !timeline {
        if let Some(mut text) = answer.take() {
            if let Some(limit) = p.sample_limit() {
                text.push_str(&format!("\n{limit}"));
            }
            return Ok((text, true));
        }
    }
    let summary = p.summary();
    let time = |ts: i64| {
        chrono::DateTime::from_timestamp(ts, 0)
            .map(|t| t.with_timezone(offset).format("%m-%d %H:%M:%S").to_string())
            .unwrap_or_default()
    };
    let origin = if p.autonomous {
        "我给自己安排了"
    } else {
        "我收到的安排是"
    };
    let state = match p.state.as_str() {
        "done" => "已执行完登记的步骤",
        "cancelled" => "已取消",
        "paused" => "已暂停",
        "review" => "待复查",
        "asking" => "等待确认",
        "blocked" => "受阻",
        _ => "还在进行中",
    };
    let mut lines = vec![format!(
        "{origin}「{}」。{state}。",
        p.goal.replace('[', "［").replace(']', "］")
    )];
    if summary["historyTruncated"] == true {
        lines.push("早期记录不完整。".into());
    }
    if let Some(t) = summary["firstObservedAt"].as_i64() {
        lines.push(format!("首次确认持续状态的时间是 {}。", time(t)));
    }
    let mut recovery = false;
    let mut current = 0;
    for event in summary["evidenceNewestFirst"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
    {
        let step = event["step"].as_u64().unwrap_or(0);
        if current != step {
            current = step;
            recovery = false;
        }
        let what = match event["status"].as_str().unwrap_or_default() {
            "lost" => {
                recovery = true;
                "状态偏离目标".to_owned()
            }
            "interrupted" => {
                recovery = true;
                "检测到采样中断".to_owned()
            }
            "observed" => {
                let action = if recovery { "重新确认" } else { "确认" };
                recovery = false;
                format!("{action} {}", event["detail"].as_str().unwrap_or_default())
            }
            "verified" => {
                let Some(s) = p.steps.get(step.saturating_sub(1) as usize) else {
                    continue;
                };
                match s.kind.as_str() {
                    "pose" | "move" if s.until.is_some() => format!("到期时确认 {}", s.value),
                    "pose" | "move" => format!("确认 {}", s.value),
                    "wait" => "等待条件已满足".into(),
                    "tell" | "elapsed_on_say" => "窗口已显示消息".into(),
                    "lookup" | "history" => "检索已取得匹配资料".into(),
                    "think" => "模型已返回处理结果".into(),
                    _ => "步骤已核验".into(),
                }
            }
            "unverified" => "时段结束前缺少核验".into(),
            _ => continue,
        };
        lines.push(format!(
            "{} 第{step}步，{what}。",
            time(event["at"].as_i64().unwrap_or_default())
        ));
    }
    if lines.len() == 1 {
        lines.push("还没有可确认的执行结果。".into());
    }
    if lines.len() > 18 {
        let end = lines.len() - 8;
        lines.splice(8..end, ["中间还有记录未展开。".to_string()]);
    }
    if let Some(text) = answer {
        lines.insert(1, text);
    }
    if let Some(id)=&p.diary_receipt {
        lines.push(format!("作出安排时保存了日记，写入回执为 {id}。当前是否仍保留需另行核对。"));
    } else if p.steps.iter().any(|s|matches!(s.value.as_str(),"write-diary"|"jot-note")) {
        lines.push("没有与这次活动关联的文字保存回执，无法确认写入。".into());
    } else if p.autonomous {
        lines.push("这份安排没有关联的日记写入回执，其他独立记录需另行核对。".into());
    }
    let evidence = p.evidence_types();
    if evidence.contains(&"desktopSample") {
        lines.push("姿态只表明当时的桌面动作，采样间隔内的情况无法确认。".to_owned());
        if !evidence.contains(&"retrieval") && !evidence.contains(&"writingReceipt") {
            lines.push("这项记录只能核对动作，尚无资料读取或作品保存凭证。".into());
        }
    }
    Ok((lines.join("\n"), !evidence.is_empty()))
}

pub fn repair_reason(d:&Dialogues, proposal:&Value, v:&Visibility, saved:bool, now:i64)->Option<&'static str>{
    let args=json!({"op":"self","goal":proposal["text"],"steps":proposal["steps"]});
    match prepare(d,&args,"","",now,v) {
        Err(e)=>Some(e),
        Ok((p,_)) if !saved && p.steps.iter().any(|s|matches!(s.value.as_str(),"write-diary"|"jot-note"))=>Some("writing_receipt_required"),
        _=>None,
    }
}

pub fn schedule_personal(
    diary: Option<String>,
    d: &Dialogues,
    goal: &str,
    steps: Value,
    intention: Option<String>,
    active: &Value,
    now: i64,
    v: &Visibility,
) -> Result<Plan> {
    if let Some(id) = &intention {
        if !active.as_array().is_some_and(|items| {
            items
                .iter()
                .any(|p| p["id"] == *id && p["kind"] == "personal")
        }) {
            return Err("inactive_intention");
        }
        if all(d)?
            .iter()
            .any(|p| p.intention.as_ref() == Some(id) && p.visible(v))
        {
            return Err("intention_already_scheduled");
        }
    }
    let args = json!({"op":"self","goal":goal,"steps":steps});
    let (mut p, _) = prepare(d, &args, "", "", now, v)?;
    p.source = format!("personal:{}", p.id);
    p.link_writing(diary)?;
    p.intention = intention;
    p.save(&d.0)?;
    Ok(p)
}

// Identify only rejected source bindings. Never substitute a quote or silently authorize a query.
pub fn missing_reference(args:&Value,text:&str)->Value {
    let quote=args["quote"].as_str().unwrap_or_default().trim();
    let mut rejected=vec![];
    if quote.is_empty() || !text.contains(quote) || quote.chars().count()>800 {
        rejected.push("quote".to_owned());
    }
    for (i,s) in args["steps"].as_array().into_iter().flatten().enumerate(){
        if s["reading"].as_str().is_some_and(|v|!quote.contains(v)){
            rejected.push(format!("steps[{i}].reading"));
        }
        for (j,q) in s["alternatives"].as_array().into_iter().flatten().enumerate(){
            if q.as_str().is_some_and(|v|!text.contains(v)){
                rejected.push(format!("steps[{i}].alternatives[{j}]"));
            }
        }
    }
    json!({"ok":false,"saved":false,"error":"missing_user_quote","requiresVerbatimSource":rejected})
}

pub fn prepare(
    d: &Dialogues,
    args: &Value,
    text: &str,
    source: &str,
    t: i64,
    v: &Visibility,
) -> Result<(Plan, String)> {
    let quote = args["quote"].as_str().unwrap_or("").trim();
    let autonomous = args["op"] == "self";
    if autonomous && (!quote.is_empty() || args.get("id").is_some()) {
        return Err("invalid_task_source");
    }
    if !autonomous
        && (quote.is_empty()
            || quote.chars().count() > 800
            || !text.contains(quote)
            || !v.allows(quote))
    {
        return Err("missing_user_quote");
    }
    let plans = all(d)?;
    let id = args["id"].as_str().unwrap_or("");
    let op = if autonomous {
        "create"
    } else {
        args["op"].as_str().unwrap_or("create")
    };
    if autonomous && plans.iter().any(|p| p.autonomous && p.active()) {
        return Err("personal_activity_pending");
    }
    let mut p = if op == "create" {
        if plans
            .iter()
            .filter(|p| !matches!(p.state.as_str(), "done" | "cancelled"))
            .count()
            >= 12
        {
            return Err("task_limit");
        }
        // A validated user excerpt can label a delegated task when the optional title is omitted.
        let action_label;
        let goal = match args.get("goal") {
            None if autonomous => {
                let steps = parse_steps(args["steps"].clone())?;
                let action = steps.iter().find(|s| matches!(s.kind.as_str(), "move" | "pose"))
                    .ok_or("unsupported_step")?;
                action_label = format!("个人活动 · {}", action.value);
                action_label.as_str()
            }
            None if !autonomous => quote,
            Some(Value::String(title)) if !autonomous && title.trim().is_empty() => quote,
            _ => args["goal"].as_str().unwrap_or("").trim(),
        };
        if goal.is_empty()
            || goal.chars().count() > 180
            || plans.iter().any(|p| p.active() && p.goal == goal)
        {
            return Err("invalid_or_duplicate_goal");
        }
        Plan {
            id: uuid::Uuid::new_v4().to_string(),
            autonomous,
            intention: None,
            diary_receipt: None,
            first_observed: None,
            last_observed: None,
            goal: goal.into(),
            quote: quote.into(),
            source: format!("aka:{source}"),
            steps: vec![],
            index: 0,
            state: "ready".into(),
            next: t,
            attempts: 0,
            revision: 0,
            log: vec![],
            result: String::new(),
            reason: String::new(),
            held: false,
            last_seen: 0,
            release_after_gap: false,
            incomplete: false,
            token: String::new(),
            lease: 0,
            replans: 0,
            connection: 0,
            updated: t,
            since: t,
            priority: if autonomous {
                0
            } else {
                args["priority"].as_u64().unwrap_or(1).min(2) as u8
            },
            reported: false,
        }
    } else {
        plans
            .into_iter()
            .find(|p| p.id == id && p.visible(v))
            .ok_or("unknown_task")?
    };
    if matches!(op, "create" | "replace") {
        if matches!(p.state.as_str(), "done" | "cancelled") {
            return Err("closed_task");
        }
        if op == "replace" {
            p.diary_receipt = None;
            p.autonomous = false;
            p.intention = None;
            p.first_observed = None;
            p.last_observed = None;
            p.quote = quote.into();
            p.source = format!("aka:{source}");
            p.result.clear();
            p.last_seen = 0;
        }
        let mut steps = parse_steps(args["steps"].clone())?;
        // Legacy startWhen describes entry into the plan. Starting a wait now
        // leaves its duration intact. No clock is inferred from the title.
        if let Some(start) = args.get("startWhen") {
            let first = steps.first_mut().ok_or("invalid_steps")?;
            let timed = first.at.is_some() || first.kind == "wait" && first.duration.is_some();
            match start.as_str() {
                Some("now") if first.when.is_empty() => {}
                Some("scheduled") if timed => {}
                Some(gate @ ("online" | "idle" | "awake"))
                    if first.when.is_empty() || first.when == gate =>
                {
                    first.when = gate.to_owned();
                }
                _ => return Err("invalid_step_time"),
            }
        }
        for step in &mut steps {
            if step.kind == "think" && step.value.trim().is_empty() {
                step.value.clone_from(&p.goal);
            }
        }
        if steps.last().is_some_and(|s| matches!(s.kind.as_str(), "lookup" | "history"))
            && args["delivery"] != "save" {
            return Err("incomplete_delivery");
        }
        if args["delivery"] == "report" && steps.last().is_some_and(|s| s.kind == "think") {
            steps.push(serde_json::from_value(json!({"kind":"tell","value":"$result"}))
                .map_err(|_| "invalid_steps")?);
        }
        validate(&steps, t)?;
        if steps[0].kind == "elapsed_on_say" && (args.get("startWhen").is_some() || args["delivery"] == "save") {
            return Err("invalid_step_time");
        }
        bind_delivery(&mut steps, quote);
        if steps.iter().any(|s| !quote.contains(&s.reading) || s.alternatives.iter().any(|q| !text.contains(q) || !v.allows(q))) {
            return Err("missing_user_quote");
        }
        if autonomous {
            // A personal decision grants no access to user data, messaging or external tools.
            if !steps
                .iter()
                .any(|s| matches!(s.kind.as_str(), "pose" | "move"))
                || steps.iter().any(|s| {
                    !matches!(s.kind.as_str(), "wait" | "pose" | "move")
                        || (s.kind == "pose"
                            && s.value != "stand"
                            && s.duration.is_none()
                            && s.until.is_none())
                })
            {
                return Err("unsupported_step");
            }
            if steps
                .iter()
                .rev()
                .find(|s| s.kind == "pose")
                .is_some_and(|s| s.value != "stand")
            {
                let release = serde_json::from_value(json!({"kind":"pose","value":"stand"}))
                    .map_err(|_| "invalid_steps")?;
                let i = steps.iter().rposition(|s| s.kind == "pose").unwrap();
                steps.insert(i + 1, release);
                validate(&steps, t)?;
            }
        }
        p.connection = 0;
        p.steps = steps;
        p.index = 0;
        p.release_after_gap = false;
        p.incomplete = false;
        p.since = t;
        p.attempts = 0;
        p.next = t;
        p.held = false;
        p.replans = 0;
        p.state = "ready".into();
        p.reason.clear();
        p.token.clear();
        p.lease = 0;
        p.record(t, if autonomous { "self" } else { op }, quote);
    } else {
        control(&mut p, op, t)?
    }
    if !p.visible(v) {
        return Err("hidden_task");
    }
    if autonomous {
        let receipt = format!("我给自己安排了「{}」。", p.goal);
        return Ok((p, receipt));
    }
    if p.is_elapsed_report() && matches!(op, "create" | "replace") {
        return Ok((p, "已记下。下次我主动开口时，会告诉你从这条消息起过了多久。".into()));
    }
    let receipt = format!(
        "{}「{}」{}。",
        match op {
            "cancel" => "已取消",
            "pause" => "已暂停",
            "confirm" => "已确认",
            "resume" => "已恢复",
            "replace" => "已调整",
            _ => "已安排",
        },
        p.goal,
        if matches!(op, "create" | "replace") {
            let first = &p.steps[0];
            let gate = match first.when.as_str() {
                "online" => "，等待下次上线",
                "idle" => "，等待空闲",
                "awake" => "，等待清醒",
                _ if first.at.is_some() || first.kind == "wait" => "，按时等待",
                _ => "，可立即开始",
            };
            format!("，共 {} 步{}", p.steps.len(), gate)
        } else {
            String::new()
        }
    );
    Ok((p, receipt))
}
fn control(p: &mut Plan, op: &str, t: i64) -> Result<()> {
    if matches!(p.state.as_str(), "done" | "cancelled") {
        return Err("closed_task");
    }
    match op {
        "cancel" => {
            p.held = false;
            p.stop(t, "cancelled", "用户取消")
        }
        "pause" => {
            p.held = false;
            p.stop(t, "paused", "用户暂停")
        }
        "resume" if matches!(p.state.as_str(), "paused" | "blocked") => {
            if p.incomplete && !p.release_after_gap {
                return Err("replacement_required");
            }
            p.stop(t, "ready", "");
            p.attempts = 0;
            p.next = t;
        }
        "confirm" if p.state == "asking" => p.advance(t, "用户已确认"),
        _ => return Err("invalid_task_control"),
    };
    Ok(())
}
pub fn commit(d: &Dialogues, h: &History, p: &Plan) -> Result<i64> {
    commit_many(d, h, std::slice::from_ref(p))
}

pub fn commit_many(d: &Dialogues, h: &History, plans: &[Plan]) -> Result<i64> {
    let tx = db(d.0.unchecked_transaction())?;
    if plans.len() > 1 {
        let existing = all(d)?;
        if existing.iter().filter(|p| !matches!(p.state.as_str(), "done" | "cancelled")).count()
            + plans.len() > 12 { return Err("task_limit"); }
        for (i, p) in plans.iter().enumerate() {
            if plans[..i].iter().any(|q| q.goal == p.goal) {
                return Err("invalid_or_duplicate_goal");
            }
        }
    }
    let rev = crate::dialogue::save(&tx, "desktop", h, false)?;
    for p in plans { p.save(&tx)?; }
    db(tx.commit())?;
    Ok(rev)
}

pub fn manage(d: &Dialogues, a: &Value, v: &Visibility, t: i64) -> Reply {
    let mut plans = all(d)?;
    plans.retain(|p| p.visible(v));
    if let Some(op) = a["control"].as_str() {
        let p = plans
            .iter_mut()
            .find(|p| a["id"] == p.id)
            .ok_or("unknown_task")?;
        control(p, op, t)?;
        p.save(&d.0)?;
    }
    Ok(json!({"tasks":plans,"events":presence(d)?}))
}
// Only a spontaneous message can carry this report. A pulse never initiates speech.
pub fn elapsed_report(d: &Dialogues, v: &Visibility, now: i64) -> Result<Option<Value>> {
    let plan = all(d)?.into_iter().rev().find(|p|
        p.state == "ready" && p.is_elapsed_report() && p.visible(v));
    let Some(p) = plan else { return Ok(None) };
    let Some(gap) = crate::life::chat_gap(p.since, now) else { return Ok(None) };
    let text = format!("从你托我报时那条消息算起，到现在过了{}。", gap["display"].as_str().unwrap());
    Ok(Some(json!({"id":p.id,"revision":p.revision,"text":text})))
}

pub fn pending_report(d: &Dialogues, receipt: &Value) -> Result<Option<Plan>> {
    let Some(report) = receipt.get("elapsedReport") else { return Ok(None) };
    Ok(all(d)?.into_iter().find(|p| p.id == report["id"] && p.revision == report["revision"]
        && p.state == "ready" && p.is_elapsed_report()))
}

fn due(p: &Plan, a: &Value, now: i64, online: i64) -> bool {
    if !p.active() || p.next > now || p.is_elapsed_report() {
        return false;
    }
    let s = &p.steps[p.index];
    let end = time(&s.until).unwrap_or(0);
    if p.state == "review"
        || p.held
        || p.log
            .last()
            .is_some_and(|x| x["status"] == "interrupted" || x["status"] == "lost")
        || !p.token.is_empty()
        || end > 0 && now >= end
    {
        return true;
    }
    if s.kind == "wait"
        && now < p.since.max(time(&s.at).unwrap_or(0)) + i64::from(s.duration.unwrap_or(0))
    {
        return false;
    }
    if time(&s.at).unwrap_or(0) > now {
        return false;
    }
    match s.when.as_str() {
        "idle" => a["idle"] == true,
        "online" => online > p.connection,
        "awake" => a["awake"] == true,
        _ => true,
    }
}
fn order(p: &Plan) -> (bool, bool, std::cmp::Reverse<u8>, i64, i64) {
    (
        !p.held,
        p.token.is_empty(),
        std::cmp::Reverse(p.priority),
        p.next,
        p.updated,
    )
}
#[cfg(test)]
pub fn pulse(d: &Dialogues, a: &Value, v: &Visibility, now: i64) -> Reply {
    tick(d, a, v, now, &Value::Null)
}
pub fn tick(d: &Dialogues, a: &Value, v: &Visibility, now: i64, intentions: &Value) -> Reply {
    event(d, "pulse", now)?;
    let mut plans = all(d)?;
    if plans.is_empty() {
        return Ok(json!({"release":a["holding"]}));
    }
    let online = connection_seq(&d.0, "main")?;
    let mut out = json!({});
    if let Some(previous) = a["holding"].as_str() {
        if !plans
            .iter()
            .any(|p| p.id == previous && p.active() && p.visible(v))
        {
            out["release"] = json!(previous);
        }
    }
    let delegated_device = plans.iter().any(|p| {
        !p.autonomous
            && p.visible(v)
            && due(p, a, now, online)
            && p.state != "review"
            && matches!(p.steps[p.index].kind.as_str(), "pose" | "move")
    });
    let mut busy = false;
    let mut occupied = false;
    plans.sort_by_key(order);
    for mut p in plans {
        if !p.visible(v) {
            if p.active() {
                p.stop(now, "paused", "原始依据已撤回");
                p.save(&d.0)?;
            }
            continue;
        }
        if p.active()
            && p.intention.as_ref().is_some_and(|id| {
                !intentions.as_array().is_some_and(|list| {
                    list.iter()
                        .any(|i| i["id"] == *id && i["kind"] == "personal")
                })
            })
        {
            p.held = false;
            p.stop(now, "paused", "关联的个人打算已暂停或结束");
            p.save(&d.0)?;
            continue;
        }
        if p.autonomous && p.active() && (delegated_device || a["reserved"] == true) {
            p.stop(now, "cancelled", "已让出动作控制权");
            p.held = false;
            p.save(&d.0)?;
            continue;
        }
        if p.active()
            && p.held
            && p.last_seen > 0
            && (p.connection < online || now - p.last_seen > 15)
        {
            p.held = false;
            p.connection = online;
            p.record(now, "interrupted", "状态采样中断，需重新核对");
            p.save(&d.0)?;
        }
        let notice_id=format!("{}:{}",p.id,p.revision);
        if a["noticeAck"]==notice_id && !p.reported {
            p.reported=true;
            p.save(&d.0)?;
        }
        if !matches!(p.state.as_str(), "paused" | "cancelled" | "done")
            && !p.autonomous
            && !p.reported
            && (matches!(p.state.as_str(), "blocked" | "asking" | "review") || !p.reason.is_empty())
            && a["available"] == true
            && out["notice"].is_null()
        {
            out["notice"] = json!(format!("{}：{}", p.goal, p.reason));
            out["noticeId"]=json!(notice_id);
        }
        if p.active() && p.next > now && p.state != "review" && a["holding"] == p.id && !occupied {
            let s = &p.steps[p.index];
            if matches!(s.kind.as_str(), "pose" | "move") && p.attempts > 0 {
                occupied = true;
                out["hold"] =
                    json!({"id":p.id,"kind":s.kind,"value":s.value,"autonomous":p.autonomous});
            }
        }
        if !due(&p, a, now, online) || p.state == "review" {
            continue;
        }
        let s = p.steps[p.index].clone();
        if s.writes() && p.diary_receipt.is_none() {
            p.stop(now, "blocked", "缺少与书写动作关联的文字保存凭证");
            p.held = false;
            p.save(&d.0)?;
            continue;
        }
        let end = time(&s.until)?;
        let device = matches!(s.kind.as_str(), "pose" | "move");
        if end > 0 && now >= end {
            if p.held
                && a[&s.kind] == s.value
                && a["moving"] != true
                && now - p.last_seen <= 15
                && p.token.is_empty()
            {
                p.last_observed = Some(now);
                p.advance(now, &format!("维持时段结束，当前核验符合目标 {}", s.value))
            } else if p.last_seen > 0
                && p.steps.get(p.index + 1).is_some_and(|next| {
                    next.kind == s.kind
                        && next.value != s.value
                        && next.when.is_empty()
                        && next.until.is_none()
                        && next.duration.is_none()
                        && time(&next.at).is_ok_and(|at| at <= now)
                })
            {
                p.stop(now, "ready", "维持时段缺少核验，正在核对收尾动作");
                p.held = false;
                p.last_seen = 0;
                p.record(now, "unverified", "时段结束前未核实状态");
                p.index += 1;
                p.release_after_gap = true;
                p.incomplete = true;
                p.attempts = 0;
            } else {
                p.held = false;
                p.stop(
                    now,
                    if p.autonomous { "cancelled" } else { "review" },
                    "已过执行时段，缺少状态核验",
                )
            }
            p.save(&d.0)?;
            continue;
        }
        if device {
            if occupied {
                continue;
            }
            occupied = true;
            if end > 0 || s.duration.is_some() || s.kind == "move" {
                out["hold"] =
                    json!({"id":p.id,"kind":s.kind,"value":s.value,"autonomous":p.autonomous});
            }
            if a[&s.kind] == s.value && !(s.kind == "pose" && a["moving"] == true) {
                // Resolve a relative hold exactly once, on the first matching observation.
                if let Some(seconds) = s.duration {
                    let current = &mut p.steps[p.index];
                    current.until = Some(
                        chrono::DateTime::from_timestamp(now + i64::from(seconds), 0)
                            .ok_or("invalid_step_time")?
                            .to_rfc3339(),
                    );
                    current.duration = None;
                }
                if end == 0 && s.duration.is_none() {
                    p.last_observed = Some(now);
                    p.advance(now, &format!("窗口已核对 {} {}", s.kind, s.value));
                    p.save(&d.0)?;
                } else if !p.held || !p.token.is_empty() || now - p.last_seen >= 9 {
                    let changed = !p.held || !p.token.is_empty();
                    if p.first_observed.is_none() && p.revision as usize == p.log.len() {
                        p.first_observed = p
                            .log
                            .iter()
                            .rev()
                            .take_while(|e| e["status"] != "replace")
                            .filter(|e| e["status"] == "observed")
                            .last()
                            .and_then(|e| e["at"].as_i64())
                            .or(Some(now));
                    }
                    p.last_observed = Some(now);
                    p.last_seen = now;
                    p.connection = online;
                    p.reason.clear();
                    p.reported = false;
                    p.held = true;
                    p.token.clear();
                    p.lease = 0;
                    p.attempts = 0;
                    p.state = "ready".into();
                    if changed {
                        p.record(now, "observed", &s.value);
                    }
                    p.save(&d.0)?;
                }
                continue;
            }
        }
        if device && p.held && a["busy"] == true {
            continue;
        }
        if device && p.held {
            p.held = false;
            p.record(now, "lost", "当前状态偏离目标");
            p.save(&d.0)?;
        }
        if !p.token.is_empty() {
            if a["ack"] == p.token && a["failed"] == true {
                p.fail(now, "窗口未能执行，等待重试");
                p.save(&d.0)?;
                continue;
            }
            if s.kind == "tell" && a["ack"] == p.token {
                p.advance(now, "桌面已显示");
                p.save(&d.0)?;
                continue;
            }
            if now < p.lease && a["startup"] != true {
                continue;
            }
            if s.kind == "tell" {
                p.stop(now, "blocked", "未收到显示回执，避免重复发送，请核实后继续");
            } else {
                p.fail(now, "动作未达到目标，等待复查");
            }
            p.save(&d.0)?;
            continue;
        }
        match s.kind.as_str() {
            "wait" => p.advance(now, "等待条件已满足"),
            "ask" => p.stop(now, "asking", &s.value),
            "pose" | "move" | "tell" => {
                if busy
                    || a["busy"] == true
                    || (s.kind == "tell" && (a["available"] != true || !out["notice"].is_null()))
                {
                    continue;
                }
                if s.kind=="pose" && a["supportedPoses"].as_array().is_some_and(|list| !list.iter().any(|v|v==&s.value)) {
                    p.stop(now,"blocked","当前形象不支持这个姿势，请切换形象或修改计划");
                    p.save(&d.0)?;
                    continue;
                }
                if s.kind == "move" && a["moving"] == true {
                    continue;
                }
                let mut value = if s.kind == "tell" && s.value == "$result" {
                    if p.result.is_empty() && p.steps[..p.index].iter()
                        .all(|step| matches!(step.kind.as_str(), "pose" | "move" | "wait")) {
                        // A body-only plan has no model draft. Report verified samples only.
                        let mut samples = Vec::new();
                        for event in p.log.iter().rev().take_while(|e| e["status"] != "replace") {
                            if event["status"] != "verified" { continue; }
                            let Some(i) = event["step"].as_u64().and_then(|n| n.checked_sub(1)) else { continue };
                            let Some(step) = p.steps[..p.index].get(i as usize) else { continue };
                            if matches!(step.kind.as_str(), "pose" | "move") {
                                samples.push(format!("第{}步 {}", i + 1, step.value));
                            }
                        }
                        samples.reverse();
                        if samples.is_empty() { String::new() } else {
                            format!("桌面已确认的动作有{}。只能核对动作，不能据此确认其他成果。", samples.join("、"))
                        }
                    } else {
                        p.result.clone()
                    }
                } else {
                    s.value.clone()
                };
                if value.trim().is_empty() {
                    p.stop(now, "blocked", "没有可展示的结果");
                    p.save(&d.0)?;
                    continue;
                }
                if s.kind == "tell" && !p.steps[..p.index].iter().any(|step| step.format == "json") {
                    if let Some(limit) = p.sample_limit() {
                        value.push('\n');
                        value.push_str(&limit);
                    }
                }
                p.token = uuid::Uuid::new_v4().to_string();
                p.state = "running".into();
                p.lease = now + if s.kind == "move" { 120 } else { 12 };
                p.record(now, "issued", &s.kind);
                out["action"] = json!({"id":p.id,"token":p.token,"kind":s.kind,"value":value});
                busy = true;
            }
            _ => continue,
        }
        p.save(&d.0)?;
    }
    if out["hold"].is_null()
        && all(d)?.iter().any(|p| {
            if !p.active() || p.state == "review" || p.index == 0 || !p.visible(v) {
                return false;
            }
            let s = &p.steps[p.index];
            let immediate = matches!(s.kind.as_str(), "pose" | "move") && due(p, a, now, online);
            let between = s.kind == "wait"
                && s.when.is_empty()
                && s.at.is_none()
                && s.duration
                    .is_some_and(|seconds| p.since + i64::from(seconds) - now <= 15)
                && p.steps
                    .get(p.index + 1)
                    .is_some_and(|n| matches!(n.kind.as_str(), "pose" | "move"));
            (immediate || between)
                && p.steps[..p.index]
                    .iter()
                    .rev()
                    .find(|step| step.kind != "wait")
                    .is_some_and(|step| matches!(step.kind.as_str(), "pose" | "move"))
        })
    {
        out["transition"] = json!(true);
    }
    if let Some(id) = a["holding"].as_str() {
        if out["hold"]["id"] != id {
            out["release"] = json!(id);
        }
    }
    Ok(out)
}
pub fn candidates(d: &Dialogues, now: i64, observation: &Value, running: &[&str]) -> Result<Vec<Plan>> {
    let mut rows = all(d)?;
    let online = connection_seq(&d.0, "main")?;
    rows.retain(|p| {
        !running.contains(&p.id.as_str())
            && due(p, observation, now, online)
            && (p.state == "review"
                || matches!(
                    p.steps[p.index].kind.as_str(),
                    "think" | "lookup" | "history"
                ))
    });
    rows.sort_by_key(order);
    Ok(rows)
}
// Recompute from visible task evidence so withdrawing a source also withdraws its influence.
fn terms(text: &str) -> std::collections::BTreeSet<(char, char)> {
    let chars = text.to_lowercase().chars().filter(|c| c.is_alphanumeric())
        .take(800).collect::<Vec<_>>();
    chars.windows(2).map(|w| (w[0], w[1])).collect()
}

fn route(steps: &[Step]) -> String {
    steps.iter().map(|s| {
        let mut kind = s.kind.clone();
        if !s.reading.is_empty() { kind.push_str("+reading"); }
        if !s.alternatives.is_empty() { kind.push_str("+fallback"); }
        if !s.required.is_empty() { kind.push_str("+required"); }
        if s.format == "json" { kind.push_str("+json"); }
        kind
    }).collect::<Vec<_>>().join(" → ")
}

#[derive(Default)]
struct Outcomes {
    completed: usize,
    blocked: usize,
    retries: usize,
    recovered: usize,
    elapsed: Vec<i64>,
    credit: f64,
    weight: f64,
    faults: std::collections::BTreeMap<String, usize>,
}

pub fn strategies(d: &Dialogues, v: &Visibility, request: &str, exclude: &str, now: i64) -> Reply {
    let query = terms(request);
    let mut table = std::collections::BTreeMap::<String, Outcomes>::new();
    for p in all(d)?.into_iter().filter(|p| p.id != exclude && p.visible(v) && !p.autonomous
        && !p.incomplete && matches!(p.state.as_str(), "done" | "blocked")) {
        let done = p.state == "done";
        if done && (!p.steps.iter().any(|s| s.kind == "think")
            || !p.log.iter().any(|e| e["status"] == "verified")) { continue; }
        let tags = terms(&format!("{} {}", p.quote, p.goal));
        let overlap = tags.intersection(&query).count() as f64
            / tags.len().min(query.len()).max(1) as f64;
        let age = now.saturating_sub(p.updated).max(0) as f64 / 604800.0;
        let weight = (0.25 + 1.75 * overlap) / (1.0 + age);
        let history = p.log.iter().rev().take_while(|e| e["status"] != "replace").collect::<Vec<_>>();
        let mut key = route(&p.steps);
        let mut retries = 0;
        let mut recovered = false;
        for event in history.iter().rev() {
            if let Some(original) = event["failedRoute"].as_str() {
                let failed = table.entry(original.to_owned()).or_default();
                failed.weight += weight;
                *failed.faults.entry("replanned".into()).or_default() += 1;
                recovered = true;
            }
            if matches!(event["status"].as_str(), Some("rejected" | "ready" | "review" | "miss")) {
                retries += 1;
            }
        }
        if key.is_empty() { continue; }
        key = key.chars().take(300).collect();
        let row = table.entry(key).or_default();
        row.completed += usize::from(done);
        row.blocked += usize::from(!done);
        row.recovered += usize::from(done && recovered);
        row.retries += retries;
        row.weight += weight;
        if done {
            row.credit += weight / (1.0 + 0.2 * retries as f64);
            if let Some(start) = history.last().and_then(|e| e["at"].as_i64()) {
                row.elapsed.push(p.updated.saturating_sub(start).max(0));
            }
        }
        for e in history {
            if let Some(status @ ("rejected" | "miss" | "blocked" | "review")) = e["status"].as_str() {
                *row.faults.entry(status.into()).or_default() += 1;
            }
        }
    }
    let mut ranked = table.into_iter().map(|(method, mut r)| {
        r.elapsed.sort_unstable();
        let score = ((1.0 + r.credit) / (2.0 + r.weight) * 100.0).round() as i64;
        json!({"route":method,"score":score,"completed":r.completed,"blocked":r.blocked,
            "recovered":r.recovered,"retries":r.retries,"failures":r.faults,
            "medianElapsedSeconds":r.elapsed.get(r.elapsed.len()/2)})
    }).collect::<Vec<_>>();
    ranked.sort_by_key(|r| std::cmp::Reverse(r["score"].as_i64()));
    if ranked.len() > 5 {
        let worst = ranked.pop().unwrap();
        ranked.truncate(4);
        ranked.push(worst);
    }
    Ok(json!(ranked))
}

impl Plan {
    pub fn request(&self) -> &str { &self.quote }

    pub fn search_order(&self, d: &Dialogues, v: &Visibility, learn: bool) -> Result<Vec<usize>> {
        let step = &self.steps[self.index];
        let queries = std::iter::once(&step.value).chain(&step.alternatives).collect::<Vec<_>>();
        let mut order = (0..queries.len()).collect::<Vec<_>>();
        if !learn || !step.flexible || order.len() == 1 { return Ok(order); }
        let mut scores = vec![(0usize, 0usize); queries.len()];
        for old in all(d)?.iter().filter(|p| p.id != self.id && p.visible(v) && !p.autonomous
            && !p.incomplete && matches!(p.state.as_str(), "done" | "blocked")) {
            for e in old.log.iter().rev().take_while(|e| e["status"] != "replace" && e["status"] != "replanned") {
                let Some(n) = e["step"].as_u64() else { continue };
                let Some(prev) = old.steps.get(n.saturating_sub(1) as usize) else { continue };
                if prev.kind != step.kind || prev.value != step.value { continue; }
                let Some(i) = e["queryIndex"].as_u64() else { continue };
                let Some(q) = std::iter::once(&prev.value).chain(&prev.alternatives).nth(i as usize) else { continue };
                let Some(pos) = queries.iter().position(|x| *x == q) else { continue };
                if e["status"] == "hit" && old.state == "done" { scores[pos].0 += 1; }
                if e["status"] == "miss" { scores[pos].1 += 1; }
            }
        }
        if scores[0].1 >= 2 && scores.iter().any(|s| s.0 >= 2) {
            order.sort_by_key(|&i| {
                let (hits, misses) = scores[i];
                std::cmp::Reverse((hits + 1) * 100 / (hits + misses + 2))
            });
        }
        Ok(order)
    }

    pub fn searched(&mut self, now: i64, index: usize, hit: bool) {
        let step = &self.steps[self.index];
        let queries = std::iter::once(&step.value).chain(&step.alternatives).collect::<Vec<_>>();
        let query = queries[index].clone();
        let mut skipped = Vec::new();
        if hit {
            for (i, candidate) in queries.into_iter().enumerate() {
                if i != index && !self.log.iter().rev()
                    .take_while(|e| e["step"] == self.index + 1 && e["status"] == "miss")
                    .any(|e| e["queryIndex"] == i)
                {
                    skipped.push(candidate.clone());
                }
            }
        }
        self.record(now, if hit { "hit" } else { "miss" }, "");
        let event = self.log.last_mut().unwrap();
        event["queryIndex"] = json!(index);
        event["searched"] = json!(query);
        event["notSearched"] = json!(skipped);
    }
}

pub fn current(d: &Dialogues, p: &Plan) -> Result<bool> {
    Ok(all(d)?
        .iter()
        .any(|q| q.id == p.id && q.revision == p.revision && q.active()))
}
impl Plan {
    fn sample_limit(&self) -> Option<String> {
        let events = self.log.iter().rev().take_while(|e| e["status"] != "replace");
        if let Some(event) = events.clone().find(|e| e["status"] == "interrupted") {
            Some(format!("第{}步采样曾中断，只能确认采样时的状态。", event["step"]))
        } else if let Some(event) = events.clone().find(|e| e["status"] == "lost") {
            Some(format!("第{}步动作曾偏离目标，无法确认全程保持。", event["step"]))
        } else if self.revision as usize > self.log.len() && self.evidence_types().contains(&"desktopSample") {
            Some("早期采样记录不完整，无法确认动作全程持续。".into())
        } else {
            None
        }
    }

    pub fn prompt(&self) -> Value {
        json!({"goal":self.goal,"instruction":self.quote,"current":self.steps[self.index],"remaining":&self.steps[self.index..],
            "observations":self.log,"verifiedEvidence":self.evidence_types(),"sampleLimit":self.sample_limit(),
            "result":self.result,"failure":self.reason,"recovery":self.state=="review"})
    }
    pub fn evaluate(&mut self, answer: Value, now: i64) -> Result<()> {
        let result = answer["result"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 1800)
            .ok_or("invalid_task_result")?;
        match answer["decision"].as_str() {
            Some("continue")
                if self.state != "review" && self.steps[self.index].kind == "think" =>
            {
                let step = &self.steps[self.index];
                let error = if step.format == "json" && !serde_json::from_str::<Value>(result)
                    .is_ok_and(|v| v.is_object() || v.is_array()) {
                    Some("请返回有效的 JSON 对象或数组".to_owned())
                } else {
                    step.required.iter().find(|v| !result.contains(v.as_str()))
                        .map(|v| format!("结果缺少指定内容「{v}」"))
                };
                if let Some(why) = error {
                    self.attempts += 1;
                    if self.attempts >= 3 {
                        self.stop(now, "blocked", &why);
                    } else {
                        self.record(now, "rejected", &why);
                        self.reason = why;
                        self.next = now + 1;
                    }
                    return Ok(());
                }
                self.result = result.to_owned();
                self.advance(now, result)
            }
            Some("replace") if self.replans < 2 => {
                let mut steps = parse_steps(answer["steps"].clone())
                    .map_err(|_| "invalid_replan")?;
                let remaining = &self.steps[self.index..];
                if steps.last().is_some_and(|s| s.kind == "think") && !steps.iter().any(|s| s.kind == "tell") {
                    if let Some(tell) = remaining.last().filter(|s| s.kind == "tell" && s.value == "$result") {
                        steps.push(tell.clone());
                    }
                }
                validate(&steps, now)?;
                bind_delivery(&mut steps, &self.quote);
                if self.state == "review" && matches!(remaining[0].kind.as_str(), "lookup" | "history")
                    && !steps.iter().find(|s| s.kind != "wait")
                        .is_some_and(|s| matches!(s.kind.as_str(), "lookup" | "history" | "ask"))
                {
                    return Err("missing_evidence");
                }
                let protected = |s: &Step| !s.reading.is_empty() || !s.required.is_empty() || !s.format.is_empty();
                if remaining.iter().any(protected) && !(steps.len() == 1 && steps[0].kind == "ask") {
                    let before = remaining.iter().filter(|s| s.kind == "think").collect::<Vec<_>>();
                    let after = steps.iter().filter(|s| s.kind == "think").collect::<Vec<_>>();
                    if json!(before) != json!(after) { return Err("incomplete_replan"); }
                }
                let mut authorized = remaining.iter().collect::<Vec<_>>();

                if self.release_after_gap {
                    return Err("replacement_required");
                }
                for s in &steps {
                    if s.kind == "think" && !protected(s) {
                        continue;
                    }
                    let i = authorized.iter().position(|old| {
                        if json!(old) == json!(s) { return true; }
                        if self.state != "review" || !std::ptr::eq(*old, &remaining[0])
                            || !matches!(old.kind.as_str(), "lookup" | "history")
                            || s.value.trim().chars().count() < 2 || !self.quote.contains(&s.value)
                            || s.value == old.value || !s.alternatives.is_empty()
                        { return false; }
                        let mut alternative = (*old).clone();
                        alternative.value = s.value.clone();
                        alternative.alternatives.clear();
                        alternative.flexible = false;
                        json!(alternative) == json!(s)
                    });
                    let Some(i) = i else {
                        if matches!(s.kind.as_str(), "wait" | "ask") {
                            continue;
                        }
                        return Err("new_authority_required");
                    };
                    if authorized[..i].iter().any(|x| {
                        protected(x) || matches!(x.kind.as_str(), "ask" | "wait" | "pose" | "move" | "tell")
                    }) {
                        return Err("new_authority_required");
                    }
                    authorized.remove(i);
                }
                if authorized
                    .iter()
                    .any(|s| matches!(s.kind.as_str(), "ask" | "wait" | "move" | "pose" | "tell"))
                    && !steps.last().is_some_and(|s| s.kind == "ask")
                {
                    return Err("incomplete_replan");
                }
                if self.index + steps.len() > 32 || !steps.iter().any(|s| s.kind != "wait") {
                    return Err("invalid_replan");
                }
                let failed_route = route(&self.steps);
                self.replans += 1;
                self.state = "ready".into();
                self.steps.truncate(self.index);
                self.steps.extend(steps);
                // A replan explanation is not a deliverable.
                self.connection = 0;
                self.record(now, "replanned", result);
                self.log.last_mut().unwrap()["failedRoute"] = json!(failed_route);
                self.next = now;
                self.since = now;
                self.attempts = 0;
                self.reason.clear();
                self.held = false;
            }
            Some("defer") if self.attempts < 3 => {
                let next = time(&answer["at"].as_str().map(String::from))?;
                if next <= now {
                    return Err("invalid_retry");
                }
                self.next = next;
                self.attempts += 1;
                self.record(now, "deferred", result);
            }
            Some("ask") => self.stop(now, "blocked", result),
            _ => return Err("invalid_replan"),
        }
        Ok(())
    }
    pub fn problem(&mut self, t: i64, why: &str) {
        if self.state == "review" {
            self.attempts += 1;
            if self.attempts >= 3 {
                let missing = self.log.iter().rev()
                    .find(|e| e["status"] != "review")
                    .is_some_and(|e| e["step"] == self.index + 1 && e["status"] == "miss");
                let reason = if missing {
                    "这次检索没有找到可核对的内容，复查也没能完成。能提供原文或更具体的查找线索吗？"
                } else {
                    why
                };
                self.stop(t, "blocked", reason)
            } else {
                self.stop(t, "review", why);
                self.next = t + 30;
            }
        } else {
            self.fail(t, why)
        }
    }
}

pub fn pending(d: &Dialogues) -> Result<bool> {
    db(d.0.query_row("SELECT EXISTS(SELECT 1 FROM commitments WHERE json_extract(body,'$.state') NOT IN ('done','cancelled','paused'))",[],|r|r.get(0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: i64 = 1_800_000_000;
    fn setup(steps: Value) -> (Dialogues, Plan) {
        let d = Dialogues(Connection::open_in_memory().unwrap());
        crate::storage::schema::init_dialogue_runtime(&d.0).unwrap();
        event(&d, "online", T).unwrap();
        let args = json!({"goal":"draft","quote":"study","steps":steps});
        let (p, _) = prepare(&d, &args, "study today", "1", T, &Visibility::default()).unwrap();
        p.save(&d.0).unwrap();
        (d, p)
    }
    #[test]
    fn records_exclude_drafts_retrieval_buffers_and_hidden_answers() {
        let (d, _) = setup(json!([{"kind":"think","value":"summary"}]));
        let args = json!({"quote":"study","delivery":"save","steps":[
            {"kind":"think","value":"draft"},{"kind":"lookup","value":"study"}]});
        let (mut p, _) = prepare(&d, &args, "study", "1", T, &Visibility::default()).unwrap();
        p.evaluate(json!({"decision":"continue","result":"unfinished draft"}), T).unwrap();
        assert!(p.completed_answer().is_none());
        p.result = "raw excerpt".into();
        p.advance(T+1, "found");
        assert!(p.completed_answer().is_none());
        let (d, mut p) = setup(json!([{"kind":"think","value":"summary"}]));
        let text = format!("{}尾句", "甲".repeat(710));
        p.evaluate(json!({"decision":"continue","result":text}), T).unwrap();
        p.save(&d.0).unwrap();
        let mut v = Visibility::default();
        let offset = chrono::FixedOffset::east_opt(0).unwrap();
        assert!(activity_record(&d,&v,&p.id,&offset).unwrap().contains(&text));
        v.hidden_messages.insert(p.source);
        assert_eq!(activity_record(&d,&v,&p.id,&offset).unwrap_err(),"unknown_task");
    }

    #[test]
    fn recovery_keeps_checks_and_rejects_invalid_drafts() {
        let (_, mut p) = setup(json!([{"kind":"think","value":"draft","format":"json","required":["title"]},
            {"kind":"tell","value":"$result"}]));
        assert!(p.evaluate(json!({"decision":"replace","result":"skip","steps":[{"kind":"tell","value":"$result"}]}), T).is_err());
        for draft in ["title", "{}", "[]"] {
            p.evaluate(json!({"decision":"continue","result":draft}), T).unwrap();
            assert!(p.result.is_empty());
            assert_eq!(p.index, 0);
        }
        assert_eq!(p.state, "blocked");
    }

    #[test]
    fn methods_only_include_visible_completed_workflows() {
        let (d, mut p) = setup(json!([{"kind":"think","value":"draft"}]));
        let mut v = Visibility::default();
        assert_eq!(strategies(&d, &v, "study", "", T).unwrap(), json!([]));
        p.evaluate(json!({"decision":"continue","result":"private words"}), T).unwrap();
        p.save(&d.0).unwrap();
        let report = strategies(&d, &v, "study", "", T).unwrap();
        assert_eq!(report[0]["route"], "think");
        assert_eq!(report[0]["completed"], 1);
        assert!(!report.to_string().contains("private words"));
        v.hidden_messages.insert(p.source);
        assert_eq!(strategies(&d, &v, "study", "", T).unwrap(), json!([]));
    }

    #[test]
    fn learned_order_requires_repeated_visible_success_and_keeps_authority() {
        let (d, p) = setup(json!([{"kind":"lookup","value":"missing","alternatives":["study"],"flexible":true},
            {"kind":"think","value":"summary"}]));
        let mut v = Visibility::default();
        for n in 0..2 {
            let mut prior = p.clone();
            prior.id = format!("old-{n}");
            prior.source = format!("source-{n}");
            prior.searched(T, 0, false);
            prior.searched(T, 1, true);
            prior.advance(T, "read");
            prior.evaluate(json!({"decision":"continue","result":"verified"}), T+3).unwrap();
            prior.save(&d.0).unwrap();
        }
        assert_eq!(p.search_order(&d, &v, true).unwrap(), vec![1, 0]);
        let mut optimized = p.clone();
        optimized.searched(T, 1, true);
        let hit = optimized.log.last().unwrap();
        assert_eq!(hit["searched"], "study");
        assert_eq!(hit["notSearched"], json!(["missing"]));
        assert_eq!(p.search_order(&d, &v, false).unwrap(), vec![0, 1]);
        let mut fixed = p.clone();
        fixed.steps[0].flexible = false;
        assert_eq!(fixed.search_order(&d, &v, true).unwrap(), vec![0, 1]);
        v.hidden_messages.insert("source-1".into());
        assert_eq!(p.search_order(&d, &v, true).unwrap(), vec![0, 1]);
        assert_eq!(strategies(&d, &v, "study", &p.id, T+4).unwrap()[0]["completed"], 1);
    }

    #[test]
    fn search_recovery_cannot_change_source_or_forge_a_delivery() {
        let (d, mut p) = setup(json!([{"kind":"lookup","value":"absent"},
            {"kind":"think","value":"draft"},{"kind":"tell","value":"report later"}]));
        assert_eq!(p.steps[2].value, "$result");
        p.stop(T, "review", "missing");
        let change = |kind: &str, value: &str| json!({"decision":"replace","result":"switch",
            "steps":[{"kind":kind,"value":value},{"kind":"think","value":"summary"},{"kind":"tell","value":"$result"}]});
        assert!(p.evaluate(change("history","study"), T).is_err());
        assert!(p.evaluate(change("lookup","unknown"), T).is_err());
        p.evaluate(change("lookup","study"), T).unwrap();
        assert!(p.result.is_empty());
        p.advance(T+1,"found");
        p.evaluate(json!({"decision":"continue","result":"ready"}), T+2).unwrap();
        p.advance(T+3,"shown");
        p.save(&d.0).unwrap();
        let methods = strategies(&d, &Visibility::default(), "study", "", T+4).unwrap();
        assert_eq!(methods[0]["recovered"], 1);
        assert_eq!(methods[0]["failures"]["replanned"], 1);
    }

    #[test]
    fn collection_needs_a_delivery_decision_and_alternatives_need_authority() {
        let (d, _) = setup(json!([{"kind":"think","value":"draft"}]));
        let mut args = json!({"goal":"compare","quote":"compare","steps":[{"kind":"lookup","value":"A"}]});
        let prepare_case = |a: &Value| prepare(&d, a, "compare A and sample", "2", T, &Visibility::default());
        assert!(matches!(prepare_case(&args), Err("incomplete_delivery")));
        let migrated = parse_steps(json!([
            {"kind":"think","instructions":"one"},
            {"kind":"think","value":"two","instructions":"other"}
        ])).unwrap();
        assert_eq!(migrated[0].value, "one");
        assert_eq!(migrated[1].value, "two");
        assert!(parse_steps(json!([{"kind":"move","instructions":"left"}])).is_err());
        assert!(parse_steps(json!([{"kind":"move","query":"left"}])).is_err());
        assert!(parse_steps(json!([{"kind":"lookup","value":"A","query":"B"}])).is_err());
        args["steps"] = json!([{"kind":"lookup","query":"A","alternatives":["sample"]},{"kind":"think"}]);
        args["delivery"] = json!("report");
        let (p, _) = prepare_case(&args).unwrap();
        assert_eq!(p.steps[2].value, "$result");
        args["steps"][0]["alternatives"] = json!(["outside"]);
        assert!(matches!(prepare_case(&args), Err("missing_user_quote")));
    }

    fn read(d: &Dialogues) -> Plan {
        all(d).unwrap().remove(0)
    }
    fn until() -> String {
        chrono::DateTime::from_timestamp(T + 120, 0)
            .unwrap()
            .to_rfc3339()
    }
    #[test]
    fn restart_rechecks_a_maintained_state_and_then_releases_it() {
        let (d, _) = setup(
            json!([{"kind":"pose","value":"ponder","until":until()},{"kind":"pose","value":"stand"}]),
        );
        let v = Visibility::default();
        let check = |t, pose| pulse(&d, &json!({"pose":pose}), &v, t).unwrap();
        check(T, "ponder");
        event(&d, "online", T + 80).unwrap();
        assert_eq!(check(T + 80, "stand")["action"]["value"], "ponder");
        assert_eq!(read(&d).index, 0);
        check(T + 82, "ponder");
        check(T + 116, "ponder");
        check(T + 120, "ponder");
        assert_eq!(check(T + 121, "ponder")["action"]["value"], "stand");
        check(T + 123, "stand");
        assert_eq!(read(&d).state, "done");
    }
    #[test]
    fn explicit_release_after_gap_is_verified_but_does_not_claim_success() {
        let (d, _) = setup(
            json!([{"kind":"pose","value":"look","until":until()},{"kind":"pose","value":"stand"},{"kind":"tell","value":"ok"}]),
        );
        let check = |offset, pose| {
            pulse(
                &d,
                &json!({"pose":pose,"available":true}),
                &Visibility::default(),
                T + offset,
            )
            .unwrap()
        };
        check(0, "look");
        event(&d, "online", T + 180).unwrap();
        check(180, "look");
        assert_eq!(check(181, "look")["action"]["value"], "stand");
        check(182, "stand");
        assert_eq!(read(&d).state, "blocked");
        assert!(check(183, "stand")["action"].is_null());
    }
    #[test]
    fn relative_wait_and_hold_survive_reconnection_without_restarting_the_clock() {
        let (d, _) = setup(
            json!([{"kind":"wait","durationSeconds":30},{"kind":"pose","value":"ponder","durationSeconds":60},{"kind":"pose","value":"stand"}]),
        );
        let check = |offset, pose| {
            pulse(
                &d,
                &json!({"pose":pose}),
                &Visibility::default(),
                T + offset,
            )
            .unwrap()
        };
        check(29, "stand");
        assert_eq!(read(&d).index, 0);
        check(30, "stand");
        check(31, "stand");
        check(36, "ponder");
        assert_eq!(time(&read(&d).steps[1].until).unwrap(), T + 96);
        event(&d, "online", T + 55).unwrap();
        assert_eq!(check(56, "stand")["action"]["value"], "ponder");
        check(59, "ponder");
        check(95, "ponder");
        assert_eq!(read(&d).index, 1);
        check(96, "ponder");
        assert_eq!(read(&d).index, 2);
    }
    #[test]
    fn the_end_sample_must_match_even_after_a_recent_success() {
        let (d, _) = setup(
            json!([{"kind":"pose","value":"look","durationSeconds":9},{"kind":"pose","value":"stand"}]),
        );
        let v = Visibility::default();
        pulse(&d, &json!({"pose":"look"}), &v, T).unwrap();
        pulse(&d, &json!({"pose":"stand"}), &v, T + 9).unwrap();
        pulse(&d, &json!({"pose":"stand"}), &v, T + 12).unwrap();
        assert_eq!(read(&d).state, "blocked");
        assert!(read(&d).log.iter().any(|e| e["status"] == "unverified"));
    }
    #[test]
    fn a_personal_activity_cannot_grant_authority_or_displace_a_delegation() {
        let (d, _) = setup(json!([{"kind":"move","value":"left","when":"idle"}]));
        let v = Visibility::default();
        let create = |steps| {
            prepare(
                &d,
                &json!({"op":"self","goal":"personal","steps":steps}),
                "",
                "2",
                T,
                &v,
            )
        };
        for kind in ["lookup", "history", "think", "ask", "tell"] {
            assert!(create(json!([{"kind":kind,"value":"text"}])).is_err());
        }
        assert!(create(json!([{"kind":"pose","value":"ponder"}])).is_err());
        let (p, _) =
            create(json!([{"kind":"pose","value":"ponder","durationSeconds":30}])).unwrap();
        p.save(&d.0).unwrap();
        assert!(create(json!([{"kind":"move","value":"right"}])).is_err());
        assert_eq!(
            pulse(&d, &json!({"pose":"ponder"}), &v, T).unwrap()["hold"]["autonomous"],
            true
        );
        let r = pulse(
            &d,
            &json!({"holding":p.id,"idle":true,"pose":"ponder"}),
            &v,
            T + 3,
        )
        .unwrap();
        assert_eq!(r["release"], p.id);
        assert_eq!(r["action"]["value"], "left");
        assert_eq!(
            all(&d)
                .unwrap()
                .iter()
                .find(|q| q.id == p.id)
                .unwrap()
                .state,
            "cancelled"
        );
    }
    #[test]
    fn multi_hour_samples_survive_drift_and_release_without_extending_time() {
        for pose in ["look", "browse-read", "sleep", "sip-tea"] {
            let (d, p) = setup(
                json!([{"kind":"pose","value":pose,"durationSeconds":28800},{"kind":"pose","value":"stand"}]),
            );
            let v = Visibility::default();
            for dt in (0..=28800).step_by(3) {
                let observed = if dt == 3600 { "stand" } else { pose };
                let r = pulse(&d, &json!({"pose":observed,"holding":p.id}), &v, T + dt).unwrap();
                if dt == 3600 {
                    assert_eq!(r["action"]["value"], pose);
                }
                if dt == 28800 {
                    assert_eq!(r["release"], p.id);
                }
            }
            pulse(&d, &json!({"pose":"stand"}), &v, T + 28803).unwrap();
            let p = read(&d);
            assert_eq!(p.state, "done");
            assert!(p.log.iter().any(|e| e["status"] == "lost"));
            assert_eq!(
                p.log.iter().filter(|e| e["status"] == "observed").count(),
                2
            );
        }
    }
    #[test]
    fn linked_activity_preserves_first_observation_and_failures_through_later_steps() {
        let d = Dialogues(Connection::open_in_memory().unwrap());
        crate::storage::schema::init_dialogue_runtime(&d.0).unwrap();
        event(&d, "online", T).unwrap();
        let v = Visibility::default();
        let active = json!([{"id":"i1","kind":"personal"}]);
        let start = || {
            schedule_personal(
                None,
                &d,
                "activity",
                json!([
            {"kind":"pose","value":"ponder","durationSeconds":24},
            {"kind":"wait","durationSeconds":4},
            {"kind":"pose","value":"look","durationSeconds":6}]),
                Some("i1".into()),
                &active,
                T,
                &v,
            )
        };
        let p = start().unwrap();
        let check =
            |n, pose| tick(&d, &json!({"pose":pose,"holding":p.id}), &v, T + n, &active).unwrap();
        check(1, "ponder");
        check(4, "stand");
        check(7, "ponder");
        event(&d, "online", T + 9).unwrap();
        check(10, "stand");
        check(13, "ponder");
        check(22, "ponder");
        assert_eq!(check(25, "ponder")["transition"], true);
        for t in [28, 31] {
            assert_eq!(check(t, "stand")["transition"], true);
        }
        check(34, "look");
        check(40, "look");
        check(43, "stand");
        let data = context(&d, &v).unwrap();
        let task = &data["tasks"][0];
        let report =
            activity_record(&d, &v, &p.id, &chrono::FixedOffset::east_opt(0).unwrap()).unwrap();
        assert!(report.contains("状态偏离目标") && report.contains("检测到采样中断"));
        assert!(report.find("状态偏离目标").unwrap() < report.find("重新确认").unwrap());
        assert!(report.contains("到期时确认 look"));
        assert_eq!(task["firstObservedAt"], T + 1);
        assert_eq!(task["lastObservedAt"], T + 43);
        assert_eq!(data["linkedActivities"]["i1"]["state"], "done");
        let evidence = task["evidenceNewestFirst"].as_array().unwrap();
        assert!(evidence.len() > 8);
        assert_eq!(evidence.last().unwrap()["at"], T + 1);
        assert!(evidence
            .iter()
            .any(|e| e["status"] == "lost" && e["at"] == T + 4));
        assert!(start().is_err());
    }

    #[test]
    fn paused_or_shared_intentions_do_not_authorize_personal_steps() {
        let d = Dialogues(Connection::open_in_memory().unwrap());
        crate::storage::schema::init_dialogue_runtime(&d.0).unwrap();
        let v = Visibility::default();
        let start = |active: &Value| {
            schedule_personal(
                None,
                &d,
                "activity",
                json!([{"kind":"move","value":"right"}]),
                Some("i1".into()),
                active,
                T,
                &v,
            )
        };
        assert!(start(&json!([{"id":"i1","kind":"shared"}])).is_err());
        start(&json!([{"id":"i1","kind":"personal"}])).unwrap();
        assert!(tick(&d, &json!({}), &v, T, &json!([])).unwrap()["action"].is_null());
        assert_eq!(read(&d).state, "paused");
    }

    #[test]
    fn offline_gap_does_not_verify_expired_work() {
        let (d, _) = setup(json!([{"kind":"pose","value":"look","until":until()}]));
        pulse(&d, &json!({"pose":"look"}), &Visibility::default(), T).unwrap();
        event(&d, "online", T + 121).unwrap();
        pulse(
            &d,
            &json!({"pose":"stand"}),
            &Visibility::default(),
            T + 121,
        )
        .unwrap();
        assert_eq!(read(&d).state, "review");
    }
    #[test]
    fn failed_action_requires_replanning_without_expanding_authority() {
        let (d, _) = setup(json!([{"kind":"move","value":"left"},{"kind":"tell","value":"ok"}]));
        let v = Visibility::default();
        for t in [T, T + 14, T + 40] {
            let a = pulse(&d, &json!({}), &v, t).unwrap();
            assert!(a["action"]["token"].is_string());
            pulse(
                &d,
                &json!({"failed":true,"ack":a["action"]["token"]}),
                &v,
                t + 1,
            )
            .unwrap();
        }
        let mut p = read(&d);
        assert_eq!(p.state, "review");
        let replan = |steps| json!({"decision":"replace","result":"adapt","steps":steps});
        assert!(p
            .evaluate(replan(json!([{"kind":"move","value":"right"}])), T + 55)
            .is_err());
        assert!(p
            .evaluate(
                replan(json!([{"kind":"tell","value":"ok"},{"kind":"tell","value":"ok"}])),
                T + 55
            )
            .is_err());
        p.evaluate(replan(json!([{"kind":"ask","value":"continue?"}])), T + 55)
            .unwrap();
        p.save(&d.0).unwrap();
        pulse(&d, &json!({}), &v, T + 56).unwrap();
        assert_eq!(read(&d).state, "asking");
    }
    #[test]
    fn hidden_input_stops_dispatch_and_blocks_reuse() {
        let (d, _) = setup(json!([{"kind":"tell","value":"private"}]));
        let mut v = Visibility::default();
        v.hidden_messages.insert("aka:1".into());
        assert!(pulse(&d, &json!({"available":true}), &v, T).unwrap()["action"].is_null());
        assert_eq!(read(&d).state, "paused");
        assert_eq!(context(&d, &v).unwrap()["tasks"], json!([]));
    }
    #[test]
    fn exhausted_review_requests_source_only_after_a_confirmed_miss() {
        for missed in [false, true] {
            let (_, mut p) = setup(json!([{"kind":"lookup","value":"draft"},{"kind":"think","value":"check"}]));
            if missed {
                p.searched(T, 0, false);
            }
            p.stop(T, "review", "review");
            for i in 1..=3 {
                p.problem(T + i * 30, "failed");
            }
            assert_eq!(p.state, "blocked");
            assert_eq!(p.reason.contains("提供原文"), missed);
            assert!(p.result.is_empty());
        }
    }
    #[test]
    fn personal_action_without_a_title_keeps_its_origin_and_validation() {
        let d = Dialogues(Connection::open_in_memory().unwrap());
        crate::storage::schema::init_dialogue_runtime(&d.0).unwrap();
        let plan = |value| prepare(&d, &json!({"op":"self","startWhen":"now",
            "steps":[{"kind":"pose","value":value,"durationSeconds":30}]}),
            "", "1", T, &Visibility::default());
        let (p, _) = plan("ponder").unwrap();
        assert!(p.autonomous && p.quote.is_empty() && p.goal.contains("ponder"));
        assert!(matches!(plan("not-a-pose"), Err("unsupported_step")));
    }

    #[test]
    fn verified_actions_can_be_delivered_without_a_model_draft() {
        let (d, mut p) = setup(json!([{"kind":"move","value":"left"},
            {"kind":"tell","value":"$result"}]));
        p.record(T+1, "interrupted", "");
        p.advance(T+2, "left");
        p.save(&d.0).unwrap();
        let out = pulse(&d, &json!({"available":true}), &Visibility::default(), T+3).unwrap();
        let text = out["action"]["value"].as_str().unwrap();
        assert!(text.contains("left") && text.contains("采样曾中断") && text.contains("只能核对动作"));
    }
    #[test]
    fn interrupted_samples_reach_review_and_delivery() {
        let (d, mut p) = setup(json!([{"kind":"pose","value":"look","durationSeconds":15},
            {"kind":"think","value":"report"},{"kind":"tell","value":"$result"}]));
        p.record(T+1, "observed", "look");
        p.record(T+5, "interrupted", "");
        p.advance(T+16, "look");
        assert_eq!(p.prompt()["verifiedEvidence"], json!(["desktopSample"]));
        assert!(p.prompt()["sampleLimit"].is_string());
        p.evaluate(json!({"decision":"continue","result":"已核对姿态"}), T+17).unwrap();
        p.save(&d.0).unwrap();
        let out = pulse(&d, &json!({"available":true}), &Visibility::default(), T+18).unwrap();
        let text = out["action"]["value"].as_str().unwrap();
        assert!(text.contains("已核对姿态") && text.contains("采样曾中断"));
    }
    #[test]
    fn untitled_delegation_keeps_its_quote_and_waits_across_days() {
        let d = Dialogues(Connection::open_in_memory().unwrap());
        crate::storage::schema::init_dialogue_runtime(&d.0).unwrap();
        event(&d, "online", T).unwrap();
        let args = json!({"op":"create","quote":"later","startWhen":"online",
            "steps":[{"kind":"move","value":"left"}]});
        let v = Visibility::default();
        assert!(prepare(&d, &args, "other", "1", T, &v).is_err());
        let (p, _) = prepare(&d, &args, "later", "1", T, &v).unwrap();
        assert_eq!(p.goal, "later");
        p.save(&d.0).unwrap();
        let a = json!({"available":true,"awake":true,"move":"right"});
        for elapsed in (60..86400).step_by(60) {
            event(&d, "pulse", T + elapsed).unwrap();
        }
        assert!(pulse(&d, &a, &v, T + 86400).unwrap()["action"].is_null());
        event(&d, "offline", T + 86400).unwrap();
        assert!(pulse(&d, &a, &v, T + 86400).unwrap()["action"].is_null());
        event(&d, "online", T+86401).unwrap();
        assert_eq!(pulse(&d, &a, &v, T+86402).unwrap()["action"]["value"], "left");
    }
    #[test]
    fn a_relative_start_survives_reopening_and_gates_lookup_exactly_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("timer.db");
        let d = Dialogues::open(&path).unwrap();
        let v = Visibility::default();
        let args = json!({"op":"create","startWhen":"now","quote":"check the draft",
            "steps":[{"kind":"wait","durationSeconds":30},{"kind":"workspace_lookup","query":"draft"},
                {"kind":"think","instruction":"summarize"},{"kind":"tell","value":"$result"}]});
        let (p, receipt) = prepare(&d,&args,"check the draft","1",T,&v).unwrap();
        assert!(receipt.contains("按时等待"));
        assert_eq!(p.steps[2].value, "summarize");
        p.save(&d.0).unwrap();
        drop(d);
        let d = Dialogues::open(&path).unwrap();
        event(&d,"online",T+10).unwrap();
        let desktop = json!({"available":true,"awake":true,"idle":true});
        pulse(&d,&desktop,&v,T+29).unwrap();
        assert!(candidates(&d,T+29,&desktop,&[]).unwrap().is_empty());
        pulse(&d,&desktop,&v,T+30).unwrap();
        let ready = candidates(&d,T+30,&desktop,&[]).unwrap();
        assert_eq!(ready.len(),1);
        assert_eq!(ready[0].steps[ready[0].index].kind,"lookup");
        assert_eq!(ready[0].steps[ready[0].index].value,"draft");
        let history = parse_steps(json!([{"kind":"chat_history","value":"draft"}])).unwrap();
        assert_eq!(history[0].kind, "history");
    }

    #[test]
    fn step_aliases_cannot_overwrite_or_repurpose_instructions() {
        assert_eq!(parse_steps(json!([{"kind":"think","value":"first","instruction":"second"}])).unwrap()[0].value,"first");
        assert!(parse_steps(json!([{"kind":"move","query":"left"}])).is_err());
        assert!(parse_steps(json!([{"kind":"lookup","value":"first","query":"second"}])).is_err());
    }

    #[test]
    fn declared_start_gates_background_work() {
        let d = Dialogues(Connection::open_in_memory().unwrap());
        crate::storage::schema::init_dialogue_runtime(&d.0).unwrap();
        event(&d, "online", T).unwrap();
        let mut args = json!({"op":"create","quote":"draft","goal":"draft","startWhen":"online",
            "steps":[{"kind":"lookup","value":"draft"},{"kind":"think","value":"draft"}]});
        let plan = |a: &Value| prepare(&d, a, "draft", "1", T, &Visibility::default());
        let (p, receipt) = plan(&args).unwrap();
        assert!(receipt.contains("等待下次上线"));
        args["startWhen"] = json!("scheduled");
        assert!(plan(&args).is_err());
        args["startWhen"] = json!("now");
        args["steps"][0]["when"] = json!("idle");
        assert!(plan(&args).is_err());
        p.save(&d.0).unwrap();
        assert!(candidates(&d, T + 5, &json!({}), &[]).unwrap().is_empty());
        event(&d, "online", T + 6).unwrap();
        assert_eq!(candidates(&d, T + 6, &json!({}), &[]).unwrap().len(), 1);
    }

    #[test]
    fn next_connection_is_an_event_even_in_the_same_second() {
        let (d, _) = setup(json!([{"kind":"wait","when":"online"}]));
        pulse(&d, &json!({}), &Visibility::default(), T).unwrap();
        assert_eq!(read(&d).state, "ready");
        event(&d, "online", T).unwrap();
        pulse(&d, &json!({}), &Visibility::default(), T).unwrap();
        assert_eq!(read(&d).state, "done");
    }
}
