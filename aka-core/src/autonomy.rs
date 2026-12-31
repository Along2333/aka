//! Per-profile background policy. Budget is charged before dispatch, including interrupted calls.
use crate::{
    dialogue::{check_session, Dialogues},
    notes::LocalTime,
    Reply,
};
use chrono::NaiveTime;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub session: String,
    pub seconds: Option<u64>,
    sleeping: Option<bool>,
    #[serde(default)]
    pub(crate) preserve_bedtime: bool,
    quiet: Option<bool>,
    quiet_from: Option<String>,
    quiet_until: Option<String>,
    daily_budget: Option<u32>,
    focus_budget: Option<u32>,
    sharing: Option<bool>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub session: String,
    pub seconds: u64,
    pub(crate) sleeping: bool,
    #[serde(default)]
    pub(crate) scheduled_rest:bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub(crate) bedtime:Option<crate::bedtime::Bedtime>,
    #[serde(default)]
    pub(crate) manual_until:i64,
    quiet: bool,
    quiet_from: String,
    quiet_until: String,
    daily_budget: u32,
    #[serde(default)]
    focus_budget: Option<u32>,
    #[serde(default)]
    shares: u32,
    #[serde(default = "default_sharing")]
    pub sharing: bool,
    day: String,
    used: u32,
    #[serde(default)]
    pub(crate) revisit: i64,
    last_attempt: Option<i64>,
    pub(crate) ack: Option<String>,
}
fn default_sharing() -> bool { true }

impl Default for Policy {
    fn default() -> Self {
        Self {
            session: "desktop".into(),
            seconds: 0,
            sleeping: false,
            scheduled_rest:false,manual_until:0,bedtime:None,
            quiet: false,
            quiet_from: "22:00".into(),
            quiet_until: "08:00".into(),
            daily_budget: 3,
            focus_budget: None, shares: 0,
            sharing: default_sharing(),
            day: String::new(),
            used: 0,
            last_attempt: None, revisit:0,
            ack: None,
        }
    }
}

