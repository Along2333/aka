//! UECA Frontier SQLite-authoritative state (`workspace/ueca/frontier.json`).
//!
//! All mutable Frontier state (time-scoped boundaries, tombstones, transient affect,
//! continuous self-model, semantic experience lessons, long-horizon projects, curiosity
//! seeds, discoveries, and private diary) is persisted inside `aka.sqlite3` under
//! `Store`'s global `revision` optimistic lock. No parallel authoritative JSON file exists.
use crate::store::{Document, Store};
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const FRONTIER_KEY: &str = "workspace/ueca/frontier.json";
pub const RECENT_ACTION_TTL_HOURS: i64 = 24;
pub const RECENT_ACTION_MAX: usize = 10;

/// Short-term episodic trace of recent external/exploration actions.
/// Automatically expires after 24 hours and is capped to the most recent 10 entries.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentAction {
    pub at: String,
    pub tool: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TimeWindow {
    pub from: String,
    pub until: String,
}

impl TimeWindow {
    pub fn contains(&self, now: NaiveTime) -> bool {
        let Ok(start) = NaiveTime::parse_from_str(&self.from, "%H:%M") else {
            return true;
        };
        let Ok(end) = NaiveTime::parse_from_str(&self.until, "%H:%M") else {
            return true;
        };
        if start <= end {
            now >= start && now <= end
        } else {
            now >= start || now <= end
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Boundary {
    pub id: String,
    pub topic: String,
    pub rule: String,
    /// `"proactive"` (blocks proactive outreach only), `"all"`, or `"topic"`.
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_window: Option<TimeWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_quote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    pub active: bool,
    pub created_at: String,
    pub updated_at: String,
}

fn parse_bound_date(raw: &str, is_end: bool, offset: FixedOffset) -> Option<DateTime<FixedOffset>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw.trim()) {
        return Some(dt.with_timezone(&offset));
    }
    if let Ok(d) = NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d") {
        let t = if is_end {
            NaiveTime::from_hms_opt(23, 59, 59)?
        } else {
            NaiveTime::from_hms_opt(0, 0, 0)?
        };
        return d.and_time(t).and_local_timezone(offset).single();
    }
    None
}

impl Boundary {
    pub fn applies_at(&self, now: DateTime<FixedOffset>) -> bool {
        if !self.active || self.superseded_by.is_some() {
            return false;
        }
        let offset = *now.offset();
        if let Some(from) = &self.valid_from {
            if let Some(dt) = parse_bound_date(from, false, offset) {
                if now < dt {
                    return false;
                }
            }
        }
        if let Some(until) = &self.valid_until {
            if let Some(dt) = parse_bound_date(until, true, offset) {
                if now > dt {
                    return false;
                }
            }
        }
        if let Some(win) = &self.time_window {
            if !win.contains(now.time()) {
                return false;
            }
        }
        true
    }

    pub fn is_expired_at(&self, now: DateTime<FixedOffset>) -> bool {
        if let Some(until) = &self.valid_until {
            if let Some(dt) = parse_bound_date(until, true, *now.offset()) {
                return now > dt;
            }
        }
        false
    }
}

/// Transient affect state (strictly separated from long-term attachment/trust).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AffectState {
    pub valence: f32,
    pub arousal: f32,
    pub energy: f32,
    pub mood_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_focus: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_online_at: Option<String>,
    pub updated_at: String,
}

impl Default for AffectState {
    fn default() -> Self {
        Self {
            valence: 0.22,
            arousal: 0.32,
            energy: 0.72,
            mood_label: "平静温和".into(),
            cause: None,
            current_focus: None,
            last_online_at: None,
            updated_at: String::new(),
        }
    }
}

impl AffectState {
    pub fn clamp(&mut self) {
        self.valence = self.valence.clamp(-1.0, 1.0);
        self.arousal = self.arousal.clamp(0.0, 1.0);
        self.energy = self.energy.clamp(0.05, 1.0);
    }

    /// Smoothly decays transient affect toward calm baseline based on elapsed hours
    /// and local circadian hour. Never mutates long-term relationship or fabricates offline life.
    pub fn decay_to(&mut self, now: DateTime<FixedOffset>) -> Option<i64> {
        let elapsed_hours = self
            .updated_at
            .as_str()
            .parse::<DateTime<FixedOffset>>()
            .ok()
            .map(|prev| (now.timestamp() - prev.timestamp()).max(0) as f32 / 3600.0);

        if let Some(h) = elapsed_hours {
            if h > 0.05 {
                let valence_tau = if self.valence < 0.0 { 3.5 } else { 5.0 };
                let v_factor = (-h / valence_tau).exp();
                let a_factor = (-h / 4.5).exp();
                self.valence = 0.20 + (self.valence - 0.20) * v_factor;
                self.arousal = 0.30 + (self.arousal - 0.30) * a_factor;
                // Circadian target energy
                let hour = now.format("%H").to_string().parse::<u32>().unwrap_or(12);
                let circadian_energy = match hour {
                    0..=5 => 0.28,
                    6..=8 => 0.62,
                    9..=18 => 0.80,
                    19..=21 => 0.64,
                    _ => 0.40,
                };
                self.energy = circadian_energy + (self.energy - circadian_energy) * (-h / 4.0).exp();
                self.clamp();
                if h > 1.5
                    && (self.valence - 0.20).abs() < 0.08
                    && (self.arousal - 0.30).abs() < 0.08
                {
                    self.cause = None;
                    if self.mood_label != "平静温和" {
                        self.mood_label = "平静温和".into();
                    }
                }
            }
        }

        let offline_seconds = self
            .last_online_at
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|prev| (now.timestamp() - prev.timestamp()).max(0));

