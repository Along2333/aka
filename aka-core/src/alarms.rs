//! Persistent alarm reminders stored in `alarms.json` inside the profile directory.
use chrono::{DateTime, Duration, FixedOffset, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{ErrorKind, Write},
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_acknowledged_at: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct AlarmFile {
    next: u64,
    alarms: Vec<Alarm>,
}

impl AlarmFile {
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        let data: Self = serde_json::from_slice(bytes).map_err(|_| "invalid_alarm_file")?;
        let mut seen = std::collections::HashSet::new();
        if data.next == 0 || data.alarms.iter().any(|a| {
            let n = a.id.strip_prefix('a').and_then(|s| s.parse::<u64>().ok());
            !n.is_some_and(|n| n > 0 && n < data.next && seen.insert(n))
                || a.label.trim().is_empty() || DateTime::parse_from_rfc3339(&a.created_at).is_err()
                || a.host_acknowledged_at.as_deref().is_some_and(|t|
                    !a.fired || DateTime::parse_from_rfc3339(t).is_err())
                || DateTime::parse_from_rfc3339(&a.fire_at_local)
                    .map_or(true, |t| t.timestamp() != a.fire_at_unix)
        }) {
            return Err("invalid_alarm_file");
        }
        Ok(data)
    }

    pub fn observed_state(&self, id: &str, scheduled: Option<&str>) -> Option<&'static str> {
        self.alarms.iter().find(|a| a.id == id && scheduled.is_none_or(|t| a.fire_at_local == t))
            .map(|a| if a.fired { "hostAcknowledged" } else { "pending" })
    }

    // Match by identity and schedule, never by words in the user's request.
    // Labels stay in the alarm store. Only a visible action can expose a past one.
    pub fn receipts(&self, changes: &Value, view: &crate::journal::Visibility) -> Value {
        let mut receipts = Vec::new();
        for op in changes.as_array().into_iter().flatten() {
            if op["tool"] != "alarm_set" || op["ok"] != true { continue; }
            let Some(a) = self.alarms.iter().find(|a| a.fired && op["alarmId"] == a.id
                && op["scheduledFor"] == a.fire_at_local && view.line(&a.label)) else { continue };
            receipts.push(json!({
                "alarmId":a.id, "label":a.label, "scheduledFor":a.fire_at_local,
                "hostAcknowledged":true, "hostAcknowledgedAt":a.host_acknowledged_at,
            }));
        }
        Value::Array(receipts)
    }

    pub fn list(&self) -> Value {
        json!(self.alarms.iter().filter(|a| !a.fired).collect::<Vec<_>>())
    }

    pub fn due(&self, now_unix: i64) -> Vec<&Alarm> {
        self.alarms.iter().filter(|a| !a.fired && a.fire_at_unix <= now_unix).collect()
    }
}

pub struct AlarmStore {
    path: PathBuf,
}

impl AlarmStore {
    pub fn open(dir: &Path) -> Self {
        Self { path: dir.join("alarms.json") }
    }

