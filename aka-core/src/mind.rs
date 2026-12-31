//! Derived context is cached by Memory revision. Validity and supersession are evaluated at recall time.
use crate::{
    intentions::{Kind, Plans, Status},
    journal::{Entry, Origin, Visibility, EVENTS, SCHEMA},
    notes::{Filter, LocalTime, Notebook, Scope, Search},
    store::{Document, Store},
    Reply,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const VERSIONS: &str = "workspace/ueca/personality/version-";
const CONSTITUTION: &str = "workspace/CONSTITUTION.md";
const INVALID: &str = "invalid_memory_record";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Lookup {
    Search(Search),
    Read {
        path: String,
        line: usize,
        #[serde(default)]
        part: usize,
    },
    Chain {
        id: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Growth {
        change: Option<crate::growth::Change>,
    },
    Lookup {
        request: Lookup,
    },
    Versions { id: String },
    Persona {
        text: String,
    },
    Remember {
        text: String,
        supersedes: Option<String>,
    },
    Forget {
        id: String,
    },
    AsOf {
        id: String,
        at: String,
    },
    Recall {
        query: String,
    },
    Plans {},
    Plan {
        text: String,
        #[serde(default)]
        kind: Kind,
    },
    Update {
        id: String,
        status: Status,
        note: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Decision {
    Grow { change: crate::growth::Change, pursuing: Option<String> },
    Silent { wonder: Option<String>, reason: Option<String> },
    Say { text: String },
    Share { text: String, evidence: String, quote: String },
    Pursue { #[serde(alias="intentionId")] pursuing: Option<String>, #[serde(alias="projectId")] id: Option<String>, title: String, progress: String, next: String, status: Option<String> },
    Remember { text: String, pursuing: Option<String> },
    Plan { text: String, steps: Option<Value>, #[serde(rename="intentionId")] intention: Option<String> },
}

#[derive(Default)]
pub struct Context {
    pub visibility: Visibility,
    pub data: Option<Value>,
    pub revision: i64,
    pub trait_evidence: Vec<String>,
    pub saved_ids: Vec<String>,
    pub history_hits: Vec<Value>,
    pub current_message: Option<Value>,
}

pub fn correction_targets(data: &Value) -> std::collections::BTreeSet<&str> {
    let mut targets = std::collections::BTreeSet::new();
    for block in std::iter::once(data).chain(data["lookups"].as_array().into_iter().flatten()) {
        for key in ["memories","handoffs"] {
            for m in block[key].as_array().into_iter().flatten() {
                if m["verification"] == "inferred" && m["source"]["type"] == "aka.chat" {
                    if let Some(id) = m["id"].as_str() { targets.insert(id); }
                }
            }
        }
    }
    targets
}

impl Context {
    // A reply may paraphrase evidence without copying any of its words.
    pub fn references(&self) -> Vec<String> {
        let Some(data) = &self.data else {
            return self.saved_ids.clone();
        };
        let mut ids: std::collections::BTreeSet<_> = self.saved_ids.iter().cloned().collect();
        let rows = |key: &str| data[key].as_array().into_iter().flatten();
        for block in std::iter::once(data).chain(rows("lookups")) {
            for key in ["memories", "handoffs"] {
                for row in block[key].as_array().into_iter().flatten() {
                    if let Some(id) = row["id"].as_str() {
                        ids.insert(id.to_owned());
                    }
                }
            }
            for key in ["notes", "preferences", "passages"] {
                for row in block[key].as_array().into_iter().flatten() {
                    for src in row["sources"].as_array().into_iter().flatten() {
                        if let Some(id) = src["eventId"].as_str() {
                            ids.insert(id.to_owned());
                        }
                    }
                }
            }
        }
        for key in ["items", "learning"] {
            for item in data["growth"][key].as_array().into_iter().flatten() {
                for id in item["evidence"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    ids.insert(id.to_owned());
                }
            }
        }
        for id in &self.trait_evidence {
            ids.insert(id.clone());
        }
        ids.into_iter().collect()
    }
}

struct Fact {
    origin_intention: Option<String>,
    legacy_quote: Option<String>,
    origin: Option<Value>,
    details: Value,
    id: String,
    summary: String,
    verification: String,
    terms: HashSet<String>,
    desktop: bool,
    unlinked_discovery: bool,
    importance: usize,
    previous: Option<String>,
    occurred: i64,
    time_basis: &'static str,
    start: i64,
    end: Option<i64>,
    retracted: bool,
    user_confirmed: bool,
    conflicts_with: Option<String>,
}

#[derive(Default)]
pub struct Mind {
    files: HashMap<String, String>,
    revision: Option<i64>,
    schema: bool,
    persona: String,
    orientation: String,
    partner: String,
    traits: Option<(u64, String)>,
    facts: Vec<Fact>,
    replaced: HashMap<String, i64>,
    forgotten: HashSet<String>,
    plans: Plans,
    notes: Notebook,
    projected: Vec<String>,
}

pub(crate) fn terms(text: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let word = word.to_lowercase();
        if word.is_ascii() || word.chars().count() == 1 {
            set.insert(word);
        } else {
            let mut chars = word.chars();
            let mut left = chars.next().unwrap();
            for right in chars {
                set.insert(format!("{left}{right}"));
                left = right;
            }
        }
    }
    set
}

fn instant(s: &str) -> Result<i64, &'static str> {
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.timestamp_millis())
        .map_err(|_| INVALID)
}

fn parse(s: &str) -> Result<Value, &'static str> {
    serde_json::from_str(s).map_err(|_| INVALID)
}

pub(crate) fn bounded(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

impl Mind {
    pub fn refresh(&mut self, store: &mut Store) -> Result<(), &'static str> {
        let Some((revision, docs)) = store.context_documents(self.revision)? else {
            return Ok(());
        };
        // Keep parsed passages and facts for unchanged documents. A failed refresh
        // drops the partial cache so the next read rebuilds from the store.
        let mut next = std::mem::take(self);
        let versions_changed = docs
            .iter()
            .any(|d| d.key.starts_with(VERSIONS) && next.files.get(&d.key) != Some(&d.text));
        if versions_changed {
            if let Some((v, _)) = next.traits.take() {
                let key = format!("{VERSIONS}{v}.json");
                next.notes.remove(&key);
                next.projected.retain(|p| p != &key);
            }
        }
        next.revision = Some(revision);
        let offset = *store.local_time(Utc::now())?.offset();
        for doc in docs {
            let key = doc.key.as_str();
            if next.files.get(key) == Some(&doc.text)
                && !(versions_changed && key.starts_with(VERSIONS))
            {
                continue;
            }
            if next
                .files
                .insert(key.to_owned(), doc.text.clone())
                .is_some()
            {
                next.notes.remove(key);
                next.projected.retain(|p| p != key);
                if let Some(id) = key
                    .strip_prefix(EVENTS)
                    .and_then(|s| s.strip_suffix(".json"))
                {
                    next.facts.retain(|f| f.id != id);
                }
            }
            let text = doc.text.trim_start_matches('\u{feff}');
            match key {
                CONSTITUTION | "prompts/ORIENTATION.md" | "workspace/PARTNER.md" => {
                    let (field, limit) = match key {
                        CONSTITUTION => (&mut next.persona, 4096),
                        "prompts/ORIENTATION.md" => (&mut next.orientation, 2048),
                        _ => (&mut next.partner, 2048),
                    };
                    *field = bounded(text, limit);
                    let projected = field.len() < text.len();
                    if projected {
                        next.projected.push(key.to_owned());
                    }
                    if projected || key == "workspace/PARTNER.md" {
                        next.notes.add(key, text, offset);
                    }
                }
                "intentions.json" => next.plans = Plans::parse(text)?,
                SCHEMA => {
                    if parse(text)?["version"] != 1 {
                        return Err("unsupported_memory_schema");
                    }
                    next.schema = true;
                }
                _ if key.starts_with(EVENTS) => next.add_fact(key, parse(text)?)?,
                _ if key.starts_with(VERSIONS) => {
                    let v = key[VERSIONS.len()..]
                        .trim_end_matches(".json")
                        .parse::<u64>()
                        .map_err(|_| INVALID)?;
                    let record = parse(text)?;
                    if v == 0 || record["version"] != v {
                        return Err(INVALID);
                    }
                    if next.traits.as_ref().is_none_or(|(version, _)| v > *version) {
                        next.traits = Some((v, record["text"].as_str().ok_or(INVALID)?.to_owned()));
                    }
                }
                _ if key.starts_with("workspace/ueca/") => (),
                _ => next.notes.add(key, text, offset),
            }
        }
        if let Some((version, traits)) = next.traits.as_mut() {
            let summary = bounded(traits, 800);
            if summary.len() < traits.len() {
                let key = format!("{VERSIONS}{version}.json");
                next.projected.push(key.clone());
                next.notes.add(&key, traits, offset);
                *traits = summary;
            }
        }
        next.replaced.clear();
        for f in &next.facts {
            if let Some(old) = &f.previous {
                next.replaced
                    .entry(old.clone())
                    .and_modify(|t| *t = (*t).min(f.start))
                    .or_insert(f.start);
            }
        }
        // Corrections preserve historical views; explicit withdrawal is not
        // time travel. It hides the whole supersession chain at every date.
        next.forgotten.clear();
        let mut related: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut pending = Vec::new();
        for f in &next.facts {
            if let Some(parent) = f.previous.as_deref() {
                related.entry(parent).or_default().push(&f.id);
                related.entry(&f.id).or_default().push(parent);
                if f.retracted {
                    pending.push(parent);
                }
            }
        }
        while let Some(id) = pending.pop() {
            if next.forgotten.insert(id.to_owned()) {
                pending.extend(related.get(id).into_iter().flatten().copied());
            }
        }
        *self = next;
        Ok(())
    }

    fn add_fact(&mut self, key: &str, row: Value) -> Result<(), &'static str> {
        let id = row["id"].as_str().ok_or(INVALID)?;
        let summary = row["summary"].as_str().ok_or(INVALID)?;
        if id.is_empty()
            || id.len() > 128
            || key != format!("{EVENTS}{id}.json")
            || summary.trim().is_empty()
            || summary.encode_utf16().count() > 600
        {
            return Err(INVALID);
        }
        if !row["validAt"].is_null() && !row["validAt"].is_string()
            || !row["retracted"].is_null() && !row["retracted"].is_boolean()
            || !row["supersedes"].is_null() && !row["supersedes"].is_string()
            || !row["conflictsWith"].is_null() && !row["conflictsWith"].is_string()
        {
            return Err(INVALID);
        }
        let base = if row["factType"].is_null() {
            row["source"]["occurredAt"].as_str()
        } else {
            None
        };
        let start = instant(
            row["validAt"]
                .as_str()
                .or(base)
                .or(row["recordedAt"].as_str())
                .ok_or(INVALID)?,
        )?;
        let end = if row["invalidAt"].is_null() {
            None
        } else {
            Some(instant(row["invalidAt"].as_str().ok_or(INVALID)?)?)
        };
        if end.is_some_and(|t| t <= start) {
            return Err(INVALID);
        }
        let linked = matches!(row["source"]["type"].as_str(), Some("aka.turn" | "aka.chat")) && row["source"]["id"] == id;
        let legacy = row["source"]["type"] == "desktop-pet.message" && row["source"]["userQuote"].is_string();
        self.facts.push(Fact {
            origin_intention: row["originIntention"].as_str().map(str::to_owned),
            legacy_quote: row["source"]["userQuote"].as_str().map(str::to_owned),
            origin: if legacy {
                Some(json!({"type":"desktop-pet.message","origin":"coop","cursor":row["source"]["cursor"],
                    "role":"user","quote":row["source"]["userQuote"],"occurredAt":row["source"]["occurredAt"]}))
            } else { linked.then(|| row["source"].clone()) },
            details: if linked {
                row["details"].clone()
            } else {
                Value::Null
            },
            id: id.into(),
            summary: summary.into(),
            verification: match row["verification"].as_str() {
                Some("source-linked") => "source-linked",
                Some("inferred") => "inferred",
                _ => "unverified",
            }
            .into(),
            terms: terms(summary)
                .into_iter()
                .chain(if legacy {
                    terms(row["source"]["userQuote"].as_str().unwrap_or_default())
                } else if linked {
                    terms(row["source"]["quote"].as_str().unwrap_or_default())
                } else {
                    HashSet::new()
                })
                .collect(),
            desktop: row["source"]["type"] == "coopanion.desktop_display_changed",
            unlinked_discovery: row["kind"] == "discovery" && row["source"]["type"].is_null(),
            previous: row["supersedes"].as_str().map(str::to_owned),
            importance: (row["importance"].as_f64().unwrap_or_default().clamp(0., 1.) * 8.)
                as usize,
            occurred: instant(
                row["source"]["occurredAt"]
                    .as_str()
                    .or(row["recordedAt"].as_str())
                    .ok_or(INVALID)?,
            )?,
            time_basis: if row["source"]["occurredAt"].is_string() {
                "occurred"
            } else {
                "recorded"
            },
            start,
            end,
            retracted: row["retracted"] == true,
            user_confirmed: row["userConfirmed"] == true,
            conflicts_with: row["conflictsWith"].as_str().map(String::from),
        });
        Ok(())
    }

    fn current(&self, f: &Fact, now: i64) -> bool {
        !f.retracted
            && !self.forgotten.contains(&f.id)
            && f.start <= now
            && f.end.is_none_or(|end| now < end)
            && self.replaced.get(&f.id).is_none_or(|t| now < *t)
    }

    pub fn intentions(&self, view: &Visibility) -> Vec<Value> {
        let mut plans = self.plans.visible(view);
        let mut linked: Vec<_> = self.facts.iter().filter(|f| f.origin_intention.is_some()
            && view.active.contains(&f.id) && view.line(&f.summary)).collect();
        if !linked.is_empty() {
            linked.sort_by_key(|f| std::cmp::Reverse(f.occurred));
            for p in &mut plans {
                let records: Vec<_> = linked.iter().filter(|f| f.origin_intention.as_deref() == p["id"].as_str())
                    .take(3).map(|f| json!({"id":f.id,"verification":f.verification})).collect();
                if !records.is_empty() { p["memoryRecords"] = json!(records); }
            }
        }
        plans
    }

    pub(crate) fn visible(&self, at: i64) -> Visibility {
        let disputed: HashSet<_> = self
            .facts
            .iter()
            .filter(|f| self.current(f, at))
            .filter_map(|f| f.conflicts_with.as_deref())
            .collect();
        let mut view = Visibility::default();
        let mut withdrawn = HashSet::new();
        for f in &self.facts {
            if self.current(f, at)
                && f.conflicts_with.is_none()
                && !disputed.contains(f.id.as_str())
            {
                view.active.insert(f.id.clone());
            } else if !f.retracted && (f.start <= at || self.forgotten.contains(&f.id)) {
                if let Some(id)=f.origin.as_ref().and_then(|s|s["messageId"].as_str()){
                    view.hidden_messages.insert(id.to_owned());
                    if !self.forgotten.contains(&f.id) && self.replaced.get(&f.id).is_some_and(|t| *t <= at) {
                        view.corrected_messages.insert(id.to_owned());
                    } else {
                        withdrawn.insert(id);
                    }
                }
                view.blocked.insert(f.summary.clone());
                for part in [
                    f.legacy_quote.as_deref(),
                    f.origin.as_ref().and_then(|src| src["quote"].as_str()),
                    f.details["partner"].as_str(),
                    f.details["interest"].as_str(),
                    f.details["pending"].as_str(),
                ]
                .into_iter()
                .flatten()
                {
                    if !part.trim().is_empty() {
                        view.blocked.insert(part.to_owned());
                    }
                }
            }
        }
        view.corrected_messages.retain(|id| !withdrawn.contains(id.as_str()));
        for f in &self.facts {
            if view.blocked.contains(&f.summary) && view.active.contains(&f.id) && f.previous.is_some()
                && !self.facts.iter().any(|old|old.summary==f.summary && self.forgotten.contains(&old.id)) {
                view.blocked.remove(&f.summary);
            }
            if view.blocked.contains(&f.summary) && !f.user_confirmed {
                view.active.remove(&f.id);
            }
        }
        view
    }

    pub fn has_source(&self, id: &str) -> bool {
        self.facts.iter().any(|f| f.id == id)
    }

    pub fn prepare(
        &self,
        entry: &Entry,
        origin: Origin,
        ctx: &Context,
    ) -> Result<Vec<Document>, &'static str> {
        if self.has_source(origin.id) {
            return Err("source_already_recorded");
        }
        if let Some(prev) = &entry.supersedes {
            let shown = ctx.data.as_ref().is_some_and(|c| {
                ["memories", "handoffs"].iter().any(|key| {
                    c[*key]
                        .as_array()
                        .is_some_and(|rows| rows.iter().any(|f| f["id"] == *prev))
                })
            });
            if !shown || !ctx.visibility.active.contains(prev) || self.replaced.contains_key(prev) {
                return Err("inactive_memory");
            }
        }
        if self
            .facts
            .iter()
            .any(|f| f.summary.trim() == entry.summary.trim())
        {
            return Err("duplicate_memory");
        }
        if !ctx.visibility.allows(entry.summary.trim()) {
            return Err("inactive_memory");
        }
        entry.documents(origin, &self.files, &ctx.history_hits)
    }

    fn recall(&self, filter: &Filter, now: LocalTime, view: &Visibility, automatic: bool) -> Vec<Value> {
        if !matches!(filter.scope, Scope::All | Scope::Events | Scope::Desktop) {
            return vec![];
        }
        let mut hits: Vec<_> = self
            .facts
            .iter()
            .filter(|f| {
                view.active.contains(&f.id)
                    && (!f.desktop || filter.desktop)
                    && (filter.scope != Scope::Desktop || f.desktop)
            })
            .filter_map(|f| {
                let when = f
                    .origin
                    .as_ref()
                    .and_then(|s| s["occurredAt"].as_str())
                    .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
                    .or_else(|| {
                        DateTime::from_timestamp_millis(f.occurred)
                            .map(|d| d.with_timezone(now.offset()))
                    });
                if (automatic && filter.incidental(&f.terms)) || !filter.contains(when.map(|d| d.date_naive())) {
                    return None;
                }
                let score = filter.score(&f.summary.to_lowercase(), &f.terms);
                let date_match =
                    filter.dated() && (!f.unlinked_discovery || filter.scope == Scope::Events);
                (score > 0 || filter.empty() || date_match || filter.scope == Scope::Desktop)
                    .then_some((score, f, when))
            })
            .collect();
        hits.sort_by_key(|(score, f, _)| {
            std::cmp::Reverse((filter.exact(&f.summary), *score + f.importance + if filter.dated() || f.importance>=6 {0} else {match (now.timestamp_millis()-f.occurred)/86_400_000 {0..=3=>3,4..=14=>2,15..=45=>1,_=>0}}, f.start))
        });
        let mut seen = HashSet::new();
        hits.into_iter()
            .filter(|(_, f, _)| seen.insert(f.summary.trim()))
            .take(6)
            .map(|(_, f, when)| {
                let mut value = json!({
                    "id": f.id, "summary": f.summary, "verification": f.verification,
                    "time": when.map(|t| t.to_rfc3339()), "timeBasis": f.time_basis
                });
                if let Some(source) = &f.origin {
                    value["source"] = source.clone();
                }
                value
            })
            .collect()
    }

    fn lookup(&self, request: Lookup, now: LocalTime) -> Reply {
        let view = self.visible(now.timestamp_millis());
        match request {
            Lookup::Search(search) => {
                let filter = Filter::new(&search, now)?;
                Ok(
                    json!({"memories":self.recall(&filter,now,&view,false),"notes":self.notes.search(&filter,now.timestamp_millis(),&view)}),
                )
            }
            Lookup::Read { path, line, part } => {
                Ok(self
                    .notes
                    .read(&path, line, part, now.timestamp_millis(), &view))
            }
            Lookup::Chain { id } => {
                let mut ids = HashSet::from([id.as_str()]);
                for _ in 0..16 {
                    let n = ids.len();
                    for f in &self.facts {
                        if let Some(old) = f.previous.as_deref() {
                            if ids.contains(f.id.as_str()) || ids.contains(old) {
                                ids.insert(old);
                                ids.insert(f.id.as_str());
                            }
                        }
                    }
                    if ids.len() == n {
                        break;
                    }
                }
                let mut chain = self
                    .facts
                    .iter()
                    .filter(|f| ids.contains(f.id.as_str()))
                    .collect::<Vec<_>>();
                chain.sort_by_key(|f| std::cmp::Reverse(f.start));
                let rows=chain.iter().take(16).map(|f|json!({
                    "id": f.id, "supersedes": f.previous, "retracted": f.retracted,
                    "validFrom": f.start, "validUntil": f.end,
                    "replacedAt": self.replaced.get(&f.id), "conflictsWith": f.conflicts_with
                })).collect::<Vec<_>>();
                Ok(json!({"chain":rows}))
            }
        }
    }

    pub fn follow_up(
        &self,
        store: &Store,
        context: &mut Context,
        request: Lookup,
    ) -> Result<(), &'static str> {
        let result = self
            .lookup(request, store.local_time(Utc::now())?)
            .unwrap_or_else(|e| json!({"error":e}));
        if let Some(data) = context.data.as_mut() {
            data["lookups"].as_array_mut().unwrap().push(result);
        }
        Ok(())
    }

    fn growth<'a>(
        &'a self,
        view: &'a Visibility,
        now: LocalTime,
        plans: &'a [Value],
    ) -> crate::growth::Growth<'a> {
        crate::growth::Growth {
            files: &self.files,
            view,
            now,
            version: self.traits.as_ref().map_or(0, |t| t.0),
            plans,
        }
    }

    pub fn context(&mut self, store: &mut Store, query: &str) -> Result<Context, &'static str> {
        self.refresh(store)?;
        let now = store.local_time(Utc::now())?;
        let filter = Filter::new(
            &Search {
                query: query.into(),
                ..Default::default()
            },
            now,
        )?;
        let visibility = self.visible(now.timestamp_millis());
        let facts = self.recall(&filter, now, &visibility, true);
        let notes = self
            .notes
            .search(&filter, now.timestamp_millis(), &visibility);
        let mut active = self.plans.active();
        active.retain(|p| visibility.allows(&p.to_string()));
        let mut handoffs = self
            .facts
            .iter()
            .filter(|f| f.origin.is_some() && visibility.active.contains(&f.id))
            .collect::<Vec<_>>();
        handoffs.sort_by_key(|f| std::cmp::Reverse((f.details["pending"].is_string(), f.occurred)));
        let handoffs=handoffs.into_iter().take(5).map(|f|{
            json!({"id":f.id,"summary":f.summary,"time":f.origin.as_ref().unwrap()["occurredAt"],
                "pending":f.details["pending"],"verification":f.verification,"source":f.origin})
        }).collect::<Vec<_>>();
        let development = self.growth(&visibility, now, &active);
        let growth = development.summary(false)?;
        let trait_evidence = development.traits_evidence();
        let traits = self
            .traits
            .as_ref()
            .filter(|_| development.traits_valid())
            .map(|(_, text)| text.as_str())
            .unwrap_or("");
        let present = ![&self.persona, &self.orientation, &self.partner, traits]
            .iter()
            .all(|s| s.is_empty())
            || ["items", "goals", "learning", "checkpoints"]
                .iter()
                .any(|k| growth[k].as_array().is_some_and(|a| !a.is_empty()))
            || !handoffs.is_empty()
            || !facts.is_empty()
            || self.notes.available()
            || !active.is_empty()
            || filter.dated();
        let data = present.then(|| {
            json!({
                "persona": self.persona, "orientation": self.orientation, "traits": traits,"growth":growth,
                "partner": visibility.filter(&self.partner),"handoffs":handoffs, "memories": facts, "intentions": active,
                "localTime":now.to_rfc3339(),"notes":notes,"workspace":self.notes.status(),
                "preferences":self.notes.preferences(now,&notes,&visibility),
                "lookups":[],"projected":self.projected,
            })
        });
        Ok(Context {
            visibility,
            revision: self.revision.unwrap(),
            data,
            trait_evidence,
            saved_ids: vec![],
            history_hits: vec![],
            current_message: None,
        })
    }

    pub fn apply(&mut self, store: &mut Store, action: Action, expected: Option<i64>) -> Reply {
        self.apply_sourced(store, action, expected, None, None)
    }

    pub fn apply_sourced(&mut self, store: &mut Store, action: Action, expected: Option<i64>, source: Option<Value>, pursuing: Option<&str>) -> Reply {
        self.refresh(store)?;
        let inferred = expected.is_some();
        if inferred && self.revision != expected {
            return Err("revision_conflict");
        }
        let now = Utc::now();
        let at = now.timestamp_millis();
        let timestamp = now.to_rfc3339_opts(SecondsFormat::Millis, true);
        let mut docs = vec![];
        let value = match action {
            Action::Growth { change } => {
                let view = self.visible(at);
                let active = self.plans.active();
                let g = self.growth(&view, store.local_time(now)?, &active);
                let Some(change) = change else {
                    return g.summary(true);
                };
                let (doc, saved) = g.change(change, inferred)?;
                docs.push(doc);
                saved
            }
            Action::AsOf { id, at } => {
                let time = instant(&at)?;
                let f = self
                    .facts
                    .iter()
                    .find(|f| f.id == id)
                    .ok_or("unknown_memory")?;
                let visible = self.visible(time).active.contains(&id);
                return Ok(
                    json!({"id":id,"at":at,"active":visible,"summary":visible.then_some(&f.summary),"source":visible.then_some(&f.origin)}),
                );
            }
            Action::Lookup { request } => return self.lookup(request, store.local_time(now)?),
            Action::Recall { query } => {
                return self.lookup(
                    Lookup::Search(Search {
                        query,
                        ..Default::default()
                    }),
                    store.local_time(now)?,
                )
            }
            Action::Plans {} => return Ok(json!(self.plans)),
            Action::Versions { id } => {
                if inferred || !self.visible(at).active.contains(&id) {return Err("inactive_memory")}
                let mut cursor=Some(id.as_str());
                let mut versions=Vec::new();
                while let Some(key)=cursor{
                    let Some(f)=self.facts.iter().find(|f|f.id==key) else {break};
                    if versions.len()>=64 || self.forgotten.contains(key) {break}
                    versions.push(json!({"id":f.id,"summary":f.summary,"at":f.start}));
                    cursor=f.previous.as_deref();
                }
                return Ok(json!(versions))
            }
            Action::Persona { text } => {
                if inferred {
                    return Err("persona_requires_user");
                }
                if text.trim().is_empty() || text.chars().count() > 4096 {
                    return Err("invalid_persona");
                }
                if !self.persona.is_empty() && text!=self.persona {
                    docs.push(Document {key:format!("workspace/ueca/persona-history/{at}-{}.json",uuid::Uuid::new_v4()),
                        text:json!({"at":timestamp,"text":self.persona}).to_string()});
                }
                docs.push(Document {
                    key: CONSTITUTION.into(),
                    text,
                });
                json!({"key":CONSTITUTION})
            }
            Action::Plan { .. } | Action::Update { .. } => {
                let mut plans = self.plans.clone();
                let item = match action {
                    Action::Plan { text, kind } => plans.create(text, kind, &timestamp)?,
                    Action::Update { id, status, note } => {
                        plans.update(&id, status, note, &timestamp)?
                    }
                    _ => unreachable!(),
                };
                docs.push(plans.document());
                item
            }
            Action::Remember { .. } | Action::Forget { .. } => {
                let (summary, previous, retracted) = match action {
                    Action::Remember { text, supersedes } => {
                        (text.trim().to_owned(), supersedes, false)
                    }
                    Action::Forget { id } => ("Withdrawn".into(), Some(id), true),
                    _ => unreachable!(),
                };
                if summary.is_empty()
                    || summary.encode_utf16().count() > 600
                    || summary.contains('\0')
                {
                    return Err("invalid_summary");
                }
                if let Some(id) = &previous {
                    if self.replaced.contains_key(id)
                        || !self
                            .facts
                            .iter()
                            .any(|f| &f.id == id && self.current(f, at))
                    {
                        return Err("inactive_memory");
                    }
                }
                if inferred && !retracted && !self.visible(at).allows(&summary) {
                    return Err("inactive_memory");
                }
                if !retracted
                    && self
                        .facts
                        .iter()
                        .any(|f| f.summary == summary && (self.current(f, at) || inferred))
                {
                    return Err("duplicate_memory");
                }
                let id = uuid::Uuid::new_v4().to_string();
                let verification = if inferred { "inferred" } else { "unverified" };
                let mut event = json!({
                    "id": id, "kind": "conversation", "summary": summary,
                    "recordedAt": timestamp, "verification": verification
                });
                if !inferred && !retracted && self.visible(at).blocked.contains(&summary) {
                    event["userConfirmed"]=json!(true);
                }
                // An intention is provenance for the choice to save, never evidence for the fact.
                if let Some(id) = pursuing { event["originIntention"] = json!(id); }
                if let Some(mut source) = source {
                    source["id"] = json!(id);
                    event["source"] = source;
                    event["validAt"] = json!(timestamp);
                }
                if let Some(id) = previous {
                    event["supersedes"] = json!(id);
                }
                if retracted {
                    event["retracted"] = json!(true);
                }
                if !self.schema {
                    docs.push(Document {
                        key: SCHEMA.into(),
                        text: r#"{"version":1}"#.into(),
                    });
                }
                docs.push(Document {
                    key: format!("{EVENTS}{id}.json"),
                    text: event.to_string(),
                });
                event
            }
        };
        let commit = store.write(self.revision.unwrap(), docs)?;
        Ok(json!({"revision":commit["revision"],"saved":value}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogue::Source;

    #[test]
    fn inferred_actions_cannot_change_the_user_owned_constitution() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Store::open(&dir.path().join("aka.sqlite3")).unwrap();
        let mut mind = Mind::default();
        mind.apply(&mut db, Action::Persona { text: "Original".into() }, None).unwrap();
        let rev = db.revision().unwrap();
        assert_eq!(
            mind.apply(&mut db, Action::Persona { text: "Inferred overwrite".into() }, Some(rev)),
            Err("persona_requires_user")
        );
        assert_eq!(db.get_document(CONSTITUTION).unwrap(), (rev, Some("Original".into())));
    }

    #[test]
    fn a_delayed_reply_keeps_the_local_day_of_the_promise_after_rebuild() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("aka.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let occurred = DateTime::parse_from_rfc3339("2025-12-31T23:59:59+08:00").unwrap();
        let recorded = DateTime::parse_from_rfc3339("2026-01-01T00:00:04+08:00").unwrap();
        let text = "明天一起挑选花盆";
        let entry: Entry = serde_json::from_value(
            json!({"quote":text,"summary":"约定挑选花盆","pending":"对照窗台尺寸"}),
        )
        .unwrap();
        let origin = Origin {
            id: "one",
            source: Source::User,
            input: text,
            occurred,
            recorded,
            revision: 0,
            turn: 1,
        };
        let docs = entry.documents(origin, &HashMap::new(), &[]).unwrap();
        assert!(docs.iter().any(|doc| doc.key == "workspace/log/2025-12.md"));
        store.write(0, docs).unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        let mut mind = Mind::default();
        mind.refresh(&mut store).unwrap();
        let results = mind
            .lookup(
                Lookup::Search(Search {
                    query: "昨天".into(),
                    ..Default::default()
                }),
                recorded,
            )
            .unwrap();
        let source = &results["memories"][0]["source"];
        assert_eq!(source["quote"], text);
        assert_eq!(source["role"], "user");
        assert_eq!(source["occurredAt"], "2025-12-31T23:59:59.000+08:00");
        assert!(results["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["summary"].as_str().unwrap().contains("对照窗台尺寸")));
    }
}
