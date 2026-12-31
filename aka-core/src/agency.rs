//! Link existing intentions, execution receipts and authored records without inferring goals.
use crate::{alarms::AlarmStore, dialogue::Dialogues, journal::Visibility, mind::Context, Reply};
use serde_json::{json, Value};

fn rows<'a>(data: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    data[key].as_array().into_iter().flatten()
}

fn linkable(name: &str) -> bool {
    !matches!(name, "commitment" | "personal_activity" | "checked_reply" | "activity_record"
        | "load_specialists" | "tools_mount" | "memory_plan" | "memory_plan_update")
}

pub fn offer(tools: &mut [Value], data: &Value) {
    let ids: Vec<_> = rows(data, "intentions").filter(|i| i["kind"] == "personal")
        .map(|i| &i["id"]).collect();
    for t in tools {
        let f = &mut t["function"];
        if f["name"] == "companion_learn" {
            let props = &mut f["parameters"]["properties"];
            let keys: Vec<_> = rows(data,"companionship").filter_map(|r|r["key"].as_str()).collect();
            if keys.is_empty() {
                props.as_object_mut().unwrap().remove("key");
                props["action"]["enum"].as_array_mut().unwrap().retain(|a| a != "correct");
            } else {
                props["key"]["enum"] = json!(keys);
            }
            if !rows(data,"companionship").any(|r| r["kind"] == "memory") {
                props["kind"]["enum"].as_array_mut().unwrap().retain(|k| k != "memory");
            }
        }
        if f["name"] == "memory_remember" {
            let props = &mut f["parameters"]["properties"];
            let targets = crate::mind::correction_targets(data);
            if targets.is_empty() {
                props.as_object_mut().unwrap().remove("supersedes");
            } else {
                props["supersedes"] = json!({"type":"string","enum":targets});
            }
        }
        if !ids.is_empty() && f["name"].as_str().is_some_and(linkable) && f["parameters"]["properties"].is_object() {
            f["parameters"]["properties"]["pursuing"] = json!({"type":"string","enum":ids,
                "description":crate::model_text::PURSUING});
        }
    }
}

pub struct Attempt {
    seq: Option<i64>,
    row: Value,
    sources: Vec<String>,
}

impl Attempt {
    pub fn intention(&self) -> Option<&str> {
        self.row["intentionId"].as_str()
    }

    pub fn decision(d: &Dialogues, persist: bool, name: &str, pursuing: Option<String>,
                    plans: &[Value], sources: &[String], now: crate::notes::LocalTime)
        -> Result<Self, &'static str>
    {
        let mut args = pursuing.map(|id| json!({"pursuing":id})).unwrap_or_else(|| json!({}));
        Self::start(d,persist,json!({"decision":name}),&mut args,plans,sources,true,now)
    }

    // Reserve the episode before dispatch. Cancellation, a crash or a timeout leaves it unresolved.
    pub fn start(d: &Dialogues, persist: bool, mut row: Value, args: &mut Value, plans: &[Value],
                 sources: &[String], reflecting: bool, now: crate::notes::LocalTime)
        -> Result<Self, &'static str>
    {
        row["startedAt"] = json!(now.to_rfc3339());
        row["phase"] = json!("requested");
        row["origin"] = json!(if reflecting {"reflection"} else {"conversation"});
        let tool = row["tool"].as_str().unwrap_or_default().to_owned();
        if let Some(id) = args.as_object_mut().and_then(|a| a.remove("pursuing")) {
            if !persist || !linkable(&tool) || !plans.iter().any(|p|
                p["id"] == id && p["kind"] == "personal" && p["status"] == "active") {
                return Err("inactive_intention");
            }
            row["intentionId"] = id;
        }
        if tool == "sleep_schedule" {
            row["action"] = json!(crate::bedtime::action_name(args));
        }
        if tool == "alarm_cancel" && args["id"].as_str().is_some_and(|id|
            id.strip_prefix('a').is_some_and(|n| n.parse::<u64>().is_ok())) {
            row["alarmId"] = args["id"].clone();
        }
        let seq = if persist {
            crate::life::episode(&d.0, "desktop", now.timestamp(), None,
                json!({"operation":row,"sources":sources}))?;
            Some(d.0.last_insert_rowid())
        } else { None };
        Ok(Self { seq, row, sources: sources.to_vec() })
    }

