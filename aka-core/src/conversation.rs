//! Ephemeral signals for the next reply. No transcript, profile or preference writes.
use crate::{
    dialogue::{History, Source, Turn},
    journal::Visibility,
};
use serde_json::{json, Value};

fn visible(turn: &Turn, v: &Visibility) -> bool {
    matches!(turn.source, Source::User)
        && turn.references.iter().all(|id| v.active.contains(id))
        && turn.memory_id.as_ref().is_none_or(|id| v.active.contains(id))
        && v.allows(&turn.text) && v.allows(&turn.reply)
}

fn cue(text: &str) -> Option<&str> {
    let mut rest = text;
    let mut last = None;
    for _ in 0..4 {
        let Some((tag, tail)) = rest.trim_start().strip_prefix('[').and_then(|s| s.split_once(']')) else { break };
        rest = tail;
        let named = tag.strip_prefix("act:").unwrap_or(tag);
        last = match named {
            "开心" | "星星眼" | "happy" => Some("joy"),
            "好奇" => Some("curious"),
            "难过" => Some("sad"),
            "平静" => Some("calm"),
            "害羞" => Some("blush"),
            "偷笑" => Some("smug"),
            "calm" | "joy" | "curious" | "sad" | "blush" | "pout" | "sleepy"
                | "surprise" | "surprised" | "angry" | "shy" | "smug" | "thinking" => Some(named),
            _ => last,
        };
    }
    last
}

fn words(text: &str) -> String {
    let mut s = text.trim_start();
    while let Some(t) = s.strip_prefix('[').and_then(|v| v.split_once(']')) {
        if cue(s).is_none() && !t.0.starts_with("act:") { break; }
        s = t.1.trim_start();
    }
    s.chars().filter(|c| c.is_alphanumeric()).take(6).collect()
}

#[derive(serde::Deserialize)]
struct Library {
    perspective: String,
    #[serde(rename = "optionalDelivery")]
    delivery: String,
    examples: Vec<[String; 3]>,
}

fn library() -> &'static Library {
    static BANK: std::sync::OnceLock<Library> = std::sync::OnceLock::new();
    BANK.get_or_init(|| serde_json::from_str(include_str!("voice-examples.json"))
        .expect("invalid bundled voice examples"))
}

pub fn perspective() -> String {
    let bank = library();
    let anchors = bank.examples.iter().filter(|row| row[0] != "reference").collect::<Vec<_>>();
    json!({"perspective": bank.perspective, "optionalDelivery": bank.delivery, "examples": anchors}).to_string()
}

// Only surface a rhythm on current evidence. Never use the reply as a fact or search key.
fn rhythm(text: &str, recent: &[&Turn]) -> Option<&'static str> {
    if text.chars().count() > 120 { return None; }
    let mut best = None;
    let mut high = 0;
    for [_, inputs, line] in &library().examples {
        let score = inputs.split_whitespace().filter(|s| text.contains(s))
            .map(|s| s.chars().count()).max().unwrap_or(0);
        if score <= high || recent.iter().any(|t| t.reply.contains(line.as_str())) { continue; }
        if recent.iter().take(3).any(|t| {
            let prior = crate::notes::split_input(&t.text).1;
            inputs.split_whitespace().any(|s| prior.contains(s))
        }) { continue; }
        high = score;
        best = Some(line.as_str());
    }
    best
}

fn last_expression(reply: &str) -> Option<&str> {
    reply.lines().rev().find_map(|line| {
        let end = line.trim_end();
        end.ends_with(']').then(|| end.rfind('[').and_then(|i| cue(&end[i..])))
            .flatten().or_else(|| cue(line))
    })
}

