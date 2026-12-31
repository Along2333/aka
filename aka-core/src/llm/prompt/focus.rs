//! Budgeted memory view for autonomous turns.

use crate::llm::meter::estimate;
use serde_json::{json, Value};

// Keep identity and the present intact. Fit whole observations into the
// remaining wire budget, including JSON escaping, without changing the store.
pub(crate) fn focus_view(data: &Value, budget: u64) -> Value {
    let mut view = json!({});
    for key in [
        "persona",
        "traits",
        "partner",
        "localTime",
        "backgroundPolicy",
        "learningAllowed",
        "personalDecisionAvailable",
    ] {
        if let Some(v) = data.get(key) {
            view[key] = v.clone();
        }
    }
    view["commitments"]["desktop"] = data["commitments"]["desktop"].clone();
    view["frontier"]["affect"] = data["frontier"]["affect"].clone();
    let facts = &data["runtimeObservations"];
    for key in [
        "earlierQuestion",
        "unobservedSecondsBeforeOpen",
        "sinceLastUserMessage",
    ] {
        if let Some(v) = facts.get(key) {
            view["runtimeObservations"][key] = v.clone();
        }
    }

    let fits = |v: &Value| estimate(&json!(v.to_string()).to_string()) <= budget;
    view["shareSources"] = json!([]);
    view["memories"] = json!([]);
    if let Some(status) = data.get("bedtime") {
        view["bedtime"] = status.clone();
        view["routine"]["lastRestMode"] = data["routine"]["lastRestMode"].clone();
        // Keep the outcome even if subsequent unrelated events evicted the rest of the cycle.
        if let Some(last) = data["restTimeline"].as_array().and_then(|a| a.last()) {
            view["restTimeline"] = json!([last]);
        }
    }
    let add_lessons = |view: &mut Value, skip: usize, count: usize| {
        let lessons = data["frontier"]["lessons"].as_array().into_iter().flatten();
        for lesson in lessons
            .rev()
            .filter(|l| l["insight"].is_string())
            .skip(skip)
            .take(count)
        {
            let mut candidate = view.clone();
            if candidate["frontier"]["lessons"].is_null() {
                candidate["frontier"]["lessons"] = json!([]);
            }
            candidate["frontier"]["lessons"]
                .as_array_mut()
                .unwrap()
                .insert(0, lesson.clone());
            if fits(&candidate) {
                *view = candidate;
            }
        }
    };
    add_lessons(&mut view, 0, 1);
    // A correction can outlive the recent dialogue and miss a query-based recall.
    if let Some(record) = data["handoffs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["source"]["evidence"] == "user_quote")
    {
        let mut candidate = view.clone();
        candidate["handoffs"] = json!([{
            "id": record["id"],
            "at": record["source"]["occurredAt"],
            "role": "user",
            "quote": record["source"]["quote"]
        }]);
        if fits(&candidate) {
            view = candidate;
        }
    }
    // Keep a decision with its evidence even in the smaller autonomous prompt.
    for key in ["intentions", "otherActionsNewestFirst"] {
        for row in data["agency"][key].as_array().into_iter().flatten().take(2) {
            let mut candidate = view.clone();
            let mut compact = row.clone();
            if let Some(obj) = compact.as_object_mut() {
                obj.remove("createdAt");
                if obj.contains_key("at") {
                    obj.remove("startedAt");
                }
            }
            if let Some(items) = compact
                .get_mut("actionsNewestFirst")
                .and_then(Value::as_array_mut)
            {
                items.truncate(2);
            }
            if candidate["agency"][key].is_null() {
                candidate["agency"][key] = json!([]);
            }
            candidate["agency"][key]
                .as_array_mut()
                .unwrap()
                .push(compact);
            if fits(&candidate) {
                view = candidate;
            } else {
                break;
            }
        }
    }
    for event in data["agency"]["changesOldestFirst"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .take(3)
    {
        let mut candidate = view.clone();
        let changes = &mut candidate["agency"]["changesOldestFirst"];
        if changes.is_null() {
            *changes = json!([]);
        }
        changes.as_array_mut().unwrap().insert(0, event.clone());
        if let Some(id) = event["inputId"].as_str() {
            candidate["agency"]["messagesByInputId"][id] =
                data["agency"]["messagesByInputId"][id].clone();
        }
        if fits(&candidate) {
            view = candidate;
        }
    }
    // Use the same evidence as a conversation. Bound the projection, not the underlying record.
    if let Some(tasks) = data["commitments"]["tasks"].as_array() {
        for t in tasks.iter().take(4) {
            let mut candidate = view.clone();
            let mut row = json!({
                "id": t["id"],
                "intentionId": t["intentionId"],
                "origin": t["origin"],
                "state": t["state"],
                "step": t["step"],
                "total": t["total"],
                "goal": t["goal"].as_str().unwrap_or_default().chars().take(90).collect::<String>(),
                "verifiedEvidence": t["verifiedEvidence"],
                "lastStatus": t["last"]["status"]
            });
            for k in ["reason", "result"] {
                if let Some(s) = t[k].as_str().filter(|s| !s.is_empty()) {
                    row[k] = json!(s.chars().take(100).collect::<String>());
                }
            }
            if candidate["commitments"]["tasks"].is_null() {
                candidate["commitments"]["tasks"] = json!([]);
            }
            candidate["commitments"]["tasks"]
                .as_array_mut()
                .unwrap()
                .push(row);
            if fits(&candidate) {
                view = candidate;
            } else {
                break;
            }
        }
    }
    if let Some(rows) = data["restTimeline"].as_array() {
        for event in rows.iter().rev().skip(1) {
            let mut candidate = view.clone();
            if let Some(list) = candidate["restTimeline"].as_array_mut() {
                list.insert(0, event.clone());
                if fits(&candidate) {
                    view = candidate;
                } else {
                    break;
                }
            }
        }
    }
    if let Some(entries) = data["myRecentExperiences"].as_array() {
        for item in entries.iter().rev().take(5) {
            let mut candidate = view.clone();
            if candidate["myRecentExperiences"].is_null() {
                candidate["myRecentExperiences"] = json!([]);
            }
            candidate["myRecentExperiences"]
                .as_array_mut()
                .unwrap()
                .insert(0, item.clone());
            if fits(&candidate) {
                view = candidate;
            }
        }
    }
    if let Some(rows) = data["routine"]["recentRestNewestFirst"].as_array() {
        for row in rows.iter().take(6) {
            let mut candidate = view.clone();
            let history = &mut candidate["routine"]["recentRestNewestFirst"];
            if history.is_null() {
                *history = json!([]);
            }
            history.as_array_mut().unwrap().push(row.clone());
            if fits(&candidate) {
                view = candidate;
            } else {
                break;
            }
        }
    }
    if view["frontier"]["lessons"].is_array() {
        add_lessons(&mut view, 1, 2);
    }
    for key in [
        "lastBackgroundAttempt",
        "lastActivity",
        "previousObservationAtUnix",
    ] {
        if let Some(v) = facts.get(key).filter(|v| !v.is_null()) {
            let mut candidate = view.clone();
            candidate["runtimeObservations"][key] = v.clone();
            if fits(&candidate) {
                view = candidate;
            }
        }
    }
    if let Some(rows) = facts["recentSamplesNewestFirst"].as_array() {
        let mut candidate = view.clone();
        candidate["runtimeObservations"]["recentSamplesNewestFirst"] =
            json!(rows.iter().take(2).collect::<Vec<_>>());
        if fits(&candidate) {
            view = candidate;
        }
    }
    // Only return tool identity and observation time. Summaries may contain private screen text.
    if let Some(rows) = data["frontier"]["recentActions"]
        .as_array()
        .filter(|rows| !rows.is_empty())
    {
        let mut candidate = view.clone();
        candidate["frontier"]["recentActions"] = json!(rows
            .iter()
            .rev()
            .take(3)
            .map(|r| json!({"at": r["at"], "tool": r["tool"]}))
            .collect::<Vec<_>>());
        if fits(&candidate) {
            view = candidate;
        }
    }
    if data["personalActivity"]["suggestionOnly"] == false {
        let mut candidate = view.clone();
        candidate["personalActivity"] = data["personalActivity"].clone();
        if fits(&candidate) {
            view = candidate;
        }
    }
    let mut seen = std::collections::HashSet::new();
    for key in ["selfModel", "projects", "seeds", "unsharedDiscoveries"] {
        if let Some(v) = data["frontier"].get(key) {
            let mut candidate = view.clone();
            candidate["frontier"][key] = v.clone();
            if fits(&candidate) {
                view = candidate;
            }
        }
    }
    // One item from each source before adding more from the same list.
    for index in 0..3 {
        for key in [
            "memories",
            "shareSources",
            "sharedPreferences",
            "companionship",
            "preferences",
            "intentions",
            "notes",
        ] {
            let Some(rows) = data[key].as_array() else {
                continue;
            };
            // Daily appends new and corrected preferences at the end.
            let row = if key == "sharedPreferences" {
                if data["backgroundPolicy"]["sharing"] != true {
                    continue;
                }
                rows.iter().rev().nth(index)
            } else {
                rows.get(index)
            };
            let Some(row) = row else {
                continue;
            };
            let mut item = row.clone();
            if let Some(summary) = row["summary"].as_str() {
                if seen.contains(summary) {
                    continue;
                }
                if let Some(obj) = item.as_object_mut() {
                    obj.remove("sources");
                }
            }
            let mut candidate = view.clone();
            if candidate[key].is_null() {
                candidate[key] = json!([]);
            }
            candidate[key].as_array_mut().unwrap().push(item);
            if fits(&candidate) {
                if let Some(summary) = row["summary"].as_str() {
                    seen.insert(summary);
                }
                view = candidate;
            }
        }
    }
    view
}
