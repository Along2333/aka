//! One explicit local-time interval, independent of inferred routines, reminders and model calls.
use crate::{autonomy::Policy, dialogue::Dialogues, notes::LocalTime, Reply};
use chrono::{Duration, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bedtime {
    start: i64,
    end: i64,
    label: String,
    #[serde(default)]
    entered: bool,
}
impl Bedtime {
    fn new(now: LocalTime, start: NaiveTime, end: NaiveTime, tonight: bool) -> Option<Self> {
        if start == end {
            return None;
        }
        let today = now.date_naive();
        let mut a = now
            .offset()
            .from_local_datetime(&today.and_time(start))
            .single()?;
        let mut b = now
            .offset()
            .from_local_datetime(&today.and_time(end))
            .single()?;
        if end < start {
            if now < b && !tonight {
                a -= Duration::days(1)
            } else {
                b += Duration::days(1)
            }
        } else if now >= b {
            return None;
        }
        Some(Self {
            start: a.timestamp(),
            end: b.timestamp(),
            label: format!(
                "{} 至 {}",
                a.format("%m月%d日 %H:%M"),
                b.format("%m月%d日 %H:%M")
            ),
            entered: false,
        })
    }
    fn label(&self) -> String {
        self.label.clone()
    }
}
impl Policy {
    pub fn in_bed(&self) -> bool {
        self.bedtime.as_ref().is_some_and(|b| b.entered)
    }
    fn release_bed(&mut self, t: LocalTime) {
        if self.in_bed() {
            self.sleeping = false;
            self.scheduled_rest = false;
            self.manual_until = t.timestamp() + 12 * 3600;
        }
        self.bedtime = None;
    }
    fn reconcile(&mut self, t: LocalTime) {
        let Some(b) = self.bedtime.as_mut() else {
            return;
        };
        if t.timestamp() >= b.end {
            let end = b.end;
            let entered = b.entered;
            self.release_bed(t);
            if entered {
                self.manual_until = end + 12 * 3600;
            }
        } else if t.timestamp() >= b.start {
            self.sleeping = true;
            self.scheduled_rest = false;
            b.entered = true;
        }
    }
}
impl Dialogues {
    pub fn sync_bed(&mut self, t: LocalTime) -> Result<Policy, &'static str> {
        let p = self.policy()?;
        if p.bedtime.as_ref().is_some_and(|b| {
            t.timestamp() >= b.end || t.timestamp() >= b.start && (!b.entered || !p.sleeping)
        }) {
            self.update_policy(|p| {
                p.reconcile(t);
                Ok(())
            })
        } else {
            Ok(p)
        }
    }
    pub fn bed_status(&mut self, t: LocalTime) -> Reply {
        let p = self.sync_bed(t)?;
        Ok(
            json!({
                "sleeping": p.sleeping,
                "sleepingNow": p.sleeping,
                "scheduled": p.bedtime.is_some(),
                "bedtimeActive": p.in_bed(),
                "bedtime": p.bedtime.as_ref().map(Bedtime::label)
            }),
        )
    }
    pub fn bed_request(
        &mut self,
        text: &str,
        t: LocalTime,
    ) -> Result<Option<String>, &'static str> {
        let s = text
            .trim()
            .trim_end_matches(['。', '！', '!'])
            .replace([' ', '\t'], "")
            .replace('：', ":");
        let p = self.sync_bed(t)?;
        if p.session != "desktop" {
            return Ok(None);
        }
        if matches!(s.as_str(), "/sleep" | "查看睡眠预约" | "查看睡觉预约") {
            return Ok(Some(match &p.bedtime {
                Some(b) => format!(
                    "{}，{}。",
                    b.label(),
                    if b.entered {
                        "正在床上休息"
                    } else {
                        "已预约上床"
                    }
                ),
                None => "没有待执行的睡眠预约。".into(),
            }));
        }
        if matches!(
            s.as_str(),
            "/sleepcancel"
                | "取消睡眠预约"
                | "取消睡觉预约"
                | "取消上床预约"
                | "取消今晚的睡眠预约"
        ) || p.in_bed()
            && matches!(
                s.as_str(),
                "醒醒" | "起床" | "起床啦" | "起床吧" | "起来吧" | "现在起床" | "醒来" | "该起床了"
            )
        {
            if p.bedtime.is_none() {
                return Ok(Some("没有待取消的睡眠预约。".into()));
            }
            self.update_policy(|p| {
                p.release_bed(t);
                Ok(())
            })?;
            return Ok(Some(
                if p.in_bed() {
                    "起来啦，已结束这次睡眠。"
                } else {
                    "已取消这次上床预约。"
                }
                .into(),
            ));
        }
        let command = text.trim().starts_with("/sleep ");
        let bedtime = ["上床", "睡觉", "睡眠", "睡到", "睡姿", "去睡", "入睡"]
            .iter()
            .any(|w| s.contains(w));
        if !command
            && (!bedtime
                || (s.starts_with('我') && !s.contains('你'))
                || s.contains("睡眠记录")
                || s.contains("睡眠质量")
                || s.contains("睡眠时间是")
                || [
                    "昨天",
                    "昨晚",
                    "之前",
                    "刚才",
                    "为什么",
                    "怎么",
                    "没有",
                    "没能",
                    "没睡",
                    "不要上床",
                    "别上床",
                    "不要睡",
                    "我准备",
                    "我打算",
                    "我的作息",
                    "我昨",
                    "我想睡",
                    "别睡",
                    "不许",
                    "不想",
                    "不用",
                    "取消",
                    "比如",
                    "假如",
                    "如果",
                    "我会",
                    "我要睡",
                    "我睡",
                    "我要上床",
                    "我上床",
                    "我去睡",
                    "提醒我",
                    "记录",
                    "日志",
                    "？",
                    "?",
                    "“",
                    "”",
                    "「",
                    "」",
                    "\"",
                    "难道",
                    "能否",
                    "是否",
                ]
                .iter()
                .any(|w| s.contains(w)))
        {
            return Ok(None);
        }
        let usage = "还没有设置预约。请发送 /sleep 23:30 08:00，按本地时间执行一次。";
        let times = if command {
            text.trim()
                .split_whitespace()
                .skip(1)
                .map(|x| NaiveTime::parse_from_str(&x.replace('：', ":"), "%H:%M"))
                .collect::<Result<Vec<_>, _>>()
                .unwrap_or_default()
        } else {
            clocks(&s)
        };
        if !command && times.len() < 2 && !s.contains("预约") {
            return Ok(None);
        }
        if times.len() != 2
            || s.contains("每天")
            || s.contains("每晚")
            || s.contains("以后都")
            || s.contains("后天")
            || s.contains("明晚")
            || s.contains("明天晚上")
            || s.starts_with("明天")
            || s.starts_with("明早")
        {
            return Ok(Some(usage.into()));
        }
        let tonight = s.contains("今晚")
            || s.contains("今天晚上")
            || s.contains("明早")
            || s.contains("明天");
        let Some(b) = Bedtime::new(t, times[0], times[1], tonight) else {
            return Ok(Some(usage.into()));
        };
        let label = b.label();
        let saved = self.update_policy(|p| {
            p.release_bed(t);
            p.bedtime = Some(b);
            p.reconcile(t);
            Ok(())
        })?;
        let receipt = if saved.in_bed() {
            "已进入睡眠时段"
        } else {
            "已预约上床"
        };
        Ok(Some(format!(
            "{receipt}，{label}。中途重启也会继续睡，到点起床。"
        )))
    }
    pub fn sleep_tool(&mut self, args: &Value, t: LocalTime) -> Reply {
        let action = args["action"].as_str().map(str::trim).unwrap_or("status");
        match action {
            "status" => self.bed_status(t),
            "wake" | "cancel" => {
                self.update_policy(|p| {
                    p.release_bed(t);
                    p.sleeping = false;
                    p.scheduled_rest = false;
                    Ok(())
                })?;
                Ok(json!({"ok":true,"sleeping":false,"bedtimeActive":false,"bedtime":null}))
            }
            "sleep_now" => {
                let end_dt = if let Some(raw_end) = args["end"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let end_time = parse_hhmm(raw_end).ok_or("invalid_end_time")?;
                    let mut candidate = t.offset().from_local_datetime(&t.date_naive().and_time(end_time)).single().ok_or("invalid_end_time")?;
                    if candidate <= t {
                        candidate += Duration::days(1);
                    }
                    candidate
                } else {
                    let mins = args["durationMinutes"].as_i64().unwrap_or(480).clamp(15, 720);
                    t + Duration::minutes(mins)
                };
                let b = Bedtime {
                    start: t.timestamp(),
                    end: end_dt.timestamp(),
                    label: format!("{} 至 {}", t.format("%m月%d日 %H:%M"), end_dt.format("%m月%d日 %H:%M")),
                    entered: false,
                };
                let label = b.label();
                let saved = self.update_policy(|p| {
                    p.release_bed(t);
                    p.bedtime = Some(b);
                    p.reconcile(t);
                    Ok(())
                })?;
                Ok(json!({
                    "ok": true,
                    "confirmed": true,
                    "scheduled": true,
                    "sleeping": saved.sleeping,
                    "sleepingNow": saved.sleeping,
                    "bedtime": label,
                    "note": "You are now asleep until the wake-up time; this persists across restarts."
                }))
            }
            "schedule" => {
                let start_raw = args["start"].as_str().map(str::trim).ok_or("missing_start_time")?;
                let end_raw = args["end"].as_str().map(str::trim).ok_or("missing_end_time")?;
                let start_time = parse_hhmm(start_raw).ok_or("invalid_start_time")?;
                let end_time = parse_hhmm(end_raw).ok_or("invalid_end_time")?;
                let b = Bedtime::new(t, start_time, end_time, true).ok_or("invalid_bedtime_range")?;
                let label = b.label();
                let saved = self.update_policy(|p| {
                    p.release_bed(t);
                    p.bedtime = Some(b);
                    p.reconcile(t);
                    Ok(())
                })?;
                let note = if saved.sleeping {
                    "Bedtime is confirmed and you are now asleep; persists across restarts."
                } else {
                    "Bedtime is confirmed and saved; it persists across restarts and will automatically put you to sleep at the scheduled start time. No user command or extra confirmation is needed."
                };
                Ok(json!({
                    "ok": true,
                    "confirmed": true,
                    "scheduled": true,
                    "sleeping": saved.sleeping,
                    "sleepingNow": saved.sleeping,
                    "bedtime": label,
                    "note": note
                }))
            }
            _ => Err("invalid_sleep_action"),
        }
    }
}
fn parse_hhmm(raw: &str) -> Option<NaiveTime> {
    let cleaned = raw.trim().replace('：', ":");
    let (h, m) = cleaned.split_once(':')?;
    let hour: u32 = h.trim().parse().ok()?;
    let min: u32 = m.trim().parse().ok()?;
    if hour == 24 && min == 0 {
        return NaiveTime::from_hms_opt(0, 0, 0);
    }
    NaiveTime::from_hms_opt(hour, min, 0)
}
fn number(s: &str) -> Option<u32> {
    if let Ok(n) = s.parse() {
        return Some(n);
    }
    let digit = |s: &str| match s {
        "零" | "〇" => Some(0),
        "一" => Some(1),
        "二" | "两" => Some(2),
        "三" => Some(3),
        "四" => Some(4),
        "五" => Some(5),
        "六" => Some(6),
        "七" => Some(7),
        "八" => Some(8),
        "九" => Some(9),
        _ => None,
    };
    if let Some((a, b)) = s.split_once('十') {
        Some(
            (if a.is_empty() { 1 } else { digit(a)? }) * 10
                + if b.is_empty() { 0 } else { digit(b)? },
        )
    } else {
        digit(s.strip_prefix('零').unwrap_or(s))
    }
}
fn clocks(text: &str) -> Vec<NaiveTime> {
    let mut out = Vec::new();
    let numeric = |c: char| c.is_ascii_digit() || "零〇一二两三四五六七八九十".contains(c);
    let mut from = 0;
    for (pos, c) in text.char_indices() {
        if !matches!(c, ':' | '点' | '时') || pos < from {
            continue;
        }
        let lead = &text[from..pos];
        let h = &lead[lead.trim_end_matches(numeric).len()..];
        let Some(mut hour) = number(h) else { continue };
        let rest = &text[pos + c.len_utf8()..];
        let digits = &rest[..rest.len() - rest.trim_start_matches(numeric).len()];
        let minute = if rest.starts_with('半') {
            30
        } else if digits.is_empty() && c != ':' {
            0
        } else if let Some(m) = number(digits) {
            m
        } else {
            continue;
        };
        let prefix = &lead[..lead.len() - h.len()];
        if hour < 12
            && ["晚上", "今晚", "夜里", "下午", "夜间"]
                .iter()
                .any(|w| prefix.ends_with(w))
        {
            hour += 12
        }
        if hour == 12 && ["凌晨", "午夜", "晚上"].iter().any(|w| prefix.ends_with(w)) {
            hour = 0
        }
        // An unqualified Chinese evening hour followed by a morning end crosses midnight.
        if out.is_empty()
            && (7..12).contains(&hour)
            && c != ':'
            && !["早上", "上午", "早晨", "清晨", "凌晨"]
                .iter()
                .any(|w| prefix.ends_with(w))
            && (["明早", "明天", "次日", "早上", "清晨"]
                .iter()
                .any(|w| rest.contains(w))
                || prefix.contains("今晚")
                || prefix.contains("晚上"))
        {
            hour += 12;
        }
        if let Some(time) = NaiveTime::from_hms_opt(hour, minute, 0) {
            out.push(time)
        }
        from = pos + c.len_utf8() + digits.len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn evening() -> LocalTime {
        chrono::DateTime::parse_from_rfc3339("2026-12-19T20:00:00+08:00").unwrap()
    }
    #[test]
    fn explicit_bed_survives_multiple_restarts_until_exact_end() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("dialogue.sqlite3");
        let t = evening();
        let mut db = Dialogues::open(&file).unwrap();
        db.update_policy(|p| {
            p.manual_until = t.timestamp() + 12 * 3600;
            Ok(())
        })
        .unwrap();
        let receipt = db
            .bed_request("今晚十一点半到明早八点保持上床睡觉，中间重启也继续睡", t)
            .unwrap()
            .unwrap();
        assert!(receipt.contains("23:30") && receipt.contains("08:00"));
        drop(db);
        for (seconds, asleep) in [
            (12599, false),
            (12600, true),
            (14400, true),
            (32000, true),
            (43199, true),
            (43200, false),
            (86400 + 12600, false),
        ] {
            let mut db = Dialogues::open(&file).unwrap();
            let p = db.sync_bed(t + Duration::seconds(seconds)).unwrap();
            assert_eq!(p.sleeping, asleep);
            assert_eq!(p.in_bed(), asleep);
            assert_eq!(p.bedtime.is_some(), seconds < 43200);
        }
    }
    #[test]
    fn chinese_evening_times_keep_the_intended_day() {
        for (s, h) in [
            ("你从十一点半到明天八点保持上床睡觉", 23),
            ("你今晚从九点到七点上床睡觉", 21),
            ("上午十一点半到下午两点睡觉", 11),
        ] {
            assert_eq!(clocks(s)[0].format("%H").to_string(), h.to_string());
        }
    }
    #[test]
    fn missed_start_and_manual_wake() {
        let mut db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let t = evening();
        db.bed_request("你从23:30到次日08:00上床睡觉", t)
            .unwrap()
            .unwrap();
        assert!(db.sync_bed(t + Duration::hours(6)).unwrap().in_bed());
        db.update_policy(|p| {
            p.configure(
                serde_json::from_value(json!({"session":"desktop","sleeping":false})).unwrap(),
            )
        })
        .unwrap();
        assert!(!db.sync_bed(t + Duration::hours(7)).unwrap().sleeping);
    }
    #[test]
    fn descriptions_invalid_times_and_expired_windows_do_not_trigger_sleep() {
        let mut db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let t = evening();
        for s in [
            "昨晚23:30到8:00怎么没上床",
            "我准备23:30睡到8:00",
            "我晚上十一点半到明早八点睡觉",
            "明晚23:30到8:00上床睡觉",
            "不要上床睡觉，23:30到8:00",
            "/sleep 23:30 23:30",
            "/sleep 40:30 08:00",
        ] {
            db.bed_request(s, t).unwrap();
            assert!(db.policy().unwrap().bedtime.is_none());
        }
        db.bed_request("/sleep 23:30 08:00", t).unwrap().unwrap();
        let p = db.sync_bed(t + Duration::hours(14)).unwrap();
        assert!(!p.sleeping && p.bedtime.is_none());
    }
    #[test]
    fn model_sleep_tool_can_schedule_sleep_now_and_wake_independently() {
        let mut db = Dialogues::open(std::path::Path::new(":memory:")).unwrap();
        let t = evening();
        let scheduled = db
            .sleep_tool(&json!({"action":"schedule","start":"23:00","end":"07:30"}), t)
            .unwrap();
        assert_eq!(scheduled["ok"], true);
        assert_eq!(scheduled["confirmed"], true);
        assert_eq!(scheduled["scheduled"], true);
        assert_eq!(scheduled["sleepingNow"], false);
        assert!(db.sync_bed(t + Duration::hours(4)).unwrap().in_bed());

        let now_sleep = db
            .sleep_tool(&json!({"action":"sleep_now","end":"08:00"}), t)
            .unwrap();
        assert_eq!(now_sleep["ok"], true);
        assert_eq!(now_sleep["confirmed"], true);
        assert_eq!(now_sleep["sleepingNow"], true);
        assert!(db.policy().unwrap().in_bed());

        let woken = db.sleep_tool(&json!({"action":"wake"}), t).unwrap();
        assert_eq!(woken["sleeping"], false);
        assert!(db.policy().unwrap().bedtime.is_none());
    }
}
