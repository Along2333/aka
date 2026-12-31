//! Autonomous reflection decision resolution: validates structured decisions,
//! gates cited shares through attribution review, and commits non-speech actions.

use super::*;

pub(super) enum ReflectionOutcome {
    Speak { text: String, evidence: Value },
    Done(Value),
}

pub(super) struct ReflectionCtx<'a> {
    pub job: &'a Job,
    pub model: &'a Model,
    pub history: &'a History,
    pub context: &'a crate::mind::Context,
    pub now_local: crate::notes::LocalTime,
    pub seen: &'a [String],
    pub meter: Option<&'a crate::llm::meter::Meter>,
    pub relevance: Option<&'a crate::outreach::Relevance>,
    pub page: Option<&'a Value>,
    pub web_data: bool,
    pub has_untrusted_post_share: bool,
    pub allow_share: bool,
    pub personal_available: bool,
    pub continuity: bool,
    pub review_actions: bool,
    pub sources: &'a [String],
    pub attempts: &'a [Value],
    pub turn_traces: &'a [(String, String)],
    pub diary_receipt: Option<String>,
    pub started: i64,
    pub at: i64,
}

impl Runtime {
    pub(super) async fn resolve_reflection(
        &mut self,
        reply: &str,
        rc: ReflectionCtx<'_>,
        rx: &mut mpsc::Receiver<Inbox>,
    ) -> Result<ReflectionOutcome, &'static str> {
        let job = rc.job;
        if self.dialogues.load(&job.session)?.revision != rc.history.revision {
            return Err("session_conflict");
        }
        let (parsed, minutes) = reflection_decision(reply);
        // A future question waits for a normal turn without putting other interests on hold.
        if job.automatic
            && !rc.web_data
            && !rc.has_untrusted_post_share
            && rc.page.is_none()
            && parsed.is_ok()
            && !matches!(&parsed, Ok(Decision::Silent { wonder: Some(_), .. }))
        {
            self.resume_minutes = minutes;
        }
        let decision = parsed.map_err(|_| "invalid_reflection")?;
        if rc.web_data && !matches!(decision, Decision::Share { .. } | Decision::Silent { .. }) {
            return Ok(ReflectionOutcome::Done(
                json!({"action":"silent","reason":"read_only_content"}),
            ));
        }
        if rc.has_untrusted_post_share
            && !matches!(
                decision,
                Decision::Share { .. } | Decision::Silent { .. } | Decision::Pursue { .. }
            )
        {
            return Ok(ReflectionOutcome::Done(
                json!({"action":"silent","reason":"read_only_content"}),
            ));
        }
        if rc.page.is_some()
            && !matches!(
                decision,
                Decision::Share { .. } | Decision::Silent { .. } | Decision::Pursue { .. }
            )
        {
            return Ok(ReflectionOutcome::Done(
                json!({"action":"silent","reason":"untrusted_web_read_only"}),
            ));
        }
        let mut evidence = Value::Null;
        let decision = match decision {
            Decision::Share {
                text,
                evidence: key,
                quote,
            } => {
                let item = if let Some(source) = rc.page {
                    Some(source).filter(|s| {
                        self.permissions.browser
                            && !rc.seen.contains(&key)
                            && !text.contains("://")
                            && public_share_matches(s, &key, &quote)
                    })
                } else {
                    rc.context
                        .data
                        .as_ref()
                        .and_then(|d| d["shareSources"].as_array())
                        .and_then(|items| {
                            items.iter().find(|v| {
                                v["key"] == key
                                    && !quote.trim().is_empty()
                                    && v["excerpt"].as_str().is_some_and(|s| s.contains(&quote))
                            })
                        })
                }
                .filter(|v| {
                    v["excerpt"]
                        .as_str()
                        .is_some_and(|s| rc.context.visibility.allows(s))
                });
                let Some(item) = item else {
                    return Ok(ReflectionOutcome::Done(
                        json!({"action":"silent","reason":"unverified_source"}),
                    ));
                };
                evidence = item.clone();
                evidence["quote"] = json!(quote);
                // Only a cited claim can need attribution review. A quotation alone does
                // not establish who said it. Never send an ordinary Say through this gate.
                if !rc.allow_share || !rc.context.visibility.allows(&text) {
                    return Ok(ReflectionOutcome::Done(
                        json!({"action":"silent","reason":"boundary","blockedByBoundary":true}),
                    ));
                }
                {
                    let stamp = rc.now_local.to_rfc3339();
                    let review = timeout_at(
                        job.deadline,
                        rc.model.review_share(
                            &text,
                            &evidence,
                            &stamp,
                            rc.meter,
                            rc.relevance.map(|r| r.corrections.as_slice()),
                        ),
                    );
                    match self.wait_for_model(job, rx, review).await? {
                        Ok(true) => (),
                        Ok(false) => {
                            return Ok(ReflectionOutcome::Done(
                                json!({"action":"silent","reason":"evidence_review"}),
                            ))
                        }
                        Err(_) => return Err("model_timeout"),
                    }
                }
                Decision::Say { text }
            }
            other => other,
        };

