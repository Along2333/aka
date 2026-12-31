use super::*;

impl State {
    pub fn learn(&mut self, a: &Value, msg: &Value, v: &Visibility, t: LocalTime) -> Reply {
        if !self.config.learning && a["action"] != "forget" && a["action"] != "quiet" {
            return Err("learning_disabled");
        }
        let quote = field(a, "quote", 180).map_err(|_| "invalid_quote")?;
        let text = msg["text"].as_str().ok_or("missing_user_text")?;
        if !text.contains(quote)
            || !live(msg, v)
            || !v.line(&a.to_string())
            || v.hidden_messages.contains(msg["id"].as_str().unwrap_or(""))
        {
            return Err("missing_source");
        }
        let kind = field(a, "kind", 20).map_err(|_| "invalid_kind")?;
        if !matches!(
            kind,
            "interest"
                | "style"
                | "boundary"
                | "habit"
                | "goal"
                | "temporary"
                | "memory"
                | "shared"
                | "feedback"
                | "emotion"
                | "taste"
        ) {
            return Err("invalid_kind");
        }
        let mut topic = field(a, "topic", 48).map_err(|_| "invalid_topic")?;
        let scene = a["scene"]
            .as_str()
            .unwrap_or("")
            .trim()
            .chars()
            .take(64)
            .collect::<String>();
        let action = field(a, "action", 16).map_err(|_| "invalid_action")?;
        let mut k = key_for(kind, topic, &scene);
        if action == "correct" {
            let requested = a["key"].as_str().unwrap_or(&k);
            let candidates: Vec<_> = self.visible(v).into_iter()
                .filter(|r| r["kind"] == kind && r["scene"].as_str().unwrap_or("") == scene)
                .map(|r| json!({"key":r["key"],"topic":r["topic"]})).collect();
            if !candidates.iter().any(|r| r["key"] == requested) {
                return Ok(json!({"ok":false,"error":"unknown_correction_target",
                    "candidates":candidates.into_iter().take(12).collect::<Vec<_>>()}));
            }
            k = requested.to_owned();
            // Keep the canonical topic stable for later correction, withdrawal and opt-out.
            topic = self.rows.iter().find(|r| r["key"] == k).and_then(|r| r["topic"].as_str())
                .ok_or("invalid_topic")?;
        }
        if action == "quiet" && kind == "boundary" {
            self.quiet_until =
                t.timestamp() + a["minutes"].as_i64().unwrap_or(60).clamp(1, 1440) * 60;
            return Ok(json!({"quietUntil":self.quiet_until}));
        }
        if !matches!(action, "infer" | "explicit" | "correct" | "forget" | "counter") {
            return Err("invalid_action");
        }
        if action == "forget" {
            self.remove(&k);
            return Ok(json!({"forgotten":true}));
        }
        if self.muted.contains(&k) {
            return Err("topic_disabled");
        }
        if self
            .withdrawn
            .iter()
            .any(|p| p["key"] == k && p["source"] == msg["id"])
        {
            return Err("missing_source");
        }
        if action == "counter" {
            let Some(pos) = self.rows.iter().position(|r| r["key"] == k && live(r, v)) else {
                return Err("unknown_preference");
            };
            let mut row = self.rows[pos].clone();
            let item = evidence_for(msg, quote, t);
            let mut counters = row["counters"].as_array().cloned().unwrap_or_default();
            if !counters
                .iter()
                .any(|c| c["source"] == item["source"] || c["day"] == item["day"])
            {
                counters.push(item);
            }
            row["counters"] = json!(counters);
            if !recount(&mut row, v) {
                return Err("missing_source");
            }
            let active = row["active"].clone();
            let counter_count = row["counterCount"].clone();
            let contested = row["contested"].clone();
            self.rows[pos] = row;
            return Ok(json!({"active":active,"counters":counter_count,"contested":contested}));
        }
        let value = field(a, "value", 180).map_err(|_| "invalid_value")?;
        let stance = a["stance"]
            .as_str()
            .map(str::trim)
            .filter(|s| matches!(*s, "aligned" | "differ" | "own"));
        let prior = self
            .visible(v)
            .iter()
            .find(|r| r["key"] == k && live(r, v))
            .cloned()
            .unwrap_or(Value::Null);
        let same = prior["value"] == value;
        if (action == "infer" || action == "explicit")
            && prior["active"] == true
            && same
            && prior["explicit"] == true
        {
            return Ok(json!({"active":true,"unchanged":true}));
        }
        if !same && !prior.is_null() && action == "infer" && prior["active"] == true {
            return Err("confirm_correction");
        }
        if prior["edited"] == true && !same && action != "correct" {
            return Err("confirm_correction");
        }
        let mut history = prior["history"].as_array().cloned().unwrap_or_default();
        if !same && !prior.is_null() {
            history.insert(
                0,
                json!({"value":prior["value"],"source":prior["source"],"day":prior["day"]}),
            );
            history.truncate(5)
        }
        let mut sources = if same && action == "infer" {
            prior["sources"].as_array().cloned().unwrap_or_default()
        } else {
            vec![]
        };
        let counters = if same && action == "infer" {
            prior["counters"].as_array().cloned().unwrap_or_default()
        } else {
            vec![]
        };
        let item = evidence_for(msg, quote, t);
        if !sources
            .iter()
            .any(|p| p["source"] == item["source"] || p["day"] == item["day"])
        {
            sources.push(item.clone());
        }
        let mut row = json!({"proof":[msg["id"]],"sources":sources,"counters":counters,"key":k,"kind":kind,"topic":topic,"value":value,"scene":scene,"source":msg["id"],"quote":quote,"day":item["day"],"at":item["at"],"count":1,"active":action!="infer","history":history,"explicit":action!="infer"});
        if let Some(st) = stance {
            row["stance"] = json!(st);
        }
        if !recount(&mut row, v) {
            return Err("missing_source");
        }
        let count = row["count"].clone();
        let active = row["active"].clone();
        self.rows.retain(|r| r["key"] != k);
        if self.rows.len() >= 500 {
            if let Some(pos) = self.rows.iter().rposition(|r| r["active"] != true) {
                self.rows.remove(pos);
            }
        }
        if self.rows.len() >= 500 {
            return Err("review_profile_capacity");
        }
        self.rows.insert(0, row);
        Ok(json!({"active":active,"days":count}))
    }
    pub(super) fn remove(&mut self, k: &str) {
        for r in self.rows.iter().filter(|r| r["key"] == k) {
            for id in r["proof"].as_array().into_iter().flatten() {
                let p = json!({"key":k,"source":id});
                if !self.withdrawn.contains(&p) {
                    self.withdrawn.push(p)
                }
            }
        }
        self.rows.retain(|r| r["key"] != k);
        if !self.muted.iter().any(|m| m == k) {
            self.muted.push(k.to_string())
        }
    }
    pub fn visible(&self, v: &Visibility) -> Vec<Value> {
        self.rows
            .iter()
            .cloned()
            .filter_map(|mut r| recount(&mut r, v).then_some(r))
            .collect()
    }
    pub fn context(&self, v: &Visibility, t: i64, query: &str) -> Value {
        let terms = crate::mind::terms(query);
        let mut items = Vec::new();
        for r in self.visible(v) {
            let explicit = r["explicit"] == true;
            if r["active"] != true || (!self.config.learning && !explicit) {
                continue;
            }
            let age = (t - r["at"].as_i64().unwrap_or(0)).max(0) / DAY;
            let kind = r["kind"].as_str().unwrap_or("");
            if (kind == "temporary" && age >= 3) || (kind == "emotion" && age >= 1) {
                continue;
            }
            let scene_str = r["scene"].as_str().unwrap_or("").trim();
            let scene_hits = if scene_str.is_empty() {
                0
            } else {
                terms.intersection(&crate::mind::terms(scene_str)).count()
            };
            let topic_hits = terms
                .intersection(&crate::mind::terms(&format!(
                    "{} {}",
                    r["topic"], r["value"]
                )))
                .count();
            let hits = topic_hits + scene_hits * 2;
            if !explicit && age >= 90 && hits == 0 {
                continue;
            }
            let permanent = matches!(kind, "boundary" | "memory" | "feedback");
            if !query.trim().is_empty()
                && !scene_str.is_empty()
                && !permanent
                && hits == 0
                && matches!(kind, "style" | "habit")
            {
                continue;
            }
            if kind == "shared" && hits == 0 && age > 2 {
                continue;
            }
            let counters = r["counterCount"].as_i64().unwrap_or(0);
            let weight = hits as i64 * 6
                + if permanent { 15 } else { (8 - age / 7).max(0) }
                + r["count"].as_i64().unwrap_or(1).min(5)
                - counters * 4;
            let owner = if kind == "taste" { "self" } else { "user" };
            let mut entry = json!({"key":r["key"],"source":r["source"],"at":r["at"],"quote":r["quote"],"kind":kind,"owner":owner,"topic":r["topic"],"value":r["value"],"scene":r["scene"],"day":r["day"],"evidence":r["count"]});
            if kind == "memory" {
                entry = json!({"key":r["key"],"kind":kind,"topic":r["topic"],"scene":r["scene"],
                    "source":r["source"],"speaker":"user","reportedAtUnix":r["at"],"quote":r["quote"],
                    "assistantInterpretationThen":r["value"]});
            } else {
                entry["explicit"] = json!(explicit);
            }
            if let Some(st) = r["stance"].as_str() {
                entry["stance"] = json!(st);
            }
            if counters > 0 {
                entry["counters"] = json!(counters);
            }
            if r["contested"] == true {
                entry["contested"] = json!(true);
            }
            items.push((weight, entry))
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.0));
        json!(items.into_iter().take(16).map(|x| x.1).collect::<Vec<_>>())
    }
}