        self.last_online_at = Some(now.to_rfc3339());
        self.updated_at = now.to_rfc3339();
        offline_seconds
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfTrait {
    pub id: String,
    pub topic: String,
    pub statement: String,
    #[serde(default)]
    pub origin_experience: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Interest {
    pub id: String,
    pub topic: String,
    /// `"spark"` | `"exploring"` | `"deep"` | `"resting"` | `"dropped"`
    pub phase: String,
    pub note: String,
    #[serde(default)]
    pub experiences: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiaryEntry {
    pub id: String,
    pub date: String,
    pub text: String,
    #[serde(default)]
    pub mood: String,
    pub created_at: String,
}

/// Complete continuous self-model (subordinate to user-approved `CONSTITUTION.md`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfModel {
    #[serde(default)]
    pub self_narrative: String,
    #[serde(default)]
    pub aesthetics: Vec<SelfTrait>,
    #[serde(default)]
    pub opinions: Vec<SelfTrait>,
    #[serde(default)]
    pub interests: Vec<Interest>,
    #[serde(default)]
    pub relationship_stance: String,
    #[serde(default)]
    pub diary: Vec<DiaryEntry>,
}

/// Semantic certainty for experiential lessons (no rigid numeric scoring).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Certainty {
    Candidate,
    Supported,
    Narrowed,
    Retracted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lesson {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_intention: Option<String>,
    pub id: String,
    pub situation: String,
    pub insight: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revisions: Vec<Value>,
    pub certainty: Certainty,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub counterexamples: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    pub updated_at: String,
}

impl Lesson {
    // The host retains all revisions. Older interpretations cannot substantiate the current one.
    pub fn current(&self) -> Value {
        let mut row = json!({"id":self.id,"insight":self.insight,"certainty":self.certainty,
            "updatedAt":self.updated_at,"authoredBy":"assistant"});
        if let Some(id) = &self.origin_intention { row["originIntention"] = json!(id); }
        if !self.situation.is_empty() && !(self.revisions.is_empty() && self.evidence.len() > 1) {
            row["situation"] = json!(self.situation);
        }
        if let Some(note) = self.evidence.last() { row["lastReportedEvidence"] = json!(note); }
        if let Some(prior) = self.revisions.last() {
            row["priorInterpretation"] = json!({"asOf":prior["updatedAt"],"certainty":prior["certainty"],
                "insight":prior["insight"]});
        } else if self.evidence.len() > 1 {
            // Legacy lessons kept supporting notes but no snapshots of the former judgement.
            let earlier = &self.evidence[..self.evidence.len()-1];
            row["historicalReports"] = json!(&earlier[earlier.len().saturating_sub(2)..]);
            row["priorInterpretation"] = Value::Null;
        }
        if let Some(note) = self.counterexamples.last() { row["lastCounterexample"] = json!(note); }
        row
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct ProjectStep {
    pub id: String,
    pub title: String,
    pub status: String,
    #[serde(default)]
    pub done_criteria: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_activity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_intention: Option<String>,
    #[serde(default, skip_serializing_if="Vec::is_empty")]
    pub steps: Vec<ProjectStep>,
    pub id: String,
    pub title: String,
    pub motivation: String,
    /// `"active"` | `"paused"` | `"done"` | `"abandoned"`
    pub status: String,
    #[serde(default)]
    pub progress_notes: Vec<String>,
    #[serde(default)]
    pub next_step: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seed {
    pub id: String,
    pub topic: String,
    pub origin: String,
    pub created_at: String,
    #[serde(default)]
    pub explored: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Discovery {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_id: Option<String>,
    pub title: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default)]
    pub shared: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrontierState {
    pub version: u32,
    pub next_seq: u64,
    #[serde(default)]
    pub boundaries: Vec<Boundary>,
    #[serde(default)]
    pub tombstones: HashSet<String>,
    #[serde(default)]
    pub affect: AffectState,
    #[serde(default)]
    pub self_model: SelfModel,
    #[serde(default)]
    pub lessons: Vec<Lesson>,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub seeds: Vec<Seed>,
    #[serde(default)]
    pub discoveries: Vec<Discovery>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_actions: Vec<RecentAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_consolidated_at: Option<String>,
}

impl Default for FrontierState {
    fn default() -> Self {
        Self {
            version: 1,
            next_seq: 1,
            boundaries: Vec::new(),
            tombstones: HashSet::new(),
            affect: AffectState::default(),
            self_model: SelfModel::default(),
            lessons: Vec::new(),
            projects: Vec::new(),
            seeds: Vec::new(),
            discoveries: Vec::new(),
            recent_actions: Vec::new(),
            last_consolidated_at: None,
        }
    }
}

impl FrontierState {
    fn alloc_id(&mut self, prefix: &str) -> String {
        let n = self.next_seq.max(1);
        self.next_seq = n + 1;
        format!("{prefix}{n}")
    }

    pub fn load(store: &Store) -> Result<(i64, Self), &'static str> {
        let (rev, body) = store.get_document(FRONTIER_KEY)?;
        let state = match body {
            Some(raw) => serde_json::from_str::<Self>(&raw).map_err(|_| "invalid_frontier")?,
            None => Self::default(),
        };
        Ok((rev, state))
    }

    pub fn commit(&self, store: &mut Store, expected_revision: i64) -> Result<i64, &'static str> {
        let text = serde_json::to_string_pretty(self).map_err(|_| "frontier_serialize_failed")?;
        let res = store.commit(
            expected_revision,
            vec![Document {
                key: FRONTIER_KEY.into(),
                text,
            }],
            None,
        )?;
        Ok(res["revision"].as_i64().unwrap_or(expected_revision + 1))
    }

    /// Adds or corrects a boundary. Immediate user corrections supersede the referenced boundary.
    pub fn upsert_boundary(
        &mut self,
        topic: &str,
        rule: &str,
        scope: &str,
        valid_from: Option<String>,
        valid_until: Option<String>,
        time_window: Option<TimeWindow>,
        source_quote: Option<String>,
        supersedes: Option<String>,
        now: DateTime<FixedOffset>,
    ) -> Result<Boundary, &'static str> {
        let topic = topic.trim();
        let rule = rule.trim();
        if topic.is_empty() || rule.is_empty() {
            return Err("invalid_boundary");
        }
        let scope = match scope.trim() {
            "proactive" | "all" | "topic" => scope.trim(),
            _ => "proactive",
        };
        let now_str = now.to_rfc3339();

        // Idempotent deduplication: if an identical active boundary already exists, update timestamp only
        if supersedes.is_none() {
            if let Some(existing) = self.boundaries.iter_mut().find(|b| {
                b.active
                    && b.superseded_by.is_none()
                    && b.topic == topic
                    && b.rule == rule
                    && b.scope == scope
                    && b.valid_from == valid_from
                    && b.valid_until == valid_until
                    && b.time_window == time_window
            }) {
                existing.updated_at = now_str;
                return Ok(existing.clone());
            }
        }

        let id = self.alloc_id("b");
        if let Some(ref prev_id) = supersedes {
            if let Some(prev) = self.boundaries.iter_mut().find(|b| &b.id == prev_id) {
                prev.active = false;
                prev.superseded_by = Some(id.clone());
                prev.updated_at = now_str.clone();
            }
        }

        let entry = Boundary {
            id,
            topic: topic.to_owned(),
            rule: rule.to_owned(),
            scope: scope.to_owned(),
            valid_from,
            valid_until,
            time_window,
            source_quote,
            supersedes,
            superseded_by: None,
            active: true,
            created_at: now_str.clone(),
            updated_at: now_str,
        };
        self.boundaries.push(entry.clone());
        Ok(entry)
    }

    /// Returns the active proactive-outreach boundary blocking autonomous contact at `now`, if any.
    pub fn proactive_blocked_at(&self, now: DateTime<FixedOffset>) -> Option<&Boundary> {
        self.boundaries.iter().find(|b| {
            !self.tombstones.contains(&b.id)
                && (b.scope == "proactive" || b.scope == "all")
                && b.applies_at(now)
        })
    }

    /// Permanently forgets any Frontier item by ID, adding a tombstone so rebuild/consolidation
    /// can never resurrect it.
    pub fn forget_item(&mut self, id: &str) -> bool {
        let id = id.trim();
        if id.is_empty() {
            return false;
        }
        let mut removed = false;

        // Collect linked superseded chain if forgetting a boundary
        let mut to_remove = HashSet::new();
        to_remove.insert(id.to_owned());
        let mut changed = true;
        while changed {
            changed = false;
            for b in &self.boundaries {
                if to_remove.contains(&b.id) {
                    if let Some(s) = &b.supersedes {
                        if to_remove.insert(s.clone()) {
                            changed = true;
                        }
                    }
                    if let Some(sb) = &b.superseded_by {
                        if to_remove.insert(sb.clone()) {
                            changed = true;
                        }
                    }
                }
            }
        }

        let before_b = self.boundaries.len();
        self.boundaries.retain(|b| !to_remove.contains(&b.id));
        if self.boundaries.len() != before_b {
            removed = true;
        }

        let before_l = self.lessons.len();
        self.lessons.retain(|l| l.id != id);
        if self.lessons.len() != before_l {
            removed = true;
        }

        let before_p = self.projects.len();
        self.projects.retain(|p| p.id != id);
        if self.projects.len() != before_p {
            removed = true;
        }

        let before_i = self.self_model.interests.len();
        self.self_model.interests.retain(|i| i.id != id);
        if self.self_model.interests.len() != before_i {
            removed = true;
        }

        let before_a = self.self_model.aesthetics.len();
        self.self_model.aesthetics.retain(|a| a.id != id);
        if self.self_model.aesthetics.len() != before_a {
            removed = true;
        }

        let before_o = self.self_model.opinions.len();
        self.self_model.opinions.retain(|o| o.id != id);
        if self.self_model.opinions.len() != before_o {
            removed = true;
        }

        let before_d = self.self_model.diary.len();
        self.self_model.diary.retain(|d| d.id != id);
        if self.self_model.diary.len() != before_d {
            removed = true;
        }

        let before_s = self.seeds.len();
        self.seeds.retain(|s| s.id != id);
        if self.seeds.len() != before_s {
            removed = true;
        }

        let before_disc = self.discoveries.len();
        self.discoveries.retain(|d| d.id != id);
        if self.discoveries.len() != before_disc {
            removed = true;
        }

        for tid in to_remove {
            self.tombstones.insert(tid);
        }
        removed
    }

    /// Semantic experience lesson update:
    /// - New experience starts as `Candidate` (or `Supported` if explicitly stated by user).
    /// - Single counterexample lowers certainty (`Narrowed`) and optionally narrows `situation`.
    /// - Sustained counterexamples retract the lesson (`Retracted`).
    pub fn record_lesson(
        &mut self,
        situation: &str,
        insight: &str,
        certainty: Certainty,
        evidence: Option<String>,
        supersedes: Option<String>,
        pursuing: Option<&str>,
        now: DateTime<FixedOffset>,
    ) -> Result<Lesson, &'static str> {
        let situation = situation.trim();
        let insight = insight.trim();
        if situation.is_empty() || insight.is_empty() {
            return Err("invalid_lesson");
        }
        if let Some(old) = &supersedes {
            let previous = self.lessons.iter_mut().find(|l| l.id == *old && l.certainty != Certainty::Retracted)
                .ok_or("unknown_lesson")?;
            previous.certainty = Certainty::Retracted;
        }
        let id = self.alloc_id("l");
        let lesson = Lesson {
            origin_intention: pursuing.map(str::to_owned),
            id,
            situation: situation.to_owned(),
            insight: insight.to_owned(),
            revisions: Vec::new(),
            certainty,
            evidence: evidence.into_iter().filter(|s| !s.trim().is_empty()).collect(),
            counterexamples: Vec::new(),
            supersedes,
            updated_at: now.to_rfc3339(),
        };
        self.lessons.push(lesson.clone());
        Ok(lesson)
    }

    pub fn revise_lesson(
        &mut self,
        id: &str,
        new_certainty: Certainty,
        narrowed_situation: Option<String>,
        revised_insight: Option<String>,
        counterexample: Option<String>,
        evidence: Option<String>,
        now: DateTime<FixedOffset>,
    ) -> Result<Lesson, &'static str> {
        let lesson = self
            .lessons
            .iter_mut()
            .find(|l| l.id == id)
            .ok_or("unknown_lesson")?;
        let previous = lesson.current();
        if revised_insight.as_deref().is_some_and(|s| !s.trim().is_empty() && s.trim() != lesson.insight)
            && narrowed_situation.as_deref().is_none_or(|s| s.trim().is_empty()) {
            lesson.situation.clear();
        }
        lesson.certainty = new_certainty;
        if let Some(sit) = narrowed_situation.filter(|s| !s.trim().is_empty()) {
            lesson.situation = sit.trim().to_owned();
        }
        if let Some(ins) = revised_insight.filter(|s| !s.trim().is_empty()) {
            lesson.insight = ins.trim().to_owned();
        }
        if let Some(ce) = counterexample.filter(|s| !s.trim().is_empty()) {
            if lesson.counterexamples.last().is_none_or(|old| old != ce.trim()) {
                lesson.counterexamples.push(ce.trim().to_owned());
            }
        }
        if let Some(ev) = evidence.filter(|s| !s.trim().is_empty()) {
            if lesson.evidence.last().is_none_or(|old| old != ev.trim()) {
                lesson.evidence.push(ev.trim().to_owned());
            }
        }
        if previous != lesson.current() {
            lesson.revisions.push(previous);
            lesson.updated_at = now.to_rfc3339();
        }
        Ok(lesson.clone())
    }

