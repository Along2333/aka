use crate::{dialogue::Dialogues, journal::Visibility, notes::LocalTime, Reply};
use chrono::{Datelike, Duration, Timelike};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const ERR: &str = "daily_storage";
const BAD: &str = "invalid_daily_setting";
#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Daily {
    auto: bool,
    adjust: i32,
    declined: Option<String>,
    capture: bool,
    hosts: Vec<String>,
    interests: Vec<String>,
    muted: Vec<String>,
    posts: Vec<Value>,
    relations: Vec<Value>,
    stopped: Vec<String>,
}
pub fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS daily_preferences(session TEXT PRIMARY KEY,body TEXT NOT NULL)",
    )
}
fn load(db: &Connection, session: &str) -> Result<Daily, &'static str> {
    let body: Option<String> = db
        .query_row(
            "SELECT body FROM daily_preferences WHERE session=?1",
            [session],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| ERR)?;
    serde_json::from_str(body.as_deref().unwrap_or("{}")).map_err(|_| ERR)
}
fn edit(
    db: &Connection,
    session: &str,
    mutate: impl FnOnce(&mut Daily) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let tx = db.unchecked_transaction().map_err(|_| ERR)?;
    let mut d = load(&tx, session)?;
    mutate(&mut d)?;
    tx.execute(
        "INSERT OR REPLACE INTO daily_preferences VALUES(?1,?2)",
        params![session, serde_json::to_string(&d).map_err(|_| ERR)?],
    )
    .map_err(|_| ERR)?;
    tx.commit().map_err(|_| ERR)
}
fn words(s: &str) -> Vec<String> {
    let mut out = vec![];
    for word in s
        .split([',', '，', '、', '\n'])
        .map(|v| v.trim().to_lowercase())
        .filter(|s| !s.is_empty() && s.len() <= 120)
        .take(24)
    {
        if !out.contains(&word) {
            out.push(word)
        }
    }
    out
}
fn minutes(now: LocalTime) -> i32 {
    (now.hour() * 60 + now.minute()) as i32
}
fn clock(m: i32) -> String {
    let m = m.rem_euclid(1440);
    format!("{:02}:{:02}", m / 60, m % 60)
}
fn median(mut n: Vec<i32>) -> i32 {
    n.sort();
    n[n.len() / 2]
}
fn learn(times: impl Iterator<Item = LocalTime>, now: LocalTime, adjust: i32) -> Value {
    let mut days = BTreeMap::new();
    for t in times {
        if t > now || t < now - Duration::days(28) || t.offset() != now.offset() {
            continue;
        }
        let date = (t - Duration::hours(4)).date_naive();
        if date >= (now - Duration::hours(4)).date_naive() {
            continue;
        }
        let m = (minutes(t) - 240).rem_euclid(1440) + 240;
        let (first, last) = days.entry(date).or_insert((m, m));
        *first = m.min(*first);
        *last = m.max(*last);
    }
    let mut result = json!({});
    for weekend in [false, true] {
        let group = if weekend { "weekend" } else { "weekday" };
        let rows: Vec<_> = days
            .iter()
            .filter(|(date, (a, b))| {
                (date.weekday().number_from_monday() > 5) == weekend && b - a >= 240
            })
            .collect();
        result[group] = json!({"days":rows.len()});
        if rows.len() < 3 {
            continue;
        }
        let start = median(rows.iter().map(|(_, v)| v.0).collect()) - 30 + adjust;
        let end = median(rows.iter().map(|(_, v)| v.1).collect()) + 45 + adjust;
        if end - start >= 1200 {
            continue;
        }
        result[group]["wake"] = json!(clock(start));
        result[group]["rest"] = json!(clock(end));
    }
    result
}
fn schedule(db: &Connection, session: &str, now: LocalTime, adjust: i32) -> Reply {
    let mut q=db.prepare("SELECT ts FROM transcript WHERE session=?1 AND role='user' AND ts>=?2 ORDER BY seq DESC LIMIT 20000").map_err(|_|ERR)?;
    let rows = q
        .query_map(
            params![session, (now - Duration::days(29)).date_naive().to_string()],
            |r| r.get::<_, String>(0),
        )
        .map_err(|_| ERR)?;
    let times = rows.filter_map(|s| s.ok()?.parse::<LocalTime>().ok());
    Ok(learn(times, now, adjust))
}
fn group(t: LocalTime) -> &'static str {
    if t.weekday().number_from_monday() > 5 {
        "weekend"
    } else {
        "weekday"
    }
}
fn rest_due(schedule: &Value, now: LocalTime) -> Option<bool> {
    let today = &schedule[group(now)];
    let time = clock(minutes(now));
    let yesterday = &schedule[group(now - Duration::days(1))];
    let wake = today["wake"].as_str().or_else(|| {
        yesterday["wake"]
            .as_str()
            .filter(|wake| time.as_str() < *wake)
    })?;
    let night = if time.as_str() < wake {
        now - Duration::days(1)
    } else {
        now
    };
    let rest = schedule[group(night)]["rest"].as_str()?;
    Some(if time.as_str() < wake {
        rest >= "04:00" || time.as_str() >= rest
    } else {
        rest >= "04:00" && time.as_str() >= rest
    })
}
fn relation_id(kind: &str, label: &str) -> String {
    crate::life::text_key(&format!("{kind}/{}", label.trim()))
}
fn valid(r: &Value, v: &Visibility) -> bool {
    v.line(&r.to_string())
        && r["proof"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|p| !v.hidden_messages.contains(p["id"].as_str().unwrap_or("")))
}
fn reviewable(row: &Value) -> bool {
    row["active"] == true || row["kind"] == "nickname"
        || row["proof"].as_array().is_some_and(|p| p.len() >= 2)
}
impl Daily {
    fn relate(&mut self, a: &Value, proof: Option<Value>) -> Result<(), &'static str> {
        let kind = a["kind"].as_str().ok_or(BAD)?;
        let label = a["label"].as_str().unwrap_or("").trim();
        let scene = a["scene"].as_str().unwrap_or("").trim();
        let perspective = a["perspective"].as_str().unwrap_or("").trim();
        if !matches!(kind, "nickname" | "joke" | "habit" | "shared" | "topic" | "opinion")
            || (kind == "opinion") == perspective.is_empty()
            || perspective.chars().count() > 160
            || [label, scene, perspective].iter().any(|s| s.chars().any(char::is_control))
            || label.is_empty()
            || label.chars().count() > 80
            || scene.chars().count() > 100
        {
            return Err(BAD);
        }
        let id = relation_id(kind, label);
        let manual = proof.is_none();
        if !manual && self.stopped.contains(&id) {
            return Ok(());
        }
        if manual {
            self.stopped.retain(|s| s != &id);
        }
        if let Some(row) = self.relations.iter_mut().find(|v| v["id"] == id) {
            if let Some(p) = proof {
                // Manual entries have no chat provenance. Never overwrite a reviewed interpretation.
                if row["proof"].as_array().is_some_and(|v| !v.is_empty())
                    && (kind != "opinion" || row["perspective"] == perspective)
                    && !row["proof"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|x| x["day"] == p["day"] || x["id"] == p["id"])
                {
                    let list = row["proof"].as_array_mut().unwrap();
                    if list.len() < 12 {
                        list.push(p)
                    }
                }
                return Ok(());
            }
        }
        if manual && kind == "nickname" {
            for v in &self.relations {
                if v["kind"] == "nickname" && v["scene"] == scene && v["id"] != id {
                    self.stopped.push(v["id"].as_str().unwrap().to_owned());
                }
            }
            self.relations
                .retain(|v| v["kind"] != "nickname" || v["scene"] != scene);
        }
        self.relations.retain(|v| v["id"] != id);
        if self.relations.len() >= 80 {
            return Err("relation_limit");
        }
        self.relations.push(json!({"id":id,"kind":kind,"label":label,"scene":scene,"perspective":perspective,"active":manual,"edited":manual,"proof":proof.into_iter().collect::<Vec<_>>()}));
        Ok(())
    }
    fn matching(&self, post: &Value) -> bool {
        let text = format!("{} {}", post["title"], post["excerpt"]).to_lowercase();
        self.capture
            && self.hosts.iter().any(|h| post["host"] == *h)
            && self.interests.iter().any(|t| text.contains(t))
            && !self.muted.iter().any(|t| text.contains(t))
    }
    fn usable(&self, p: &Value, now: i64, v: &Visibility) -> bool {
        p["timeSec"]
            .as_i64()
            .is_some_and(|at| (0..=72 * 3600).contains(&(now - at)))
            && self.matching(p)
            && valid(p, v)
    }
    fn capture(&mut self, page: &Value, now: LocalTime, view: &Visibility) {
        if !self.capture || page["ok"] != true {
            return;
        }
        let Ok(mut url) = reqwest::Url::parse(page["url"].as_str().unwrap_or("")) else {
            return;
        };
        let Some(host) = url.domain().map(str::to_owned) else {
            return;
        };
        if url.scheme() != "https"
            || !self.hosts.contains(&host)
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return;
        }
        url.set_fragment(None);
        let clean_path = url.path().trim_end_matches('/').to_owned();
        url.set_path(&clean_path);
        let args: Vec<_> = url
            .query_pairs()
            .filter(|(k, v)| {
                matches!(
                    k.as_ref(),
                    "id" | "p" | "post" | "post_id" | "article_id" | "tid" | "v"
                ) && v.len() <= 64
                    && v.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        url.set_query(None);
        if !args.is_empty() {
            let mut pairs = args;
            pairs.sort();
            url.query_pairs_mut().extend_pairs(pairs);
        }
        let path = url.path().trim_end_matches('/');
        if (path.is_empty() && url.query().is_none())
            || url.as_str().len() > 500
            || path.split('/').any(|p| {
                matches!(
                    p,
                    "account" | "settings" | "login" | "messages" | "inbox" | "auth" | "private"
                )
            })
        {
            return;
        }
        let key = format!("post:{}", crate::life::text_key(url.as_str()));
        if self.posts.iter().any(|p| p["key"] == key) || self.stopped.contains(&key) {
            return;
        }
        let title = page["title"]
            .as_str()
            .unwrap_or("")
            .trim()
            .chars()
            .take(100)
            .collect::<String>();
        let excerpt = page["article"]
            .as_str()
            .unwrap_or("")
            .trim()
            .chars()
            .take(300)
            .collect::<String>();
        if title.is_empty() || excerpt.chars().count() < 12 {
            return;
        }
        let post = json!({"subscription":page["subscription"]==true,"id":key,"key":key,"kind":"post","title":title,"excerpt":excerpt,"host":host,"url":url.as_str(),"time":now.to_rfc3339(),"timeSec":now.timestamp(),"speaker":"external"});
        if self.usable(&post, now.timestamp(), view) {
            self.posts.insert(0, post);
            self.posts.truncate(40);
        }
    }
}
impl Dialogues {
    pub fn daily(
        &mut self,
        session: &str,
        a: &Value,
        now: LocalTime,
        view: &Visibility,
        browser: bool,
    ) -> Reply {
        crate::dialogue::check_session(session)?;
        let op = a["op"].as_str().unwrap_or("get");
        let id = a["id"].as_str().unwrap_or("");
        if !matches!(op, "get" | "tick") {
            edit(&self.0, session, |d| {
                match op {
                    "schedule" => {
                        d.auto = a["auto"].as_bool().ok_or(BAD)?;
                        d.adjust = a["adjust"].as_i64().unwrap_or(0).clamp(-120, 120) as i32;
                        d.declined = None;
                    }
                    "decline" => {
                        d.auto = false;
                        d.declined = Some(now.date_naive().to_string());
                    }
                    "sources" => {
                        let capture = a["capture"].as_bool().ok_or(BAD)?;
                        let hosts = words(a["hosts"].as_str().unwrap_or(""));
                        let interests = words(a["interests"].as_str().unwrap_or(""));
                        if capture
                            && (!browser
                                || hosts.is_empty()
                                || interests.is_empty()
                                || hosts.iter().any(|s| {
                                    !s.contains('.')
                                        || s.ends_with(".local")
                                        || s.contains("..")
                                        || !s.chars().all(|c| {
                                            c.is_ascii_alphanumeric() || c == '.' || c == '-'
                                        })
                                }))
                        {
                            return Err("check_sources");
                        }
                        d.capture = capture;
                        d.hosts = hosts;
                        d.interests = interests;
                        d.muted = words(a["muted"].as_str().unwrap_or(""));
                    }
                    "remove" | "dislike" => {
                        let post = d.posts.iter().find(|p| p["key"] == id).ok_or(BAD)?;
                        if op == "dislike" {
                            let text =
                                format!("{} {}", post["title"], post["excerpt"]).to_lowercase();
                            for term in &d.interests {
                                if text.contains(term) && !d.muted.contains(term) {
                                    d.muted.push(term.clone())
                                }
                            }
                        }
                        d.stopped.push(id.into());
                        d.posts.retain(|p| p["key"] != id);
                    }
                    "add" => d.relate(a, None)?,
                    "correct" => {
                        let old = d.relations.iter().find(|r| r["id"] == id && valid(r,view)).ok_or(BAD)?;
                        if old["kind"] != a["kind"] { return Err(BAD); }
                        let replacement = relation_id(a["kind"].as_str().ok_or(BAD)?, a["label"].as_str().ok_or(BAD)?);
                        if replacement != id && d.relations.iter().any(|r| r["id"] == replacement) {
                            return Err("relation_exists");
                        }
                        d.relations.retain(|r| r["id"] != id);
                        d.stopped.push(id.to_owned());
                        d.relate(a,None)?;
                    }
                    "stop" => {
                        if !d.relations.iter().any(|v| v["id"] == id) {
                            return Err(BAD);
                        }
                        d.relations.retain(|v| v["id"] != id);
                        d.stopped.push(id.to_owned());
                    }
                    "accept" => {
                        let r = d
                            .relations
                            .iter()
                            .find(|v| v["id"] == id && valid(v, view) && reviewable(v))
                            .ok_or(BAD)?
                            .clone();
                        if r["kind"] == "nickname" {
                            for x in &mut d.relations {
                                if x["kind"] == "nickname" && x["scene"] == r["scene"] {
                                    x["active"] = json!(false)
                                }
                            }
                        }
                        let row = d.relations.iter_mut().find(|v| v["id"] == id).unwrap();
                        row["active"] = json!(true);
                    }
                    _ => return Err(BAD),
                }
                let posts = std::mem::take(&mut d.posts);
                d.posts = posts
                    .into_iter()
                    .filter(|p| d.usable(p, now.timestamp(), view))
                    .collect();
                Ok(())
            })?;
        }
        let mut d = load(&self.0, session)?;
        let mut policy = self.sync_bed(now)?;
        if op == "tick" && !d.auto && !policy.scheduled_rest {
            return Ok(json!({"sleeping":policy.sleeping}));
        }
        let advice = schedule(&self.0, session, now, d.adjust)?;
        if matches!(op, "tick" | "decline" | "schedule") && policy.session == session {
            let due = !policy.in_bed() && d.auto && rest_due(&advice, now) == Some(true);
            let recent:bool=self.0.query_row("SELECT EXISTS(SELECT 1 FROM routine WHERE session=?1 AND kind='chat' AND ended>?2)",params![session,now.timestamp()-1800],|r|r.get(0)).map_err(|_|ERR)?;
            let enter =
                due && !policy.sleeping && !recent && now.timestamp() >= policy.manual_until;
            if enter || (!due && policy.scheduled_rest) {
                policy = self.update_policy(|p| {
                    if !due && p.scheduled_rest {
                        p.sleeping = false;
                        p.scheduled_rest = false;
                    } else if enter && !p.sleeping && now.timestamp() >= p.manual_until {
                        p.sleeping = true;
                        p.scheduled_rest = true;
                    }
                    Ok(())
                })?;
            }
        }
        if op == "tick" {
            return Ok(json!({"sleeping":policy.sleeping}));
        }
        d.relations.retain(|v| valid(v, view) && reviewable(v));
        let posts = std::mem::take(&mut d.posts);
        d.posts = posts
            .into_iter()
            .filter(|p| d.usable(p, now.timestamp(), view))
            .collect();
        d.stopped.clear();
        Ok(
            json!({"preferences":d,"advice":advice,"sleeping":policy.sleeping,"scheduled":policy.scheduled_rest,"manualUntil":policy.manual_until,"browser":browser}),
        )
    }
    pub fn purge_subscriptions(&self,session:&str)->Result<(),&'static str>{
        edit(&self.0,session,|d|{d.posts.retain(|p|p["subscription"]!=true);Ok(())})
    }
    pub fn observe_post(&self, session: &str, page: &Value, now: LocalTime, view: &Visibility) {
        if load(&self.0, session).is_ok_and(|d| d.capture) {
            let _ = edit(&self.0, session, |d| {
                d.capture(page, now, view);
                Ok(())
            });
        }
    }
    pub fn propose(&self, session: &str, a: &Value, msg: &Value, view: &Visibility) -> Reply {
        let label = a["label"].as_str().unwrap_or("").trim();
        let text = msg["text"].as_str().ok_or(BAD)?;
        if msg["role"] != "user" || msg["source"] != "aka"
            || !msg["id"].as_str().is_some_and(|id| id.starts_with("aka:") && id.len()>6)
            || !text.contains(label)
            || !view.line(text)
            || !view.line(&a.to_string())
            || view
                .hidden_messages
                .contains(msg["id"].as_str().unwrap_or(""))
        {
            return Err("missing_source");
        }
        let time = msg["ts"].as_str().and_then(|s| s.parse::<LocalTime>().ok()).ok_or(BAD)?;
        if !crate::companion::State::load(self, session, time)?.config.learning {
            return Err("learning_disabled");
        }
        let (before, after) = text.split_once(label).ok_or(BAD)?;
        let start = before.char_indices().rev().nth(35).map_or(0, |(i,_)| i);
        let excerpt = format!("{}{}{}", &before[start..], label, after.chars().take(36).collect::<String>());
        let proof = json!({"day":time.date_naive().to_string(),"id":msg["id"],"quote":excerpt});
        edit(&self.0, session, |d| d.relate(a, Some(proof)))?;
        Ok(json!({"candidateOnly":true}))
    }
    pub fn enrich(
        &self,
        session: &str,
        data: &mut Value,
        now: LocalTime,
        view: &Visibility,
        browser: bool,
    ) -> Result<(), &'static str> {
        let d = load(&self.0, session)?;
        let active: Vec<_> = d
            .relations
            .iter()
            .filter(|v| v["active"] == true && valid(v, view))
            .take(32)
            .map(|v| {
                let days = v["proof"].as_array().map_or(0, Vec::len);
                json!({"kind":v["kind"],"label":v["label"],"scene":v["scene"],
                    "perspective":v["perspective"],"userDays":days,
                    "basis":if days == 0 {"manual"} else if days >= 3 {"recurring"} else {"confirmed"}})
            })
            .collect();
        data.as_object_mut().ok_or(BAD)?.remove("sharedPreferences");
        if !active.is_empty() {
            data["sharedPreferences"] = json!(active)
        }
        if browser && d.capture && data["backgroundPolicy"]["sharing"] == true {
            let seen = self.shared_keys(session)?;
            if let Some(rows) = data["shareSources"].as_array_mut() {
                rows.extend(
                    d.posts
                        .iter()
                        .filter(|p| {
                            d.usable(p, now.timestamp(), view)
                                && !seen.iter().any(|k| p["key"] == *k)
                        })
                        .take(4)
                        .cloned(),
                )
            }
        }
        Ok(())
    }
    pub fn share_keywords(&self,session:&str)->Result<(Vec<String>,Vec<String>),&'static str>{
        let d=load(&self.0,session)?;
        Ok((d.interests,d.muted))
    }
    pub fn post_live(&self, session: &str, e: &Value, now: LocalTime, v: &Visibility) -> bool {
        load(&self.0, session).is_ok_and(|d| {
            d.posts.iter().any(|p| {
                p["key"] == e["key"]
                    && p["excerpt"] == e["excerpt"]
                    && p["url"] == e["url"]
                    && d.usable(p, now.timestamp(), v)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn time(day: u32, hour: u32) -> LocalTime {
        format!("2026-12-{day:02}T{hour:02}:00:00+08:00")
            .parse()
            .unwrap()
    }
    #[test]
    fn separates_weekends_ignores_gaps_outliers_and_other_timezones() {
        let now = time(19, 14);
        let mut days = vec![];
        for day in 5..19 {
            let weekend = group(time(day, 8)) == "weekend";
            days.push(time(day, if weekend { 10 } else { 8 }));
            days.push(time(
                day,
                if day == 14 {
                    23
                } else if weekend {
                    21
                } else {
                    19
                },
            ));
        }
        days.push(time(4, 6));
        days.push("2026-12-03T06:00:00-03:00".parse().unwrap());
        days.push("2026-12-03T22:00:00-03:00".parse().unwrap());
        let plan = learn(days.into_iter(), now, 0);
        assert_eq!(
            plan["weekday"],
            json!({"days":10,"wake":"07:30","rest":"19:45"})
        );
        assert_eq!(
            plan["weekend"],
            json!({"days":4,"wake":"09:30","rest":"21:45"})
        );
        assert_eq!(rest_due(&plan, time(19, 9)), Some(true));
        assert_eq!(rest_due(&plan, time(19, 10)), Some(false));
        assert_eq!(rest_due(&plan, time(19, 22)), Some(true));
        assert!(rest_due(&learn(std::iter::empty(), now, 0), now).is_none());
    }
    #[test]
    fn approved_schedule_never_reverses_manual_wake_or_manual_sleep() {
        let mut db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let v = Visibility::default();
        for day in [14, 15, 16, 17] {
            for hour in [8, 20] {
                db.capture_input(
                    "desktop",
                    &format!("m{day}-{hour}"),
                    &time(day, hour).to_rfc3339(),
                    "sample",
                    0,
                )
                .unwrap();
            }
        }
        let tick = json!({"op":"tick"});
        let at = time(18, 22);
        let run = |db: &mut Dialogues, a: &Value, t| {
            db.daily("desktop", a, t, &v, false).unwrap()["sleeping"].clone()
        };
        assert_eq!(run(&mut db, &tick, at), false);
        assert_eq!(
            run(
                &mut db,
                &json!({"op":"schedule","auto":true,"adjust":15}),
                at
            ),
            true
        );
        assert_eq!(run(&mut db, &tick, time(19, 1)), true);
        assert_eq!(run(&mut db, &tick, time(19, 8)), false);
        assert_eq!(run(&mut db, &tick, time(18, 11)), false);
        db.update_policy(|p| {
            p.manual_until = at.timestamp() + 3600;
            Ok(())
        })
        .unwrap();
        assert_eq!(run(&mut db, &tick, at), false);
        db.update_policy(|p| {
            p.sleeping = true;
            p.scheduled_rest = false;
            Ok(())
        })
        .unwrap();
        assert_eq!(run(&mut db, &json!({"op":"decline"}), at), true);
    }
    #[test]
    fn articles_are_opt_in_unique_revocable_and_expire() {
        let now = time(18, 18);
        let mut db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let v = Visibility::default();
        let page = json!({"ok":true,"title":"Night sky","article":"A comet is visible tonight.","url":"https://example.org/p/2?utm_source=test#comments"});
        let cfg = json!({"op":"sources","capture":true,"hosts":"example.org","interests":"comet"});
        db.observe_post("desktop", &page, now, &v);
        assert!(db.daily("desktop", &cfg, now, &v, false).is_err());
        assert_eq!(
            db.daily("desktop", &cfg, now, &v, true).unwrap()["preferences"]["posts"],
            json!([])
        );
        for url in [
            "https://elsewhere.example/p",
            "https://example.org/account",
            "https://example.org/p/2?ref=back",
            "https://example.org/p/2/",
        ] {
            let mut p = page.clone();
            p["url"] = json!(url);
            db.observe_post("desktop", &p, now, &v);
        }
        let a = db.daily("desktop", &Value::Null, now, &v, true).unwrap();
        let posts = a["preferences"]["posts"].as_array().unwrap();
        assert_eq!(posts.len(), 1);
        assert!(db.post_live("desktop", &posts[0], now, &v));
        assert!(!db.post_live("desktop", &posts[0], now + Duration::hours(73), &v));
        db.daily(
            "desktop",
            &json!({"op":"dislike","id":posts[0]["id"]}),
            now,
            &v,
            true,
        )
        .unwrap();
        assert!(!db.post_live("desktop", &posts[0], now, &v));
        db.observe_post("desktop", &page, now, &v);
        assert_eq!(
            db.daily("desktop", &Value::Null, now, &v, true).unwrap()["preferences"]["posts"],
            json!([])
        );
    }
    #[test]
    fn shared_habits_require_distinct_days_and_consent_and_lose_withdrawn_sources() {
        let mut db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let mut v = Visibility::default();
        let now = time(18, 18);
        let a = json!({"kind":"habit","label":"evening tea","scene":"dusk"});
        let add = |db: &Dialogues, day| {
            db.propose("desktop",&a,&json!({"role":"user","source":"aka","text":"evening tea","id":format!("aka:m{day}"),"ts":time(day,17).to_rfc3339()}),&Visibility::default()).unwrap()
        };
        let list = |db: &mut Dialogues, v: &Visibility| {
            db.daily("desktop", &Value::Null, now, v, false).unwrap()["preferences"]["relations"]
                .clone()
        };
        add(&db, 16);
        add(&db, 16);
        assert_eq!(list(&mut db, &v), json!([]));
        add(&db, 17);
        let row = list(&mut db, &v)[0].clone();
        assert_eq!(row["active"], false);
        db.daily(
            "desktop",
            &json!({"op":"accept","id":row["id"]}),
            now,
            &v,
            false,
        )
        .unwrap();
        let mut data = json!({});
        db.enrich("desktop", &mut data, now, &v, false).unwrap();
        assert_eq!(data["sharedPreferences"][0]["label"], a["label"]);
        v.hidden_messages.insert("aka:m16".to_owned());
        assert_eq!(list(&mut db, &v), json!([]));
        v.hidden_messages.clear();
        db.daily(
            "desktop",
            &json!({"op":"stop","id":row["id"]}),
            now,
            &v,
            false,
        )
        .unwrap();
        add(&db, 17);
        add(&db, 18);
        assert_eq!(list(&mut db, &v), json!([]));
    }

    fn direct(day: u32) -> Value {
        json!({"role":"user","source":"aka","id":format!("aka:d{day}"),
            "ts":time(day,17).to_rfc3339(),"text":format!("第{day}天我们在雨中散步，谈到了沿河的小路。")})
    }
    #[test]
    fn only_direct_user_days_can_support_an_interpretation() {
        let mut db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let v = Visibility::default();
        let now = time(18,18);
        let a = json!({"kind":"opinion","label":"雨中散步","scene":"雨天","perspective":"我更喜欢走河边。"});
        for (k, bad) in [("role","assistant"),("source","archive"),("id",""),("text","今天晴天")] {
            let mut m=direct(16);
            m[k]=json!(bad);
            assert!(db.propose("desktop",&a,&m,&v).is_err());
        }
        let mut off = crate::companion::State::load(&db,"desktop",now).unwrap();
        off.config.learning=false;
        off.save(&db,"desktop").unwrap();
        assert_eq!(db.propose("desktop",&a,&direct(16),&v),Err("learning_disabled"));
        off.config.learning=true;
        off.save(&db,"desktop").unwrap();
        db.propose("desktop",&a,&direct(16),&v).unwrap();
        let mut replay=direct(17);
        replay["id"]=direct(16)["id"].clone();
        db.propose("desktop",&a,&replay,&v).unwrap();
        let mut other=a.clone();
        other["perspective"]=json!("我喜欢山路。");
        db.propose("desktop",&other,&direct(17),&v).unwrap();
        let id=relation_id("opinion","雨中散步");
        let accept=json!({"op":"accept","id":id});
        assert!(db.daily("desktop",&accept,now,&v,false).is_err());
        db.propose("desktop",&a,&direct(17),&v).unwrap();
        let mut data=json!({});
        db.enrich("desktop",&mut data,now,&v,false).unwrap();
        assert!(data["sharedPreferences"].is_null());
        let result=db.daily("desktop",&accept,now,&v,false).unwrap();
        let row=&result["preferences"]["relations"][0];
        assert_eq!(row["proof"].as_array().unwrap().len(),2);
        assert_eq!(row["proof"][0]["quote"],direct(16)["text"]);
        assert_eq!(row["perspective"],a["perspective"]);
        db.propose("desktop",&a,&direct(18),&v).unwrap();
        db.enrich("desktop",&mut data,now,&v,false).unwrap();
        let r=&data["sharedPreferences"][0];
        assert_eq!(r["basis"],"recurring");
        assert_eq!(r["userDays"],3);
        assert_eq!(r["perspective"],a["perspective"]);
        assert!(!data.to_string().contains("第16天"));
        let mut hidden=Visibility::default();
        hidden.hidden_messages.insert("aka:d16".into());
        db.enrich("desktop",&mut data,now,&hidden,false).unwrap();
        assert!(data["sharedPreferences"].is_null());
    }
    #[test]
    fn shared_topics_survive_reopening_and_corrections_and_forgetting_win() {
        let root=tempfile::tempdir().unwrap();
        let path=root.path().join("dialogue.sqlite3");
        let v=Visibility::default();
        let now=time(18,18);
        let a=json!({"kind":"topic","label":"雨中散步","scene":"雨天"});
        let id=relation_id("topic","雨中散步");
        for day in [16,17] {
            let db=Dialogues::open(&path).unwrap();
            db.propose("desktop",&a,&direct(day),&v).unwrap();
        }
        let mut db=Dialogues::open(&path).unwrap();
        db.daily("desktop",&json!({"op":"accept","id":id}),now,&v,false).unwrap();
        drop(db);
        let mut db=Dialogues::open(&path).unwrap();
        let mut data=json!({});
        db.enrich("desktop",&mut data,now,&v,false).unwrap();
        assert_eq!(data["sharedPreferences"][0]["label"],a["label"]);
        db.enrich("other",&mut data,now,&v,false).unwrap();
        assert!(data["sharedPreferences"].is_null());
        let mut fix=json!({"op":"correct","id":id,"kind":"topic","label":""});
        assert!(db.daily("desktop",&fix,now,&v,false).is_err());
        fix["label"]=json!("河边散步");
        let r=db.daily("desktop",&fix,now,&v,false).unwrap();
        let row=&r["preferences"]["relations"][0];
        assert_eq!(row["label"],fix["label"]);
        assert_eq!(row["proof"],json!([]));
        db.daily("desktop",&json!({"op":"stop","id":row["id"]}),now,&v,false).unwrap();
        drop(db);
        let db=Dialogues::open(&path).unwrap();
        for day in [17,18] {
            db.propose("desktop",&a,&direct(day),&v).unwrap();
            let mut m=direct(day);
            m["text"]=fix["label"].clone();
            db.propose("desktop",&fix,&m,&v).unwrap();
        }
        assert!(load(&db.0,"desktop").unwrap().relations.is_empty());
    }
}
