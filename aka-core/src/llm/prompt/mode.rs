//! Prompt detail only. Tool access, scheduling and receipt checks stay with the runtime.
use crate::{dialogue::Source, mind::Context};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Standard,
    Companion,
    Task,
}

impl Mode {
    pub(super) fn for_turn(context: &Context, source: Source, extra: &[Value]) -> Self {
        let Some(data) = context.data.as_ref() else {
            return Self::Standard;
        };
        if !matches!(source, Source::User) || !data["commitments"].is_object() {
            return Self::Standard;
        }
        let active = data["commitments"]["tasks"].as_array().is_some_and(|tasks| {
            tasks.iter().any(|task| {
                task["processing"] == true
                    || matches!(
                        task["state"].as_str(),
                        Some("ready" | "running" | "review" | "asking")
                    )
            })
        });
        // A private lookup can return evidence without a function-call message.
        if active
            || !extra.is_empty()
            || data["lookups"].as_array().is_some_and(|rows| !rows.is_empty())
            || data["interruptedTurns"]
                .as_array()
                .is_some_and(|rows| !rows.is_empty())
            || data.get("selectedHistory").is_some()
        {
            return Self::Task;
        }
        let request = context.current_message.as_ref().and_then(|m| m["text"].as_str());
        if request.is_some_and(delegation_hint) {
            Self::Task
        } else {
            Self::Companion
        }
    }
}

// First-turn fallback before the model has selected any tools. Only read user clauses,
// never the rendered prompt, which may contain observations, examples or retrieved text.
fn delegation_hint(text: &str) -> bool {
    const REQUESTS: &[&str] = &[
        "帮我",
        "替我",
        "麻烦你",
        "帮忙",
        "交给你",
        "委托你",
        "我想让你",
        "安排一下",
        "提醒我",
        "记得提醒",
        "记住",
        "查一下",
        "查一查",
        "搜索",
        "搜一下",
        "打开",
        "设置闹钟",
        "创建任务",
        "取消任务",
        "继续执行",
        "执行任务",
        "整理一下",
        "总结一下",
        "给我查",
        "给我搜",
        "给我写",
        "给我设",
        "给我整理",
        "给我发",
        "定个闹钟",
    ];
    const TIMED: &[&str] = &[
        "分钟后",
        "小时后",
        "今晚",
        "明早",
        "秒后",
        "待会",
        "等会",
        "稍后",
        "下次",
        "明天",
        "每天",
        "定时",
    ];
    const ACTIONS: &[&str] = &[
        "帮我",
        "替我",
        "提醒",
        "告诉我",
        "通知我",
        "发给我",
        "查",
        "搜索",
        "整理",
        "汇报",
        "执行",
        "叫我",
    ];
    text.split(['。', '！', '？', '，', ',', '\n', '；', ';'])
        .any(|clause| {
            let line = clause.trim();
            if line.starts_with(['“', '‘', '「', '《', '"', '`', '>'])
                || ["不用", "不要", "别", "不必", "如果", "假如"]
                    .iter()
                    .any(|s| line.starts_with(s))
            {
                return false;
            }
            let direct = line.trim_start_matches("大肥鱼").trim_start();
            let direct = direct.strip_prefix('请').unwrap_or(direct).trim_start();
            let direct = direct.strip_prefix('你').unwrap_or(direct);
            let direct = ["能不能", "能否", "能", "可以", "先"]
                .iter()
                .find_map(|prefix| direct.strip_prefix(prefix))
                .unwrap_or(direct)
                .trim_start();
            if REQUESTS.iter().any(|s| direct.starts_with(s))
                || (direct.contains("告诉我") && direct.contains("过了多久"))
            {
                return true;
            }
            if !direct.starts_with(['我', '他', '她'])
                && (TIMED.iter().any(|s| direct.contains(s))
                    || direct.split_once('点').is_some_and(|(time, _)| {
                        time.ends_with(|c: char| c.is_ascii_digit() || "一二三四五六七八九十两".contains(c))
                    }))
                && ACTIONS.iter().any(|s| direct.contains(s))
            {
                return true;
            }
            let lower = line.to_ascii_lowercase();
            let english = ["please ", "could you ", "can you ", "would you "]
                .iter()
                .find_map(|prefix| lower.strip_prefix(prefix))
                .unwrap_or(&lower);
            [
                "help me ",
                "remind me ",
                "schedule ",
                "set an alarm",
                "look up ",
                "search for ",
                "open ",
                "check ",
                "summarize ",
                "send me ",
            ]
            .iter()
            .any(|s| english.starts_with(s))
        })
}
