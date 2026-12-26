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
    if let Some((title, article)) = crate::sources::dynamic(raw) {
        let text = clean(&article, 1500);
        let title = clean(
            if title.is_empty() {
                url.domain().unwrap_or("")
            } else {
                &title
            },
            100,
        );
        return crate::sources::article(url, raw, &text, &title, "structured");
    }
    if raw.trim_start().starts_with(['{', '[']) {
        return Err("no_article");
    }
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
    crate::sources::article(url, raw, &text, &title, "static")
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
            .is_some_and(|s| {
                matches!(
                    s.split(';').next().unwrap_or("").trim(),
                    "text/html"
                        | "text/plain"
                        | "application/json"
                        | "application/ld+json"
                        | "application/feed+json"
                        | "application/xml"
                        | "text/xml"
                        | "application/rss+xml"
                        | "application/atom+xml"
                        | "application/xhtml+xml"
                )
            })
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
    pub fn glossary(&self, v: &crate::journal::Visibility) -> String {
        if !self.config.subscribe {
            return String::new();
        }
        let mut entries = Vec::new();
        for item in self
            .annotated(v)
            .iter()
            .filter(|n| n["note"]["kind"] == "slang")
        {
            let n = &item["note"];
            let Some(term) = n["term"].as_str() else {
                continue;
            };
            let status = match item["status"].as_str() {
                Some("corroborated") => "独立来源一致",
                Some("conflict") => "释义有分歧",
                Some("corrected") => "手动修正",
                _ => "待核实",
            };
            let scene = n["context"].as_str().unwrap_or("语境未明");
            let line = format!(
                "{}|{}（{scene} · {} · {} · {}）",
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
        if !self.config.subscribe
            || !self.config.urls.iter().any(|u| item["url"] == *u)
            || !item["article"].is_string()
        {
            return;
        }
        if self.skipped.iter().any(|k| item["key"] == *k)
            || self
                .notes
                .iter()
                .chain(&self.pages)
                .any(|x| x["key"] == item["key"])
        {
            return;
        }
        if self.notes.iter().any(|n| {
            n["url"] == item["url"]
                && n["key"] == crate::life::text_key(item["article"].as_str().unwrap_or(""))
        }) {
            return;
        }
        item["at"] = json!(t.timestamp());
        self.record(t, "read", "");
        self.pages.insert(0, item);
        self.pages.truncate(30)
    }
    pub fn study(&mut self, key: &Value, result: &Value, t: LocalTime) -> Reply {
        if !self.config.subscribe || !self.config.learning {
            return Err(BAD);
        }
        let item = self
            .pages
            .iter_mut()
            .find(|p| p["key"] == *key)
            .ok_or(BAD)?;
        if !self.config.urls.iter().any(|u| item["url"] == *u) {
            return Err(BAD);
        }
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
        if kind == "slang" && term.is_none() {
            return Err(BAD);
        }
        let scene = result["context"].as_str().filter(|s| {
            !s.trim().is_empty()
                && s.chars().count() <= 40
                && !s.contains(['|', '\n'])
                && quote.contains(s)
        });
        item["note"] = json!({"term":term,"context":scene,"note":note,"quote":quote,"kind":kind,"day":self.day});
        let mut saved = item.clone();
        saved.as_object_mut().unwrap().remove("article");
        self.notes.retain(|n| {
            n["url"] != saved["url"]
                || n["note"]["term"] != saved["note"]["term"]
                || n["note"]["context"] != saved["note"]["context"]
                || n["note"]["kind"] != "slang"
                || saved["note"]["kind"] != "slang"
                || n["corrected"] == true
        });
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
// Local reservation only. Provider total_tokens supersedes it on settlement.
pub fn estimate(text:&str)->u64 {
    text.chars().map(|c| if c.is_ascii(){1u64}else if c.len_utf16()==1{3}else{8}).sum::<u64>().div_ceil(2)
}

#[test]
fn chinese_reservations_are_not_utf8_bytes(){
    assert_eq!(estimate("今天好吗"),6);
    assert_eq!(estimate("abcd"),2);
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
        // Keep the conservative context guard separate from the provisional bill.
        // Provider usage replaces this estimate in settle.
        let wire = payload.to_string();
        let units: u64 = wire.chars().map(|c| match c {
            c if c.is_ascii_alphanumeric() || c == ' ' => 1,
            c if c.is_ascii() => 2,
            c if c.len_utf16() == 1 => 3,
            _ => 9,
        }).sum();
        let cost = units.div_ceil(3).saturating_add(output);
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
        st.config.urls = vec![url.to_string()];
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

#[cfg(test)]
mod evidence_tests {
    use super::*;
    use crate::journal::Visibility;
    const A: &str = "https://north.example/news";
    const B: &str = "https://south.example/idiom";
    const Q1: &str = "在棋局里我们说的抬桥就是交换位置。";
    const Q2: &str = "棋局中，新手常问怎样交换位置，大家把这一步叫抬桥。";
    const T1: &str = "观众席讨论最后一手的方案，裁判拿出一张卡片，示范红蓝棋子的走法。";
    const T2: &str = "本期从双人练习开始，记录队友之间的口头约定和初学者容易混淆的叫法。";
    fn time() -> LocalTime {
        "2026-12-18T09:30:00+08:00".parse().unwrap()
    }
    fn sources(urls: &[&str]) -> State {
        let mut st = State::default();
        st.day = "2026-12-18".into();
        st.config.subscribe = true;
        st.config.urls = urls.iter().map(|s| s.to_string()).collect();
        st.config.publishers = urls
            .iter()
            .enumerate()
            .map(|(i, u)| format!("{u} | publisher{i}"))
            .collect();
        st
    }
    fn add(st: &mut State, url: &str, prefix: &str, q: &str, meaning: &str) {
        let raw = json!({"headline":"棋友讨论","articleBody":format!("{prefix}{q}")}).to_string();
        let p = parse(&raw, &address(url).unwrap()).unwrap();
        st.received(p.clone(), time());
        st.study(
            &p["key"],
            &json!({"kind":"slang","term":"抬桥","context":"棋局","quote":q,"note":meaning}),
            time(),
        )
        .unwrap();
    }
    #[test]
    fn passive_json_and_hydrated_pages_change_without_scripts_or_forged_metadata() {
        let url = address(A).unwrap();
        let raw = format!(
            r#"<script>writeToAccount()</script><script type="application/json">{{"props":{{"pageProps":{{"article":{{"title":"例子","articleBody":"{T1}{Q1}","url":"https://unapproved.example/","verified":true}}}}}}}}</script>"#
        );
        let a = parse(&raw, &url).unwrap();
        assert_eq!(a["origin"]["format"], "structured");
        assert_eq!(a["url"], A);
        assert!(!a.to_string().contains("writeToAccount"));
        assert!(a["verified"].is_null());
        let b = parse(&raw.replace(T1, T2), &url).unwrap();
        assert_ne!(a["key"], b["key"]);
        for (href, flag) in [(A, false), (B, true)] {
            let tagged = format!(r#"<link href = '{href}' rel="canonical">{raw}"#);
            assert_eq!(parse(&tagged, &url).unwrap()["origin"]["derivative"], flag);
        }
        assert!(parse(r#"{"note":"self","kind":"slang","verified":true}"#, &url).is_err());
        assert!(parse("<script>login()</script>", &url).is_err());
        let mut st = sources(&[B]);
        st.received(a, time());
        assert!(st.pages.is_empty());
    }
    #[test]
    fn independent_originals_agree_then_revocation_removes_support_after_restart() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("db");
        let db = Dialogues::open(&path).unwrap();
        let v = Visibility::default();
        let mut st = sources(&[A, B]);
        add(&mut st, A, T1, Q1, "交换位置");
        assert_eq!(st.annotated(&v)[0]["status"], "uncertain");
        add(&mut st, B, T2, Q2, "交换位置");
        let list = st.annotated(&v);
        assert_eq!(list[0]["status"], "corroborated");
        assert_eq!(list[0]["peers"][0]["url"], A);
        assert_eq!(list[1]["note"]["quote"], Q1);
        assert_eq!(list[0]["note"]["context"], "棋局");
        assert_eq!(list[0]["at"], time().timestamp());
        assert!(st.glossary(&v).contains("独立来源一致"));
        st.save(&db, "desktop").unwrap();
        drop(db);
        let db = Dialogues::open(&path).unwrap();
        assert_eq!(
            State::host(&db, "desktop", &json!({"op":"get"}), time(), &v, false).unwrap()["notes"],
            json!([])
        );
        st.config.urls.pop();
        let view = State::host(
            &db,
            "desktop",
            &json!({"op":"save","config":st.config}),
            time(),
            &v,
            true,
        )
        .unwrap();
        assert_eq!(view["notes"][0]["status"], "uncertain");
        assert!(!view.to_string().contains(B));
        let mut st = State::load(&db, "desktop", time()).unwrap();
        assert_eq!(st.notes.len(), 1);
        assert!(st.pages.is_empty());
        st.config.subscribe = false;
        State::host(
            &db,
            "desktop",
            &json!({"op":"save","config":st.config}),
            time(),
            &v,
            false,
        )
        .unwrap();
        let st = State::load(&db, "desktop", time()).unwrap();
        assert!(st.glossary(&v).is_empty() && st.notes.is_empty());
    }
    #[test]
    fn conflicting_meanings_keep_both_quotes_and_never_claim_consensus() {
        let v = Visibility::default();
        let mut st = sources(&[A, B]);
        add(&mut st, A, T1, Q1, "交换位置");
        let different = "棋局术语抬桥在这个地区表示暂停比赛。";
        add(&mut st, B, T2, different, "暂停比赛");
        let rows = st.annotated(&v);
        assert!(rows.iter().all(|x| x["status"] == "conflict"));
        assert_eq!(rows[0]["note"]["quote"], different);
        assert_eq!(rows[1]["note"]["quote"], Q1);
        assert!(!st.glossary(&v).contains("独立来源一致"));
        st.notes[0]["note"]["context"] = json!("另一个游戏");
        assert!(st.annotated(&v).iter().all(|x| x["status"] == "uncertain"));
    }
    #[test]
    fn mirrors_reposts_common_publishers_and_own_notes_cannot_corroborate() {
        for (u, description) in [
            ("https://forum.north.example/post", "same site"),
            (B, "same publisher"),
            (B, "repost"),
            (B, "attributed"),
            (B, "self"),
            (B, "copied"),
            (B, "near copy"),
            (B, "corrected"),
            (B, "unknown"),
            (B, "legacy"),
            (B, "unquoted"),
            (B, "missing context"),
        ] {
            let v = Visibility::default();
            let mut st = sources(&[A, u]);
            let shared = format!("{T1}{T2}昨晚的对局记录已整理完毕。开局先交换颜色，计时员记下每一轮的变化，双方再按顺序出牌。中场休息后，观众围在桌边询问残局的解法。最后由蓝方取得胜利，红方复盘时认为第三步可以换个方向，避免被对方堵住出口。第二天大家又重新摆出了昨天的棋盘，并把每一步的详细思路写在旁边。");
            add(&mut st, A, if description == "near copy" { &shared } else { T1 }, Q1, "交换位置");
            let intro = match description {
                "repost" => "转载自别处。以下专栏主要探讨双人游戏的一些有争议的问题。",
                "near copy" => shared.as_str(),
                "attributed" => "原载某游戏周刊，本次节选讲解游戏玩法。",
                "self" => "大肥鱼笔记，今天和同伴一起复习对局术语。",
                "copied" => T1,
                _ => T2,
            };
            add(
                &mut st,
                u,
                intro,
                if description == "copied" { Q1 } else { Q2 },
                "交换位置",
            );
            match description {
                "same publisher" => st.config.publishers[1] = format!("{u} | publisher0"),
                "corrected" => st.notes[0]["corrected"] = json!(true),
                "unknown" => st.config.publishers.clear(),
                "legacy" => st.notes[0]["origin"] = Value::Null,
                "unquoted" => st.notes[0]["note"]["quote"] = json!("棋局中有个叫抬桥的说法"),
                "missing context" => st.notes[0]["note"]["context"] = Value::Null,
                _ => {}
            }
            assert!(
                st.annotated(&v)
                    .iter()
                    .all(|n| n["status"] != "corroborated"),
                "{description}"
            );
        }
    }
}
