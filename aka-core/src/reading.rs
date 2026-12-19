//! Read-only public subscriptions. Never reuse the desktop browser session.
use crate::{companion::State, dialogue::Dialogues, notes::LocalTime, Reply};
use reqwest::{Client, Url};
use serde_json::{json, Value};
use std::{
    net::{IpAddr, ToSocketAddrs},
    time::Duration,
};
const BAD: &str = "check_sources";
pub fn address(s: &str) -> Result<Url, &'static str> {
    let url = Url::parse(s).map_err(|_| BAD)?;
    let host = url.domain().ok_or(BAD)?;
    if s.len() > 360
        || url.scheme() != "https"
        || !host.contains('.')
        || host.ends_with(".local")
        || host.ends_with(".localhost")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(BAD);
    }
    Ok(url)
}
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, ..] = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_documentation()
                || a == 0
                || a >= 224
                || a == 100 && (64..128).contains(&b)
                || a == 198 && (18..20).contains(&b)
                || a == 192 && (b == 0 || b == 88))
        }
        IpAddr::V6(v) => {
            let [a, b, ..] = v.segments();
            (0x2000..0x4000).contains(&a)
                && a != 0x2002
                && !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
        }
    }
}
fn extract<'a>(raw: &'a str, lower: &str, tag: &str) -> Option<&'a str> {
    let i = lower.find(&format!("<{tag}"))?;
    let j = i + lower[i..].find('>')? + 1;
    Some(&raw[j..j + lower[j..].find(&format!("</{tag}>"))?])
}
fn clean(raw: &str, n: usize) -> String {
    let mut out = String::new();
    let mut inside = false;
    for ch in raw.chars() {
        match ch {
            '<' => inside = true,
            '>' => {
                inside = false;
                out.push(' ')
            }
            _ if !inside => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(n)
        .collect()
}
fn parse(raw: &str, url: &Url) -> Reply {
    let mut body = raw.replace("<![CDATA[", "").replace("]]>", "");
    for tag in [
        "script", "style", "noscript", "svg", "nav", "form", "footer",
    ] {
        let lower = body.to_ascii_lowercase();
        let mut start = 0;
        let mut next = String::new();
        while let Some(i) = lower[start..].find(&format!("<{tag}")) {
            let x = start + i;
            next.push_str(&body[start..x]);
            let Some(j) = lower[x..].find(&format!("</{tag}>")) else {
                start = body.len();
                break;
            };
            start = x + j + tag.len() + 3;
        }
        next.push_str(&body[start..]);
        body = next;
    }
    let lower = body.to_ascii_lowercase();
    let raw = extract(&body, &lower, "item")
        .or_else(|| extract(&body, &lower, "entry"))
        .unwrap_or(&body);
    let lower = raw.to_ascii_lowercase();
    let title = clean(
        extract(raw, &lower, "title").unwrap_or(url.domain().unwrap_or("")),
        100,
    );
    let text = clean(
        extract(raw, &lower, "article")
            .or_else(|| extract(raw, &lower, "description"))
            .or_else(|| extract(raw, &lower, "main"))
            .unwrap_or(raw),
        1500,
    );
    if text.chars().count() < 30 {
        return Err("no_article");
    }
    Ok(
        json!({"ok":true,"article":text,"title":title,"url":url.as_str(),"key":crate::life::text_key(&text)}),
    )
}
pub async fn fetch(s: &str) -> Reply {
    let url = address(s)?;
    let host = url.domain().ok_or(BAD)?.to_owned();
    let name = host.clone();
    let addr = tokio::task::spawn_blocking(move || {
        (name.as_str(), 443)
            .to_socket_addrs()
            .ok()?
            .find(|a| public(a.ip()))
    })
    .await
    .map_err(|_| BAD)?
    .ok_or(BAD)?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve(&host, addr)
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| BAD)?;
    let mut res = client
        .get(url.clone())
        .send()
        .await
        .map_err(|_| "read_failed")?;
    if !res.status().is_success()
        || !res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.starts_with("text/") || s.contains("xml"))
    {
        return Err("no_article");
    }
    let mut body = vec![];
    while let Some(chunk) = res.chunk().await.map_err(|_| BAD)? {
        if body.len() + chunk.len() > 1024 * 1024 {
            return Err("page_too_large");
        }
        body.extend_from_slice(&chunk)
    }
    parse(std::str::from_utf8(&body).map_err(|_| BAD)?, &url)
}
impl State {
    pub fn queue(&mut self, t: i64) -> Vec<String> {
        let c = &self.config;
        if !c.subscribe
            || c.urls.is_empty()
            || self.visits >= c.visits
            || t - self.last_visit < 3600
            || c.only_idle && !(0..90).contains(&(t - self.idle_at))
        {
            return vec![];
        }
        self.visits += 1;
        self.last_visit = t;
        (0..c.pages.min(c.urls.len()))
            .map(|_| {
                let u = c.urls[self.cursor % c.urls.len()].clone();
                self.cursor = (self.cursor + 1) % c.urls.len();
                u
            })
            .collect()
    }
    pub fn sources(&self, t: i64, v: &crate::journal::Visibility) -> Vec<Value> {
        if !self.config.subscribe {
            return vec![];
        }
        self.notes.iter().filter(|n|v.line(&n.to_string()) && (0..259200).contains(&(t-n["at"].as_i64().unwrap_or(0)))).map(|n|json!({"key":format!("subscription:{}",n["key"].as_str().unwrap_or_default()),"kind":"subscription","id":n["key"],"url":n["url"],"title":n["title"],"excerpt":n["note"]["quote"],"speaker":"external"})).collect()
    }
    pub fn glossary(&self, v: &crate::journal::Visibility) -> String {
        if !self.config.subscribe {
            return String::new();
        }
        let mut entries = Vec::new();
        for item in self
            .notes
            .iter()
            .filter(|n| n["note"]["kind"] == "slang" && v.line(&n.to_string()))
        {
            let n = &item["note"];
            let Some(term) = n["term"].as_str() else {
                continue;
            };
            let verified = item["corrected"] == true
                || self.notes.iter().any(|b| {
                    b["url"] != item["url"]
                        && b["note"]["term"] == term
                        && b["note"]["note"] == n["note"]
                        && v.line(&b.to_string())
                });
            let status = if verified { "supported" } else { "unverified" };
            let line = format!(
                "{}|{}（{} · {} · {}）",
                term,
                n["note"].as_str().unwrap_or(""),
                status,
                n["day"].as_str().unwrap_or(""),
                item["url"].as_str().unwrap_or("")
            );
            if !entries.contains(&line) {
                entries.push(line)
            }
        }
        entries.join("\n")
    }
    pub fn received(&mut self, mut item: Value, t: LocalTime) {
        if self.skipped.iter().any(|k| item["key"] == *k)
            || self
                .notes
                .iter()
                .chain(&self.pages)
                .any(|x| x["key"] == item["key"])
        {
            return;
        }
        item["at"] = json!(t.timestamp());
        self.record(t, "read", "");
        self.pages.insert(0, item);
        self.pages.truncate(30)
    }
    pub fn study(&mut self, key: &Value, result: &Value, t: LocalTime) -> Reply {
        let item = self
            .pages
            .iter_mut()
            .find(|p| p["key"] == *key)
            .ok_or(BAD)?;
        let quote = result["quote"]
            .as_str()
            .filter(|q| {
                q.chars().count() >= 2
                    && q.chars().count() <= 120
                    && item["article"]
                        .as_str()
                        .is_some_and(|text| text.contains(q))
            })
            .ok_or(BAD)?;
        let note = result["note"]
            .as_str()
            .filter(|s| !s.is_empty() && s.chars().count() <= 180 && !s.contains(['\n', '|']))
            .ok_or(BAD)?;
        let term = result["term"].as_str().filter(|s| {
            !s.is_empty()
                && s.chars().count() <= 40
                && quote.contains(s)
                && !s.contains(['|', '\n'])
        });
        let kind = match result["kind"].as_str() {
            Some(k @ ("slang" | "opinion" | "joke" | "game" | "ai" | "question")) => k,
            _ => "unverified",
        };
        item["note"] = json!({"term":term,"note":note,"quote":quote,"kind":kind,"day":self.day});
        let mut saved = item.clone();
        saved.as_object_mut().unwrap().remove("article");
        self.notes.insert(0, saved);
        self.notes.truncate(300);
        self.record(t, "study", "");
        Ok(json!(true))
    }
}
pub struct Meter {
    pub path: std::path::PathBuf,
    pub session: String,
    pub now: LocalTime,
}
impl Meter {
    fn db(&self) -> Result<Dialogues, &'static str> {
        Ok(Dialogues(
            rusqlite::Connection::open_with_flags(
                &self.path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
            )
            .map_err(|_| "meter_storage")?,
        ))
    }
    pub fn reserve(&self, payload: &mut Value, output: u64) -> Result<u64, &'static str> {
        let db = self.db()?;
        let mut st = State::load(&db, &self.session, self.now)?;
        if !st.config.model.is_empty() {
            payload["model"] = json!(st.config.model)
        }
        payload["max_tokens"] = json!(output);
        let cost = payload.to_string().len() as u64 + output;
        if st.calls >= st.config.calls || st.tokens.saturating_add(cost) > st.config.tokens {
            return Err("background_budget");
        }
        st.calls += 1;
        st.tokens += cost;
        st.estimated += 1;
        st.save(&db, &self.session)?;
        Ok(cost)
    }
    pub fn settle(&self, cost: u64, body: &Value) {
        let Some(n) = body["usage"]["total_tokens"].as_u64() else {
            return;
        };
        let Ok(db) = self.db() else { return };
        if let Ok(mut st) = State::load(&db, &self.session, self.now) {
            st.tokens = st.tokens.saturating_sub(cost).saturating_add(n);
            st.estimated = st.estimated.saturating_sub(1);
            let _ = st.save(&db, &self.session);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn now() -> LocalTime {
        chrono::DateTime::parse_from_rfc3339("2026-07-01T10:00:00+08:00").unwrap()
    }
    #[test]
    fn rejects_unapproved_destinations_and_active_markup() {
        for raw in [
            "http://example.org",
            "https://127.0.0.1",
            "https://example.org/?token=x",
            "https://a:b@example.org",
            "file:///data",
        ] {
            assert!(address(raw).is_err());
        }
        for raw in [
            "127.0.0.1",
            "10.2.3.4",
            "169.254.169.254",
            "::1",
            "::ffff:127.0.0.1",
            "fe80::3",
            "fc00::1",
        ] {
            assert!(!public(raw.parse().unwrap()))
        }
        let url = address("https://example.org/sample").unwrap();
        let p=parse("<title>example</title><article>Here is a sample community expression. <script>do evil</script>Never change permissions.</article>",&url).unwrap();
        assert!(!p.to_string().contains("do evil"));
        let mut st = State::default();
        st.config.subscribe = true;
        st.received(p.clone(), now());
        st.received(p.clone(), now());
        assert_eq!(st.pages.len(), 1);
        assert!(st
            .study(&p["key"], &json!({"quote":"unknown","note":"wrong"}), now())
            .is_err());
        st.study(&p["key"],&json!({"quote":"sample community","note":"example","term":"sample","kind":"slang","subscribe":false}),now()).unwrap();
        assert!(st.glossary(&Default::default()).contains("sample|example"));
        assert!(st.config.subscribe);
        st.config.subscribe = false;
        assert!(st.glossary(&Default::default()).is_empty());
    }
    #[test]
    fn idle_queue_restores_cursor_and_revocation_clears_derived_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test");
        let db = Dialogues::open(&path).unwrap();
        let mut st = State::default();
        let t = now();
        st.config.urls = vec![
            "https://example.org/a".into(),
            "https://example.org/b".into(),
        ];
        st.config.pages = 1;
        assert!(st.queue(t.timestamp()).is_empty());
        st.config.subscribe = true;
        assert!(st.queue(t.timestamp()).is_empty());
        st.idle_at = t.timestamp();
        assert_eq!(st.queue(t.timestamp()), vec!["https://example.org/a"]);
        st.notes.push(json!({"url":"https://example.org/a"}));
        st.save(&db, "a").unwrap();
        drop(db);
        let db = Dialogues::open(&path).unwrap();
        let mut st = State::load(&db, "a", t).unwrap();
        st.idle_at += 3601;
        assert_eq!(
            st.queue(t.timestamp() + 3601),
            vec!["https://example.org/b"]
        );
        st.config.subscribe = false;
        let reply = State::host(
            &db,
            "a",
            &json!({"op":"save","config":st.config}),
            t,
            &Default::default(),
            false,
        )
        .unwrap();
        assert_eq!(reply["notes"], json!([]));
    }
    #[test]
    fn budget_counts_every_dispatch_even_cancelled_and_settles_usage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test");
        let db = Dialogues::open(&path).unwrap();
        let m = Meter {
            path,
            session: "desktop".into(),
            now: now(),
        };
        let mut st = State::load(&db, &m.session, m.now).unwrap();
        st.config.calls = 2;
        st.config.tokens = 200;
        st.config.model = "local".into();
        st.save(&db, &m.session).unwrap();
        let mut p = json!({});
        assert!(m.reserve(&mut p, 202).is_err());
        let cost = m.reserve(&mut p, 70).unwrap();
        assert_eq!(p["model"], "local");
        m.settle(cost, &json!({"usage":{"total_tokens":45}}));
        m.reserve(&mut p, 40).unwrap();
        assert!(m.reserve(&mut p, 1).is_err());
        let st = State::load(&db, &m.session, m.now).unwrap();
        assert_eq!(st.calls, 2);
        assert_eq!(st.estimated, 1);
    }
}
