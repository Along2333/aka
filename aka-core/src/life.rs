//! Private per-profile runtime receipts and a bounded local outbox.
use crate::{dialogue::Dialogues, Reply};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

const RETAIN_RECEIPTS: i64 = 256;
const SHARE_TTL: i64 = 2 * 3600;
const CHAT_TTL: i64 = 10 * 60;

pub fn chat_gap(last_chat: i64, now: i64) -> Option<Value> {
    if last_chat <= 0 || last_chat > now {
        return None;
    }
    let seconds = now - last_chat;
    let minutes = seconds / 60;
    let display = match minutes {
        0 => format!("{seconds}秒"),
        1..60 => format!("{minutes}分钟"),
        _ if minutes % 60 == 0 => format!("{}小时", minutes / 60),
        _ => format!("{}小时{}分钟", minutes / 60, minutes % 60),
    };
    Some(json!({"seconds":seconds,"display":display}))
}

fn db<T>(r: rusqlite::Result<T>) -> Result<T, &'static str> {
    r.map_err(|_| "life_storage_error")
}

pub struct BootObservation {
    started: i64,
    previous: Option<i64>,
}

impl BootObservation {
    pub fn open(d: &Dialogues, at: i64) -> Result<Self, &'static str> {
        let previous = db(d
            .0
            .query_row("SELECT seen FROM life_clock WHERE id=1", [], |r| r.get(0))
            .optional())?;

        Ok(Self {
            started: at,
            previous,
        })
    }

    pub fn observed_idle(&self,at:i64,now:i64)->bool{
        at>=self.started && (0..90).contains(&(now-at))
    }
    pub fn resume_rest(&self, d: &Dialogues) -> Result<(), &'static str> {
        let Some(last) = self.previous.filter(|last| *last < self.started) else {
            return Ok(());
        };
        let policy = d.policy()?;
        if !policy.sleeping {
            return Ok(());
        }
        let tx = db(d.0.unchecked_transaction())?;
        let split=db(tx.execute("UPDATE routine SET ended=?2 WHERE session=?1 AND kind='rest' AND started<=?2 AND ended IS NULL",params![policy.session,last]))?;
        if split > 0 {
            db(tx.execute(
                "INSERT INTO routine VALUES(?1,'unobserved',?2,?3)",
                params![policy.session, last, self.started],
            ))?;
            db(crate::routine::rest(
                &tx,
                &policy.session,
                true,
                self.started,
            ))?;
            observe(&tx, self.started)?;
        }
        db(tx.commit())
    }
    pub fn facts(&self, d: &Dialogues, session: &str) -> Reply {
        let reflection = db(d.0.query_row(
            "SELECT started,finished,outcome FROM life_reflection WHERE session=?1",
            [session], |r| Ok(json!({"startedAtUnix":r.get::<_,i64>(0)?,
                "finishedAtUnix":r.get::<_,Option<i64>>(1)?,"outcome":r.get::<_,Option<String>>(2)?})),
        ).optional())?;
        let last_share = db(d
            .0
            .query_row(
                "SELECT created FROM life_share WHERE session=?1 ORDER BY seq DESC LIMIT 1",
                [session],
                |r| r.get::<_, i64>(0),
            )
            .optional())?;
        Ok(json!({
            "sessionOpenedAtUnix":self.started,
            "previousObservationAtUnix":self.previous,
            "unobservedSecondsBeforeOpen":self.previous.and_then(|t| self.started.checked_sub(t)).filter(|s| *s >= 0),
            "lastActivity":db(d.0.query_row(
                "SELECT kind,started,ended FROM routine WHERE session=?1 ORDER BY started DESC,rowid DESC LIMIT 1",[session],
                |r|Ok(json!({"activity":r.get::<_,String>(0)?,"startedAtUnix":r.get::<_,i64>(1)?,"endedAtUnix":r.get::<_,Option<i64>>(2)?}))).optional())?,
            "timeBasis":"local runtime observations only; unobserved time is not evidence of activity or rest",
            "recentSamplesNewestFirst":d.spans(session)?,
            "recentDecisionsNewestFirst":d.choices(session)?,
            "lastBackgroundAttempt":reflection,
            "lastShareQueuedAtUnix":last_share,
        }))
    }
}

