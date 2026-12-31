//! Ephemeral signals for the next reply. No transcript, profile or preference writes.
use crate::{
    dialogue::{History, Source, Turn},
    journal::Visibility,
};
use serde_json::{json, Value};

pub(crate) fn visible(turn: &Turn, v: &Visibility) -> bool {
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
    #[serde(default, rename = "seriousLens")]
    serious_lens: String,
    #[serde(default, rename = "seriousExamples")]
    serious_examples: Vec<[String; 3]>,
}

const STOCK_TRANSITIONS: &[&str] = &[
    "本质上",
    "换个角度",
    "归根结底",
    "总而言之",
    "不可否认",
    "你说得很有道理",
    "你说得对，不过",
    "从另一个角度",
    "一方面",
    "另一方面",
];

const CONCEDE_PIVOTS: &[&str] = &[
    "我认",
    "我同意，但",
    "我赞同",
    "第一条",
    "第二点",
    "第三条",
    "至于",
];

fn library() -> &'static Library {
    static BANK: std::sync::OnceLock<Library> = std::sync::OnceLock::new();
    BANK.get_or_init(|| serde_json::from_str(include_str!("voice-examples.json"))
        .expect("invalid bundled voice examples"))
}

pub fn perspective() -> String {
    let bank = library();
    format!("\n{} {}\n", bank.perspective, bank.delivery)
}

fn strip_cues(text: &str) -> &str {
    let mut s = text.trim_start();
    while let Some(t) = s.strip_prefix('[').and_then(|v| v.split_once(']')) {
        if cue(s).is_none() && !t.0.starts_with("act:") && !t.0.starts_with("move:") {
            break;
        }
        s = t.1.trim_start();
    }
    s.trim()
}

fn has_numbered_list(text: &str) -> bool {
    let has_one = text.contains("1.") || text.contains("1、") || text.contains("第一");
    let has_two = text.contains("2.") || text.contains("2、") || text.contains("第二");
    has_one && has_two
}

fn exchange_median_chars(recent: &[&Turn]) -> Option<usize> {
    if recent.len() < 2 {
        return None;
    }
    let mut lens = Vec::with_capacity(recent.len() * 2);
    for t in recent {
        let u = crate::notes::split_input(&t.text).1.trim().chars().count();
        let a = strip_cues(&t.reply).chars().count();
        if u > 0 {
            lens.push(u);
        }
        if a > 0 {
            lens.push(a);
        }
    }
    if lens.len() < 2 {
        return None;
    }
    lens.sort_unstable();
    Some(lens[lens.len() / 2])
}

fn convergence(recent: &[&Turn], text: &str) -> Option<Value> {
    let transitions: usize = recent
        .iter()
        .take(2)
        .map(|t| {
            let reply = strip_cues(&t.reply);
            STOCK_TRANSITIONS.iter().filter(|p| reply.contains(**p)).count()
        })
        .sum();
    let pivots: usize = recent
        .iter()
        .take(2)
        .map(|t| {
            let reply = strip_cues(&t.reply);
            CONCEDE_PIVOTS.iter().filter(|p| reply.contains(**p)).count()
        })
        .sum();
    let mirrored = recent.first().is_some_and(|last| {
        let user_prev = crate::notes::split_input(&last.text).1;
        let reply_prev = strip_cues(&last.reply);
        let u_start: String = words(user_prev).chars().take(2).collect();
        let a_start: String = words(reply_prev).chars().take(2).collect();
        let same_open = u_start.chars().count() >= 2 && u_start == a_start;
        let same_list = has_numbered_list(reply_prev)
            && (has_numbered_list(user_prev) || has_numbered_list(text));
        let u_paras = user_prev.split("\n\n").filter(|s| !s.trim().is_empty()).count();
        let a_paras = reply_prev.split("\n\n").filter(|s| !s.trim().is_empty()).count();
        let u_len = user_prev.trim().chars().count();
        let a_len = reply_prev.chars().count();
        let same_essay = u_paras >= 2
            && a_paras >= 2
            && u_len >= 120
            && a_len >= 120
            && u_len.abs_diff(a_len) * 4 <= u_len.max(a_len);
        same_open || same_list || same_essay
    });
    if transitions == 0 && pivots < 2 && !mirrored {
        return None;
    }
    Some(json!({
        "stockTransitionsInLastTwo": transitions,
        "concedePivotsInLastTwo": pivots,
        "mirroredStructure": mirrored,
    }))
}

fn serious_rhythm(text: &str, recent: &[&Turn]) -> Option<&'static str> {
    let bank = &library().serious_examples;
    if bank.is_empty() {
        return None;
    }
    let mut best = None;
    let mut high = 0usize;
    for [_, inputs, line] in bank {
        if recent.iter().any(|t| t.reply.contains(line.as_str())) {
            continue;
        }
        let score = crate::mind::terms(text)
            .intersection(&crate::mind::terms(inputs))
            .count();
        if score > high {
            high = score;
            best = Some(line.as_str());
        }
    }
    if best.is_some() {
        return best;
    }
    let idx = (text.chars().count() + recent.len()) % bank.len();
    bank.iter()
        .cycle()
        .skip(idx)
        .take(bank.len())
        .find(|[_, _, line]| !recent.iter().any(|t| t.reply.contains(line.as_str())))
        .map(|[_, _, line]| line.as_str())
}

