//! Background LLM budget reservation and usage settlement.
//!
//! Extracted from `reading.rs` so model billing is decoupled from
//! web/RSS subscription logic.

use crate::{companion::State, dialogue::Dialogues, notes::LocalTime};
use serde_json::{json, Value};

pub struct Meter {
    pub path: std::path::PathBuf,
    pub session: String,
    pub now: LocalTime,
}

/// Conservative local token reservation only. Provider `total_tokens` supersedes it on settlement.
pub fn estimate(text: &str) -> u64 {
    text.chars()
        .map(|c| {
            if c.is_ascii() {
                1u64
            } else if c.len_utf16() == 1 {
                3
            } else {
                8
            }
        })
        .sum::<u64>()
        .div_ceil(2)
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
        let units: u64 = wire
            .chars()
            .map(|c| match c {
                c if c.is_ascii_alphanumeric() || c == ' ' => 1,
                c if c.is_ascii() => 2,
                c if c.len_utf16() == 1 => 3,
                _ => 9,
            })
            .sum();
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

    #[test]
    fn chinese_reservations_are_not_utf8_bytes() {
        assert_eq!(estimate("今天好吗"), 6);
        assert_eq!(estimate("abcd"), 2);
    }
}