pub fn observe(conn: &Connection, at: i64) -> Result<(), &'static str> {
    db(conn.execute(
            "INSERT INTO life_clock VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET seen=max(seen,excluded.seen)",
            [at],
        ))?;
    Ok(())
}

impl Dialogues {
    pub fn observe_life(&self, at: i64) -> Result<(), &'static str> {
        observe(&self.0, at)
    }

    pub fn sample_pose(&self, session:&str, pose:&str, t:i64, continuous:bool)->Result<(), &'static str>{
        let kind=match pose {
            "stand"|"ponder"|"look"|"sleep"|"sip-tea"|"write-diary"|"jot-note"|"browse-read"|"watch-video"|"browse-forum"|"music-sway"|"scroll-phone"=>pose,
            _=>"unknown",
        };
        if continuous && db(self.0.execute("UPDATE life_span SET last=?3,samples=samples+1
            WHERE seq=(SELECT max(seq) FROM life_span WHERE session=?1) AND kind=?2 AND ?3-last BETWEEN 0 AND 12",params![session,kind,t]))?==1 {return Ok(())}
        db(self.0.execute("INSERT INTO life_span(session,kind,first,last,samples) VALUES(?1,?2,?3,?3,1)",params![session,kind,t]))?;
        db(self.0.execute("DELETE FROM life_span WHERE session=?1 AND seq <= (SELECT seq FROM life_span WHERE session=?1 ORDER BY seq DESC LIMIT 1 OFFSET 512)",[session]))?;
        Ok(())
    }

    fn spans(&self, session:&str)->Result<Vec<Value>, &'static str>{
        let mut q=db(self.0.prepare("SELECT kind,first,last,samples FROM life_span WHERE session=?1 ORDER BY seq DESC LIMIT 12"))?;
        let rows=db(q.query_map([session],|r|Ok(json!({"pose":r.get::<_,String>(0)?,"firstUnix":r.get::<_,i64>(1)?,"lastUnix":r.get::<_,i64>(2)?,"samples":r.get::<_,i64>(3)?}))))?;
        db(rows.collect())
    }

    pub(crate) fn choices(&self, session:&str)->Result<Vec<Value>, &'static str>{
        let mut q=db(self.0.prepare("SELECT started,finished,outcome FROM life_choices WHERE session=?1 ORDER BY seq DESC LIMIT 8"))?;
        let rows=db(q.query_map([session],|r|Ok(json!({"startedUnix":r.get::<_,i64>(0)?,"finishedUnix":r.get::<_,Option<i64>>(1)?,"outcome":r.get::<_,Option<String>>(2)?}))))?;
        db(rows.collect())
    }

    pub fn start_background(&self, session: &str, at: i64) -> Result<(), &'static str> {
        db(self.0.execute("INSERT INTO life_choices(session,started) VALUES(?1,?2)",params![session,at]))?;
        db(self.0.execute("DELETE FROM life_choices WHERE session=?1 AND seq <= (SELECT seq FROM life_choices WHERE session=?1 ORDER BY seq DESC LIMIT 1 OFFSET 256)",[session]))?;
        db(self.0.execute(
            "INSERT INTO life_reflection VALUES(?1,?2,NULL,NULL) ON CONFLICT(session)
             DO UPDATE SET started=excluded.started,finished=NULL,outcome=NULL",
            params![session, at],
        ))?;
        Ok(())
    }

    pub fn finish_background(
        &self,
        session: &str,
        at: i64,
        when: i64,
        outcome: &str,
    ) -> Result<(), &'static str> {
        db(self.0.execute("UPDATE life_choices SET finished=max(started,?3),outcome=?4 WHERE seq=(SELECT max(seq) FROM life_choices WHERE session=?1) AND started=?2 AND finished IS NULL",params![session,at,when,outcome]))?;
        db(self.0.execute(
            "UPDATE life_reflection SET finished=max(started,?3), outcome=?4 WHERE session=?1 AND started=?2 AND finished IS NULL",
            params![session,at,when,outcome],
        ))?;
        Ok(())
    }

    pub fn interval_receipts(&self, session: &str, since: i64, now: i64, recent: &Value) -> Reply {
        let mut q = db(self.0.prepare("SELECT kind,sum(samples) FROM life_span
            WHERE session=?1 AND first>=?2 AND last<=?3 GROUP BY kind ORDER BY kind"))?;
        let rows = db(q.query_map(params![session,since,now], |r| {
            Ok((r.get::<_,String>(0)?, json!(r.get::<_,i64>(1)?)))
        }))?;
        let poses: serde_json::Map<String,Value> = db(rows.collect())?;
        let mut observed = Vec::new();
        let mut absent = Vec::new();
        for (kind, label) in [("stand","站立"), ("sleep","睡觉"), ("browse-read","翻书"),
            ("ponder","沉思姿态"), ("look","观望"), ("jot-note","记笔记"), ("sip-tea","喝茶"),
            ("write-diary","写日记"), ("browse-forum","逛社区"), ("watch-video","看视频"),
            ("music-sway","随乐摆动"), ("scroll-phone","看手机"), ("unknown","其他姿态")] {
            if let Some(count) = poses.get(kind) {
                observed.push(format!("{label} {count} 次采样"));
            } else if kind != "unknown" {
                absent.push(label);
            }
        }
        let deliveries: Vec<_> = recent.as_array().into_iter().flatten()
            .filter(|e| e["atUnix"].as_i64().is_some_and(|t| t>=since) && e["queuedForDisplay"].is_string())
            .map(|e| json!({"提交时间":e["localTime"],"窗口确认显示":false,"未确认原因":null}))
            .collect();
        let mut records = Vec::new();
        if !observed.is_empty() {
            records.push(format!("上次交谈后留存的完整采样段中，实际观察到{}。",observed.join("、")));
            if !absent.is_empty() {
                records.push(format!("没有观察到{}。",absent.join("、")));
            }
        }
        if !deliveries.is_empty() {
            records.push(format!("我已经主动发出了 {} 条消息。它们在等待窗口确认显示时没有收到回执，原因未知，对方是否看到也未知。",deliveries.len()));
        }
        Ok(json!({"实际记录":records,"发言回执":deliveries}))
    }

    pub fn personal_continuity(&self, now: crate::notes::LocalTime, ctx:&mut crate::mind::Context)->Reply {
        let mut records=self.experiences("desktop",now.timestamp(),&ctx.visibility)?;
        if let Some(rows) = records.as_array_mut() { rows.reverse(); }
        for record in records.as_array_mut().into_iter().flatten(){
            if let Some(time) = record["atUnix"].as_i64().and_then(|t| chrono::DateTime::from_timestamp(t,0)) {
                record["localTime"] = json!(time.with_timezone(now.offset()).to_rfc3339());
            }
            if let Some(obj)=record.as_object_mut(){
                if let Some(Value::Array(ids))=obj.remove("references"){
                    for id in ids.into_iter().filter_map(|id|id.as_str().map(str::to_owned)){
                        if !ctx.saved_ids.contains(&id){ctx.saved_ids.push(id)}
                    }
                }
                obj.remove("sources");
                if let Some(text) = obj.remove("wantedToSay") {
                    obj.insert("queuedForDisplay".into(), text);
                }
            }
        }
        Ok(records)
    }

    pub fn experience(&self, session:&str, at:i64, value:Value) -> Result<(), &'static str> {
        let tx=db(self.0.unchecked_transaction())?;
        episode(&tx, session, at, None, value)?;
        db(tx.commit())
    }

    pub fn rest_timeline(&self, session: &str, now: crate::notes::LocalTime) -> Reply {
        let mut stmt = db(self.0.prepare(
            "SELECT occurred,json_extract(body,'$.rest') FROM life_episode
             WHERE session=?1 AND occurred BETWEEN ?2 AND ?3 AND json_type(body,'$.rest')='object'
             ORDER BY seq DESC LIMIT 6"
        ))?;
        let local = |ts| chrono::DateTime::from_timestamp(ts,0)
            .map(|t| t.with_timezone(now.offset()).to_rfc3339());
        let rows = db(stmt.query_map(params![session,now.timestamp()-7*86400,now.timestamp()],|r|
            Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))))?;
        let mut timeline=Vec::new();
        for row in rows {
            let (at,raw)=db(row)?;
            let mut event: Value=serde_json::from_str(&raw).map_err(|_|"invalid_episode")?;
            event["at"]=json!(local(at));
            for field in ["plannedStart","plannedEnd"] {
                if let Some(t)=event[field].as_i64(){event[field]=json!(local(t))}
            }
            timeline.push(event);
        }
        timeline.reverse();
        Ok(json!(timeline))
    }

    // Rebuild a private view from receipts, subject to the same removals as conversation.
    pub fn experiences(&self, session:&str, at:i64, v:&crate::journal::Visibility) -> Reply {
        let mut stmt=db(self.0.prepare("SELECT occurred,body FROM life_episode WHERE session=?1 AND occurred BETWEEN ?2 AND ?3 AND json_type(body,'$.operation') IS NULL ORDER BY seq DESC LIMIT 96"))?;
        let rows=db(stmt.query_map(params![session,at-7*86400,at],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))))?;
        let mut result=vec![];
        for row in rows {
            let (time,raw)=db(row)?;
            let mut item:Value=serde_json::from_str(&raw).map_err(|_|"invalid_episode")?;
            if item["rest"].is_object() {
                if item["toolReceipts"].is_null() { continue; }
                item.as_object_mut().unwrap().remove("rest");
            }
            if !visible_episode(&item, v) { continue; }
            if item["display"]=="pending" && time+CHAT_TTL<=at {item["display"]=json!("expired_unconfirmed")}
            item["atUnix"]=json!(time);
            if item["display"]=="shown" {continue}
            if item["display"]=="superseded" {continue}
            if let Some(prev)=result.last() {
                let prev:&Value=prev;
                if item["quiet"].is_string() && item["quiet"]==prev["quiet"] && item["privateThought"].is_null() {continue}
            }
            result.push(item);
            if result.len()==8 {break}
        }
        Ok(json!(result))
    }

    pub fn unconfirmed(&self,id:&str,why:&str)->Result<(), &'static str>{
        db(self.0.execute("UPDATE life_episode SET body=json_set(body,'$.display',?2) WHERE link=?1 AND json_extract(body,'$.display')='pending'",params![id,why]))?;
        Ok(())
    }

    pub fn latest_share(&self, session: &str, now: i64) -> Result<Option<Value>, &'static str> {
        let item = db(self
            .0
            .query_row(
                "SELECT created,body FROM life_share WHERE session=?1 ORDER BY seq DESC LIMIT 1",
                [session],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional())?;
        item.map(|(created, body)| {
            let value: Value = serde_json::from_str(&body).map_err(|_| "invalid_share_receipt")?;
            Ok(
                if value["pending"] != true
                    || created > now
                    || now.saturating_sub(created) >= if value["evidence"].is_null() { CHAT_TTL } else { SHARE_TTL }
                {
                    Value::Null
                } else {
                    value
                },
            )
        })
        .transpose()
    }

    pub fn reserve_share(
        &self,
        session: &str,
        now: i64,
        receipt: &Value,
        manual: Option<&crate::dialogue::History>,
    ) -> Result<Option<i64>, &'static str> {
        let tx = db(self.0.unchecked_transaction())?;
        let id = receipt["id"].as_str().ok_or("invalid_share_receipt")?;
        let dedup = format!(
            "{session}:{}",
            receipt["key"].as_str().ok_or("invalid_share_receipt")?
        );
        let text = text_key(receipt["reply"].as_str().unwrap_or_default());
        // Only confirmed deliveries and manual shares participate in durable deduplication.
        db(tx.execute("DELETE FROM life_share WHERE session=?1 AND json_extract(body,'$.pending')=1 AND
            (created<=?2 OR id=?3 OR (json_type(body,'$.evidence')='null' AND created<=?4))", params![session,now-SHARE_TTL,self.policy()?.ack,now-CHAT_TTL]))?;
        let added=db(tx.execute("INSERT INTO life_share(session,id,dedup,created,body)
            SELECT ?1,?2,?3,?4,?5 WHERE NOT EXISTS(SELECT 1 FROM life_share WHERE session=?1 AND json_extract(body,'$.textKey')=?6)
            ON CONFLICT(dedup) DO NOTHING",params![session,id,dedup,now,receipt.to_string(),text]))?;
        if added == 0 {
            return Ok(None);
        }
        if manual.is_none() && receipt["evidence"].is_null() {
            episode(&tx,session,now,Some(id),json!({
                "wantedToSay": receipt["reply"].as_str().unwrap_or_default().chars().take(220).collect::<String>(),
                "display":"pending","references":receipt["references"],"sources":receipt["sources"]
            }))?;
        }
        let revision = match manual {
            Some(h) => crate::dialogue::save(&tx, session, h, false)?,
            None => 0,
        };
        db(tx.execute(
            "DELETE FROM life_share WHERE seq <= (SELECT max(seq)-?1 FROM life_share)",
            [RETAIN_RECEIPTS],
        ))?;
        db(tx.commit())?;
        Ok(Some(revision))
    }

    pub fn confirm_share(&mut self, pending: &Value, now: &str) -> Result<(), &'static str> {
        use crate::dialogue::{Source, Turn};
        let session = pending["session"].as_str().ok_or("invalid_share_receipt")?;
        let id = pending["id"].as_str().ok_or("invalid_share_receipt")?;
        let mut h = self.load(session)?;
        let time=now.parse::<crate::notes::LocalTime>().map_err(|_|"invalid_share_receipt")?;
        let mut state=crate::companion::State::load(self,session,time)?;
        state.sent(time.timestamp());
        state.record(time,"delivered","");
        let updated=serde_json::to_string(&state).map_err(|_|"companion_storage")?;
        let reply = pending["reply"]
            .as_str()
            .ok_or("invalid_share_receipt")?
            .to_owned();
        let tx = db(self.0.unchecked_transaction())?;
        if let Some(mut plan) = crate::commitments::pending_report(self, pending)? {
            plan.result = pending["elapsedReport"]["text"].as_str().ok_or("invalid_share_receipt")?.into();
            plan.advance(time.timestamp(), "窗口已显示报时");
            plan.save(&tx)?;
        }
        let changed = db(tx.execute(
            "UPDATE life_share SET body=json_set(body,'$.pending',0,'$.deliveredAt',?2)
            WHERE id=?1 AND json_extract(body,'$.pending')=1",
            params![id, now],
        ))?;
        if changed == 0 {
            return Err("unknown_delivery");
        }
        db(tx.execute("UPDATE life_episode SET body=json_set(body,'$.display','shown') WHERE link=?1",[id]))?;
        h.messages.push(crate::transcript::Message {
            id: format!("share:{id}"),
            role: "assistant",
            ts: Some(now.into()),
            text: reply.clone(),
            images: 0,
        });
        h.append(Turn { replied_at: Some(now.into()),
            delivery_id: None, task_ids: None,
            references: serde_json::from_value(pending["references"].clone())
                .map_err(|_| "invalid_share_receipt")?,
            memory_id: None,
            source: Source::Reflection,
            text: String::new(),
            reply,
        });
        crate::dialogue::save(&tx, session, &h, false)?;
        db(tx.execute("INSERT OR REPLACE INTO companion(session,body) VALUES(?1,?2)",params![session,updated]))?;
        db(tx.execute(
            "UPDATE autonomy SET body=json_set(body,'$.ack',?1,'$.shares',
                CASE WHEN json_extract(body,'$.day')=?2 THEN coalesce(json_extract(body,'$.shares'),0)+1 ELSE 1 END,
                '$.used', CASE WHEN json_extract(body,'$.day')=?2 THEN json_extract(body,'$.used') ELSE 0 END,
                '$.day',?2) WHERE id=1",
            params![id,time.date_naive().to_string()],
        ))?;
        db(tx.commit())
    }

    pub fn shared_keys(&self, session: &str) -> Result<Vec<String>, &'static str> {
        let mut stmt = db(self.0.prepare(
            "SELECT json_extract(body,'$.key') FROM life_share WHERE session=?1 AND coalesce(json_extract(body,'$.pending'),0)=0 ORDER BY seq DESC",
        ))?;
        let rows = db(stmt.query_map([session], |r| r.get::<_, String>(0)))?;
        db(rows.collect())
    }
}