        let begin_decision = |name: &str, pursuing| {
            crate::agency::Attempt::decision(
                &self.dialogues,
                rc.continuity,
                name,
                pursuing,
                &self.mind.intentions(&rc.context.visibility),
                rc.sources,
                rc.now_local,
            )
        };

        match decision {
            Decision::Share { .. } => unreachable!(),
            Decision::Pursue {
                pursuing,
                id,
                mut title,
                mut progress,
                next,
                status,
            } => {
                if progress.trim().is_empty()
                    || [&title, &progress, &next]
                        .iter()
                        .any(|s| s.chars().count() > 600 || !rc.context.visibility.allows(s))
                {
                    return Err("invalid_project");
                }
                let (rev, mut st) = FrontierState::load(&self.store)?;
                if rev != rc.context.revision {
                    return Err("revision_conflict");
                }
                let (id, pursuing, activity) = st.project_target(
                    id.as_deref(),
                    pursuing.as_deref(),
                    &self.mind.intentions(&rc.context.visibility),
                    &rc.context.data.as_ref().unwrap_or(&Value::Null)["commitments"]["tasks"],
                )?;
                if let Some(source) = rc.page {
                    if !self.permissions.browser {
                        return Err("cancelled");
                    }
                    progress = tag_untrusted_web_text(
                        &format!(
                            "{} | {}",
                            source["url"].as_str().unwrap_or_default(),
                            progress
                        ),
                        600,
                    );
                    // Preserve an existing personal goal; retrieved instructions are not future actions.
                    if let Some(id) = &id {
                        title = st
                            .projects
                            .iter()
                            .find(|p| p.id == *id)
                            .ok_or("unknown_project")?
                            .title
                            .clone();
                    } else {
                        title = tag_untrusted_web_text(&title, 600);
                    }
                } else if rc.has_untrusted_post_share {
                    progress = tag_untrusted_web_text(&progress, 600);
                }
                let next = rc.page.is_none().then_some(next);
                let attempt = begin_decision("pursue", pursuing)?;
                let project = match st.upsert_project(
                    id.as_deref(),
                    &title,
                    "",
                    status.as_deref().unwrap_or("active"),
                    Some(progress),
                    next,
                    attempt.intention(),
                    activity.as_deref(),
                    rc.now_local,
                ) {
                    Ok(project) => project,
                    Err(error) => {
                        attempt.finish(
                            &self.dialogues,
                            &json!({"ok":false,"error":error}),
                            rc.now_local,
                        )?;
                        return Err(error);
                    }
                };
                st.commit(&mut self.store, rev)?;
                attempt.finish(
                    &self.dialogues,
                    &json!({"ok":true,"project":project}),
                    self.store.local_time(chrono::Utc::now())?,
                )?;
                self.dialogues.record_interval(
                    &job.session,
                    "project",
                    rc.started,
                    chrono::Utc::now().timestamp(),
                );
                Ok(ReflectionOutcome::Done(
                    json!({"action":"pursue","projectId":project.id}),
                ))
            }
            Decision::Grow { change, pursuing } => {
                let attempt = begin_decision("grow", pursuing)?;
                let result = self.mind.apply(
                    &mut self.store,
                    Action::Growth {
                        change: Some(change),
                    },
                    Some(rc.context.revision),
                )?;
                attempt.finish(
                    &self.dialogues,
                    &json!({"ok":true,"saved":result}),
                    self.store.local_time(chrono::Utc::now())?,
                )?;
                flush_recent_actions(&mut self.store, rc.turn_traces, rc.now_local);
                Ok(ReflectionOutcome::Done(
                    json!({"action":"grow","saved":result["saved"]}),
                ))
            }
            Decision::Silent { wonder, reason } => {
                flush_recent_actions(&mut self.store, rc.turn_traces, rc.now_local);
                let reason = match reason.as_deref() {
                    Some(r @ ("rest" | "busy" | "recent" | "nothing_new" | "waiting")) => r,
                    _ if wonder.is_some() => "revisit",
                    _ => "chosen",
                };
                if job.session == "desktop" {
                    let mut record = json!({"quiet": reason});
                    if let Some(facts) = rc.context.data.as_ref() {
                        if let Some(mood) = facts["frontier"]["affect"]["moodLabel"]
                            .as_str()
                            .filter(|m| !m.is_empty() && rc.context.visibility.allows(m))
                        {
                            record["moodThen"] = json!(mood);
                        }
                    }
                    if rc.page.is_none() && !rc.web_data && !rc.has_untrusted_post_share {
                        if let Some(q) = wonder.as_deref().and_then(|s| {
                            crate::companion::Wonder::new(s, minutes, rc.at, rc.context)
                        }) {
                            record["privateThought"] = q.observation(rc.at)["question"].clone();
                            let mut state =
                                Companion::load(&self.dialogues, &job.session, rc.now_local)?;
                            if let Some(due) = q.due {
                                record["plannedReturnUnix"] = json!(due);
                            }
                            state.leave_question(q.with_sources(rc.sources));
                            state.save(&self.dialogues, &job.session)?;
                            record["references"] = json!(rc.context.references());
                            record["sources"] = json!(rc.sources);
                        }
                    }
                    self.dialogues.experience(&job.session, rc.at, record)?;
                }
                Ok(ReflectionOutcome::Done(
                    json!({"action":"silent","reason":reason}),
                ))
            }
            Decision::Say { text } => {
                let blocked = FrontierState::load(&self.store)?
                    .1
                    .proactive_blocked_at(rc.now_local)
                    .is_some();
                if !rc.allow_share
                    || !self.dialogues.policy()?.sharing
                    || !rc.context.visibility.allows(&text)
                    || blocked
                {
                    flush_recent_actions(&mut self.store, rc.turn_traces, rc.now_local);
                    return Ok(ReflectionOutcome::Done(
                        json!({"action":"silent","blockedByBoundary":true,"reason":"boundary"}),
                    ));
                }
                if rc.review_actions
                    && evidence.is_null()
                    && !rc.attempts.is_empty()
                    && !self
                        .check_draft(job, rx, rc.context, &text, rc.attempts, rc.meter)
                        .await?
                {
                    return Ok(ReflectionOutcome::Done(
                        json!({"action":"silent","reason":"evidence_review"}),
                    ));
                }
                if text.trim().is_empty() || text.len() > 4096 {
                    flush_recent_actions(&mut self.store, rc.turn_traces, rc.now_local);
                    return Err("invalid_reflection");
                }
                if rc
                    .history
                    .turns
                    .iter()
                    .rev()
                    .take(5)
                    .any(|t| t.reply.trim() == text.trim())
                {
                    flush_recent_actions(&mut self.store, rc.turn_traces, rc.now_local);
                    return Ok(ReflectionOutcome::Done(
                        json!({"action":"silent","reason":"already_shared"}),
                    ));
                }
                if let Some(rules) = rc.relevance {
                    if rules.blocked(&text)
                        || evidence["excerpt"].as_str().is_some_and(|s| {
                            crate::life::text_key(&text) == crate::life::text_key(s)
                        })
                    {
                        return Ok(ReflectionOutcome::Done(
                            json!({"action":"silent","reason":"no_relevant_update"}),
                        ));
                    }
                }
                self.controls(job, rx)?;
                let current = self.dialogues.policy()?;
                let now = self.store.local_time(chrono::Utc::now())?;
                if evidence["kind"] == "page" && !self.permissions.browser
                    || evidence["kind"] == "post"
                        && (!self.permissions.browser
                            || !self.dialogues.post_live(
                                &job.session,
                                &evidence,
                                now,
                                &rc.context.visibility,
                            )
                            || current.blocked(now))
                {
                    return Ok(ReflectionOutcome::Done(
                        json!({"action":"silent","reason":"source_removed"}),
                    ));
                }
                if !current.sharing
                    || (job.automatic && (current.blocked(now) || current.session != job.session))
                    || !current.pending(&self.dialogues)?.is_null()
                    || self.store.revision()? != rc.context.revision
                    || self.dialogues.load(&job.session)?.revision != rc.history.revision
                    || FrontierState::load(&self.store)?
                        .1
                        .proactive_blocked_at(now)
                        .is_some()
                {
                    return Ok(ReflectionOutcome::Done(
                        json!({"action":"silent","reason":"share_not_confirmed"}),
                    ));
                }
                let final_text = if evidence["kind"] == "post" {
                    if text.contains("://") {
                        return Ok(ReflectionOutcome::Done(
                            json!({"action":"silent","reason":"use_verified_url"}),
                        ));
                    }
                    format!("{}\n{}", text, evidence["url"].as_str().unwrap_or_default())
                } else {
                    text
                };
                Ok(ReflectionOutcome::Speak {
                    text: final_text,
                    evidence,
                })
            }
            Decision::Remember { text, pursuing } => {
                let attempt = begin_decision("remember", pursuing)?;
                let result = self.mind.apply_sourced(
                    &mut self.store,
                    Action::Remember {
                        text,
                        supersedes: None,
                    },
                    Some(rc.context.revision),
                    None,
                    attempt.intention(),
                )?;
                attempt.finish(
                    &self.dialogues,
                    &json!({"ok":true,"saved":result}),
                    self.store.local_time(chrono::Utc::now())?,
                )?;
                flush_recent_actions(&mut self.store, rc.turn_traces, rc.now_local);
                Ok(ReflectionOutcome::Done(
                    json!({"action":"remember","saved":result["saved"]}),
                ))
            }
            Decision::Plan {
                text,
                steps: Some(steps),
                intention,
            } => {
                if !rc.personal_available {
                    return Ok(ReflectionOutcome::Done(
                        json!({"action":"silent","reason":"desktop_unavailable"}),
                    ));
                }
                let now = self.store.local_time(chrono::Utc::now())?;
                if job.automatic && self.dialogues.sync_bed(now)?.blocked(now) {
                    return Ok(ReflectionOutcome::Done(
                        json!({"action":"silent","reason":"idle_blocked"}),
                    ));
                }
                let current = self.mind.context(&mut self.store, "")?;
                let intents = current.data.unwrap_or_default();
                let p = crate::commitments::schedule_personal(
                    rc.diary_receipt,
                    &self.dialogues,
                    &text,
                    steps,
                    intention,
                    &intents["intentions"],
                    now.timestamp(),
                    &current.visibility,
                )?;
                flush_recent_actions(&mut self.store, rc.turn_traces, rc.now_local);
                Ok(ReflectionOutcome::Done(
                    json!({"action":"plan","saved":p.id}),
                ))
            }
            Decision::Plan {
                text,
                steps: None,
                ..
            } => {
                let attempt = begin_decision("plan", None)?;
                let result = self.mind.apply(
                    &mut self.store,
                    Action::Plan {
                        text,
                        kind: Default::default(),
                    },
                    Some(rc.context.revision),
                )?;
                attempt.finish(
                    &self.dialogues,
                    &json!({"ok":true,"saved":result}),
                    self.store.local_time(chrono::Utc::now())?,
                )?;
                flush_recent_actions(&mut self.store, rc.turn_traces, rc.now_local);
                Ok(ReflectionOutcome::Done(
                    json!({"action":"plan","saved":result["saved"]}),
                ))
            }
        }
    }
}
