//! Personal development references active evidence. Host approval is separate from reflection.
use crate::{
    journal::{Visibility, EVENTS},
    mind::bounded,
    notes::LocalTime,
    store::Document,
};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const STATE: &str = "workspace/ueca/agency/continuity.json";
const REVIEW: &str = "workspace/ueca/review.json";
const PREFIX: &str = "workspace/ueca/personality/";
const INVALID: &str = "invalid_growth_record";
type Files = HashMap<String, String>;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Propose {
        text: String,
        reason: String,
        evidence: Vec<String>,
    },
    Apply {
        id: String,
    },
    Restore {
        version: u64,
        reason: String,
    },
    Candidate {
        category: Category,
        text: String,
        evidence: Vec<String>,
    },
    Check {
        id: String,
        supported: bool,
        comparison: String,
        evidence: Vec<String>,
    },
    Checkpoint {
        id: String,
        note: String,
        external: bool,
    },
}

#[derive(Deserialize, Serialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Relationship,
    Interest,
    Learning,
}

#[derive(Default, Deserialize, Serialize)]
struct State {
    items: Vec<Item>,
    checkpoints: Vec<Value>,
}
#[derive(Deserialize, Serialize)]
struct Item {
    id: String,
    category: Category,
    text: String,
    evidence: Vec<String>,
    checks: Vec<Value>,
    updated: String,
}

pub struct Growth<'a> {
    pub files: &'a Files,
    pub view: &'a Visibility,
    pub now: LocalTime,
    pub version: u64,
    pub plans: &'a [Value],
}

fn valid(text: &str, limit: usize) -> Result<(), &'static str> {
    if text.trim().is_empty() || text.chars().count() > limit || text.contains('\0') {
        return Err(INVALID);
    }
    Ok(())
}
fn doc(key: String, value: &Value) -> Document {
    Document {
        key,
        text: value.to_string(),
    }
}
fn read(files: &Files, key: &str) -> Option<Value> {
    serde_json::from_str(files.get(key)?.trim_start_matches('\u{feff}')).ok()
}
fn ids(row: &Value) -> Vec<String> {
    serde_json::from_value(row["evidence"].clone()).unwrap_or_default()
}
fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

