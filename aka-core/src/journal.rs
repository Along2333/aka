//! A selected turn has one event. Every derived line references that event.
use crate::{dialogue::Source, notes::LocalTime, store::Document};
use chrono::{DateTime, SecondsFormat};
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};

pub const EVENTS: &str = "workspace/ueca/events/";
pub const SCHEMA: &str = "workspace/ueca/schema-version.json";
const INVALID: &str = "invalid_memory_entry";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WrittenReply {
    pub reply: String,
    pub memory: Entry,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub summary: String,
    quote: Option<String>,
    message_id: Option<String>,
    partner: Option<String>,
    interest: Option<String>,
    pending: Option<String>,
    pub supersedes: Option<String>,
    invalid_at: Option<String>,
}

pub struct Origin<'a> {
    pub id: &'a str,
    pub source: Source,
    pub input: &'a str,
    pub occurred: LocalTime,
    pub recorded: LocalTime,
    pub revision: i64,
    pub turn: i64,
}

impl Entry {
    pub fn documents(
        &self,
        origin: Origin,
        files: &HashMap<String, String>,
        hits: &[serde_json::Value],
    ) -> Result<Vec<Document>, &'static str> {
        let Origin {
            id,
            source,
            input,
            occurred,
            recorded,
            revision,
            turn,
        } = origin;
        let user = matches!(source, Source::User);
        for text in [
            Some(&self.summary),
            self.quote.as_ref(),
            self.partner.as_ref(),
            self.interest.as_ref(),
            self.pending.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            if text.trim().is_empty()
                || text.chars().count() > 180
                || text.chars().any(char::is_control)
                || text.contains("[memory:")
            {
                return Err(INVALID);
            }
        }
        let historical = if let Some(id) = &self.message_id {
            if !user {
                return Err("invalid_memory_evidence");
            }
            let message = hits
                .iter()
                .find(|m| m["id"].as_str() == Some(id.as_str()))
                .ok_or("unknown_history_source")?;
            Some(crate::transcript::evidence(
                message,
                self.quote.as_deref().ok_or("missing_memory_evidence")?,
            )?)
        } else {
            if hits.iter().any(|m| m["interrupted"] != true) && self.quote.is_none() {
                return Err("missing_memory_evidence");
            }
            if let Some(q) = self
                .quote
                .as_ref()
                .filter(|q| user && !input.contains(q.as_str()))
            {
                Some(crate::transcript::evidence(
                    crate::transcript::interrupted_quote(hits, q)?,
                    q,
                )?)
            } else {
                None
            }
        };
        if historical.is_some() && (self.partner.is_some() || self.supersedes.is_some()) {
            return Err("invalid_memory_evidence");
        }
        if (historical.is_none() && self.quote.as_ref().is_some_and(|q| !input.contains(q)))
            || ((self.partner.is_some() || self.supersedes.is_some())
                && (!user || self.quote.is_none()))
        {
            return Err("invalid_memory_evidence");
        }
        if let Some(until) = &self.invalid_at {
            if DateTime::parse_from_rfc3339(until).map_err(|_| INVALID)? <= recorded {
                return Err("invalid_memory_expiry");
            }
        }
        let stamp = occurred.to_rfc3339_opts(SecondsFormat::Millis, false);
        let speaker = if user { "user" } else { "desktop" };
        let evidence = match (user, self.quote.is_some()) {
            _ if historical
                .as_ref()
                .is_some_and(|m| m["role"] == "assistant") =>
            {
                "assistant_quote"
            }
            (true, true) => "user_quote",
            (false, true) => "observation",
            _ => "inference",
        };
        let mut event = json!({
            "id":id,"kind":"conversation","summary":self.summary,
            "verification":if self.quote.as_deref()==Some(self.summary.as_str()){"source-linked"}else{"inferred"},
            "recordedAt":recorded.to_rfc3339_opts(SecondsFormat::Millis,false),
            "source":{"type":"aka.turn","id":id,"occurredAt":stamp,"role":speaker,
                "origin":"aka","messageId":user.then(||format!("aka:{id}")),
                "evidence":evidence,"quote":self.quote,"revision":revision,"turn":turn},
            "details":{"partner":self.partner,"interest":self.interest,"pending":self.pending}
        });
        if let Some(mut source) = historical {
            source["id"] = json!(id);
            event["source"] = source;
        }
        if let Some(previous) = &self.supersedes {
            event["supersedes"] = json!(previous);
        }
        if let Some(until) = &self.invalid_at {
            event["invalidAt"] = json!(until);
        }
        let mut docs = vec![Document {
            key: format!("{EVENTS}{id}.json"),
            text: event.to_string(),
        }];
        if !files.contains_key(SCHEMA) {
            docs.push(Document {
                key: SCHEMA.into(),
                text: r#"{"version":1}"#.into(),
            });
        }
        let day = occurred.date_naive();
        let month = day.format("%Y-%m");
        let mut append = |path: String, body: &str| {
            let key = format!("workspace/{path}");
            let mut text = files.get(&key).cloned().unwrap_or_default();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&format!("## {day}\n{stamp} [memory:{id}] {body}\n"));
            docs.push(Document { key, text });
        };
        let mut line = format!("summary: {}", self.summary);
        if let Some(q) = &self.quote {
            line.push_str(&format!(" | {evidence}: {q}"));
        }
        append(format!("log/{month}.md"), &line);
        let mut handoff = format!("summary: {}", self.summary);
        if let Some(next) = &self.pending {
            handoff.push_str(&format!(" | pending: {next}"));
        }
        append(format!("handoffs/continuity-{month}.md"), &handoff);
        if let Some(profile) = &self.partner {
            append(
                "partner/continuity-preferences.md".into(),
                &format!("inferred: {profile}"),
            );
        }
        if let Some(note) = &self.interest {
            append(
                "interests/continuity.md".into(),
                &format!("inferred: {note}"),
            );
        }
        Ok(docs)
    }
}

#[derive(Default)]
pub struct Visibility {
    pub active: HashSet<String>,
    pub blocked: HashSet<String>,
    pub hidden_messages: HashSet<String>,
    // Only supersession allows independent receipts to outlive a hidden source.
    pub corrected_messages: HashSet<String>,
}

impl Visibility {
    pub fn allows(&self, text: &str) -> bool {
        !self.blocked.iter().any(|s| text.contains(s))
    }
    pub fn line(&self, text: &str) -> bool {
        if let Some((_, tail)) = text.split_once("[memory:") {
            if !tail
                .split_once(']')
                .is_some_and(|(id, _)| self.active.contains(id))
            {
                return false;
            }
        }
        self.allows(text)
    }
    pub fn filter(&self, text: &str) -> String {
        text.lines()
            .filter(|line| self.line(line))
            .collect::<Vec<_>>()
            .join("\n")
    }
}
