//! Saved intentions share the existing intentions.json identifiers and state transitions.
use crate::store::Document;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Companion,
    #[default]
    Personal,
    Shared,
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Paused,
    Done,
    Dropped,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Intention {
    id: String,
    summary: String,
    kind: Kind,
    status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    created_at: String,
    updated_at: String,
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Plans {
    next: u64,
    intentions: Vec<Intention>,
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
}

impl Default for Plans {
    fn default() -> Self {
        Self {
            next: 1,
            intentions: vec![],
            extra: Default::default(),
        }
    }
}

const INVALID: &str = "invalid_intentions";

impl Plans {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let plans: Self = serde_json::from_str(text).map_err(|_| INVALID)?;
        let mut seen = HashSet::new();
        if plans.next == 0 || plans.next > 9_007_199_254_740_991 {
            return Err(INVALID);
        }
        for item in &plans.intentions {
            let id = item
                .id
                .strip_prefix('i')
                .and_then(|v| v.parse::<u64>().ok())
                .ok_or(INVALID)?;
            if id == 0
                || id >= plans.next
                || item.id != format!("i{id}")
                || !seen.insert(id)
                || item.summary.trim().is_empty()
                || item.summary.encode_utf16().count() > 160
                || item
                    .note
                    .as_ref()
                    .is_some_and(|s| s.encode_utf16().count() > 280)
                || chrono::DateTime::parse_from_rfc3339(&item.created_at).is_err()
                || chrono::DateTime::parse_from_rfc3339(&item.updated_at).is_err()
            {
                return Err(INVALID);
            }
        }
        plans.limits()?;
        Ok(plans)
    }

    fn limits(&self) -> Result<(), &'static str> {
        let mut active = 0;
        let mut paused = 0;
        for p in &self.intentions {
            match p.status {
                Status::Active => active += 1,
                Status::Paused => paused += 1,
                _ => (),
            }
        }
        if active > 5 || active + paused > 12 {
            return Err("intention_limit");
        }
        Ok(())
    }

    pub fn visible(&self, view: &crate::journal::Visibility) -> Vec<Value> {
        self.intentions.iter().filter_map(|p| {
            let row = json!({"id":p.id,"kind":p.kind,"summary":p.summary,"note":p.note,
                "status":p.status,"updatedAt":p.updated_at,"createdAt":p.created_at});
            view.line(&row.to_string()).then_some(row)
        }).collect()
    }

    pub fn active(&self) -> Vec<Value> {
        self.intentions
            .iter()
            .filter(|p| p.status == Status::Active)
            .map(|p| json!({"id":p.id,"kind":p.kind,"summary":p.summary,"note":p.note}))
            .collect()
    }

    pub fn create(
        &mut self,
        summary: String,
        kind: Kind,
        now: &str,
    ) -> Result<Value, &'static str> {
        let summary = summary.trim();
        if summary.is_empty()
            || summary.encode_utf16().count() > 160
            || summary.contains('\0')
            || self.next >= 9_007_199_254_740_991
        {
            return Err("invalid_intention");
        }
        if self
            .intentions
            .iter()
            .any(|p| matches!(p.status, Status::Active | Status::Paused) && p.summary == summary)
        {
            return Err("duplicate_intention");
        }
        let item = Intention {
            id: format!("i{}", self.next),
            summary: summary.to_string(),
            kind,
            status: Status::Active,
            note: None,
            created_at: now.into(),
            updated_at: now.into(),
            extra: Default::default(),
        };
        let result = json!(item);
        self.intentions.push(item);
        self.next += 1;
        self.limits()?;
        Ok(result)
    }

    pub fn update(
        &mut self,
        id: &str,
        status: Status,
        note: Option<String>,
        now: &str,
    ) -> Result<Value, &'static str> {
        let item = self
            .intentions
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("unknown_intention")?;
        if !matches!(item.status, Status::Active | Status::Paused) {
            return Err("intention_closed");
        }
        if let Some(note) = note {
            if note.encode_utf16().count() > 280 || note.contains('\0') {
                return Err("invalid_intention");
            }
            item.note = (!note.trim().is_empty()).then(|| note.trim().into());
        }
        item.status = status;
        item.updated_at = now.into();
        let result = json!(item);
        self.limits()?;
        Ok(result)
    }

    pub fn document(&self) -> Document {
        Document {
            key: "intentions.json".into(),
            text: json!(self).to_string(),
        }
    }
}
