//! Persistent alarm reminders stored in `alarms.json` inside the profile directory.
use chrono::{DateTime, Duration, FixedOffset, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

const MAX_ALARMS: usize = 32;
const MAX_LABEL_CHARS: usize = 140;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Alarm {
    pub id: String,
    pub label: String,
    pub fire_at_unix: i64,
    pub fire_at_local: String,
    pub created_at: String,
    #[serde(default)]
    pub fired: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct AlarmFile {
    next: u64,
    alarms: Vec<Alarm>,
}

pub struct AlarmStore {
    path: PathBuf,
    data: AlarmFile,
}

impl AlarmStore {
    pub fn open(dir: &Path) -> Self {
        let path = dir.join("alarms.json");
        let data = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<AlarmFile>(&s).ok())
            .unwrap_or(AlarmFile {
                next: 1,
                alarms: Vec::new(),
            });
        Self { path, data }
    }

    fn save(&self) -> Result<(), &'static str> {
        let tmp = self.path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(&self.data).map_err(|_| "alarm_save_failed")?;
        fs::write(&tmp, text).map_err(|_| "alarm_save_failed")?;
        fs::rename(&tmp, &self.path).map_err(|_| "alarm_save_failed")?;
        Ok(())
    }

    pub fn set(
        &mut self,
        label: &str,
        after_seconds: Option<i64>,
        at: Option<&str>,
        now_local: DateTime<FixedOffset>,
    ) -> Result<Value, &'static str> {
        let label = label.trim();
        if label.is_empty() || label.chars().count() > MAX_LABEL_CHARS {
            return Err("invalid_alarm_label");
        }
        let active_count = self.data.alarms.iter().filter(|a| !a.fired).count();
        if active_count >= MAX_ALARMS {
            return Err("too_many_alarms");
        }

        let target_local = if let Some(sec) = after_seconds {
            if !(1..=86400 * 30).contains(&sec) {
                return Err("invalid_alarm_time");
            }
            now_local + Duration::seconds(sec)
        } else if let Some(raw_at) = at.map(str::trim).filter(|s| !s.is_empty()) {
            parse_target_time(raw_at, now_local)?
        } else {
            return Err("missing_alarm_time");
        };

        let id = format!("a{}", self.data.next.max(1));
        self.data.next = self.data.next.max(1) + 1;
        let alarm = Alarm {
            id,
            label: label.to_owned(),
            fire_at_unix: target_local.timestamp(),
            fire_at_local: target_local.to_rfc3339(),
            created_at: now_local.to_rfc3339(),
            fired: false,
        };
        let out = json!(alarm);
        self.data.alarms.push(alarm);
        self.save()?;
        Ok(out)
    }

    pub fn list(&self) -> Value {
        let pending: Vec<&Alarm> = self.data.alarms.iter().filter(|a| !a.fired).collect();
        json!(pending)
    }

    pub fn cancel(&mut self, id: &str) -> Result<bool, &'static str> {
        let before = self.data.alarms.len();
        self.data.alarms.retain(|a| a.id != id);
        let removed = self.data.alarms.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn due(&self, now_unix: i64) -> Vec<Alarm> {
        self.data
            .alarms
            .iter()
            .filter(|a| !a.fired && a.fire_at_unix <= now_unix)
            .cloned()
            .collect()
    }

    pub fn acknowledge(&mut self, id: &str) -> Result<bool, &'static str> {
        let mut changed = false;
        for a in &mut self.data.alarms {
            if a.id == id && !a.fired {
                a.fired = true;
                changed = true;
            }
        }
        if changed {
            // Keep at most 20 recent fired alarms to avoid unbounded growth
            let fired_count = self.data.alarms.iter().filter(|a| a.fired).count();
            if fired_count > 20 {
                let mut drop_n = fired_count - 20;
                self.data.alarms.retain(|a| {
                    if a.fired && drop_n > 0 {
                        drop_n -= 1;
                        false
                    } else {
                        true
                    }
                });
            }
            self.save()?;
        }
        Ok(changed)
    }
}

fn parse_target_time(
    raw: &str,
    now_local: DateTime<FixedOffset>,
) -> Result<DateTime<FixedOffset>, &'static str> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        if dt.timestamp() <= now_local.timestamp() {
            return Err("alarm_time_in_past");
        }
        return Ok(dt.with_timezone(now_local.offset()));
    }
    if let Ok(nt) = NaiveTime::parse_from_str(raw, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(raw, "%H:%M:%S"))
    {
        let today = now_local.date_naive().and_time(nt);
        let mut dt = now_local
            .offset()
            .from_local_datetime(&today)
            .single()
            .ok_or("invalid_alarm_time")?;
        if dt.timestamp() <= now_local.timestamp() {
            dt += Duration::days(1);
        }
        return Ok(dt);
    }
    Err("invalid_alarm_time")
}

pub fn now_unix() -> i64 {
    Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn alarm_set_due_and_acknowledge_persist_across_reload() {
        let dir = tempdir().unwrap();
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        let now = offset.with_ymd_and_hms(2026, 12, 14, 21, 0, 0).unwrap();

        let mut store = AlarmStore::open(dir.path());
        let created = store.set("喝水", Some(60), None, now).unwrap();
        let id = created["id"].as_str().unwrap().to_owned();
        assert_eq!(store.list().as_array().unwrap().len(), 1);
        assert!(store.due(now.timestamp() + 30).is_empty());
        assert_eq!(store.due(now.timestamp() + 60).len(), 1);

        let mut reloaded = AlarmStore::open(dir.path());
        assert_eq!(reloaded.due(now.timestamp() + 61).len(), 1);
        assert!(reloaded.acknowledge(&id).unwrap());
        assert!(reloaded.due(now.timestamp() + 120).is_empty());
    }

    #[test]
    fn hhmm_time_rolls_over_to_next_day_when_passed() {
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        let now = offset.with_ymd_and_hms(2026, 12, 14, 21, 30, 0).unwrap();
        let dt = parse_target_time("08:00", now).unwrap();
        assert_eq!(dt.format("%Y-%m-%d %H:%M").to_string(), "2026-12-15 08:00");
    }
}