    // Copy only typed, local metadata. Never copy tool arguments, model prose or bridge output.
    pub fn finish(mut self, d: &Dialogues, result: &Value, now: crate::notes::LocalTime) -> Reply {
        let row = &mut self.row;
        let ok = result["ok"].as_bool().or_else(|| result.get("error").map(|_| false));
        row["at"] = json!(now.to_rfc3339());
        row["ok"] = json!(ok);
        row["phase"] = json!(match ok { Some(true) => "acknowledged", Some(false) => "failed", None => "unknown" });
        for k in ["cancelled","saved","confirmed","scheduled","executed","dismissed"] {
            if result[k].is_boolean() { row[k] = result[k].clone(); }
        }
        if matches!(row["tool"].as_str(), Some("alarm_set" | "alarm_list" | "alarm_cancel"))
            && matches!(result["error"].as_str(), Some("invalid_alarm_file" | "alarm_read_failed" | "alarm_save_failed" | "alarm_store_busy")) {
            row["storageError"] = result["error"].clone();
        }
        if row["tool"] == "history_search" && result["coverage"].is_object() {
            row["coverage"] = result["coverage"].clone();
        }
        let mut refs = vec![];
        if ok == Some(true) {
            match row["tool"].as_str().or_else(|| row["decision"].as_str()).unwrap_or_default() {
                "memory_plan" | "memory_plan_update" | "plan" => {
                    let saved = if row["tool"] == "memory_plan_update" { &result["updated"] } else { &result["saved"] };
                    row["intentionId"] = saved["saved"]["id"].clone();
                    row["declaredStatus"] = saved["saved"]["status"].clone();
                }
                "memory_remember" | "remember" => {
                    let saved = &result["saved"]["saved"];
                    row["memoryId"] = saved["id"].clone();
                    row["replacedPrevious"] = json!(saved["supersedes"].is_string());
                    row["verification"] = saved["verification"].clone();
                    refs.push(saved["id"].clone());
                }
                "project_update" | "pursue" => {
                    row["projectId"] = result["project"]["id"].clone();
                    if result["project"]["originActivity"].is_string() {
                        row["originActivity"] = result["project"]["originActivity"].clone();
                    }
                    row["declaredStatus"] = result["project"]["status"].clone();
                }
                "lesson_record" | "lesson_revise" => {
                    row["lessonId"] = result["lesson"]["id"].clone();
                    row["certainty"] = result["lesson"]["certainty"].clone();
                }
                "companion_learn" => row["changed"] = json!(result["unchanged"] != true),
                "memory_search" => {
                    for key in ["memories","passages","notes","intentions"] {
                        if let Some(items) = result["results"][key].as_array() {
                            row["resultCounts"][key] = json!(items.len());
                        }
                    }
                }
                "alarm_list" => row["pendingCount"] = json!(result["alarms"].as_array().map(Vec::len)),
                "alarm_set" => {
                    row["scheduledFor"] = result["alarm"]["fireAtLocal"].clone();
                    row["alarmId"] = result["alarm"]["id"].clone();
                }
                "sleep_schedule" => row["planId"] = result["planId"].clone(),
                "work_plan" => {
                    row["displayOnly"] = json!(true);
                    row["current"] = result["current"].clone();
                    row["total"] = json!(result["steps"].as_array().map(Vec::len));
                }
                _ => {}
            }
        }
        if let Some(seq) = self.seq {
            let body = json!({"operation":row,"sources":self.sources,"references":refs});
            let n = d.0.execute("UPDATE life_episode SET body=?1 WHERE seq=?2 AND session='desktop'
                AND json_extract(body,'$.operation.phase')='requested'", rusqlite::params![body.to_string(),seq])
                .map_err(|_| "episode_write")?;
            if n != 1 { return Err("missing_episode"); }
        }
        if row["tool"] == "sleep_schedule" { row["result"] = result.clone(); }
        Ok(self.row)
    }
}

// An unavailable or rejected draft may be replaced only by local receipts.
pub fn receipt(steps: &[Value], context: &Context) -> Option<String> {
    let mut lines = Vec::new();
    let data = context.data.as_ref().unwrap_or(&Value::Null);
    let last_query = steps.iter().rposition(|step| step["tool"] == "alarm_list");
    for (index, step) in steps.iter().enumerate() {
        if step["storageError"].is_string() {
            let reason = match step["tool"].as_str() {
                Some("alarm_set") => "新增提醒未保存",
                Some("alarm_cancel") => "取消提醒未保存",
                _ => "无法查询现有提醒",
            };
            let message = format!("提醒存储暂不可用，{reason}");
            if !lines.contains(&message) { lines.push(message); }
            continue;
        }
        if step["ok"] != true { continue; }
        let line = match step["tool"].as_str()? {
            "alarm_list" => {
                if Some(index) != last_query { continue; }
                let mut details = vec![format!("查询时有 {} 条待触发提醒",step["pendingCount"].as_u64()?)];
                for (key, status) in [("pendingAtLastAlarmQuery","查询时待触发"),("alarmDisplayReceipts","窗口已确认显示")] {
                    for alarm in data[key].as_array().into_iter().flatten().rev().take(4) {
                        if let Some(label) = alarm["label"].as_str().filter(|s| context.visibility.line(s)) {
                            details.push(format!("{status} · {label}"));
                        }
                    }
                }
                details.join("\n")
            },
            "history_search" => {
                let mut sources = Vec::new();
                for (key,name) in [("aka","本地聊天"),("coop","外部档案")] {
                    if let Some(status) = step["coverage"].get(key) {
                        sources.push(if let Some(n) = status["priorMatchesOnPage"].as_u64() {
                            format!("{name}本页匹配到 {n} 条历史消息")
                        } else { format!("{name}不可用") });
                    }
                }
                if sources.is_empty() { continue; }
                sources.join("，")
            }
            "alarm_set" => {
                let at = chrono::DateTime::parse_from_rfc3339(step["scheduledFor"].as_str()?).ok()?;
                format!("已设置提醒 {}，预定时间 {}",step["alarmId"].as_str()?,at.format("%m-%d %H:%M:%S"))
            }
            "alarm_cancel" if step["cancelled"] == true => format!("已取消提醒 {}",step["alarmId"].as_str()?),
            "lesson_record" => "已记录经验".into(),
            "lesson_revise" if step["certainty"] == "retracted" => "已撤回经验".into(),
            "lesson_revise" => "已修订经验".into(),
            "memory_remember" if step["replacedPrevious"] == true => "已用更正后的记忆替换旧记录".into(),
            "memory_remember" if step["memoryId"].is_string() => "已保存记忆".into(),
            "memory_plan" | "memory_plan_update" if step["intentionId"].is_string() => "已更新打算".into(),
            "project_update" if step["projectId"].is_string() => "已更新项目".into(),
            "companion_learn" if step["changed"] == true => "已更新相处记录".into(),
            "sleep_schedule" if step["action"] != "status" => "已处理休息安排".into(),
            _ => continue,
        };
        if lines.last() != Some(&line) { lines.push(line); }
    }
    (!lines.is_empty()).then(||format!("回复未能核实。以下是本轮已确认的操作。\n{}",lines.join("\n")))
}

fn state_change(op: &Value) -> bool {
    ["alarmId","lessonId","projectId","memoryId","planId","declaredStatus"].iter()
        .any(|key| op[*key].is_string())
}

fn visible_actions(d: &Dialogues, at: i64, v: &Visibility, committed: Option<&crate::alarms::AlarmFile>, plans: &[Value])
    -> Result<Vec<Value>, &'static str>
{
    let mut stmt = d.0.prepare("SELECT body FROM life_episode WHERE session='desktop'
        AND occurred BETWEEN ?1 AND ?2 AND json_type(body,'$.operation')='object'
        ORDER BY seq DESC LIMIT 96").map_err(|_| "episode_read")?;
    let found = stmt.query_map([at-7*86400,at], |r| r.get::<_,String>(0)).map_err(|_| "episode_read")?;
    let mut actions = vec![];
    for result in found {
        let mut item: Value = serde_json::from_str(&result.map_err(|_| "episode_read")?)
            .map_err(|_| "invalid_episode")?;
        // Sources include surrounding conversation. Keep the typed receipt when
        // only that context changed. Never detach a referenced fact or a withdrawal.
        let mut op = if crate::life::visible_episode(&item,v) {
            item["operation"].take()
        } else {
            let mut hidden = rows(&item,"sources").filter_map(Value::as_str)
                .filter(|s| v.hidden_messages.contains(*s)).peekable();
            if hidden.peek().is_none() || !hidden.all(|s| v.corrected_messages.contains(s))
                || rows(&item,"references").next().is_some() { continue; }
            let receipt = &item["operation"];
            if !state_change(receipt) || receipt["memoryId"].is_string()
                || !v.line(&receipt.to_string()) { continue; }
            receipt.clone()
        };
        if op["intentionId"].is_string() && !plans.iter().any(|p| p["id"] == op["intentionId"]) { continue; }
        if let Some(id) = op["alarmId"].as_str() {
            let cancelled = op["cancelled"] == true || actions.iter().any(|later: &Value|
                later["alarmId"] == id && later["cancelled"] == true && later["ok"] == true);
            op["currentAlarmState"] = match committed {
                Some(data) => json!(data.observed_state(id,op["scheduledFor"].as_str())),
                None => json!("unavailable"),
            };
            if cancelled { op["observedOutcome"] = json!("cancelled"); }
        }
        if op["origin"] == "conversation" {
            if let Some(source) = item["sources"].as_array().and_then(|s|s.last()).and_then(Value::as_str) {
                if source.starts_with("aka:") && !v.hidden_messages.contains(source) { op["inputId"] = json!(source); }
            }
        }
        actions.push(op);
    }
    Ok(actions)
}

// Only the per-turn projection joins private alarm labels to persisted metadata.
pub struct Projection {
    pub agency: Value,
    pub displays: Value,
}

// One read model for chat, independent thought, task review, diary and draft checking.
// A declared status is never promoted into a verified outcome, or vice versa.
pub fn project(d: &Dialogues, alarms: &AlarmStore, ctx: &Context, mut plans: Vec<Value>,
               tasks: &Value, frontier: &Value, now: i64) -> Result<Projection, &'static str> {
    let committed = alarms.read().ok();
    let actions = visible_actions(d,now,&ctx.visibility,committed.as_ref(),&plans)?;
    plans.sort_by(|a,b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
    let mut closed = 0;
    plans.retain_mut(|p| {
        if !matches!(p["status"].as_str(),Some("active"|"paused")) {
            closed += 1;
            if closed > 4 { return false; }
        }
        let related: Vec<_> = rows(tasks,"tasks").filter(|t| t["intentionId"] == p["id"])
            .map(|t| &t["id"]).collect();
        if !related.is_empty() { p["taskIds"] = json!(related); }
        for key in ["projects","completedProjects","lessons"] {
            let items: Vec<_> = rows(frontier,key).filter(|r| r["originIntention"] == p["id"]
                && ctx.visibility.line(&r.to_string()))
                .map(|r| json!({"id":r["id"],"status":r.get("status").or_else(||r.get("certainty"))}))
                .take(4).collect();
            if !items.is_empty() { p[key] = json!(items); }
        }
        let recent: Vec<_> = actions.iter().filter(|a| a["intentionId"] == p["id"]).take(4).collect();
        if !recent.is_empty() { p["actionsNewestFirst"] = json!(recent); }
        true
    });
    let independent: Vec<_> = actions.iter().filter(|a| a["intentionId"].is_null()
        || !plans.iter().any(|p| p["id"] == a["intentionId"])).take(6).collect();
    // Keep linked state changes together even after unrelated reads fill the recent window.
    let mut changes: Vec<Value> = Vec::new();
    let mut messages = json!({});
    for op in &actions {
        if !state_change(op) { continue; }
        let mut change = op.clone();
        change.as_object_mut().unwrap().remove("startedAt");
        if let Some(input) = op["inputId"].as_str() {
            if messages.get(input).is_none() {
                messages[input] = d.exchange(input, &ctx.visibility)?;
            }
        }
        changes.push(change);
        if changes.len() == 10 { break; }
    }
    changes.reverse();
    let work: Vec<_> = rows(tasks,"tasks").map(|t| json!({"id":t["id"],"intentionId":t["intentionId"],
        "origin":t["origin"],"state":t["state"],"step":t["step"],"total":t["total"],
        "verifiedEvidence":t["verifiedEvidence"],"lastAt":t["last"]["at"],"lastStatus":t["last"]["status"]})).collect();
    let agency = json!({"intentions":plans,"otherActionsNewestFirst":independent,"tasks":work,
        "changesOldestFirst":changes,"messagesByInputId":messages});
    let displays = committed.map(|a| a.receipts(&agency["changesOldestFirst"], &ctx.visibility))
        .unwrap_or(Value::Null);
    Ok(Projection { agency, displays })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interruption_stays_unconfirmed_and_unknown_results_are_not_success() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dialogue.sqlite3");
        let now = chrono::Utc::now().fixed_offset();
        let plans = vec![json!({"id":"i1","status":"active","kind":"personal"})];
        let mut args = json!({"pursuing":"i1","private":"never persist"});
        {
            let d = Dialogues::open(&path).unwrap();
            let _interrupted = Attempt::start(&d,true,json!({"tool":"get_time"}),&mut args,
                &plans,&[],false,now).unwrap();
            assert!(args.get("pursuing").is_none());
        }
        let d = Dialogues::open(&path).unwrap();
        let a = Attempt::start(&d,true,json!({"tool":"memory_search"}),&mut args,&plans,
            &["aka:withdrawn".into()],true,now).unwrap();
        a.finish(&d,&json!({"unexpected":"never persist"}),now).unwrap();
        let mut v = Visibility::default();
        let alarms = AlarmStore::open(dir.path()).read().unwrap();
        let read = |v: &Visibility| visible_actions(&d,now.timestamp(),v,Some(&alarms),&plans).unwrap();
        let actions = read(&v);
        assert_eq!(actions[0]["phase"],"unknown");
        assert!(actions[0]["ok"].is_null());
        assert_eq!(actions[1]["phase"],"requested");
        assert_eq!(actions[1]["intentionId"],"i1");
        assert!(actions[1].get("ok").is_none());
        assert!(!json!(actions).to_string().contains("never persist"));
        v.hidden_messages.insert("aka:withdrawn".into());
        assert_eq!(read(&v).len(),1);
        assert!(visible_actions(&d,now.timestamp(),&v,Some(&alarms),&[]).unwrap().is_empty());
    }

    #[test]
    fn action_volume_cannot_evict_private_experiences_or_bypass_retention() {
        let d = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let now = chrono::Utc::now().fixed_offset();
        let t = now.timestamp();
        d.experience("desktop",t,json!({"quiet":"waiting"})).unwrap();
        for _ in 0..103 {
            let a = Attempt::start(&d,true,json!({"tool":"get_time"}),&mut json!({}),&[],
                &[],false,now).unwrap();
            a.finish(&d,&json!({"ok":true}),now).unwrap();
        }
        let count = || d.0.query_row("SELECT COUNT(*) FROM life_episode",[],|r| r.get::<_,i64>(0)).unwrap();
        assert_eq!(count(),97);
        assert_eq!(d.experiences("desktop",t,&Visibility::default()).unwrap()[0]["quiet"],"waiting");
        d.experience("desktop",t+7*86400+1,json!({"quiet":"chosen"})).unwrap();
        assert_eq!(count(),1);
    }
}