// Only surface a rhythm on current evidence. Never use the reply as a fact or search key.
fn rhythm(text: &str, recent: &[&Turn], serious: bool) -> Option<&'static str> {
    if !serious && text.chars().count() <= 120 {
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
        if best.is_some() {
            return best;
        }
    }
    if serious {
        return serious_rhythm(text, recent);
    }
    None
}

/// Compact post-history fallback anchor for long or serious chats to curb attention decay and convergence.
pub fn turn_anchor(data: &Value, visible_turns: usize) -> Option<String> {
    let signals = data.get("conversationSignals").filter(|v| v.is_object())?;
    let sustained = signals["sustainedTurns"].as_u64().unwrap_or(0);
    let median = signals["recentExchangeMedianChars"].as_u64().unwrap_or(0);
    let has_convergence = signals.get("convergenceSignals").is_some_and(Value::is_object);
    let serious_sustained = sustained >= 4 && median >= 45;
    if visible_turns < 8 && !has_convergence && !serious_sustained {
        return None;
    }
    let mut parts = vec![
        "Literal-first: treat only spoken words and visible cues as facts; never mind-read unstated feelings or motives.".to_owned(),
    ];
    let lens = data["seriousLens"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(library().serious_lens.as_str());
    if serious_sustained && !lens.is_empty() {
        parts.push(lens.to_owned());
    }
    if has_convergence {
        parts.push("Break mirrored phrasing, point-by-point replies, and concede-then-pivot openers; pick one angle in your own rhythm.".to_owned());
    }
    Some(parts.join(" "))
}

fn last_expression(reply: &str) -> Option<&str> {
    reply.lines().rev().find_map(|line| {
        let end = line.trim_end();
        end.ends_with(']').then(|| end.rfind('[').and_then(|i| cue(&end[i..])))
            .flatten().or_else(|| cue(line))
    })
}

fn continuity(recent: &[&Turn], text: &str, gap: Option<i64>, serious: bool) -> Value {
    let mut signals = json!({});
    if let Some(line) = rhythm(text, recent, serious) {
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
    let median_exchange = exchange_median_chars(&recent);
    let serious = text.chars().count() > 45
        || (recent.len() >= 2 && median_exchange.is_some_and(|m| m >= 45));
    let mut result = json!({
        "recentExpressionsOldestFirst":cues,
        "questionsInLastThree":questions,
        "repeatedOpening":repeated,
        "afterPause":gap.is_some_and(|s| s >= 1800),
        "unfinishedInput":data["interruptedTurns"].as_array().is_some_and(|a| !a.is_empty()),
        "energy":data["frontier"]["affect"]["energy"],
        "sustainedTurns":recent.len()
    });
    if let Some(m) = median_exchange {
        result["recentExchangeMedianChars"] = json!(m);
    }
    if let Some(conv) = convergence(&recent, text) {
        result["convergenceSignals"] = conv;
    }
    result["thread"] = continuity(&recent, text, gap, serious);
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
    fn voice_is_shared_by_chat_and_outreach_but_not_private_focus() {
        use crate::model::build_system_prompt;
        let mut ctx = crate::mind::Context::default();
        let build = |ctx: &crate::mind::Context, source| {
            build_system_prompt("persona", ctx, source, &[], true, None)
        };
        let examples = &perspective();
        let library: Value = serde_json::from_str(include_str!("voice-examples.json")).unwrap();
        assert!(library["examples"].as_array().unwrap().iter().all(|row| row.as_array().unwrap().len() == 3));
        ctx.data = Some(json!({"conversationSignals": {}, "backgroundPolicy":{"sharing":false}}));
        assert!(build(&ctx, Source::User).contains(examples));
        ctx.data.as_mut().unwrap()["backgroundPolicy"]["sharing"] = json!(true);
        let spontaneous = build(&ctx, Source::Reflection);
        assert!(spontaneous.contains(examples));
        assert!(spontaneous.contains(crate::model_text::SOCIAL_VOICE));
        ctx.data.as_mut().unwrap()["backgroundPolicy"]["sharing"] = json!(false);
        let quiet = build(&ctx, Source::Reflection);
        assert!(!quiet.contains(examples));
        assert!(!quiet.contains(crate::model_text::SOCIAL_VOICE));
    }

    #[test]
    fn each_voice_example_is_reachable_without_recent_history() {
        let bank = library();
        for [scene, inputs, line] in &bank.examples {
            assert!(inputs.split_whitespace().any(|input| {
                rhythm(input, &[], false) == Some(line.as_str())
            }), "unreachable example: {scene}");
        }
        for [scene, input, line] in &bank.serious_examples {
            assert_eq!(rhythm(input, &[], true), Some(line.as_str()), "{scene}");
        }
    }

    #[test]
    fn a_boundary_can_replace_a_recent_joke_without_reusing_it() {
        let mut h = sample();
        let view = Visibility::default();
        let data = json!({"learningAllowed":false});
        let turn = h.turns.last_mut().unwrap();
        turn.text = "偷懒了".to_owned();
        turn.reply = rhythm(&turn.text, &[], false).unwrap().to_owned();
        let expected = rhythm("别叫我", &[], false).unwrap();
        assert_ne!(expected, turn.reply);
        let signals = frame(&data, &h, &view, "别叫我小笨蛋");
        assert_eq!(signals["thread"]["fictionalRhythm"], expected);
        assert_eq!(rhythm("别叫我小笨蛋", &[], false), Some(expected));
        for (request, refusal, boundary) in [
            ("快夸我", "我不是想让你表扬我", "别夸我"),
            ("快逗我笑", "别逗我笑", "别逗我"),
        ] {
            let accepted = rhythm(request, &[], false).unwrap();
            let declined = rhythm(refusal, &[], false).unwrap();
            assert_ne!(accepted, declined);
            assert_eq!(Some(declined), rhythm(boundary, &[], false));
        }
    }

    #[test]
    fn short_context_tracks_changes_without_reusing_examples() {
        let mut h = sample();
        let view = Visibility::default();
        let bank = library();
        assert!(bank.examples.len() >= 100);
        assert!(bank.examples.iter().all(|row| row.iter().all(|s| !s.is_empty())));
        let scene = &bank.examples[0][1];
        assert!(rhythm(scene, &[], false).is_some());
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
            h.append(Turn { replied_at: None, delivery_id: None, task_ids: None, memory_id:None, references:vec![],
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

    #[test]
    fn serious_context_and_convergence_respect_visibility() {
        let mut h = History::default();
        let long_u = "我觉得在设计长期陪伴系统时，最重要的是把记忆边界和行为约束写死，否则模型一到长对话就容易飘。";
        let long_a = "本质上这确实是一个权衡，换个角度看：1. 边界要清楚；2. 也要留出灵活空间。";
        for _ in 0..4 {
            h.append(Turn { replied_at: None,
                delivery_id: None, task_ids: None,
                memory_id: None,
                references: vec![],
                source: Source::User,
                text: long_u.into(),
                reply: long_a.into(),
            });
        }
        let v = Visibility::default();
        let a = frame(&json!({}), &h, &v, "1. 我还是更看重可控性；2. 否则出了问题很难排查。");
        assert_eq!(a["sustainedTurns"], 4);
        assert!(a["recentExchangeMedianChars"].as_u64().unwrap() >= 45);
        assert_eq!(a["convergenceSignals"]["stockTransitionsInLastTwo"], 4);
        assert_eq!(a["convergenceSignals"]["mirroredStructure"], true);
        assert!(a["thread"]["fictionalRhythm"].is_string());

        // Withdrawing all turns must clear convergence and serious rhythm evidence.
        for t in &mut h.turns {
            t.memory_id = Some("hidden".into());
        }
        let b = frame(&json!({}), &h, &v, "嗯");
        assert_eq!(b["sustainedTurns"], 0);
        assert!(b["convergenceSignals"].is_null());
        assert!(b["recentExchangeMedianChars"].is_null());
    }

    #[test]
    fn turn_anchor_only_fires_when_needed_and_stays_compact() {
        assert!(turn_anchor(&json!({}), 12).is_none());
        let calm = json!({"conversationSignals": {"sustainedTurns": 2, "recentExchangeMedianChars": 12}});
        assert!(turn_anchor(&calm, 3).is_none());

        let long_chat = turn_anchor(&calm, 8).unwrap();
        assert!(long_chat.contains("Literal-first"));
        assert!(!long_chat.contains(&library().serious_lens));
        assert!(long_chat.chars().count() < 600);

        let conv = json!({
            "seriousLens": "Custom lens: test edge cases first.",
            "conversationSignals": {
                "sustainedTurns": 2,
                "convergenceSignals": {"stockTransitionsInLastTwo": 2, "mirroredStructure": false}
            }
        });
        let anchor = turn_anchor(&conv, 2).unwrap();
        assert!(anchor.contains("Literal-first"));
        assert!(anchor.contains("Break mirrored phrasing"));
        assert!(!anchor.contains("Custom lens"));

        let deep = json!({
            "seriousLens": "Custom lens: test edge cases first.",
            "conversationSignals": {"sustainedTurns": 4, "recentExchangeMedianChars": 60}
        });
        let deep_anchor = turn_anchor(&deep, 4).unwrap();
        assert!(deep_anchor.contains("Custom lens: test edge cases first."));
    }
}
