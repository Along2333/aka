//! Short, attributed excerpts retained independently of the recent-turn window.
use crate::journal::Visibility;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const CAPACITY: usize = 8;
const MAX_QUOTE: usize = 120;

#[derive(Serialize, Deserialize)]
pub struct Topic {
    id: String,
    at: String,
    #[serde(flatten)]
    quotes: Quotes,
    references: Vec<String>,
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Quotes {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    user: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    assistant: String,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Changes {
    open: Vec<Quotes>,
    close: Vec<String>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Topics(Vec<Topic>);

impl Topics {
    pub fn present(&mut self, view: &Visibility) -> Value {
        self.0.retain(|t| {
            t.references.iter().all(|id| view.active.contains(id))
                && view.allows(&t.quotes.user)
                && view.allows(&t.quotes.assistant)
        });
        Value::Array(
            self.0
                .iter()
                .map(|t| json!({"id":t.id,"at":t.at,"quotes":t.quotes}))
                .collect(),
        )
    }

    pub fn apply(&mut self, changes: Changes, user: &str, reply: &str, at: &str, refs: &[String]) {
        self.0.retain(|t| !changes.close.contains(&t.id));
        for quotes in changes.open {
            let valid = |part: &str, source: &str| {
                part.is_empty()
                    || (!part.trim().is_empty()
                        && part.chars().count() <= MAX_QUOTE
                        && !part.chars().any(char::is_control)
                        && source.contains(part))
            };
            if self.0.len() >= CAPACITY {
                break;
            }
            if (quotes.user.is_empty() && quotes.assistant.is_empty())
                || !valid(&quotes.user, user)
                || !valid(&quotes.assistant, reply)
                || self.0.iter().any(|t| t.quotes == quotes)
            {
                continue;
            }
            self.0.push(Topic {
                id: uuid::Uuid::new_v4().to_string(),
                at: at.to_owned(),
                quotes,
                references: refs.to_vec(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invented_or_swapped_quotes_and_hides_withdrawn_sources() {
        let mut topics = Topics::default();
        let changes=serde_json::from_value(json!({"open":[
            {"user":"made up"}, {"assistant":"my story"}, {"user":"tell me more"},
            {"user":"my story","assistant":"tell me more"}, {"user":"my story","assistant":"tell me more"}
        ]})).unwrap();
        topics.apply(changes, "my story", "tell me more", "now", &["e".into()]);
        let mut view = Visibility::default();
        view.active.insert("e".into());
        assert_eq!(topics.present(&view).as_array().unwrap().len(), 1);
        view.active.clear();
        assert_eq!(topics.present(&view), json!([]));
    }
}
