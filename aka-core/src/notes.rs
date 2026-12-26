//! A revision-local index over Memory text. Only indexed passages can be read back.
use crate::journal::Visibility;
use crate::mind::{bounded, terms};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub type LocalTime = DateTime<FixedOffset>;
const CHARS: usize = 420;
const LIMIT: usize = 10;

#[derive(Debug, Default, Deserialize, PartialEq, Eq, Hash, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    #[default]
    All,
    Log,
    Partner,
    Handoffs,
    Archive,
    Notes,
    Events,
    Desktop,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Search {
    pub query: String,
    pub scope: Scope,
    pub related_queries: Vec<String>,
    pub since: Option<String>,
    pub until: Option<String>,
}

pub struct Filter {
    pub scope: Scope,
    pub since: Option<NaiveDate>,
    pub until: Option<NaiveDate>,
    time: Option<NaiveTime>,
    phrases: Vec<(String, HashSet<String>)>,
    pub desktop: bool,
}

fn short_day(year: i32, month: u32, day: u32, today: NaiveDate) -> Option<NaiveDate> {
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    if date > today {
        NaiveDate::from_ymd_opt(year - 1, month, day)
    } else {
        Some(date)
    }
}

fn iso(text: &str) -> Option<NaiveDate> {
    text.match_indices('-').find_map(|(i, _)| {
        let s = text.get(i.checked_sub(4)?..i + 6)?;
        (s.as_bytes()[7] == b'-').then(|| s.parse().ok()).flatten()
    })
}

