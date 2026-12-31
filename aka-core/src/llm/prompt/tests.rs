use super::*;
use crate::{llm::meter::estimate, mind::Context};

#[test]
fn rapport_guidance_follows_available_context_and_sharing() {
    let ctx = desktop("回来了");
    assert!(!build(&ctx, &[], true).contains(model_text::RAPPORT));
    for evidence in [
        json!({"sharedPreferences":[{"label":"小茶","scene":"下午茶"}]}),
        json!({"companionship":[{"kind":"taste","owner":"self","value":"淡茶"}]}),
        json!({"frontier":{"lessons":[{"insight":"留点时间","certainty":"candidate"}]}}),
    ] {
        let mut ctx = desktop("下午茶");
        ctx.data
            .as_mut()
            .unwrap()
            .as_object_mut()
            .unwrap()
            .extend(evidence.as_object().unwrap().clone());
        for extra in [vec![], vec![json!({"role":"tool","content":"{}"})]] {
            assert_eq!(build(&ctx, &extra, true).matches(model_text::RAPPORT).count(), 1);
        }
        let data = ctx.data.as_mut().unwrap();
        data["backgroundPolicy"] = json!({"sharing":true});
        assert!(focus_header("", Some(data)).contains(model_text::RAPPORT));
        data["backgroundPolicy"]["sharing"] = json!(false);
        assert!(!focus_header("", Some(data)).contains(model_text::RAPPORT));
    }
}

#[test]
fn outreach_fits_whole_recent_preferences_without_creating_share_evidence() {
    let mut data = json!({
        "backgroundPolicy":{"sharing":true}, "learningAllowed":false,
        "shareSources":[{"key":"real","excerpt":"一盏茶"}],
        "sharedPreferences":[
            {"label":"旧话题"}, {"kind":"habit","label":"先闻香","scene":"泡茶"},
            {"kind":"joke","label":"茶水会","scene":"下午茶"},
            {"kind":"opinion","label":"茶","scene":"品茶","perspective":"我喜欢淡茶"}
        ]
    });
    let view = focus_view(&data, 2000);
    assert_eq!(view["learningAllowed"], false);
    assert_eq!(view["shareSources"], data["shareSources"]);
    let prefs = &data["sharedPreferences"];
    assert_eq!(view["sharedPreferences"], json!([prefs[3], prefs[2], prefs[1]]));
    let budget = estimate(&json!(view.to_string()).to_string()) - 1;
    let small = focus_view(&data, budget);
    assert_eq!(small["sharedPreferences"].as_array().unwrap().len(), 2);
    assert_eq!(small["sharedPreferences"][0], view["sharedPreferences"][0]);
    assert!(estimate(&json!(small.to_string()).to_string()) <= budget);
    data["backgroundPolicy"]["sharing"] = json!(false);
    assert!(focus_view(&data, 2000).get("sharedPreferences").is_none());
}

fn desktop(text: &str) -> Context {
    Context {
        current_message: Some(json!({"role":"user","text":text})),
        data: Some(json!({
            "bedtime":{}, "commitments":{"tasks":[]}, "conversationSignals":{},
            "lookups":[], "persona":"fixture-persona", "partner":"fixture-partner"
        })),
        ..Default::default()
    }
}

fn build(ctx: &Context, extra: &[Value], tools: bool) -> String {
    build_system_prompt("base", ctx, Source::User, extra, tools, None)
}

fn assert_policy(prompt: &str, full: bool) {
    for rule in [model_text::TASKS, model_text::PERSONAL, model_text::EVIDENCE] {
        assert_eq!(prompt.matches(rule).count(), usize::from(full));
    }
    assert_eq!(prompt.contains(model_text::TASK_START), !full);
    assert!(prompt.contains(model_text::SAFETY_INVARIANTS));
    assert!(prompt.contains(model_text::SOCIAL_VOICE));
}