fn continuity(recent: &[&Turn], text: &str, gap: Option<i64>) -> Value {
    let mut signals = json!({});
    if let Some(line) = rhythm(text, recent) {
        signals["fictionalRhythm"] = json!(line);
    }
    let terms = crate::mind::terms(text);
    let overlaps = recent.iter().enumerate().filter_map(|(i, turn)| {
        let prior = crate::mind::terms(crate::notes::split_input(&turn.text).1);
        terms.intersection(&prior).any(|s| s.chars().count() >= 2).then_some(i + 1)
    }).take(3).collect::<Vec<_>>();
    signals["overlapTurnsAgo"] = json!(overlaps);
    signals["shortTurnRun"] = json!(recent.iter().take_while(|t| {
        crate::notes::split_input(&t.text).1.trim().chars().count() <= 12
    }).count());
    if let Some((i, mood)) = recent.iter().enumerate().find_map(|(i, t)| {
        last_expression(&t.reply).filter(|s| *s != "calm").map(|m| (i, m))
    }) {
        signals["lastAccent"] = json!({"expression":mood,"turnsAgo":i+1,
            "secondsSinceLastReply":gap});
    }
    signals
}

pub fn frame(data: &Value, h: &History, v: &Visibility, text: &str) -> Value {
    let gap = data["runtimeObservations"]["secondsSinceLastDirectReply"].as_i64();
    let mut recent = h.turns.iter().rev().filter(|t| visible(t, v)).take(6).collect::<Vec<_>>();
    if gap.is_some_and(|s| s >= 1800) { recent.clear(); }
    let mut cues = recent.iter().take(3).map(|t| last_expression(&t.reply)).collect::<Vec<_>>();
    cues.reverse();
    let questions = recent.iter().take(3).filter(|t| t.reply.contains(['?', '？'])).count();
    let starts = recent.iter().map(|t| words(&t.reply)).collect::<Vec<_>>();
    let repeated = starts.first().filter(|s| s.chars().count() >= 2).is_some_and(|s| {
        let prefix = s.chars().take(2).collect::<String>();
        starts.iter().skip(1).any(|prior| prior.starts_with(&prefix))
    });
    let mut result = json!({
        "recentExpressionsOldestFirst":cues,
        "questionsInLastThree":questions,
        "repeatedOpening":repeated,
        "afterPause":gap.is_some_and(|s| s >= 1800),
        "unfinishedInput":data["interruptedTurns"].as_array().is_some_and(|a| !a.is_empty()),
        "energy":data["frontier"]["affect"]["energy"]
    });
    result["thread"] = continuity(&recent, text, gap);
    if data["learningAllowed"] != true { return result; }
    let current = crate::mind::terms(text);
    let mut ranked = vec![];
    for (i, pref) in data["sharedPreferences"].as_array().into_iter().flatten().enumerate() {
        if !v.allows(&pref.to_string()) { continue; }
        let scene = pref["scene"].as_str().unwrap_or_default();
        let label = pref["label"].as_str().unwrap_or_default();
        let matched = crate::mind::terms(scene).intersection(&current).count() * 2
            + crate::mind::terms(label).intersection(&current).count();
        if matched > 0 {
            ranked.push((i, matched, pref["userDays"].as_u64().unwrap_or(0).min(3)));
        }
    }
    ranked.sort_by_key(|&(_, relevance, days)| std::cmp::Reverse((relevance, days)));
    result["possiblePreferenceIndices"] = json!(ranked.iter().take(2).map(|x| x.0).collect::<Vec<_>>());

    // Infer conversational pace from repeated user turns only. Never learn assistant wording.
    let mut lengths = recent.iter().map(|t| crate::notes::split_input(&t.text).1.trim().chars().count())
        .filter(|&n| n > 0 && n <= 120).collect::<Vec<_>>();
    if lengths.len() >= 3 {
        lengths.sort_unstable();
        result["recentUserMedianChars"] = json!(lengths[lengths.len()/2]);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_are_scoped_to_direct_desktop_chat() {
        use crate::model::build_system_prompt;
        let mut ctx = crate::mind::Context::default();
        let build = |ctx: &crate::mind::Context, source| {
            build_system_prompt("persona", ctx, source, &[], true, None)
        };
        let examples = &perspective();
        let library: Value = serde_json::from_str(include_str!("voice-examples.json")).unwrap();
        assert!(library["examples"].as_array().unwrap().iter().all(|row| row.as_array().unwrap().len() == 3));
        assert!(!build(&ctx, Source::User).contains(examples));
        ctx.data = Some(json!({"conversationSignals": {}, "backgroundPolicy":{"sharing":false}}));
        assert!(build(&ctx, Source::User).contains(examples));
        let quiet = build(&ctx, Source::Reflection);
        assert!(!quiet.contains(examples));
        assert!(!quiet.contains(crate::model_text::SOCIAL_VOICE));
    }

    #[test]
    fn short_context_tracks_changes_without_reusing_examples() {
        let mut h = sample();
        let view = Visibility::default();
        let bank = library();
        assert!(bank.examples.len() >= 100);
        assert!(bank.examples.iter().all(|row| row.iter().all(|s| !s.is_empty())));
        let scene = &bank.examples[0][1];
        assert!(rhythm(scene, &[]).is_some());
        h.turns[2].text = scene.clone();
        h.turns[2].reply = "[joy] Ha\nAh [sad]".into();
        let a = frame(&json!({}), &h, &view, scene);
        assert_eq!(a["thread"]["lastAccent"]["expression"], "sad");
        assert_eq!(a["thread"]["overlapTurnsAgo"], json!([1]));
        assert!(a["thread"]["fictionalRhythm"].is_null());
        let b = frame(&json!({"runtimeObservations":{"secondsSinceLastDirectReply":1900}}), &h, &view, "");
        assert!(b["thread"]["lastAccent"].is_null());
        assert!(b["thread"]["fictionalRhythm"].is_null());
        assert_eq!(b["thread"]["shortTurnRun"], 0);
        h.turns[2].references.push("withdrawn".into());
        let c = frame(&json!({}), &h, &view, scene);
        assert!(c["thread"]["fictionalRhythm"].is_string());
        assert_eq!(c["thread"]["overlapTurnsAgo"], json!([]));
    }

    fn sample() -> History {
        let mut h = History::default();
        for (question, reply) in [("one","[sad] Hmm?"),("two","[calm] Okay."),("three","[joy] Hmm!")] {
            h.append(Turn { delivery_id:None, memory_id:None, references:vec![],
                source:Source::User, text:question.into(), reply:reply.into() });
        }
        h
    }

    #[test]
    fn pace_and_style_only_use_visible_evidence() {
        assert_eq!(cue("[move:left][开心] 嗯"), Some("joy"));
        assert_eq!(cue("[act:smug]"), Some("smug"));
        let mut h = sample();
        let data = json!({"learningAllowed":true,"sharedPreferences":[
            {"scene":"写作","label":"甲"},{"scene":"夜跑","label":"乙"},{"scene":"夜跑","label":"丙","userDays":3}]});
        let v = Visibility::default();
        let a = frame(&data,&h,&v,"夜跑");
        assert_eq!(a["possiblePreferenceIndices"],json!([2,1]));
        assert_eq!(a["recentUserMedianChars"],3);
        assert_eq!(a["repeatedOpening"],true);
        assert_eq!(a["questionsInLastThree"],1);
        h.turns[0].memory_id = Some("hidden".into());
        h.turns[1].source = Source::Reflection;
        let b = frame(&data,&h,&v,"");
        assert_eq!(b["recentExpressionsOldestFirst"],json!(["joy"]));
        assert_eq!(b["questionsInLastThree"],0);
        assert!(b["recentUserMedianChars"].is_null());
        assert_eq!(b["repeatedOpening"],false);
        assert!(!b.to_string().contains("Hmm"));
    }

    #[test]
    fn pauses_reset_delivery_habits_and_learning_can_be_off() {
        let h = sample();
        let v = Visibility::default();
        let a = frame(&json!({"learningAllowed":false}),&h,&v,"");
        assert!(a["recentUserMedianChars"].is_null());
        assert!(a["possiblePreferenceIndices"].is_null());
        let b = frame(&json!({"learningAllowed":true,"runtimeObservations":{"secondsSinceLastDirectReply":1800}}),&h,&v,"");
        assert_eq!(b["recentExpressionsOldestFirst"],json!([]));
        assert_eq!(b["afterPause"],true);
    }
}