fn number_before(text: &str) -> Option<u32> {
    text.rsplit(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

fn number_after(text: &str) -> Option<u32> {
    text.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

fn date_in(text: &str, today: NaiveDate) -> Option<NaiveDate> {
    if let Some(d) = iso(text) {
        return Some(d);
    }
    if let Some((left, right)) = text.split_once('月') {
        let month = number_before(left)?;
        let day = number_after(right)?;
        if let Some((prefix, _)) = left.rsplit_once('年') {
            return NaiveDate::from_ymd_opt(number_before(prefix)? as i32, month, day);
        }
        return short_day(today.year(), month, day, today);
    }
    let lower = text.to_lowercase();
    if lower.contains("前天") || lower.contains("day before yesterday") {
        return today.pred_opt()?.pred_opt();
    }
    if ["昨天", "昨日", "昨儿", "昨晚", "yesterday"]
        .iter()
        .any(|w| lower.contains(w))
    {
        return today.pred_opt();
    }
    if ["今天", "今日", "today"].iter().any(|w| lower.contains(w)) {
        return Some(today);
    }
    None
}

fn clock(text: &str) -> Option<NaiveTime> {
    text.match_indices([':', '：', '点', '時', '时'])
        .find_map(|(i, sep)| {
            let h = number_before(&text[..i])?;
            let m = number_after(&text[i + sep.len()..])?;
            NaiveTime::from_hms_opt(h, m, 0)
        })
}

pub fn split_input(s: &str) -> (Option<&str>, &str) {
    if let Some((head, user)) = s.split_once('\n') {
        if head.starts_with("[空间与体感感知: ") && head.ends_with(']') && !user.trim().is_empty()
        {
            return (Some(head), user);
        }
    }
    (None, s)
}

impl Filter {
    pub fn new(search: &Search, now: LocalTime) -> Result<Self, &'static str> {
        let query = split_input(&search.query).1.trim();
        if query.len() > 16384 {
            return Err("invalid_text");
        }
        let date = |s: &str| s.parse::<NaiveDate>().map_err(|_| "invalid_date");
        let since = search.since.as_deref().map(date).transpose()?;
        let until = search.until.as_deref().map(date).transpose()?;
        if search.related_queries.len() > 3
            || search
                .related_queries
                .iter()
                .any(|s| s.len() > 512 || s.trim().is_empty())
            || matches!((since,until),(Some(a),Some(b)) if a>b)
        {
            return Err("invalid_search");
        }
        let day = if search.since.is_none() && search.until.is_none() {
            date_in(query, now.date_naive())
        } else {
            None
        };
        let desktop = search.scope == Scope::Desktop
            || [
                "屏幕",
                "前台窗口",
                "桌面状态",
                "全屏",
                "screen",
                "window",
                "desktop",
            ]
            .iter()
            .any(|w| query.to_lowercase().contains(w));
        let phrases = std::iter::once(query)
            .chain(search.related_queries.iter().map(|s| s.trim()))
            .filter(|q| !q.is_empty())
            .map(|q| {
                let mut keys = terms(q);
                if day.is_some() {
                    keys.retain(|k| !k.chars().any(|c| c.is_ascii_digit()));
                }
                if q.chars().count() > 2 {
                    keys.retain(|k| {
                        !matches!(
                            k.as_str(),
                            "什么"
                                | "昨天"
                                | "我们"
                                | "记得"
                                | "之前"
                                | "怎么"
                                | "了吗"
                                | "你还"
                                | "还记"
                                | "说过"
                                | "the"
                                | "what"
                                | "yesterday"
                                | "did"
                                | "you"
                                | "we"
                        )
                    });
                }
                (q.to_lowercase(), keys)
            })
            .collect();
        Ok(Self {
            scope: search.scope,
            since: since.or(day),
            until: until.or(day),
            time: clock(query),
            phrases,
            desktop,
        })
    }
    pub fn dated(&self) -> bool {
        self.since.is_some() || self.until.is_some()
    }
    pub fn contains(&self, date: Option<NaiveDate>) -> bool {
        !self.dated()
            || date.is_some_and(|d| {
                self.since.is_none_or(|s| d >= s) && self.until.is_none_or(|u| d <= u)
            })
    }
    pub fn empty(&self) -> bool {
        self.phrases.is_empty() && !self.dated()
    }
    pub fn exact(&self, text: &str) -> bool {
        self.phrases
            .first()
            .is_some_and(|(phrase, _)| text.trim().to_lowercase() == *phrase)
    }
    // A lone short token in a long question is weak evidence for unsolicited recall.
    // Explicit searches still use the full index.
    pub fn incidental(&self, index: &HashSet<String>) -> bool {
        if self.dated() || self.desktop || self.phrases.len() != 1 {
            return false;
        }
        let (phrase, keys) = &self.phrases[0];
        if phrase.chars().count() < 10 || keys.len() < 5 {
            return false;
        }
        let mut shared = keys.intersection(index);
        shared.next().is_some_and(|key| {
            (key.chars().count() <= 2 && !key.is_ascii()) || key.chars().all(|c| c.is_ascii_digit())
        })
            && shared.next().is_none()
    }

    pub fn score(&self, text: &str, index: &HashSet<String>) -> usize {
        self.phrases
            .iter()
            .map(|(phrase, keys)| {
                let exact = !keys.is_empty() && text.contains(phrase);
                let count = keys.intersection(index).count();
                count * 10 + if exact { 100 } else { 0 }
            })
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_days_use_the_local_calendar_across_years() {
        let now = DateTime::parse_from_rfc3339("2026-01-01T00:05:00+08:00").unwrap();
        let day = now.date_naive();
        for text in [
            "昨天",
            "昨日",
            "昨儿",
            "12月31日",
            "2025-12-31",
            "yesterday",
        ] {
            assert_eq!(date_in(text, day), day.pred_opt());
        }
        assert_eq!(date_in("前天", day), day.pred_opt().unwrap().pred_opt());
        assert_eq!(
            date_in("2024年2月29日", day),
            NaiveDate::from_ymd_opt(2024, 2, 29)
        );
        assert_eq!(
            clock("下午13点12分说过什么"),
            NaiveTime::from_hms_opt(13, 12, 0)
        );
    }

    #[test]
    fn only_the_envelope_is_removed_from_a_desktop_question() {
        assert_eq!(
            split_input("[空间与体感感知: 2D位置: 任务栏]\n用户输入\n下一行").1,
            "用户输入\n下一行"
        );
        assert_eq!(split_input("[备注]\n正文"), (None, "[备注]\n正文"));
    }
}

#[derive(Default)]
struct Meta {
    from: Option<i64>,
    until: Option<i64>,
    replaced: bool,
    importance: usize,
}

impl Meta {
    fn current(&self, now: i64) -> bool {
        !self.replaced && self.from.is_none_or(|v| v <= now) && self.until.is_none_or(|v| now < v)
    }
    fn parse(lines: &[&str]) -> Option<(Self, usize)> {
        let mut meta = Self::default();
        if lines.first() != Some(&"---") {
            return Some((meta, 0));
        }
        let end = lines[1..].iter().position(|l| l.trim() == "---")? + 1;
        for line in &lines[1..end] {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim().trim_matches(['\'', '"']);
            if value.is_empty() || value == "null" {
                continue;
            }
            let date = || {
                DateTime::parse_from_rfc3339(value)
                    .ok()
                    .map(|t| t.timestamp_millis())
            };
            match key.trim() {
                "valid_at" => meta.from = Some(date()?),
                "invalid_at" => meta.until = Some(date()?),
                "superseded_by" => meta.replaced = true,
                "importance" => {
                    meta.importance = (value.parse::<f64>().ok()?.clamp(0., 1.) * 8.) as usize
                }
                _ => (),
            }
        }
        Some((meta, end + 1))
    }
}

struct Passage {
    source_id: Option<String>,
    title: String,
    text: String,
    lower: String,
    keys: HashSet<String>,
    line: usize,
    end: usize,
    part: usize,
    day: Option<NaiveDate>,
    basis: &'static str,
    time: Option<NaiveTime>,
}
struct Note {
    key: String,
    scope: Scope,
    meta: Meta,
    passages: Vec<Passage>,
}
#[derive(Default)]
pub struct Notebook {
    files: Vec<Note>,
    skipped: HashSet<String>,
}

impl Passage {
    fn visible(&self, view: &Visibility) -> bool {
        self.source_id
            .as_ref()
            .is_none_or(|id| view.active.contains(id))
            && view.allows(&self.text)
            && view.allows(&self.title)
    }
    fn source(&self, note: &Note) -> Value {
        json!({
            "eventId":self.source_id,"path": note.key, "line": self.line, "endLine": self.end,
            "part": self.part, "title": self.title,
            "date": self.day.map(|d|d.to_string()), "dateBasis": self.basis,
            "time": self.time.map(|t|t.format("%H:%M").to_string()),
            "scope": format!("{:?}",note.scope).to_lowercase()
        })
    }
    fn entry(&self, note: &Note) -> Value {
        json!({"summary":self.text,"sources":[self.source(note)],"verification":"unverified"})
    }
}

impl Notebook {
    pub fn remove(&mut self, key: &str) {
        self.files.retain(|n| n.key != key);
        self.skipped.remove(key);
    }
    pub fn add(&mut self, key: &str, body: &str, offset: FixedOffset) {
        let path = key.strip_prefix("workspace/").unwrap_or(key);
        let lower = path.to_ascii_lowercase();
        if lower.split('/').any(|part| {
            matches!(
                part,
                "credentials"
                    | "secrets"
                    | "reports"
                    | "secret.md"
                    | "secret.txt"
                    | "credentials.md"
                    | "credentials.txt"
                    | "passwords.md"
                    | "passwords.txt"
            )
        }) {
            self.skipped.insert(key.to_owned());
            return;
        }
        let scope = match lower.split('/').next().unwrap_or("") {
            "partner.md" | "partner" => Scope::Partner,
            "handoffs" => Scope::Handoffs,
            "archive" => Scope::Archive,
            "log" => Scope::Log,
            _ => Scope::Notes,
        };
        let lines = body.lines().collect::<Vec<_>>();
        let Some((meta, first)) = Meta::parse(&lines) else {
            self.skipped.insert(key.to_owned());
            return;
        };
        let mut note = Note {
            key: key.to_owned(),
            scope,
            meta,
            passages: vec![],
        };
        // Handoffs can span several days. Walk the dated user messages back from
        // the UTC export time. The inferred day stays labelled as an estimate.
        let typed = scope == Scope::Handoffs
            && lines.iter().any(|l| {
                l.contains("] [typed] ") || l.starts_with("[调用]") || l.starts_with("[回执]")
            });
        let mut stamps = HashMap::new();
        if typed {
            let mut cursor = path
                .strip_prefix("handoffs/")
                .and_then(|s| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H-%M-%SZ.md").ok())
                .map(|dt| dt.and_utc().with_timezone(&offset).naive_local());
            for (i, line) in lines.iter().enumerate().rev() {
                let Some((stamp, _)) = line
                    .strip_prefix('[')
                    .and_then(|l| l.split_once("] [typed] "))
                else {
                    continue;
                };
                let Some(time) = clock(stamp) else { continue };
                let explicit = iso(stamp).or_else(|| {
                    let (m, d) = stamp.split_whitespace().next()?.split_once('-')?;
                    let date = cursor?.date();
                    short_day(date.year(), m.parse().ok()?, d.parse().ok()?, date)
                });
                cursor = explicit.map(|d| d.and_time(time)).or_else(|| {
                    let dt = cursor?;
                    let day = if time > dt.time() {
                        dt.date().pred_opt()?
                    } else {
                        dt.date()
                    };
                    Some(day.and_time(time))
                });
                stamps.insert(
                    i,
                    (
                        cursor.map(|dt| dt.date()),
                        if explicit.is_some() {
                            "stamp"
                        } else if cursor.is_some() {
                            "inferred"
                        } else {
                            "unknown"
                        },
                    ),
                );
            }
        }
        let mut title = String::new();
        let mut heading = None;
        for (i, line) in lines.iter().enumerate().skip(first) {
            let line = line.trim();
            if typed && !stamps.contains_key(&i) {
                continue;
            }
            if line.is_empty() {
                continue;
            }
            if line.starts_with('#') {
                let depth = line.chars().take_while(|c| *c == '#').count();
                if depth <= 2 || iso(line).is_some() {
                    heading = iso(line)
                }
                title = bounded(line.trim_start_matches('#').trim(), 140);
                continue;
            }
            let (day, basis) = stamps.get(&i).copied().unwrap_or_else(|| {
                if let Some(date) = iso(line.get(..10).unwrap_or("")) {
                    (Some(date), "line")
                } else if heading.is_some() {
                    (heading, "heading")
                } else {
                    (None, "unknown")
                }
            });
            let time = if scope == Scope::Partner {
                clock(&title).or_else(|| clock(&bounded(line, 28)))
            } else {
                clock(&bounded(line, 28)).or_else(|| clock(&title))
            };
            // A preference and the quotation explaining it often share one dated section.
            if scope == Scope::Partner && !line.contains("[memory:") {
                if let Some(prev) = note.passages.last_mut().filter(|p| {
                    !title.is_empty()
                        && p.source_id.is_none()
                        && p.title == title
                        && p.day == day
                        && p.part == 0
                        && p.text.chars().count() + line.chars().count() < CHARS
                }) {
                    prev.text.push('\n');
                    prev.text.push_str(line);
                    prev.end = i + 1;
                    prev.lower.push('\n');
                    prev.lower.push_str(&line.to_lowercase());
                    prev.keys.extend(terms(line));
                    continue;
                }
            }
            let source_id = line
                .split_once("[memory:")
                .and_then(|(_, tail)| tail.split_once(']'))
                .map(|(id, _)| id.to_owned());
            let mut chars = line.chars().peekable();
            let mut part = 0;
            while chars.peek().is_some() {
                let text = chars.by_ref().take(CHARS).collect::<String>();
                let lower = format!("{title}\n{text}").to_lowercase();
                note.passages.push(Passage {
                    source_id: source_id.clone(),
                    title: title.clone(),
                    keys: terms(&lower),
                    text,
                    lower,
                    line: i + 1,
                    end: i + 1,
                    part,
                    day,
                    basis,
                    time,
                });
                part += 1;
            }
        }
        self.files.push(note);
    }

    pub fn available(&self) -> bool {
        !self.files.is_empty()
    }

    // Dated interaction preferences are standing context, even in a new session.
    pub fn preferences(&self, now: LocalTime, notes: &[Value], view: &Visibility) -> Vec<Value> {
        let mut prefs = vec![];
        for note in &self.files {
            if note.scope != Scope::Partner
                || !note.key.ends_with("preferences.md")
                || !note.meta.current(now.timestamp_millis())
            {
                continue;
            }
            for p in &note.passages {
                if !p.visible(view) {
                    continue;
                }
                if let Some(day) = p.day.filter(|date| *date <= now.date_naive()) {
                    prefs.push((day, p.time, note, p));
                }
            }
        }
        prefs.sort_by_key(|(day, time, _, p)| std::cmp::Reverse((*day, *time, p.line)));
        prefs
            .into_iter()
            .take(2)
            .filter(|(_, _, _, p)| !notes.iter().any(|n| n["summary"] == p.text))
            .map(|(_, _, n, p)| p.entry(n))
            .collect()
    }

    pub fn status(&self) -> Value {
        json!({"indexed":self.files.len(),"skipped":self.skipped.len()})
    }
    pub fn search(&self, f: &Filter, now: i64, view: &Visibility) -> Vec<Value> {
        if f.empty() {
            return vec![];
        }
        let mut matches = vec![];
        let mut strongest = 0;
        let mut corroboration = HashMap::<_, HashSet<_>>::new();
        if f.dated() {
            for note in self.files.iter().filter(|n| n.meta.current(now)) {
                for p in note
                    .passages
                    .iter()
                    .filter(|p| p.visible(view) && p.time.is_some() && f.contains(p.day))
                {
                    corroboration
                        .entry((p.day, p.time))
                        .or_default()
                        .insert(note.scope);
                }
            }
        }
        for note in &self.files {
            if !note.meta.current(now) || (f.scope != Scope::All && note.scope != f.scope) {
                continue;
            }
            // Archived identity snapshots are historical evidence only.
            if note.scope == Scope::Archive
                && f.scope != Scope::Archive
                && ["CONSTITUTION.md", "PARTNER.md", "ORIENTATION.md"]
                    .iter()
                    .any(|name| note.key.ends_with(name))
            {
                continue;
            }
            for p in &note.passages {
                if !f.contains(p.day) || !p.visible(view) {
                    continue;
                }
                let score = f.score(&p.lower, &p.keys);
                strongest = strongest.max(score);
                if score == 0 && !f.dated() {
                    continue;
                }
                let source = match note.scope {
                    Scope::Partner => 12,
                    Scope::Log => 10,
                    Scope::Handoffs => 6,
                    Scope::Archive => 0,
                    _ => 3,
                };
                let time = if f.time.is_some() && f.time == p.time {
                    200
                } else {
                    0
                };
                // Shared timestamps improve ranking without changing either source's date.
                let shared = match corroboration.get(&(p.day, p.time)) {
                    Some(kinds)
                        if kinds.contains(&Scope::Partner) && kinds.contains(&Scope::Handoffs) =>
                    {
                        55
                    }
                    Some(kinds) if kinds.len() > 1 => 25,
                    _ => 0,
                };
                matches.push((
                    score + note.meta.importance + source + time + shared,
                    note,
                    p,
                ));
            }
        }
        // A single shared bigram across a long question is weak evidence.
        // Scoped, dated and expanded searches can still retrieve those excerpts.
        if f.scope == Scope::All
            && !f.dated()
            && strongest <= 10
            && matches!(f.phrases.as_slice(), [(_,keys)] if keys.len()>=6)
        {
            return vec![];
        }
        matches.sort_by_key(|(score, n, p)| {
            (std::cmp::Reverse((*score, p.day)), &n.key, p.line, p.part)
        });
        let mut output = Vec::<Value>::new();
        let mut seen = HashMap::<&str, usize>::new();
        let mut counts = HashMap::new();
        for (_, note, p) in matches {
            if let Some(i) = seen.get(p.text.as_str()) {
                let sources = output[*i]["sources"].as_array_mut().unwrap();
                if sources.len() < 4 {
                    sources.push(p.source(note))
                }
                continue;
            }
            if output.len() == LIMIT {
                continue;
            }
            let count = counts.entry(&note.key).or_insert(0);
            if f.scope == Scope::All && f.dated() && *count >= 3 {
                continue;
            }
            *count += 1;
            seen.insert(&p.text, output.len());
            output.push(p.entry(note));
        }
        output
    }

    pub fn read(&self, path: &str, line: usize, part: usize, now: i64, view: &Visibility) -> Value {
        let Some(note) = self
            .files
            .iter()
            .find(|n| n.key == path && n.meta.current(now))
        else {
            return json!({"error":"source_unavailable"});
        };
        let Some(i) = note
            .passages
            .iter()
            .position(|p| p.line <= line && line <= p.end && p.part == part && p.visible(view))
        else {
            return json!({"error":"line_unavailable"});
        };
        let start = i.saturating_sub(1);
        let nearby = note
            .passages
            .iter()
            .skip(start)
            .take(4)
            .filter(|p| p.visible(view))
            .map(|p| p.entry(note))
            .collect::<Vec<_>>();
        json!({"passages":nearby})
    }
}