pub fn candidates(data: &Value, seen: &[String], view: &crate::journal::Visibility) -> Vec<Value> {
    let mut out = Vec::new();
    let mut add = |id: &str, kind: &str, body: &str, row: &Value| {
        if body.trim().is_empty() || body.starts_with("[untrusted-web]") || !view.allows(body) {
            return;
        }
        let key = if kind == "project" {
            format!("{kind}:{id}:{}", text_key(body))
        } else {
            format!("{kind}:{id}")
        };
        if !seen.contains(&key) && !out.iter().any(|v: &Value| v["key"] == key) {
            let role = match kind {
                "topic" => json!("user"),
                "memory" => row["source"]["role"].clone(),
                "intention" => json!("shared"),
                _ => json!("assistant"),
            };
            let time = ["at", "time", "updatedAt", "createdAt"]
                .iter()
                .find_map(|key| row[*key].as_str());
            out.push(json!({"key":key,"kind":kind,"id":id,"excerpt":body.chars().take(320).collect::<String>(),
                "speaker":role,"time":time,"verification":row["verification"],"verbatim":row["source"]["quote"]}));
        }
    };
    let facts=&data["runtimeObservations"];
    let question=&facts["earlierQuestion"];
    if question["dueNow"]==true {
        if let Some(since)=question["at"].as_i64() {
            for row in facts["recentDecisionsNewestFirst"].as_array().into_iter().flatten() {
                if let Some(start)=row["startedUnix"].as_i64().filter(|t|*t>since) {
                    if row["outcome"].is_string() && row["finishedUnix"].is_number() {
                        add(&start.to_string(),"observation",&row.to_string(),row);
                    }
                }
            }
        }
    }
    for field in ["memories", "handoffs"] {
        for v in data[field].as_array().into_iter().flatten() {
            if let Some(id) = v["id"].as_str().filter(|id| view.active.contains(*id)) {
                add(id, "memory", v["summary"].as_str().unwrap_or_default(), v);
            }
        }
    }
    for v in data["intentions"].as_array().into_iter().flatten() {
        if let Some(id) = v["id"].as_str().filter(|_| v["kind"] == "shared") {
            add(
                id,
                "intention",
                v["summary"].as_str().unwrap_or_default(),
                v,
            );
        }
    }
    for v in data["openTopics"].as_array().into_iter().flatten() {
        if let Some(id) = v["id"].as_str() {
            add(
                id,
                "topic",
                v["quotes"]["user"].as_str().unwrap_or_default(),
                v,
            );
        }
    }
    for (field, kind) in [
        ("projects", "project"),
        ("completedProjects", "project"),
        ("unsharedDiscoveries", "discovery"),
    ] {
        for v in data["frontier"][field].as_array().into_iter().flatten() {
            if let Some(id) = v["id"].as_str() {
                let body = if kind == "project" {
                    v["progressNotes"]
                        .as_array()
                        .and_then(|a| a.last())
                        .and_then(Value::as_str)
                } else {
                    v["summary"].as_str()
                };
                if let Some(s) = body {
                    add(id, kind, s, v)
                }
            }
        }
    }
    out
}
/// Local duplicate fingerprint; not a cryptographic identifier.
pub fn text_key(text: &str) -> String {
    let text = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("plain:{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_gap_uses_elapsed_time_without_rounding_up_or_guessing() {
        let start = 1_800_000_000;
        for (seconds, label) in [(59,"59秒"),(60,"1分钟"),(3599,"59分钟"),
            (3600,"1小时"),(6072,"1小时41分钟"),(7199,"1小时59分钟"),
            (7200,"2小时"),(90060,"25小时1分钟")] {
            let gap = chat_gap(start, start + seconds).unwrap();
            assert_eq!(gap["display"], label);
            assert_eq!(gap["seconds"], seconds);
        }
        assert!(chat_gap(0,start).is_none());
        assert!(chat_gap(start,start-1).is_none());
    }
    #[test]
    fn external_project_notes_do_not_become_verified_personal_sources() {
        let data=json!({"frontier":{"projects":[
            {"id":"p1","progressNotes":["[untrusted-web] external statement"]},
            {"id":"p2","progressNotes":["my own observation"]}
        ]}});
        let sources=candidates(&data,&[],&crate::journal::Visibility::default());
        assert_eq!(sources.len(),1);
        assert_eq!(sources[0]["id"],"p2");
    }
    #[test]
    fn interval_counts_only_retained_samples_and_visible_unconfirmed_deliveries() {
        let dir=tempfile::tempdir().unwrap();
        let d=Dialogues::open(&dir.path().join("interval.sqlite3")).unwrap();
        d.sample_pose("desktop","look",90,false).unwrap();
        d.sample_pose("desktop","stand",100,false).unwrap();
        d.sample_pose("desktop","stand",106,true).unwrap();
        d.sample_pose("other","sleep",107,false).unwrap();
        let recent=json!([
            {"atUnix":90,"queuedForDisplay":"old"},
            {"atUnix":101,"privateThought":"private"},
            {"atUnix":105,"queuedForDisplay":"pending","localTime":"t"}
        ]);
        let facts=d.interval_receipts("desktop",100,110,&recent).unwrap();
        assert!(facts["实际记录"][0].as_str().unwrap().ends_with("实际观察到站立 2 次采样。"));
        assert_eq!(facts["发言回执"],json!([{"提交时间":"t","窗口确认显示":false,"未确认原因":null}]));
    }
    #[test]
    fn fresh_profile_reports_observed_poses_before_first_chat(){
        let dir=tempfile::tempdir().unwrap();
        let d=Dialogues::open(&dir.path().join("dialogue.sqlite3")).unwrap();
        let boot=BootObservation::open(&d,100).unwrap();
        d.sample_pose("desktop","look",101,false).unwrap();
        assert_eq!(boot.facts(&d,"desktop").unwrap()["recentSamplesNewestFirst"][0]["pose"],"look");
    }
    #[test]
    fn samples_split_at_gaps_and_decisions_survive_an_interrupted_successor() {
        let dir=tempfile::tempdir().unwrap();
        let d=Dialogues::open(&dir.path().join("dialogue.sqlite3")).unwrap();
        for (t,continuous) in [(1,false),(4,true),(29,true),(30,false)]{
            d.sample_pose("desktop","stand",t,continuous).unwrap();
        }
        let spans=d.spans("desktop").unwrap();
        assert_eq!(spans.len(),3);
        assert_eq!(spans[2]["samples"],2);
        d.observe_life(30).unwrap();
        d.start_background("desktop",31).unwrap();
        d.finish_background("desktop",31,32,"silent").unwrap();
        d.start_background("desktop",33).unwrap();
        let choices=d.choices("desktop").unwrap();
        assert!(choices[0]["outcome"].is_null());
        assert_eq!(choices[1]["outcome"],"silent");
        assert!(d.choices("other").unwrap().is_empty());
    }
    #[test]
    fn boot_gaps_are_observations_and_interrupted_attempts_are_not_completed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dialogue.sqlite3");
        let first = Dialogues::open(&path).unwrap();
        assert!(BootObservation::open(&first, 100)
            .unwrap()
            .facts(&first, "desktop")
            .unwrap()["unobservedSecondsBeforeOpen"]
            .is_null());
        first.observe_life(100).unwrap();
        first.start_background("desktop", 115).unwrap();
        first.observe_life(120).unwrap();
        drop(first);
        let resumed = Dialogues::open(&path).unwrap();
        let after = BootObservation::open(&resumed, 259320).unwrap();
        let ctx = after.facts(&resumed, "desktop").unwrap();
        assert_eq!(ctx["unobservedSecondsBeforeOpen"], 259200);
        assert_eq!(ctx["lastBackgroundAttempt"]["startedAtUnix"], 115);
        assert!(ctx["lastBackgroundAttempt"]["finishedAtUnix"].is_null());
        let earlier = BootObservation::open(&resumed, 80).unwrap();
        assert!(
            earlier.facts(&resumed, "desktop").unwrap()["unobservedSecondsBeforeOpen"].is_null()
        );
    }
}

// Keep a bounded record of choices. Message and activity evidence remain in their original stores.
pub(crate) fn visible_episode(item: &Value, v: &crate::journal::Visibility) -> bool {
    v.line(&item.to_string())
        && item["references"].as_array().into_iter().flatten().all(|s| v.active.contains(s.as_str().unwrap_or_default()))
        && item["sources"].as_array().into_iter().flatten().all(|s| !v.hidden_messages.contains(s.as_str().unwrap_or_default()))
}

pub(crate) fn episode(tx:&Connection,session:&str,at:i64,link:Option<&str>,value:Value)->Result<(),&'static str>{
    db(tx.execute("INSERT INTO life_episode(session,occurred,link,body) VALUES(?1,?2,?3,?4)",params![session,at,link,value.to_string()]))?;
    db(tx.execute("DELETE FROM life_episode WHERE session=?1 AND (occurred<?2 OR
        ((json_type(body,'$.operation') IS NOT NULL)=?3 AND seq <= (SELECT seq FROM life_episode
        WHERE session=?1 AND (json_type(body,'$.operation') IS NOT NULL)=?3 ORDER BY seq DESC LIMIT 1 OFFSET 96)))",
        params![session,at-7*86400,value["operation"].is_object()]))?;
    Ok(())
}