    pub fn read(&self) -> Result<AlarmFile, &'static str> {
        match fs::read(&self.path) {
            Ok(bytes) => AlarmFile::decode(&bytes),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(AlarmFile { next: 1, alarms: vec![] }),
            Err(_) => Err("alarm_read_failed"),
        }
    }

    // All readers observe the last committed file. Serialize writers across Core instances.
    fn update<T>(&self, change: impl FnOnce(&mut AlarmFile) -> Result<(T, bool), &'static str>)
        -> Result<T, &'static str>
    {
        let lock = fs::File::options().create(true).truncate(false).read(true).write(true)
            .open(self.path.with_extension("json.lock")).map_err(|_| "alarm_save_failed")?;
        lock.try_lock().map_err(|_| "alarm_store_busy")?;
        let mut next = self.read()?;
        let (out, changed) = change(&mut next)?;
        if changed {
            let tmp = self.path.with_extension("json.tmp");
            let text = serde_json::to_vec_pretty(&next).map_err(|_| "alarm_save_failed")?;
            let save = || -> std::io::Result<()> {
                let mut f = fs::File::create(&tmp)?;
                f.write_all(&text)?;
                f.sync_all()?;
                drop(f);
                fs::rename(&tmp, &self.path)
            };
            save().map_err(|_| "alarm_save_failed")?;
        }
        Ok(out)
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

        self.update(|data| {
            if data.alarms.iter().filter(|a| !a.fired).count() >= MAX_ALARMS {
                return Err("too_many_alarms");
            }
            let id = format!("a{}", data.next);
            data.next = data.next.checked_add(1).ok_or("alarm_id_exhausted")?;
            let alarm = Alarm {
                id,
                label: label.to_owned(),
                fire_at_unix: target_local.timestamp(),
                fire_at_local: target_local.to_rfc3339(),
                created_at: now_local.to_rfc3339(),
                fired: false,
                host_acknowledged_at: None,
            };
            let out = json!(alarm);
            data.alarms.push(alarm);
            Ok((out, true))
        })
    }

    pub fn cancel(&self, id: &str) -> Result<bool, &'static str> {
        self.update(|data| {
            let before = data.alarms.len();
            data.alarms.retain(|a| a.id != id || a.fired);
            let removed = data.alarms.len() != before;
            Ok((removed, removed))
        })
    }

    pub fn acknowledge(&self, id: &str) -> Result<bool, &'static str> {
        self.update(|data| {
            let Some(alarm) = data.alarms.iter_mut().find(|a| a.id == id) else {
                return Ok((false, false));
            };
            if alarm.fired {
                return Ok((true, false));
            }
            alarm.fired = true;
            alarm.host_acknowledged_at = Some(Utc::now().to_rfc3339());
            let mut drop_n = data.alarms.iter().filter(|a| a.fired).count().saturating_sub(20);
            data.alarms.retain(|a| {
                if a.fired && drop_n > 0 {
                    drop_n -= 1;
                    false
                } else {
                    true
                }
            });
            Ok((true, true))
        })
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
        assert_eq!(store.read().unwrap().list().as_array().unwrap().len(), 1);
        assert!(store.read().unwrap().due(now.timestamp() + 30).is_empty());
        assert_eq!(store.read().unwrap().due(now.timestamp() + 60).len(), 1);

        let reloaded = AlarmStore::open(dir.path());
        assert_eq!(reloaded.read().unwrap().due(now.timestamp() + 61).len(), 1);
        assert!(reloaded.acknowledge(&id).unwrap());
        assert!(reloaded.read().unwrap().due(now.timestamp() + 120).is_empty());
    }

    #[test]
    fn failed_alarm_changes_never_replace_the_committed_view() {
        let dir = tempdir().unwrap();
        let mut writer = AlarmStore::open(dir.path());
        let other = AlarmStore::open(dir.path());
        let now = Utc::now().fixed_offset();
        let tmp = dir.path().join("alarms.json.tmp");
        fs::create_dir(&tmp).unwrap();
        assert_eq!(writer.set("one", Some(5), None, now), Err("alarm_save_failed"));
        assert_eq!(writer.read().unwrap().list(), json!([]));
        fs::remove_dir(&tmp).unwrap();
        assert_eq!(writer.set("one", Some(5), None, now).unwrap()["id"], "a1");
        fs::create_dir(&tmp).unwrap();
        assert_eq!(writer.cancel("a1"), Err("alarm_save_failed"));
        assert_eq!(writer.acknowledge("a1"), Err("alarm_save_failed"));
        for reader in [&writer, &other] {
            assert_eq!(reader.read().unwrap().due(now.timestamp()+6)[0].id,"a1");
        }
        fs::remove_dir(&tmp).unwrap();
        assert!(other.acknowledge("a1").unwrap());
        let before = fs::read(&writer.path).unwrap();
        assert!(writer.acknowledge("a1").unwrap());
        assert!(!writer.cancel("a1").unwrap());
        assert_eq!(fs::read(&writer.path).unwrap(),before);
        assert_eq!(writer.set("two", Some(5), None, now).unwrap()["id"], "a2");
    }

    #[test]
    fn invalid_alarm_files_are_preserved_until_repaired() {
        let dir = tempdir().unwrap();
        let mut store = AlarmStore::open(dir.path());
        let now = Utc::now().fixed_offset();
        store.set("one", Some(5), None, now).unwrap();
        let valid = fs::read(&store.path).unwrap();
        let mut broken: Value = serde_json::from_slice(&valid).unwrap();
        broken["next"] = json!(1);
        for bytes in [valid[..valid.len()-1].to_vec(),serde_json::to_vec(&broken).unwrap()] {
            fs::write(&store.path,&bytes).unwrap();
            assert_eq!(store.set("two",Some(1),None,now),Err("invalid_alarm_file"));
            assert_eq!(store.cancel("a1"),Err("invalid_alarm_file"));
            assert_eq!(store.acknowledge("a1"),Err("invalid_alarm_file"));
            assert_eq!(fs::read(&store.path).unwrap(),bytes);
        }
        fs::write(&store.path,&valid).unwrap();
        assert_eq!(store.read().unwrap().list()[0]["label"],"one");
    }

    #[test]
    fn hhmm_time_rolls_over_to_next_day_when_passed() {
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        let now = offset.with_ymd_and_hms(2026, 12, 14, 21, 30, 0).unwrap();
        let dt = parse_target_time("08:00", now).unwrap();
        assert_eq!(dt.format("%Y-%m-%d %H:%M").to_string(), "2026-12-15 08:00");
    }
}