impl Policy {
    pub fn configure(&mut self, s: Settings) -> Result<(), &'static str> {
        check_session(&s.session)?;
        if let Some(seconds) = s.seconds {
            if seconds != 0 && !(60..=86400).contains(&seconds) {
                return Err("invalid_interval");
            }
            if seconds!=self.seconds || self.session!=s.session { self.revisit=0; }
            self.seconds = seconds;
            if self.session!=s.session{
                if self.in_bed(){self.sleeping=false;}
                self.bedtime=None;
            }
            self.session = s.session;
        } else if s.session != self.session {
            return Err("wrong_session");
        }
        if let Some(n)=s.focus_budget {
            if n>100{return Err("invalid_budget")}
            self.focus_budget=Some(n);
        }
        if let Some(n) = s.daily_budget {
            if n > 100 {
                return Err("invalid_budget");
            }
            self.daily_budget = n;
        }
        if let Some(b) = s.sleeping {
            if !b && self.in_bed() {
                if s.preserve_bedtime { return Err("bedtime_active"); }
                self.bedtime = None;
            }
            self.sleeping = b;
            self.scheduled_rest=false;
            self.manual_until=chrono::Utc::now().timestamp()+12*3600;
        }
        if let Some(sharing) = s.sharing {
            self.sharing = sharing;
        }
        if let Some(b) = s.quiet {
            self.quiet = b;
        }
        for (target, value) in [
            (&mut self.quiet_from, s.quiet_from),
            (&mut self.quiet_until, s.quiet_until),
        ] {
            if let Some(t) = value {
                let parsed =
                    NaiveTime::parse_from_str(&t, "%H:%M").map_err(|_| "invalid_quiet_hours")?;
                *target = parsed.format("%H:%M").to_string();
            }
        }
        Ok(())
    }
    pub fn blocked(&self, now: LocalTime) -> bool {
        self.seconds == 0 || self.quiet_at(now)
    }

    pub fn quiet_at(&self, now: LocalTime) -> bool {
        let time = now.format("%H:%M").to_string();
        self.quiet
            || self.sleeping
            || if self.quiet_from <= self.quiet_until {
                time >= self.quiet_from && time < self.quiet_until
            } else {
                time >= self.quiet_from || time < self.quiet_until
            }
    }
    pub fn outreach_available(&self,now:LocalTime)->bool{
        self.daily_budget>0 && (self.day!=now.date_naive().to_string() || self.shares<self.daily_budget)
    }
    #[cfg(test)]
    pub fn sent(&mut self){ self.shares+=1; }
    pub fn effective_focus_budget(&self) -> u32 {
        match self.focus_budget {
            Some(n) => n,
            None if self.daily_budget == 0 => 0,
            None => self.daily_budget.max(12),
        }
    }
    pub fn budget_exhausted(&self, now: LocalTime) -> bool {
        let limit = self.effective_focus_budget();
        limit == 0 || (self.day == now.date_naive().to_string() && self.used >= limit)
    }
    #[cfg(test)]
    pub fn charge(&mut self, now: LocalTime) -> bool { self.reserve(now,false) }

    pub fn scheduled(&mut self, now:LocalTime, due:Option<i64>)->bool {
        // A deliberate wake may precede the idle cadence. Keep quiet hours,
        // back-pressure and both daily budgets; never spend twice on one date.
        if due.is_some_and(|d| d<=now.timestamp() && self.last_attempt.is_none_or(|t| t<d)) {
            if !self.reserve(now,true){return false}
            self.last_attempt=Some(now.timestamp());
            self.revisit=0;
            return true
        }
        self.reserve(now,false)
    }
    pub fn reserve(&mut self, now: LocalTime, delegated:bool) -> bool {
        if self.blocked(now) {
            return false;
        }
        let day = now.date_naive().to_string();
        if self.day != day {
            self.day = day;
            self.used = 0;
            self.shares = 0;
        }
        if self.used >= self.effective_focus_budget()
            || !delegated && self
                .last_attempt
                .is_some_and(|t| now.timestamp() - t < self.seconds as i64)
        {
            return false;
        }
        if !delegated { self.last_attempt = Some(now.timestamp()); self.revisit=0; }
        self.used += 1;
        true
    }
    pub fn pending(&self, db: &Dialogues) -> Reply {
        if db.0.table_exists(None,"life_share").map_err(|_|"life_storage_error")? {
            if let Some(value) = db.latest_share(&self.session, chrono::Utc::now().timestamp())? {
                return Ok(if value["id"].as_str() == self.ack.as_deref() { json!(null) } else { value });
            }
        }
        let h = db.load(&self.session)?;
        if let Some(turn) = h.turns.last() {
            if turn.delivery_id.is_some() && turn.delivery_id != self.ack {
                return Ok(
                    json!({"id":turn.delivery_id,"reply":turn.reply,"session":self.session,"references":turn.references}),
                );
            }
        }
        Ok(json!(null))
    }
    pub fn acknowledge(
        &mut self,
        id: &str,
        pending: &serde_json::Value,
    ) -> Result<(), &'static str> {
        if self.ack.as_deref() == Some(id) {
            return Ok(());
        }
        if pending["id"] != id {
            return Err("unknown_delivery");
        }
        self.ack = Some(id.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn due_review_keeps_daily_limit_without_delaying_private_work() {
        let t=chrono::DateTime::parse_from_rfc3339("2026-01-01T12:00:00+08:00").unwrap();
        let mut p=Policy{seconds:1800,focus_budget:Some(3),..Default::default()};
        assert!(p.charge(t));
        assert!(!p.charge(t));
        assert!(p.reserve(t,true));
        assert!(p.charge(t+chrono::Duration::minutes(30)));
        assert!(!p.reserve(t+chrono::Duration::minutes(31),true));
        assert!(!p.reserve(t+chrono::Duration::hours(12),true));
    }
    #[test]
    fn focus_can_continue_after_outreach_quota_but_respects_quiet_time() {
        let mut p=Policy {seconds:60,daily_budget:1,focus_budget:Some(2),..Default::default()};
        let now=chrono::DateTime::parse_from_rfc3339("2025-01-01T12:00:00+08:00").unwrap();
        assert!(p.charge(now));
        assert!(p.outreach_available(now));
        p.sent();
        assert!(!p.outreach_available(now));
        assert!(p.charge(now+chrono::Duration::minutes(2)));
        assert!(!p.charge(now+chrono::Duration::minutes(3)));
        assert!(!p.charge(now+chrono::Duration::hours(12)));
        assert!(p.charge(now+chrono::Duration::days(1)));
        assert!(p.outreach_available(now+chrono::Duration::days(1)));
    }
    #[test]
    fn default_focus_budget_opens_to_twelve_while_daily_zero_disables_and_outreach_stays_three() {
        let mut p = Policy {
            seconds: 60,
            ..Default::default()
        };
        assert_eq!(p.effective_focus_budget(), 12);
        let now = chrono::DateTime::parse_from_rfc3339("2025-01-01T12:00:00+08:00").unwrap();
        for i in 0..3 {
            assert!(p.outreach_available(now));
            assert!(p.charge(now + chrono::Duration::minutes(i * 2)));
            p.sent();
        }
        assert!(!p.outreach_available(now));
        for i in 3..12 {
            assert!(p.charge(now + chrono::Duration::minutes(i * 2)));
        }
        assert!(p.budget_exhausted(now));
        assert!(!p.charge(now + chrono::Duration::minutes(30)));
        let off = Policy {
            seconds: 60,
            daily_budget: 0,
            ..Default::default()
        };
        assert_eq!(off.effective_focus_budget(), 0);
        assert!(off.budget_exhausted(now));
    }
    #[test]
    fn quiet_sleep_and_daily_charges_use_local_midnight() {
        let time = |s| chrono::DateTime::parse_from_rfc3339(s).unwrap();
        let mut p = Policy {
            seconds: 60,
            daily_budget: 1,
            focus_budget: Some(1),
            ..Default::default()
        };
        let day = time("2025-01-01T12:00:00+08:00");
        assert!(!p.charge(time("2025-01-01T07:59:00+08:00")));
        p.sleeping = true;
        assert!(!p.charge(day));
        p.sleeping = false;
        p.quiet = true;
        assert!(!p.charge(day));
        p.quiet = false;
        assert!(p.charge(day));
        assert!(!p.charge(time("2025-01-01T20:30:00+08:00")));
        assert!(p.charge(time("2025-01-02T08:00:00+08:00")));
        assert!(p.blocked(time("2025-01-02T22:00:00+08:00")));
    }
}
