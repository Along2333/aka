//! Rank grounded automatic offers locally. Direct replies never enter this path.
use crate::{
    companion::State, dialogue::Dialogues, journal::Visibility, life::text_key, notes::LocalTime,
};
use serde_json::{json, Value};
use std::collections::HashSet;

pub struct Relevance {
    wanted: Vec<String>,
    muted: Vec<String>,
    recent: HashSet<String>,
    pub corrections: Vec<Value>,
    pub fingerprint: String,
    busy_topics: HashSet<String>,
    now: i64,
}
fn normalized(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
impl Relevance {
    pub fn load(
        db: &Dialogues,
        session: &str,
        st: &State,
        v: &Visibility,
        t: LocalTime,
    ) -> Result<Self, &'static str> {
        let now = t.timestamp();
        let (mut wanted, mut muted) = db.share_keywords(session)?;
        wanted.extend(st.config.prefer_topics.clone());
        muted.extend(st.config.avoid_topics.clone());
        let mut corrections = vec![];
        let mut identity = vec![];
        for r in st.visible(v).iter().filter(|r| r["active"] == true) {
            if matches!(r["kind"].as_str(), Some("interest" | "goal" | "habit")) {
                if let Some(value) = r["value"].as_str() {
                    wanted.push(value.to_owned());
                }
                for old in r["history"].as_array().into_iter().flatten() {
                    if old["value"] != r["value"] {
                        if let Some(value) = old["value"].as_str() {
                            muted.push(value.into());
                        }
                    }
                }
            }
            if r["explicit"] == true
                && matches!(
                    r["kind"].as_str(),
                    Some("interest" | "feedback" | "boundary" | "style" | "goal" | "habit")
                )
            {
                let rule = json!({"kind":r["kind"],"topic":r["topic"],"value":r["value"],"scene":r["scene"]});
                identity.push(rule.clone());
                if corrections.len() < 12
                    && matches!(r["kind"].as_str(), Some("feedback" | "boundary" | "style"))
                {
                    corrections.push(rule);
                }
            }
        }
        wanted.retain(|s| v.line(s));
        let normalize = |items: Vec<String>| {
            let mut out: Vec<_> = items
                .iter()
                .map(|s| normalized(s))
                .filter(|s| !s.is_empty())
                .collect();
            out.sort();
            out.dedup();
            out
        };
        let wanted = normalize(wanted);
        let muted = normalize(muted);
        let fingerprint = text_key(&json!([wanted, muted, identity]).to_string());
        let mut recent = HashSet::new();
        let mut q=db.0.prepare("SELECT key,ts,text FROM transcript WHERE session=?1 AND role='user' ORDER BY seq DESC LIMIT 12").map_err(|_|"life_storage_error")?;
        let rows = q
            .query_map([session], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|_| "life_storage_error")?;
        for row in rows {
            let (id, stamp, text) = row.map_err(|_| "life_storage_error")?;
            if v.hidden_messages.contains(&id) || !v.line(&text) {
                continue;
            }
            if stamp
                .and_then(|s| s.parse::<LocalTime>().ok())
                .is_some_and(|at| (0..7 * 86400).contains(&(now - at.timestamp())))
            {
                recent.extend(
                    crate::mind::terms(&text.chars().take(500).collect::<String>())
                        .into_iter()
                        .filter(|term| term.chars().count() >= 2),
                );
            }
        }
        let mut busy_topics = HashSet::new();
        if db
            .0
            .table_exists(None, "life_share")
            .map_err(|_| "life_storage_error")?
        {
            let mut q=db.0.prepare("SELECT json_extract(body,'$.topicKey'),json_extract(body,'$.deliveredAt') FROM life_share WHERE session=?1 AND json_extract(body,'$.deliveredAt') IS NOT NULL ORDER BY seq DESC LIMIT 64").map_err(|_|"life_storage_error")?;
            let rows = q
                .query_map([session], |r| {
                    Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(|_| "life_storage_error")?;
            for row in rows {
                let (key, stamp) = row.map_err(|_| "life_storage_error")?;
                if let Some(k) = key {
                    if stamp
                        .parse::<LocalTime>()
                        .is_ok_and(|at| now - at.timestamp() < 86400)
                    {
                        busy_topics.insert(k);
                    }
                }
            }
        }
        Ok(Self {
            wanted,
            muted,
            recent,
            corrections,
            fingerprint,
            busy_topics,
            now,
        })
    }
    pub fn blocked(&self, text: &str) -> bool {
        let key = normalized(text);
        self.muted.iter().any(|word| key.contains(word))
    }
    fn score(&self, e: &Value) -> Option<(u8, String)> {
        let text = e["excerpt"].as_str()?;
        if text.trim().chars().count() < 3
            || self.blocked(text)
            || self.blocked(e["title"].as_str().unwrap_or(""))
        {
            return None;
        }
        let key = normalized(&format!("{} {}", e["title"].as_str().unwrap_or(""), text));
        let topic = self
            .wanted
            .iter()
            .filter(|word| key.contains(word.as_str()))
            .max_by_key(|w| w.len());
        let overlap = crate::mind::terms(text).intersection(&self.recent).count();
        let shared = matches!(e["kind"].as_str(), Some("intention" | "topic"));
        let post = e["kind"] == "post";
        let personal = matches!(e["kind"].as_str(), Some("project" | "discovery" | "observation")) && e["id"].is_string();
        if !shared && !post && !personal && topic.is_none() && overlap < 2 {
            return None;
        }
        let bucket = text_key(topic.map(String::as_str).unwrap_or(e["key"].as_str()?));
        if self.busy_topics.contains(&bucket) {
            return None;
        }
        Some((
            u8::from(shared) * 4 + u8::from(topic.is_some() || post) * 3 + overlap.min(3) as u8,
            bucket,
        ))
    }
    pub fn rank(&self, items: &mut Value) {
        if let Some(rows) = items.as_array_mut() {
            rows.retain_mut(|e| {
                let Some((score, bucket)) = self.score(e) else {
                    return false;
                };
                e["relevance"] = json!(score);
                e["topicKey"] = json!(bucket);
                true
            });
            rows.sort_by_key(|r| std::cmp::Reverse(r["relevance"].as_u64()));
            rows.truncate(5);
        }
    }
    pub fn current(&self, pending: &Value, last_chat: i64) -> bool {
        let Some(at) = pending["proposedAt"].as_i64() else {
            return false;
        };
        (0..7200).contains(&(self.now - at))
            && last_chat < at
            && pending["preferenceKey"] == self.fingerprint
            && !self.blocked(pending["reply"].as_str().unwrap_or(""))
            && (pending["evidence"].is_null() || self.score(&pending["evidence"]).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autonomy::Policy;
    fn time() -> LocalTime {
        "2026-12-18T20:00:00+08:00".parse().unwrap()
    }
    fn item(s: &str) -> Value {
        json!({"kind":"memory","key":s,"excerpt":s})
    }
    fn profile(db: &Dialogues, st: &State, t: LocalTime) -> Relevance {
        Relevance::load(db, "desktop", st, &Visibility::default(), t).unwrap()
    }
    fn receipt(r: &Relevance) -> Value {
        let mut data = json!([item("星空摄影构图")]);
        r.rank(&mut data);
        assert_eq!(data.as_array().unwrap().len(), 1);
        let reply = "今晚一起选两张构图吗？";
        json!({"id":"demo","session":"desktop","key":"sample","textKey":text_key(reply),"reply":reply,"references":[],"pending":true,"evidence":data[0],"topicKey":data[0]["topicKey"],"preferenceKey":r.fingerprint,"proposedAt":r.now})
    }
    #[test]
    fn personal_topics_need_no_user_overlap_and_casual_speech_expires() {
        let db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let t = time();
        db.observe_life(t.timestamp()).unwrap();
        let rules = profile(&db, &State::default(), t);
        for kind in ["project", "discovery"] {
            let source = json!({"kind":kind,"key":"fold","id":"paper","excerpt":"折纸的反面也有花纹"});
            assert!(rules.score(&source).is_some());
        }
        let note = json!({"id":"now","key":"chat","session":"desktop","pending":true,
            "evidence":null,"proposedAt":t.timestamp(),"preferenceKey":rules.fingerprint,
            "reply":"要是雪也能写字呢？"});
        assert!(rules.current(&note, 0));
        assert!(!rules.current(&note, t.timestamp()));
        db.reserve_share("desktop", t.timestamp(), &note, None).unwrap();
        assert_eq!(db.latest_share("desktop", t.timestamp()+599).unwrap().unwrap(), note);
        assert!(db.latest_share("desktop", t.timestamp()+600).unwrap().unwrap().is_null());
    }
    #[test]
    fn old_or_hidden_user_text_is_not_a_reason_to_interrupt() {
        let t = time();
        let db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let st = State::default();
        db.0.execute("INSERT INTO transcript(session,key,role,ts,text,images,refs) VALUES('desktop','a','user',?1,'星空摄影',0,'[]')",[t.to_rfc3339()]).unwrap();
        let subject = item("星空摄影构图");
        assert!(profile(&db, &st, t).score(&subject).is_some());
        assert!(profile(&db, &st, t).score(&item("你好呀")).is_none());
        assert!(profile(&db, &st, t + chrono::Duration::days(7))
            .score(&subject)
            .is_none());
        let mut v = Visibility::default();
        v.hidden_messages.insert("a".into());
        assert!(Relevance::load(&db, "desktop", &st, &v, t)
            .unwrap()
            .score(&subject)
            .is_none());
    }
    #[test]
    fn correction_and_foreground_chat_supersede_queued_interest() {
        let db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let t = time();
        let mut st = State::load(&db, "desktop", t).unwrap();
        let v = Visibility::default();
        let mut a = json!({"kind":"interest","topic":"hobby","value":"摄影","action":"explicit","quote":"摄影"});
        st.learn(&a, &json!({"id":"a","text":"喜欢摄影"}), &v, t)
            .unwrap();
        let rules = profile(&db, &st, t);
        let pending = receipt(&rules);
        assert!(rules.current(&pending, 0));
        assert!(!rules.current(&pending, t.timestamp()));
        assert!(!profile(&db, &st, t + chrono::Duration::hours(2)).current(&pending, 0));
        a["action"] = json!("correct");
        a["value"] = json!("绘画");
        a["quote"] = json!("绘画");
        st.learn(&a, &json!({"id":"b","text":"现在是绘画"}), &v, t)
            .unwrap();
        let corrected = profile(&db, &st, t);
        assert!(!corrected.current(&pending, 0));
        assert!(corrected.score(&item("星空摄影构图")).is_none());
        assert!(corrected.score(&item("绘画入门")).is_some());
        st.config.prefer_topics = vec!["绘画".into()];
        st.config.avoid_topics = vec!["绘画".into()];
        assert!(profile(&db, &st, t).score(&item("绘 画 入门")).is_none());
    }
    #[test]
    fn delivered_receipt_throttle_and_topic_cooldown_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("db");
        let t = time();
        let mut db = Dialogues::open(&file).unwrap();
        db.observe_life(t.timestamp()).unwrap();
        db.update_policy(|p| {
            p.seconds = 60;
            Ok(())
        })
        .unwrap();
        let mut st = State::load(&db, "desktop", t).unwrap();
        st.config.prefer_topics = vec!["摄影".into()];
        st.save(&db, "desktop").unwrap();
        let pending = receipt(&profile(&db, &st, t));
        assert!(db
            .reserve_share("desktop", t.timestamp(), &pending, None)
            .unwrap()
            .is_some());
        drop(db);
        let mut db = Dialogues::open(&file).unwrap();
        let saved = db
            .latest_share("desktop", t.timestamp() + 5)
            .unwrap()
            .unwrap();
        assert_eq!(pending, saved);
        db.confirm_share(&saved, &t.to_rfc3339()).unwrap();
        drop(db);
        let mut db = Dialogues::open(&file).unwrap();
        assert!(db
            .latest_share("desktop", t.timestamp() + 10)
            .unwrap()
            .unwrap()
            .is_null());
        assert!(db.confirm_share(&saved, &t.to_rfc3339()).is_err());
        assert_eq!(db.load("desktop").unwrap().turns.len(), 1);
        assert!(db
            .reserve_share("desktop", t.timestamp() + 60, &pending, None)
            .unwrap()
            .is_none());
        let st = State::load(&db, "desktop", t).unwrap();
        assert!(!st.available(t.timestamp() + 3599));
        assert!(st.available(t.timestamp() + 3600));
        assert!(profile(&db, &st, t + chrono::Duration::hours(6))
            .score(&item("摄影新发现"))
            .is_none());
        assert!(profile(&db, &st, t + chrono::Duration::hours(24))
            .score(&item("摄影新发现"))
            .is_some());
    }
    #[test]
    fn quiet_window_and_explicit_pause_win_at_fixed_boundaries() {
        let mut policy = Policy::default();
        policy.seconds = 60;
        let t = time();
        assert!(!policy.blocked(t));
        assert!(policy.blocked(t + chrono::Duration::hours(2)));
        assert!(policy.blocked(t + chrono::Duration::hours(11)));
        assert!(!policy.blocked(t + chrono::Duration::hours(12)));
        let db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        State::host(
            &db,
            "desktop",
            &json!({"op":"pause","minutes":30}),
            t,
            &Visibility::default(),
            false,
        )
        .unwrap();
        let mut st = State::load(&db, "desktop", t).unwrap();
        assert!(!st.available(t.timestamp() + 1799));
        assert!(st.available(t.timestamp() + 1800));
        st.chat(t.timestamp() + 1800);
        assert!(!st.available(t.timestamp() + 1919));
        assert!(st.available(t.timestamp() + 1920));
    }
}