impl Growth<'_> {
    fn sources(&self, evidence: &[String]) -> Result<Vec<Value>, &'static str> {
        if !(1..=8).contains(&evidence.len())
            || evidence.iter().collect::<HashSet<_>>().len() != evidence.len()
        {
            return Err("invalid_evidence");
        }
        evidence
            .iter()
            .map(|id| {
                let record =
                    read(self.files, &format!("{EVENTS}{id}.json")).ok_or("inactive_evidence")?;
                if !self.view.active.contains(id)
                    || !record["source"]["occurredAt"].is_string()
                    || (record["verification"] != "source-linked"
                        && record["source"]["evidence"] != "user_quote"
                        && record["source"]["evidence"] != "observation")
                {
                    return Err("inactive_evidence");
                }
                Ok(record["source"].clone())
            })
            .collect()
    }
    fn spans(&self, evidence: &[String], interest: bool) -> bool {
        let Ok(sources) = self.sources(evidence) else {
            return false;
        };
        let mut observed = HashSet::new();
        let mut days = HashSet::new();
        let mut times = Vec::new();
        for src in sources {
            let Some(key) = ["cursor", "receiptId", "id"]
                .iter()
                .find_map(|k| src.get(*k).filter(|v| v.is_number() || v.is_string()))
            else {
                continue;
            };
            if !observed.insert(key.to_string()) {
                continue;
            }
            if let Ok(t) = DateTime::parse_from_rfc3339(src["occurredAt"].as_str().unwrap()) {
                days.insert(t.date_naive());
                times.push(t.timestamp());
            }
        }
        if !interest {
            return days.len() >= 2;
        }
        times.len() >= 5
            && days.len() >= 3
            && times.iter().max().unwrap() - times.iter().min().unwrap() >= 7 * 86400
    }
    pub fn traits_valid(&self) -> bool {
        if self.version == 0 {
            return true;
        }
        let Some(v) = read(
            self.files,
            &format!("{PREFIX}version-{}.json", self.version),
        ) else {
            return false;
        };
        v.get("evidence").is_none()
            || (v["restoredFrom"] == 0 && v["text"] == "")
            || self.spans(&ids(&v), false)
    }
    pub fn traits_evidence(&self) -> Vec<String> {
        if self.version == 0 || !self.traits_valid() {
            return vec![];
        }
        read(
            self.files,
            &format!("{PREFIX}version-{}.json", self.version),
        )
        .map(|v| ids(&v))
        .unwrap_or_default()
    }
    fn state(&self) -> Result<State, &'static str> {
        let mut state: State = match self.files.get(STATE) {
            Some(text) => serde_json::from_str(text).map_err(|_| INVALID)?,
            None => State::default(),
        };
        if let Some(review) = read(self.files, REVIEW) {
            for row in rows(&review["agency"]["interests"]) {
                if !matches!(
                    row["phase"].as_str(),
                    Some("candidate" | "exploring" | "established" | "discovered")
                ) {
                    continue;
                }
                if let (Some(id), Some(text)) = (row["id"].as_str(), row["title"].as_str()) {
                    if state.items.iter().all(|i| i.id != id) {
                        state.items.push(Item {
                            id: id.into(),
                            category: Category::Interest,
                            text: text.into(),
                            evidence: ids(row),
                            checks: vec![],
                            updated: row["updatedAt"].as_str().unwrap_or_default().into(),
                        });
                    }
                }
            }
        }
        Ok(state)
    }

    fn phase(&self, item: &Item) -> &'static str {
        let Ok(sources) = self.sources(&item.evidence) else {
            return "inactive";
        };
        if item.checks.last().is_some_and(|c| c["supported"] == false) {
            return "disputed";
        }
        match item.category {
            Category::Interest if self.spans(&item.evidence, true) => "established",
            Category::Relationship
                if sources.iter().any(|s| {
                    (s["role"] == "user"
                        && s["evidence"] == "user_quote"
                        && s["quote"] == item.text)
                        || s["userQuote"] == item.text
                }) =>
            {
                "explicit"
            }
            Category::Learning
                if item.checks.iter().any(|c| c["supported"] == true)
                    && self.spans(&item.evidence, false) =>
            {
                "supported"
            }
            _ => "candidate",
        }
    }

    pub fn summary(&self, host: bool) -> Result<Value, &'static str> {
        let state = self.state()?;
        let mut out = Vec::new();
        for item in state.items.iter().rev() {
            let phase = self.phase(item);
            if !host && (matches!(phase, "inactive" | "disputed") || !self.view.allows(&item.text))
            {
                continue;
            }
            if host {
                let mut v = json!(item);
                v["phase"] = json!(phase);
                out.push(v);
            } else if out.len() < 10 {
                out.push(json!({"id":item.id,"category":item.category,"text":bounded(&item.text,180),"phase":phase,"evidence":item.evidence}));
            }
        }
        let mut checkpoints = vec![];
        let mut seen = HashSet::new();
        for entry in state.checkpoints.iter().rev() {
            if host
                || (self.plans.iter().any(|p| p["id"] == entry["id"])
                    && seen.insert(entry["id"].to_string())
                    && self.view.allows(&entry.to_string()))
            {
                checkpoints.push(entry.clone());
            }
        }
        let mut legacy = vec![];
        let mut history = vec![];
        let mut keys = self.files.keys().collect::<Vec<_>>();
        keys.sort();
        let mut replaced = HashSet::new();
        for key in &keys {
            if key.starts_with("workspace/ueca/knowledge/") {
                if let Some(row) = read(self.files, key) {
                    if let Some(id) = row["supersedes"].as_str() {
                        replaced.insert(id.to_owned());
                    }
                }
            }
        }
        for key in keys {
            if key.starts_with(PREFIX) {
                if host {
                    if let Some(v) = read(self.files, key) {
                        history.push(v);
                    }
                }
                continue;
            }
            if !(key.starts_with("workspace/ueca/knowledge/")
                || key.starts_with("workspace/ueca/skills/"))
            {
                continue;
            }
            if let Some(v) = read(self.files, key) {
                let time = |k: &str| {
                    v[k].as_str()
                        .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
                };
                if v["retracted"] == true
                    || replaced.contains(v["id"].as_str().unwrap_or_default())
                    || time("validAt").is_some_and(|t| t > self.now)
                    || time("invalidAt").is_some_and(|t| t <= self.now)
                    || self.sources(&ids(&v)).is_err()
                {
                    continue;
                }
                if let Some(text) = v["statement"].as_str().or_else(|| {
                    v["method"]
                        .as_str()
                        .filter(|_| v["checksCount"].as_u64().unwrap_or(0) >= 2)
                }) {
                    if self.view.allows(text) {
                        legacy.push(json!({"id":v["id"],"text":bounded(text,200),"evidence":ids(&v),"phase":"supported"}));
                    }
                }
            }
        }
        let mut goals = vec![];
        if let Some(review) = read(self.files, REVIEW) {
            let agency = &review["agency"];
            for goal in rows(&agency["goals"]) {
                if host {
                    goals.push(goal.clone());
                    continue;
                }
                if goal["phase"] != "active" || self.sources(&ids(goal)).is_err() {
                    continue;
                }
                let tasks=rows(&agency["activities"]).filter(|a|a["goalId"]==goal["id"]&&a["phase"]=="queued"&&self.sources(&ids(a)).is_ok()).take(3)
                    .map(|a|json!({"id":a["id"],"question":a["question"],"checkpoint":a["checkpoint"],"externalPending":a["work"].is_object()})).collect::<Vec<_>>();
                goals.push(json!({"title":goal["title"],"id":goal["id"],"tasks":tasks}));
            }
            for r in rows(&review["results"]) {
                let f = &r["finding"];
                if r["status"] == "completed" && self.sources(&ids(f)).is_ok() {
                    let phase = match rows(&r["checks"])
                        .last()
                        .and_then(|c| c["verdict"].as_str())
                    {
                        Some("supported") => "supported",
                        None => "candidate",
                        _ => "disputed",
                    };
                    if host || phase != "disputed" {
                        legacy.push(json!({"id":r["job"]["id"],"text":f["finding"],"evidence":ids(f),"phase":phase}));
                    }
                }
            }
        }
        if !host {
            goals.truncate(4);
            legacy.truncate(5);
        }
        let mut result = json!({"version":self.version,"items":out,"learning":legacy,"goals":goals,"checkpoints":checkpoints});
        if host {
            result["history"] = json!(history);
            if let Some(review) = read(self.files, REVIEW) {
                result["tasks"] = review["agency"]["activities"].clone();
                result["reviews"] = review["results"].clone();
            }
        }
        Ok(result)
    }

    pub fn change(
        &self,
        change: Change,
        automatic: bool,
    ) -> Result<(Document, Value), &'static str> {
        let mut state = self.state()?;
        let stamp = self.now.to_rfc3339();
        let id = uuid::Uuid::new_v4().to_string();
        let saved = match change {
            Change::Propose {
                text,
                reason,
                evidence,
            } => {
                valid(&text, 800)?;
                valid(&reason, 300)?;
                if !self.spans(&evidence, false) {
                    return Err("cross_day_evidence_required");
                }
                let proposal = json!({"id":id,"text":text,"baseVersion":self.version,"reason":reason,"evidence":evidence,"recordedAt":stamp});
                return Ok((
                    doc(format!("{PREFIX}proposal-{id}.json"), &proposal),
                    proposal,
                ));
            }
            Change::Apply { .. } | Change::Restore { .. } if automatic => return Err("host_only"),
            Change::Apply { id: proposal_id } => {
                let p = read(self.files, &format!("{PREFIX}proposal-{proposal_id}.json"))
                    .ok_or("unknown_proposal")?;
                if p["baseVersion"] != self.version || p["id"] != proposal_id {
                    return Err("stale_proposal");
                }
                valid(p["text"].as_str().ok_or(INVALID)?, 800)?;
                if !self.spans(&ids(&p), false) {
                    return Err("cross_day_evidence_required");
                }
                return self.revision(json!({"proposalId":proposal_id,"text":p["text"],"reason":p["reason"],"evidence":ids(&p)}));
            }
            Change::Restore { version, reason } => {
                valid(&reason, 300)?;
                if version >= self.version {
                    return Err("invalid_restore_version");
                }
                let old = if version == 0 {
                    json!({"text":"","evidence":[]})
                } else {
                    read(self.files, &format!("{PREFIX}version-{version}.json"))
                        .ok_or("invalid_restore_version")?
                };
                if version != 0 && old.get("evidence").is_some() && !self.spans(&ids(&old), false) {
                    return Err("inactive_evidence");
                }
                let mut v = json!({"restoredFrom":version,"reason":reason,"text":old["text"]});
                if old.get("evidence").is_some() {
                    v["evidence"] = old["evidence"].clone();
                }
                return self.revision(v);
            }
            Change::Candidate {
                category,
                text,
                evidence,
            } => {
                valid(&text, 180)?;
                self.sources(&evidence)?;
                if state
                    .items
                    .iter()
                    .any(|i| i.category == category && i.text.trim() == text.trim())
                {
                    return Err("duplicate_candidate");
                }
                state.items.push(Item {
                    id: id.clone(),
                    category,
                    text,
                    evidence,
                    updated: stamp,
                    checks: vec![],
                });
                json!({"id":id,"phase":self.phase(state.items.last().unwrap())})
            }
            Change::Check {
                id,
                supported,
                comparison,
                evidence,
            } => {
                valid(&comparison, 240)?;
                let i = state
                    .items
                    .iter_mut()
                    .find(|i| i.id == id)
                    .ok_or("unknown_candidate")?;
                if evidence.iter().any(|e| i.evidence.contains(e)) {
                    return Err("independent_evidence_required");
                }
                i.evidence.extend(evidence.clone());
                if evidence.is_empty() {
                    return Err("invalid_evidence");
                }
                self.sources(&i.evidence)?;
                i.updated = stamp.clone();
                i.checks.push(json!({"supported":supported,"comparison":comparison,"evidence":evidence,"at":stamp}));
                json!({"id":id,"phase":self.phase(i)})
            }
            Change::Checkpoint { id, note, external } => {
                valid(&note, 240)?;
                if !self.plans.iter().any(|p| p["id"] == id) {
                    return Err("inactive_intention");
                }
                let row = json!({"id":id,"note":note,"status":if external{"awaiting_external"}else{"in_progress"},"at":stamp});
                state.checkpoints.push(row.clone());
                row
            }
        };
        Ok((doc(STATE.into(), &json!(state)), saved))
    }
    fn revision(&self, mut v: Value) -> Result<(Document, Value), &'static str> {
        let version = self.version.checked_add(1).ok_or(INVALID)?;
        v["version"] = json!(version);
        v["recordedAt"] = json!(self.now.to_rfc3339());
        Ok((doc(format!("{PREFIX}version-{version}.json"), &v), v))
    }
}
