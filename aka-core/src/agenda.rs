//! Local study bookmarks. Only offsets and content fingerprints persist, never a second copy of the source.
use crate::{
    autonomy::Policy, companion::State, frontier::FrontierState, journal::Visibility,
    notes::LocalTime, store::Store, Reply,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const CHUNK: usize = 1200;
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Agenda {
    marks: BTreeMap<String, Mark>,
    last: i64,
}
#[derive(Serialize, Deserialize, Default)]
struct Mark {
    end: usize,
    excerpt: Option<(usize, usize)>,
    filed: bool,
    at: i64,
}
struct Source {
    id: String,
    title: String,
    category: &'static str,
    text: String,
    rank: usize,
    focus: std::sync::Arc<std::collections::HashSet<String>>,
}
fn inventory(
    store: &mut Store,
    v: &Visibility,
    st: &State,
    browser: bool,
) -> Result<Vec<Source>, &'static str> {
    let mut out = Vec::new();
    let (rev, docs) = store
        .context_documents(None)?
        .ok_or("catalog_unavailable")?;
    let (current, frontier) = FrontierState::load(store)?;
    if rev != current {
        return Err("revision_conflict");
    }
    let focus = crate::mind::terms(
        &frontier
            .projects
            .iter()
            .filter(|p| {
                p.status == "active"
                    && !frontier.tombstones.contains(&p.id)
                    && v.line(&p.title)
                    && v.line(&p.next_step)
            })
            .map(|p| format!("{} {}", p.title, p.next_step))
            .collect::<Vec<_>>()
            .join(" "),
    );
    let focus = std::sync::Arc::new(focus);
    let mut add = |key: &str, title: &str, category, text: &str| {
        if !v.line(key) || !v.line(title) || text.trim().is_empty() || !v.line(text) {
            return;
        }
        let id = Sha256::digest(format!("{key}\0{text}").as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let sample: String = text.chars().take(CHUNK).collect();
        let rank = crate::mind::terms(&format!("{title} {sample}"))
            .intersection(&focus)
            .count();
        out.push(Source {
            id,
            title: title.chars().take(100).collect(),
            category,
            text: text.into(),
            rank,
            focus: focus.clone(),
        });
    };
    for d in docs {
        let k = &d.key;
        if k == "workspace/partner/game-glossary.md" {
            add(k, "游戏词典", "glossary", &d.text)
        } else if k.starts_with("workspace/notes/")
            && !k.contains("/.")
            && (k.ends_with(".txt") || k.ends_with(".md"))
        {
            add(k, k.rsplit('/').next().unwrap_or(k), "note", &d.text)
        }
    }
    for d in frontier
        .discoveries
        .iter()
        .filter(|d| !frontier.tombstones.contains(&d.id))
    {
        add(&d.id, &d.title, "discovery", &d.summary)
    }
    if browser && st.config.subscribe {
        for n in &st.notes {
            if !v.line(&n.to_string()) || !st.config.urls.iter().any(|url| n["url"] == *url) {
                continue;
            }
            if let (Some(key), Some(note)) = (n["key"].as_str(), n["note"]["note"].as_str()) {
                add(
                    key,
                    n["title"].as_str().unwrap_or("订阅笔记"),
                    "subscription",
                    note,
                )
            }
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.rank));
    Ok(out)
}
fn step(mark: Option<&Mark>, source: &Source) -> &'static str {
    match mark {
        None => "read",
        Some(m) if m.end < source.text.len() => "read",
        Some(m) if m.excerpt.is_none() => "study",
        Some(m) if !m.filed => "organize",
        _ => "done",
    }
}
fn excerpt(s: &Source) -> (usize, usize) {
    let mut best = (0, 0);
    let mut weight = 0;
    let mut pos = 0;
    for sentence in s
        .text
        .split_inclusive(['。', '！', '？', '\n', '.', '!', '?'])
    {
        let clean = sentence.trim().trim_start_matches('#').trim();
        let len = clean.chars().take(161).count();
        let score = if len == 0 {
            0
        } else if len <= 160 {
            len + 40
        } else {
            32
        };
        let hits = if s.focus.is_empty() || score == 0 {
            0
        } else {
            crate::mind::terms(&clean.chars().take(160).collect::<String>())
                .intersection(&s.focus)
                .count()
        };
        let score = score + hits * 201;
        if score > weight {
            weight = score;
            let start = pos + sentence.find(clean).unwrap_or(0);
            best = (
                start,
                start + clean.char_indices().nth(160).map_or(clean.len(), |p| p.0),
            );
        }
        pos += sentence.len();
    }
    if weight == 0 {
        (
            0,
            s.text.char_indices().nth(160).map_or(s.text.len(), |p| p.0),
        )
    } else {
        best
    }
}
impl Agenda {
    fn next<'a>(&self, items: &'a [Source]) -> Option<&'a Source> {
        items
            .iter()
            .filter(|s| step(self.marks.get(&s.id), s) != "done")
            .min_by_key(|s| (!self.marks.contains_key(&s.id), std::cmp::Reverse(s.rank)))
    }
    fn advance(&mut self, items: &[Source], t: i64) -> Option<&'static str> {
        if t <= self.last {
            return None;
        }
        self.marks
            .retain(|key, _| items.iter().any(|s| s.id == *key));
        let s = self.next(items)?;
        let mark = self.marks.entry(s.id.clone()).or_default();
        let event = match step(Some(mark), s) {
            "read" => {
                mark.end += s.text[mark.end..]
                    .char_indices()
                    .nth(CHUNK)
                    .map_or(s.text.len() - mark.end, |p| p.0);
                "localRead"
            }
            "study" => {
                mark.excerpt = Some(excerpt(s));
                "localStudy"
            }
            "organize" => {
                mark.filed = true;
                "localFile"
            }
            _ => return None,
        };
        mark.at = t;
        self.last = t;
        Some(event)
    }
    fn describe(&self, items: &[Source], host: bool) -> Value {
        let mut filed = vec![];
        let mut next = Value::Null;
        if let Some(s) = self.next(items) {
            let mark = self.marks.get(&s.id);
            let end = mark.map_or(0, |m| m.end);
            next = json!({"step":step(mark,s),"read":s.text[..end].chars().count(),"total":s.text.chars().count(),"at":mark.map(|m|m.at)});
            if host {
                if let Some((a, b)) = mark.and_then(|m| m.excerpt) {
                    next["quote"] = json!(s.text.get(a..b))
                }
                next["title"] = json!(s.title);
                next["projectMatch"] = json!(s.rank > 0);
            }
        }
        for s in items {
            if let Some(m) = self.marks.get(&s.id).filter(|m| m.filed) {
                if let Some((a, b)) = m.excerpt {
                    if let Some(quote) = s.text.get(a..b) {
                        filed.push(
                            json!({"title":s.title,"quote":quote,"kind":s.category,"at":m.at}),
                        );
                    }
                }
            }
        }
        let mut out = json!({"next":next,"organized":filed.len(),"total":items.len()});
        if host {
            filed.sort_by_key(|r| std::cmp::Reverse(r["at"].as_i64()));
            out["index"] = json!(filed.into_iter().take(30).collect::<Vec<_>>());
        }
        out
    }
}
impl State {
    pub fn pending_study(&self, v: &Visibility) -> Option<Value> {
        if !self.config.subscribe || !self.config.learning || self.studied >= 2 {
            return None;
        }
        self.pages
            .iter()
            .rev()
            .find(|p| {
                p["note"].is_null()
                    && p["attempted"] != self.day
                    && v.line(&p.to_string())
                    && self.config.urls.iter().any(|u| p["url"] == *u)
            })
            .cloned()
    }
    pub fn agenda_view(
        &self,
        store: &mut Store,
        v: &Visibility,
        browser: bool,
        policy: &Policy,
        t: LocalTime,
        session: &str,
    ) -> Reply {
        let items = inventory(store, v, self, browser)?;
        let mut out = self.agenda.describe(&items, true);
        out["lastStep"] = json!(self.log.iter().find(|l| matches!(
            l["kind"].as_str(),
            Some("localRead" | "localStudy" | "localFile" | "read" | "study")
        )));
        out["state"] = json!(if policy.session != session || policy.seconds == 0 {
            "off"
        } else if policy.sleeping {
            "rest"
        } else if policy.blocked(t) {
            "quiet"
        } else if !self.config.learning {
            "disabled"
        } else if policy.budget_exhausted(t)
            || self.calls >= self.config.calls
            || self.tokens >= self.config.tokens
        {
            "budget"
        } else {
            "ready"
        });
        if browser && self.config.subscribe {
            out["idleOnly"] = json!(self.config.only_idle);
            out["queued"] = json!(self.reading_queue.len());
            out["pending"] = json!(self
                .pages
                .iter()
                .filter(|p| p["note"].is_null() && v.line(&p.to_string()))
                .count());
        }
        Ok(out)
    }
    pub fn work(
        &mut self,
        store: &mut Store,
        v: &Visibility,
        browser: bool,
        policy: &Policy,
        t: LocalTime,
        session: &str,
    ) -> Reply {
        if policy.session != session
            || policy.blocked(t)
            || !self.config.learning
            || self.calls >= self.config.calls
            || self.tokens >= self.config.tokens
        {
            return Ok(Value::Null);
        }
        let items = inventory(store, v, self, browser)?;
        let event = self.agenda.advance(&items, t.timestamp());
        if let Some(kind) = event {
            self.record(t, kind, "")
        }
        let mut out = self.agenda.describe(&items, false);
        out["completedStep"] = json!(event);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dialogue::Dialogues, life::BootObservation, store::Document};
    fn time(day: i64) -> LocalTime {
        "2026-02-27T14:00:00+08:00".parse::<LocalTime>().unwrap() + chrono::Duration::days(day)
    }
    fn enabled() -> Policy {
        let mut p = Policy::default();
        p.configure(serde_json::from_value(json!({"session":"desktop","seconds":60})).unwrap())
            .unwrap();
        p
    }
    fn seed(store: &mut Store, body: &str) {
        store
            .write(
                store.revision().unwrap(),
                vec![Document {
                    key: "workspace/notes/sample.md".into(),
                    text: body.into(),
                }],
            )
            .unwrap();
    }
    #[test]
    fn restart_after_offline_days_resumes_one_chunk_without_backfill() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dialogue.sqlite3");
        let p = enabled();
        let v = Visibility::default();
        let db = Dialogues::open(&path).unwrap();
        let mut store = Store::open(&dir.path().join("aka.sqlite3")).unwrap();
        let original = format!("{}。安静的海岸。", "海".repeat(1201));
        seed(&mut store, &original);
        let mut st = State::load(&db, "desktop", time(0)).unwrap();
        let info = st
            .work(&mut store, &v, false, &p, time(0), "desktop")
            .unwrap();
        assert_eq!(info["next"]["read"], 1200);
        assert!(!info.to_string().contains("海岸"));
        st.save(&db, "desktop").unwrap();
        db.observe_life(time(0).timestamp()).unwrap();
        drop(db);
        let db = Dialogues::open(&path).unwrap();
        let boot = BootObservation::open(&db, time(9).timestamp()).unwrap();
        assert!(!boot.observed_idle(time(9).timestamp() - 1, time(9).timestamp()));
        assert_eq!(
            boot.facts(&db, "desktop").unwrap()["unobservedSecondsBeforeOpen"],
            9 * 86400
        );
        let mut st = State::load(&db, "desktop", time(9)).unwrap();
        assert_eq!(st.log.len(), 1);
        assert_eq!(
            st.agenda_view(&mut store, &v, false, &p, time(9), "desktop")
                .unwrap()["next"]["read"],
            1200
        );
        assert_eq!(
            st.work(&mut store, &v, false, &p, time(9), "desktop")
                .unwrap()["next"]["step"],
            "study"
        );
        assert_eq!(
            st.work(&mut store, &v, false, &p, time(9), "desktop")
                .unwrap()["completedStep"],
            Value::Null
        );
        assert_eq!(
            st.work(&mut store, &v, false, &p, time(10), "desktop")
                .unwrap()["next"]["step"],
            "organize"
        );
        st.save(&db, "desktop").unwrap();
        let mut st = State::load(&db, "desktop", time(11)).unwrap();
        assert_eq!(
            st.work(&mut store, &v, false, &p, time(11), "desktop")
                .unwrap()["organized"],
            1
        );
        let status = st
            .agenda_view(&mut store, &v, false, &p, time(11), "desktop")
            .unwrap();
        assert_eq!(status["index"][0]["quote"], "安静的海岸。");
        assert_eq!(st.log.len(), 4);
        assert!(!serde_json::to_string(&st).unwrap().contains("安静的海岸"));
        assert_eq!(
            store
                .get_document("workspace/notes/sample.md")
                .unwrap()
                .1
                .unwrap(),
            original
        );
        assert_eq!(State::load(&db, "other", time(11)).unwrap().agenda.last, 0);
        let mut hidden = Visibility::default();
        hidden.blocked.insert("海岸".into());
        assert_eq!(
            st.agenda_view(&mut store, &hidden, false, &p, time(11), "desktop")
                .unwrap()["total"],
            0
        );
        seed(&mut store, "revised");
        let changed = st
            .agenda_view(&mut store, &v, false, &p, time(11), "desktop")
            .unwrap();
        assert_eq!(changed["organized"], 0);
        assert_eq!(changed["next"]["read"], 0);
    }
    #[test]
    fn active_project_selects_related_source_and_grounded_sentence() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("test")).unwrap();
        seed(
            &mut store,
            "A much longer but unrelated introduction.\nAperture controls light.",
        );
        store
            .write(
                store.revision().unwrap(),
                vec![Document {
                    key: "workspace/notes/aaa.md".into(),
                    text: "weather".into(),
                }],
            )
            .unwrap();
        let (rev, mut frontier) = FrontierState::load(&store).unwrap();
        frontier
            .upsert_project(
                None,
                "Camera",
                "photography",
                "active",
                None,
                Some("aperture".into()),
                None,
                None,
                time(0),
            )
            .unwrap();
        frontier.commit(&mut store, rev).unwrap();
        let v = Visibility::default();
        let mut st = State::default();
        let p = enabled();
        let next = st
            .agenda_view(&mut store, &v, false, &p, time(0), "desktop")
            .unwrap();
        assert_eq!(next["next"]["title"], "sample.md");
        for day in 0..3 {
            st.work(&mut store, &v, false, &p, time(day), "desktop")
                .unwrap();
        }
        let view = st
            .agenda_view(&mut store, &v, false, &p, time(3), "desktop")
            .unwrap();
        assert_eq!(view["index"][0]["quote"], "Aperture controls light.");
        assert_eq!(view["next"]["title"], "aaa.md");
        assert_eq!(
            FrontierState::load(&store).unwrap().1.projects[0].status,
            "active"
        );
    }
    #[test]
    fn scheduled_rest_manual_sleep_quiet_and_learning_opt_out_hold_progress() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("test")).unwrap();
        seed(&mut store, "a line");
        let v = Visibility::default();
        let mut st = State::default();
        let mut p = enabled();
        for k in 0..6 {
            p.sleeping = k == 0 || k == 1;
            p.scheduled_rest = k == 0;
            st.config.learning = k != 2;
            st.config.calls = if k == 3 { 0 } else { 15 };
            p.seconds = if k == 4 { 0 } else { 60 };
            let t = if k == 5 {
                time(0) + chrono::Duration::hours(9)
            } else {
                time(0)
            };
            assert!(st
                .work(&mut store, &v, false, &p, t, "desktop")
                .unwrap()
                .is_null());
        }
        assert!(st.log.is_empty());
        assert_eq!(
            st.work(&mut store, &v, false, &p, time(1), "desktop")
                .unwrap()["completedStep"],
            "localRead"
        );
    }
    #[test]
    fn pending_authorized_pages_survive_midnight_but_expire_and_respect_revocation() {
        let db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let v = Visibility::default();
        let mut st = State::load(&db, "desktop", time(0)).unwrap();
        let url = "https://example.org/news";
        st.config.subscribe = true;
        st.config.urls.push(url.into());
        st.received(
            json!({"key":"example","article":"local fixture","url":url,"attempted":st.day}),
            time(0),
        );
        assert!(st.pending_study(&v).is_none());
        st.save(&db, "desktop").unwrap();
        let mut st = State::load(&db, "desktop", time(1)).unwrap();
        assert_eq!(st.pending_study(&v).unwrap()["key"], "example");
        st.config.urls.clear();
        assert!(st.pending_study(&v).is_none());
        assert!(State::load(&db, "desktop", time(5))
            .unwrap()
            .pending_study(&v)
            .is_none());
    }
}