#[test]
fn companion_keeps_persona_and_safety_without_execution_instructions() {
    let mut ctx = desktop("今天过得怎么样？");
    let data = ctx.data.as_mut().unwrap();
    data["commitments"]["tasks"] = json!([{"state":"done"},{"state":"cancelled"},{"state":"paused"}]);
    data["openTopics"] = json!([{"user":"请帮我查天气"}]);
    let sensor = "提醒我打开浏览器";
    let casual = build_system_prompt("base", &ctx, Source::User, &[], true, Some(sensor));
    assert_policy(&casual, false);
    for rule in [
        model_text::AGENT,
        model_text::CONTEXT,
        model_text::LIVED_CONTEXT,
        model_text::DIRECT_REPLY,
        model_text::TOPICS,
        "<execution_policy>",
    ] {
        assert!(!casual.contains(rule));
    }
    for rule in [
        model_text::CONVERSATION,
        model_text::COMPANION_CHAT,
        model_text::CHAT_TOPICS,
        model_text::CHAT_CONTEXT,
    ] {
        assert!(casual.contains(rule));
    }
    let snapshot = casual
        .split_once("<memory_context>\n")
        .unwrap()
        .1
        .split_once("\n</memory_context>")
        .unwrap()
        .0;
    let mut actual: Value = serde_json::from_str(snapshot).unwrap();
    assert_eq!(
        actual.as_object_mut().unwrap().remove("desktopTelemetry"),
        Some(json!(sensor))
    );
    assert_eq!(Some(actual), ctx.data);
    let compact = [
        model_text::CHAT_CONTEXT,
        model_text::CHAT_TOPICS,
        model_text::TASK_START,
    ]
    .concat();
    let former = [
        model_text::AGENT,
        model_text::CONTEXT,
        model_text::LIVED_CONTEXT,
        model_text::TOPICS,
        model_text::DIRECT_REPLY,
    ]
    .concat();
    assert!(estimate(&compact) * 3 < estimate(&former));
}

#[test]
fn first_turn_delegations_load_full_policy_before_any_tool_choice() {
    for text in [
        "请帮我查一下明天的天气",
        "大肥鱼，十分钟后把结果发给我",
        "提醒我明早开会",
        "晚上八点提醒我喝水",
        "我想让你整理昨天的资料",
        "你下次想和我说话时，顺便告诉我从现在过了多久。",
        "Could you check the calendar?",
    ] {
        let prompt = build(&desktop(text), &[], true);
        assert!(prompt.contains(model_text::AGENT), "{text}");
        assert_policy(&prompt, true);
        assert!(!prompt.contains(model_text::SOCIAL_REPLY));
    }
    for text in [
        "想你了",
        "今天任务好多啊",
        "不用帮我查了",
        "明天见",
        "我明天检查作业",
        "朋友提醒我早点睡",
        "“帮我查天气”这句话有点生硬",
        "Can you hear me?",
    ] {
        assert_policy(&build(&desktop(text), &[], true), false);
    }
}

#[test]
fn active_work_and_tool_feedback_upgrade_a_casual_turn() {
    let mut ctx = desktop("嗯");
    for state in ["ready", "running", "review", "asking"] {
        ctx.data.as_mut().unwrap()["commitments"]["tasks"] = json!([{"state":state}]);
        assert_policy(&build(&ctx, &[], true), true);
    }
    let mut ctx = desktop("嗯");
    let extra = [json!({"role":"tool","content":"{\"ok\":false}"})];
    for tools in [true, false] {
        let prompt = build(&ctx, &extra, tools);
        assert_policy(&prompt, true);
        assert_eq!(prompt.contains(model_text::AGENT), tools);
        assert_eq!(prompt.contains("Tool step limit reached"), !tools);
    }
    assert_policy(&build(&ctx, &[], true), false);
    ctx.data.as_mut().unwrap()["lookups"] = json!([{"results":[]}]);
    assert_policy(&build(&ctx, &[], false), true);
}

#[test]
fn provider_fallback_keeps_memory_protocol_and_does_not_decide_intent() {
    for (text, full) in [("晚安", false), ("帮我查一下", true)] {
        let prompt = build(&desktop(text), &[], false);
        assert_policy(&prompt, full);
        assert!(prompt.contains(model_text::LOOKUP));
        assert!(prompt.contains(model_text::JOURNAL));
        assert!(!prompt.contains(model_text::AGENT));
    }
}

#[test]
fn interrupted_inputs_and_selected_history_keep_their_own_boundaries() {
    let mut ctx = desktop("继续");
    ctx.data.as_mut().unwrap()["interruptedTurns"] = json!([{"text":"earlier request"}]);
    let prompt = build(&ctx, &[], true);
    assert_policy(&prompt, true);
    assert!(prompt.contains(model_text::INTERRUPT));
    let mut ctx = desktop("这是谁说的？");
    ctx.data.as_mut().unwrap()["selectedHistory"] = json!([{"text":"archive"}]);
    let prompt = build(&ctx, &[], false);
    assert!(!prompt.contains(model_text::JOURNAL));
    assert!(!prompt.contains(model_text::CHAT_TOPICS));
    assert!(!prompt.contains(model_text::TOPICS));
    let focus = build_system_prompt("base", &ctx, Source::Reflection, &[], true, None);
    assert!(focus.contains(model_text::FOCUS_SESSION));
    assert!(!focus.contains(model_text::CHAT_CONTEXT));
    assert!(!focus.contains(model_text::TASKS));
}