    pub fn update_affect(
        &mut self,
        valence: Option<f32>,
        arousal: Option<f32>,
        energy: Option<f32>,
        mood_label: Option<String>,
        current_focus: Option<String>,
        cause: Option<String>,
        now: DateTime<FixedOffset>,
    ) {
        if let Some(v) = valence {
            self.affect.valence = v;
        }
        if let Some(a) = arousal {
            self.affect.arousal = a;
        }
        if let Some(e) = energy {
            self.affect.energy = e;
        }
        self.affect.clamp();
        if let Some(m) = mood_label.filter(|s| !s.trim().is_empty()) {
            self.affect.mood_label = m.trim().chars().take(32).collect();
        }
        if let Some(c) = cause {
            let trimmed = c.trim();
            self.affect.cause = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.chars().take(80).collect())
            };
        }
        if let Some(f) = current_focus {
            let trimmed = f.trim();
            self.affect.current_focus = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            };
        }
        self.affect.last_online_at = Some(now.to_rfc3339());
        self.affect.updated_at = now.to_rfc3339();
    }

    pub fn upsert_self_trait(
        &mut self,
        kind: &str,
        topic: &str,
        statement: &str,
        origin_experience: &str,
        now: DateTime<FixedOffset>,
    ) -> Result<SelfTrait, &'static str> {
        let topic = topic.trim();
        let statement = statement.trim();
        if topic.is_empty() || statement.is_empty() {
            return Err("invalid_self_trait");
        }
        let now_str = now.to_rfc3339();
        let is_aesthetic = kind == "aesthetic";
        let prefix = if is_aesthetic { "ae" } else { "op" };
        let existing_id = {
            let list = if is_aesthetic {
                &self.self_model.aesthetics
            } else {
                &self.self_model.opinions
            };
            list.iter().find(|t| t.topic == topic).map(|t| t.id.clone())
        };
        let id = existing_id.unwrap_or_else(|| self.alloc_id(prefix));
        let item = SelfTrait {
            id: id.clone(),
            topic: topic.to_owned(),
            statement: statement.to_owned(),
            origin_experience: origin_experience.trim().to_owned(),
            updated_at: now_str,
        };
        let list = if is_aesthetic {
            &mut self.self_model.aesthetics
        } else {
            &mut self.self_model.opinions
        };
        if let Some(slot) = list.iter_mut().find(|t| t.id == id) {
            *slot = item.clone();
        } else {
            list.push(item.clone());
        }
        if list.len() > 24 {
            list.drain(0..list.len() - 24);
        }
        Ok(item)
    }

    pub fn upsert_interest(
        &mut self,
        topic: &str,
        phase: &str,
        note: &str,
        experience: Option<String>,
        now: DateTime<FixedOffset>,
    ) -> Result<Interest, &'static str> {
        let topic = topic.trim();
        if topic.is_empty() {
            return Err("invalid_interest");
        }
        let phase = match phase.trim() {
            "spark" | "exploring" | "deep" | "resting" | "dropped" => phase.trim(),
            _ => "spark",
        };
        let now_str = now.to_rfc3339();
        if let Some(existing) = self
            .self_model
            .interests
            .iter_mut()
            .find(|i| i.topic.eq_ignore_ascii_case(topic))
        {
            existing.phase = phase.to_owned();
            if !note.trim().is_empty() {
                existing.note = note.trim().to_owned();
            }
            if let Some(exp) = experience.filter(|s| !s.trim().is_empty()) {
                existing.experiences.push(exp.trim().to_owned());
                if existing.experiences.len() > 8 {
                    existing.experiences.remove(0);
                }
            }
            existing.updated_at = now_str;
            return Ok(existing.clone());
        }
        let id = self.alloc_id("in");
        let item = Interest {
            id,
            topic: topic.to_owned(),
            phase: phase.to_owned(),
            note: note.trim().to_owned(),
            experiences: experience
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .collect(),
            updated_at: now_str,
        };
        self.self_model.interests.push(item.clone());
        if self.self_model.interests.len() > 24 {
            self.self_model.interests.remove(0);
        }
        Ok(item)
    }

    pub fn add_diary(
        &mut self,
        text: &str,
        mood: Option<String>,
        now: DateTime<FixedOffset>,
    ) -> Result<DiaryEntry, &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Err("invalid_diary");
        }
        let id = self.alloc_id("d");
        let entry = DiaryEntry {
            id,
            date: now.format("%Y-%m-%d").to_string(),
            text: text.to_owned(),
            mood: mood.unwrap_or_else(|| self.affect.mood_label.clone()),
            created_at: now.to_rfc3339(),
        };
        self.self_model.diary.push(entry.clone());
        if self.self_model.diary.len() > 30 {
            self.self_model.diary.remove(0);
        }
        Ok(entry)
    }

    pub fn set_steps(&mut self, id: &str, value: &serde_json::Value, explicit_next: bool) -> Result<Project, &'static str> {
        let p = self.projects.iter_mut().find(|p| p.id == id).ok_or("unknown_project")?;
        let steps: Vec<ProjectStep> = serde_json::from_value(value.clone()).map_err(|_|"invalid_checklist")?;
        let mut ids = std::collections::HashSet::new();
        if steps.is_empty() || steps.len()>12 || steps.iter().filter(|s|s.status=="in_progress").count()>1 ||
            steps.iter().any(|s| s.id.trim().is_empty() || s.id.len()>48 || !ids.insert(s.id.trim())
                || s.title.trim().is_empty() || s.title.chars().count()>160 || s.note.chars().count()>400
                || s.done_criteria.chars().count()>240 || !matches!(s.status.as_str(),"pending"|"in_progress"|"done"|"blocked")
                || (s.status=="done" && s.note.trim().is_empty()) || (p.status=="done" && s.status!="done")) {
            return Err("invalid_checklist");
        }
        if !explicit_next {
            p.next_step = steps.iter().find(|s|s.status=="in_progress").or_else(||steps.iter().find(|s|s.status=="pending"))
                .map(|s|s.title.clone()).unwrap_or_default();
        }
        p.steps = steps;
        Ok(p.clone())
    }

    pub fn project_target(&self, id: Option<&str>, pursuing: Option<&str>, plans: &[Value], tasks: &Value)
        -> Result<(Option<String>, Option<String>, Option<String>), &'static str>
    {
        let id = id.map(str::trim).filter(|s| !s.is_empty());
        let task = id.and_then(|s| tasks.as_array()?.iter().find(|t| t["id"] == s && t["origin"] == "self"));
        let activity = task.and_then(|t| t["id"].as_str());
        let alias = id.filter(|s| plans.iter().any(|p| p["id"] == *s))
            .or_else(||task.and_then(|t|t["intentionId"].as_str()));
        let active = |i: &str| plans.iter().any(|p| p["id"] == i && p["kind"] == "personal" && p["status"] == "active");
        if alias.zip(pursuing).is_some_and(|(a,b)| a != b) { return Err("conflicting_intention"); }
        let intention = alias.or(pursuing);
        if intention.is_some_and(|i| !active(i)) { return Err("inactive_intention"); }
        let linked = activity.and_then(|a| self.projects.iter().find(|p| p.origin_activity.as_deref() == Some(a)));
        let project = if linked.is_some() {
            linked
        } else if let Some(i) = alias {
            let mut matching = self.projects.iter().filter(|p| p.origin_intention.as_deref() == Some(i)
                && matches!(p.status.as_str(), "active" | "paused"));
            let first = matching.next();
            if matching.next().is_some() { return Err("ambiguous_project"); }
            first
        } else if let Some(pid) = id.filter(|_| activity.is_none()) {
            Some(self.projects.iter().find(|p| p.id == pid).ok_or("unknown_project")?)
        } else { None };
        let origin = project.and_then(|p| p.origin_intention.as_deref());
        if origin.zip(intention).is_some_and(|(a,b)| a != b) { return Err("conflicting_intention"); }
        Ok((project.map(|p| p.id.clone()), intention.or(origin.filter(|i| active(i))).map(str::to_owned),
            activity.map(str::to_owned)))
    }

    pub fn upsert_project(
        &mut self,
        id: Option<&str>,
        title: &str,
        motivation: &str,
        status: &str,
        progress_note: Option<String>,
        next_step: Option<String>,
        pursuing: Option<&str>,
        activity: Option<&str>,
        now: DateTime<FixedOffset>,
    ) -> Result<Project, &'static str> {
        let status = match status.trim() {
            "active" | "paused" | "done" | "abandoned" => status.trim(),
            _ => "active",
        };
        let now_str = now.to_rfc3339();
        let same = pursuing.and_then(|i| self.projects.iter().find(|p|
            p.origin_intention.as_deref() == Some(i) && p.title == title.trim()
                && matches!(p.status.as_str(), "active" | "paused")).map(|p|p.id.clone()));
        if let Some(pid) = id.map(str::trim).filter(|s| !s.is_empty()).or(same.as_deref()) {
            let proj = self
                .projects
                .iter_mut()
                .find(|p| p.id == pid)
                .ok_or("unknown_project")?;
            if !title.trim().is_empty() {
                proj.title = title.trim().to_owned();
            }
            if !motivation.trim().is_empty() {
                proj.motivation = motivation.trim().to_owned();
            }
            if status=="done" && proj.steps.iter().any(|s|s.status!="done"){return Err("unfinished_steps")}
            proj.status = status.to_owned();
            if let Some(note) = progress_note.filter(|s| !s.trim().is_empty()) {
                if proj.progress_notes.last().is_none_or(|last| last!=note.trim()) {
                    proj.progress_notes.push(note.trim().to_owned());
                }
                if proj.progress_notes.len() > 10 {
                    proj.progress_notes.remove(0);
                }
            }
            if let Some(ns) = next_step {
                proj.next_step = ns.trim().to_owned();
            }
            proj.updated_at = now_str;
            return Ok(proj.clone());
        }
        if title.trim().is_empty() {
            return Err("invalid_project");
        }
        let pid = self.alloc_id("p");
        let proj = Project {
            origin_activity: activity.map(str::to_owned),
            origin_intention: pursuing.map(str::to_owned),
            steps: Vec::new(),
            id: pid,
            title: title.trim().to_owned(),
            motivation: motivation.trim().to_owned(),
            status: status.to_owned(),
            progress_notes: progress_note
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .collect(),
            next_step: next_step.unwrap_or_default().trim().to_owned(),
            updated_at: now_str,
        };
        self.projects.push(proj.clone());
        Ok(proj)
    }

    pub fn add_seed(
        &mut self,
        topic: &str,
        origin: &str,
        now: DateTime<FixedOffset>,
    ) -> Result<Seed, &'static str> {
        let topic = topic.trim();
        if topic.is_empty() {
            return Err("invalid_seed");
        }
        if let Some(existing) = self
            .seeds
            .iter()
            .find(|s| !s.explored && s.topic.eq_ignore_ascii_case(topic))
        {
            return Ok(existing.clone());
        }
        let id = self.alloc_id("s");
        let seed = Seed {
            id,
            topic: topic.to_owned(),
            origin: origin.trim().to_owned(),
            created_at: now.to_rfc3339(),
            explored: false,
        };
        self.seeds.push(seed.clone());
        if self.seeds.len() > 20 {
            self.seeds.remove(0);
        }
        Ok(seed)
    }

    pub fn add_discovery(
        &mut self,
        seed_id: Option<String>,
        title: &str,
        summary: &str,
        source_url: Option<String>,
        now: DateTime<FixedOffset>,
    ) -> Result<Discovery, &'static str> {
        let title = title.trim();
        let summary = summary.trim();
        if title.is_empty() || summary.is_empty() {
            return Err("invalid_discovery");
        }
        if let Some(ref sid) = seed_id {
            if let Some(s) = self.seeds.iter_mut().find(|x| &x.id == sid) {
                s.explored = true;
            }
        }
        let id = self.alloc_id("f");
        let disc = Discovery {
            id,
            seed_id,
            title: title.to_owned(),
            summary: summary.to_owned(),
            source_url,
            shared: false,
            created_at: now.to_rfc3339(),
        };
        self.discoveries.push(disc.clone());
        if self.discoveries.len() > 20 {
            self.discoveries.remove(0);
        }
        Ok(disc)
    }

    /// Idempotent nightly consolidation: expires elapsed boundaries, removes tombstoned items,
    /// deduplicates active boundaries, decays affect, and prunes stale unexplored seeds (>7 days).
    pub fn consolidate(&mut self, now: DateTime<FixedOffset>) {
        // 1. Purge any tombstoned items
        let tombs = &self.tombstones;
        self.boundaries.retain(|b| !tombs.contains(&b.id));
        self.lessons.retain(|l| !tombs.contains(&l.id));
        self.projects.retain(|p| !tombs.contains(&p.id));
        self.self_model.interests.retain(|i| !tombs.contains(&i.id));
        self.self_model.aesthetics.retain(|a| !tombs.contains(&a.id));
        self.self_model.opinions.retain(|o| !tombs.contains(&o.id));
        self.self_model.diary.retain(|d| !tombs.contains(&d.id));
        self.seeds.retain(|s| !tombs.contains(&s.id));
        self.discoveries.retain(|d| !tombs.contains(&d.id));

        // 2. Mark expired boundaries inactive
        for b in &mut self.boundaries {
            if b.active && b.is_expired_at(now) {
                b.active = false;
                b.updated_at = now.to_rfc3339();
            }
        }

        // 3. Deduplicate active boundaries with identical topic+rule+scope+window
        let mut seen = HashSet::new();
        self.boundaries.retain(|b| {
            if !b.active || b.superseded_by.is_some() {
                return true;
            }
            let key = format!(
                "{}|{}|{}|{:?}|{:?}|{:?}",
                b.topic, b.rule, b.scope, b.valid_from, b.valid_until, b.time_window
            );
            seen.insert(key)
        });

        // 4. Prune unexplored seeds older than 7 days
        let seven_days = 7 * 86400;
        self.seeds.retain(|s| {
            if s.explored {
                return false;
            }
            DateTime::parse_from_rfc3339(&s.created_at)
                .map(|dt| now.timestamp() - dt.timestamp() <= seven_days)
                .unwrap_or(true)
        });

        // 5. Prune expired short-term action traces (>24h) and cap to recent 10
        self.prune_recent_actions(now);

        // 6. Decay transient affect smoothly
        self.affect.decay_to(now);
        self.last_consolidated_at = Some(now.to_rfc3339());
    }

    pub fn prune_recent_actions(&mut self, now: DateTime<FixedOffset>) {
        let ttl_secs = RECENT_ACTION_TTL_HOURS * 3600;
        self.recent_actions.retain(|item| {
            DateTime::parse_from_rfc3339(item.at.trim())
                .map(|dt| {
                    let age = now.timestamp() - dt.timestamp();
                    age <= ttl_secs && age >= -3600
                })
                .unwrap_or(false)
        });
        if self.recent_actions.len() > RECENT_ACTION_MAX {
            let drain = self.recent_actions.len() - RECENT_ACTION_MAX;
            self.recent_actions.drain(0..drain);
        }
    }

    pub fn record_recent_action(
        &mut self,
        tool: &str,
        summary: &str,
        now: DateTime<FixedOffset>,
    ) {
        let tool = tool.trim();
        let summary_clean = summary
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if tool.is_empty() || summary_clean.is_empty() {
            return;
        }
        let summary: String = summary_clean.chars().take(160).collect();
        self.prune_recent_actions(now);
        let at = now.to_rfc3339();
        if let Some(last) = self.recent_actions.last_mut() {
            if last.tool == tool && last.summary == summary {
                last.at = at;
                return;
            }
        }
        self.recent_actions.push(RecentAction {
            at,
            tool: tool.to_owned(),
            summary,
        });
        if self.recent_actions.len() > RECENT_ACTION_MAX {
            let drain = self.recent_actions.len() - RECENT_ACTION_MAX;
            self.recent_actions.drain(0..drain);
        }
    }

    /// Compact context view injected into model prompts (omitting tombstoned/retracted/expired noise).
    pub fn context_view(&self, now: DateTime<FixedOffset>) -> Value {
        let active_boundaries: Vec<&Boundary> = self
            .boundaries
            .iter()
            .filter(|b| !self.tombstones.contains(&b.id) && b.active && !b.is_expired_at(now))
            .collect();
        let active_lessons: Vec<_> = self
            .lessons
            .iter()
            .filter(|l| !self.tombstones.contains(&l.id) && l.certainty != Certainty::Retracted
                && !self.lessons.iter().any(|new| new.supersedes.as_deref() == Some(&l.id)))
            .map(Lesson::current)
            .collect();
        let active_projects: Vec<&Project> = self
            .projects
            .iter()
            .filter(|p| {
                !self.tombstones.contains(&p.id) && matches!(p.status.as_str(), "active" | "paused")
            })
            .collect();
        let active_interests: Vec<&Interest> = self
            .self_model
            .interests
            .iter()
            .filter(|i| !self.tombstones.contains(&i.id) && i.phase != "dropped")
            .collect();
        let recent_diary: Vec<&DiaryEntry> = self
            .self_model
            .diary
            .iter()
            .rev()
            .take(5)
            .collect();
        let pending_seeds: Vec<&Seed> = self.seeds.iter().filter(|s| !s.explored).take(6).collect();
        let unshared_discoveries: Vec<&Discovery> =
            self.discoveries.iter().rev().filter(|d| !d.shared).collect();
        let ttl_secs = RECENT_ACTION_TTL_HOURS * 3600;
        let recent_actions: Vec<&RecentAction> = self
            .recent_actions
            .iter()
            .filter(|item| {
                DateTime::parse_from_rfc3339(item.at.trim())
                    .map(|dt| {
                        let age = now.timestamp() - dt.timestamp();
                        age <= ttl_secs && age >= -3600
                    })
                    .unwrap_or(false)
            })
            .rev()
            .take(RECENT_ACTION_MAX)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();

        json!({
            "affect": self.affect,
            "proactiveBlockedNow": self.proactive_blocked_at(now).map(|b| &b.rule),
            "boundaries": active_boundaries,
            "selfModel": {
                "selfNarrative": self.self_model.self_narrative,
                "relationshipStance": self.self_model.relationship_stance,
                "aesthetics": self.self_model.aesthetics,
                "opinions": self.self_model.opinions,
                "interests": active_interests,
                "recentDiary": recent_diary,
            },
            "lessons": active_lessons,
            "projects": active_projects,
            "seeds": pending_seeds,
            "unsharedDiscoveries": unshared_discoveries,
            "recentActions": recent_actions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use tempfile::tempdir;

    /// Review Section 2 — 6-step Golden Acceptance Test:
    /// 1. User sets boundary: "这周备考，晚上先别主动找我" (Mon–Sun 18:00–23:59 proactive block).
    /// 2. Background review loads old state (revision R1) and stalls before commit.
    /// 3. User corrects: "周五考完了，周五晚上就可以" -> updates valid_until to Thu 23:59, linked via `supersedes`.
    /// 4. Stale background task attempts commit at R1 -> rejected with `revision_conflict`; nightly consolidation runs twice idempotently + store reloads.
    /// 5. Simulated Thu night (blocked), Fri night (allowed), next week (allowed).
    /// 6. Explicit forget -> permanently removed, tombstoned, never resurrected after consolidation/reload.
    #[test]
    fn old_project_needs_no_checklist() {
        let old=serde_json::json!({"id":"p1","title":"sample","motivation":"","status":"active","updatedAt":"2025-02-01","nextStep":"read"});
        let p:Project=serde_json::from_value(old).unwrap();
        assert!(p.steps.is_empty());
        assert_eq!(p.next_step,"read");
    }
    #[test]
    fn golden_six_step_exam_boundary_concurrency_and_forget() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("aka.sqlite3");
        let mut store = Store::open(&db_path).unwrap();
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();

        // Step 1: Monday 2026-12-14 10:00 — user states exam week evening proactive boundary
        let mon = offset.with_ymd_and_hms(2026, 12, 14, 10, 0, 0).unwrap();
        let (rev0, mut st) = FrontierState::load(&store).unwrap();
        let b1 = st
            .upsert_boundary(
                "备考晚间免打扰",
                "这周备考，晚上先别主动找我",
                "proactive",
                Some("2026-12-14".into()),
                Some("2026-12-20".into()),
                Some(TimeWindow {
                    from: "18:00".into(),
                    until: "23:59".into(),
                }),
                Some("这周备考，晚上先别主动找我。".into()),
                None,
                mon,
            )
            .unwrap();
        let rev1 = st.commit(&mut store, rev0).unwrap();

        // Step 2: Background task loads state at rev1 and holds it
        let (stale_rev, mut stale_bg_state) = FrontierState::load(&store).unwrap();
        assert_eq!(stale_rev, rev1);

        // Step 3: Wednesday 2026-12-16 14:00 — user corrects: Friday evening is OK (ends Thu 2026-12-17)
        let wed = offset.with_ymd_and_hms(2026, 12, 16, 14, 0, 0).unwrap();
        let (rev_before_fix, mut current) = FrontierState::load(&store).unwrap();
        let b2 = current
            .upsert_boundary(
                "备考晚间免打扰",
                "周五考完了，周五晚上就可以主动找我（仅周一至周四晚间免打扰）",
                "proactive",
                Some("2026-12-14".into()),
                Some("2026-12-17".into()),
                Some(TimeWindow {
                    from: "18:00".into(),
                    until: "23:59".into(),
                }),
                Some("周五考完了，周五晚上就可以。".into()),
                Some(b1.id.clone()),
                wed,
            )
            .unwrap();
        assert_eq!(b2.supersedes.as_deref(), Some(b1.id.as_str()));
        let rev2 = current.commit(&mut store, rev_before_fix).unwrap();
        assert!(rev2 > rev1);

        // Step 4: Release stale background task -> MUST fail with revision_conflict, never overwrite!
        stale_bg_state.affect.mood_label = "stale_bg_overwrite".into();
        let stale_commit = stale_bg_state.commit(&mut store, stale_rev);
        assert_eq!(stale_commit, Err("revision_conflict"));

        // Run nightly consolidation TWICE (idempotency check) and reopen SQLite (restart check)
        let thu_morning = offset.with_ymd_and_hms(2026, 12, 17, 3, 0, 0).unwrap();
        let (r, mut s) = FrontierState::load(&store).unwrap();
        s.consolidate(thu_morning);
        let r = s.commit(&mut store, r).unwrap();
        s.consolidate(thu_morning);
        let _ = s.commit(&mut store, r).unwrap();
        drop(store);

        let mut store = Store::open(&db_path).unwrap();
        let (_, reloaded) = FrontierState::load(&store).unwrap();
        assert_ne!(reloaded.affect.mood_label, "stale_bg_overwrite");
        let active_count = reloaded.boundaries.iter().filter(|b| b.active).count();
        assert_eq!(active_count, 1, "idempotent consolidation must not duplicate boundaries");

        // Step 5: Simulate Thu night (blocked), Fri night (allowed), Next week Thu night (allowed)
        let thu_night = offset.with_ymd_and_hms(2026, 12, 17, 20, 30, 0).unwrap();
        let fri_night = offset.with_ymd_and_hms(2026, 12, 18, 20, 30, 0).unwrap();
        let next_week = offset.with_ymd_and_hms(2026, 12, 24, 20, 30, 0).unwrap();
        assert!(reloaded.proactive_blocked_at(thu_night).is_some());
        assert!(reloaded.proactive_blocked_at(fri_night).is_none());
        assert!(reloaded.proactive_blocked_at(next_week).is_none());

        // Step 6: Explicit forget -> permanently removed (entire superseded chain), tombstoned, never resurrects
        let (rf, mut forgetting) = FrontierState::load(&store).unwrap();
        assert!(forgetting.forget_item(&b2.id));
        let rf2 = forgetting.commit(&mut store, rf).unwrap();
        let (rc, mut after_forget) = FrontierState::load(&store).unwrap();
        assert_eq!(rc, rf2);
        after_forget.consolidate(thu_night);
        let _ = after_forget.commit(&mut store, rc).unwrap();

        let store_again = Store::open(&db_path).unwrap();
        let (_, final_state) = FrontierState::load(&store_again).unwrap();
        assert!(final_state.boundaries.is_empty());
        assert!(final_state.tombstones.contains(&b1.id));
        assert!(final_state.tombstones.contains(&b2.id));
        assert!(final_state.proactive_blocked_at(thu_night).is_none());
    }

    #[test]
    fn offline_three_days_decays_affect_without_fabricating_diary() {
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        let t0 = offset.with_ymd_and_hms(2026, 12, 10, 22, 0, 0).unwrap();
        let t3 = offset.with_ymd_and_hms(2026, 12, 13, 10, 0, 0).unwrap();
        let mut st = FrontierState::default();
        st.update_affect(Some(0.95), Some(0.90), Some(0.25), Some("兴奋".into()), None, Some("刚打赢一局".into()), t0);
        assert_eq!(st.affect.cause.as_deref(), Some("刚打赢一局"));
        let offline_secs = st.affect.decay_to(t3).unwrap();
        assert_eq!(offline_secs, 60 * 3600);
        assert!(st.affect.valence < 0.35);
        assert!(st.affect.energy > 0.65);
        assert!(st.self_model.diary.is_empty());
    }

    #[test]
    fn semantic_lesson_narrows_on_counterexample_and_retracts_on_sustained_conflict() {
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        let t0 = offset.with_ymd_and_hms(2026, 12, 15, 10, 0, 0).unwrap();
        let mut st = FrontierState::default();
        let l = st
            .record_lesson(
                "用户抱怨工作累时",
                "先共情再问要不要听建议",
                Certainty::Candidate,
                Some("上次直接给方案用户显得敷衍".into()),
                None,
                None,
                t0,
            )
            .unwrap();
        let narrowed = st
            .revise_lesson(
                &l.id,
                Certainty::Narrowed,
                Some("用户下班后倾诉情绪时（不含明确问解法时）".into()),
                None,
                Some("今天用户直接要排查命令，先给结论更开心".into()),
                None,
                t0,
            )
            .unwrap();
        assert_eq!(narrowed.certainty, Certainty::Narrowed);
        assert_eq!(narrowed.counterexamples.len(), 1);

        let retracted = st
            .revise_lesson(
                &l.id,
                Certainty::Retracted,
                None,
                None,
                Some("再次反例".into()),
                None,
                t0,
            )
            .unwrap();
        assert_eq!(retracted.certainty, Certainty::Retracted);
        let view = st.context_view(t0);
        assert!(view["lessons"].as_array().unwrap().is_empty());
    }

    #[test]
    fn recent_actions_persist_cap_at_max_and_expire_after_24h() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("aka.sqlite3");
        let mut store = Store::open(&db_path).unwrap();
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();

        let t0 = offset.with_ymd_and_hms(2026, 12, 17, 10, 0, 0).unwrap();
        let (rev0, mut st) = FrontierState::load(&store).unwrap();
        for i in 0..12 {
            let ti = t0 + chrono::Duration::minutes(i);
            st.record_recent_action("browser_open", &format!("post #{i}"), ti);
        }
        assert_eq!(st.recent_actions.len(), RECENT_ACTION_MAX);
        assert_eq!(st.recent_actions.first().unwrap().summary, "post #2");
        assert_eq!(st.recent_actions.last().unwrap().summary, "post #11");

        let _rev1 = st.commit(&mut store, rev0).unwrap();
        let (_, reloaded) = FrontierState::load(&store).unwrap();
        assert_eq!(reloaded.recent_actions.len(), RECENT_ACTION_MAX);

        // 12 hours later: still visible in context_view
        let t12 = t0 + chrono::Duration::hours(12);
        let view_12 = reloaded.context_view(t12);
        assert_eq!(view_12["recentActions"].as_array().unwrap().len(), RECENT_ACTION_MAX);

        // 25 hours later: expired in context_view and pruned on consolidate
        let t25 = t0 + chrono::Duration::hours(25);
        let view_25 = reloaded.context_view(t25);
        assert!(view_25["recentActions"].as_array().unwrap().is_empty());

        let mut pruned = reloaded;
        pruned.consolidate(t25);
        assert!(pruned.recent_actions.is_empty());
    }
}
