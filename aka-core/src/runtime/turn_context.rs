//! Turn context preparation: loads history, memory, frontier, routine,
//! companion state, relevance rules, and vision observations before the model loop.

use super::*;

pub(super) fn current_desktop(observed: &Value, now: i64) -> Option<&Value> {
    let age = now.checked_sub(observed["observedAt"].as_i64()?)?;
    (0..=20).contains(&age).then_some(observed)
}

#[test]
fn desktop_evidence_expires_without_inferring_presence() {
    let idle = json!({"observedAt":100,"idleSeconds":1800});
    assert_eq!(current_desktop(&idle, 120), Some(&idle));
    assert_eq!(current_desktop(&idle, 121), None);
    assert_eq!(current_desktop(&idle, 99), None);
    assert_eq!(current_desktop(&Value::Null, 121), None);
    let fresh = json!({"observedAt":121,"idleSeconds":0});
    assert_eq!(current_desktop(&fresh, 121), Some(&fresh));
}

pub(super) struct TurnPrep {
    pub model: Arc<Model>,
    pub history: History,
    pub reflecting: bool,
    pub context: crate::mind::Context,
    pub now_local: crate::notes::LocalTime,
    pub policy: crate::autonomy::Policy,
    pub companion: Companion,
    pub seen: Vec<String>,
    pub interrupted: Vec<Value>,
    pub meter: Option<crate::llm::meter::Meter>,
    pub allow_share: bool,
    pub sources: Vec<String>,
    pub web_data: bool,
    pub page: Option<Value>,
    pub relevance: Option<crate::outreach::Relevance>,
    pub has_untrusted_post_share: bool,
    pub personal_available: bool,
    pub lookup_enabled: bool,
    pub effective_perms: ToolPermissions,
    pub bridge: Option<ToolBridge>,
    pub agent_enabled: bool,
    pub effective_text: String,
    pub effective_images: Vec<String>,
}

impl Runtime {
    pub(super) async fn prepare_turn(
        &mut self,
        job: &Job,
        rx: &mut mpsc::Receiver<Inbox>,
        at: i64,
        seen_question: &mut Option<crate::companion::Wonder>,
    ) -> Result<TurnPrep, &'static str> {
        let model = self.model.clone()?;
        let mut history = self.dialogues.load(&job.session)?;
        let reflecting = matches!(job.source, Source::Reflection);
        let mut context = self
            .mind
            .context(&mut self.store, if reflecting { "" } else { &job.text })?;
        if self.mind.has_source(&job.source_id) {
            return Err("source_already_recorded");
        }
        if !job.archive_ids.is_empty() {
            let mut selected = crate::archive::selected(&self.directory, &job.archive_ids)?;
            if let Some(rows) = selected.as_array_mut() {
                rows.retain(|row| {
                    context.visibility.allows(row["text"].as_str().unwrap_or(""))
                        && !context
                            .visibility
                            .hidden_messages
                            .contains(row["id"].as_str().unwrap_or_default())
                });
            }
            let data = context.data.get_or_insert_with(|| json!({"lookups":[]}));
            data["selectedHistory"] = selected;
        }
        if matches!(job.source, Source::User) {
            self.dialogues.capture_input(
                &job.session,
                &format!("aka:{}", job.source_id),
                &job.occurred.to_rfc3339(),
                crate::notes::split_input(&job.text).1,
                job.images.len(),
            )?;
        }
        if job.automatic {
            let now = self.store.local_time(chrono::Utc::now())?;
            let st = Companion::load(&self.dialogues, &job.session, now)?;
            if st.calls >= st.config.calls || st.tokens >= st.config.tokens {
                return Err("idle_blocked");
            }
            self.dialogues.update_policy(|p| {
                if p.session == job.session
                    && p.scheduled(now, st.visible_due(now.timestamp(), &context.visibility))
                {
                    Ok(())
                } else {
                    Err("idle_blocked")
                }
            })?;
        }
        let now_local = self.store.local_time(chrono::Utc::now())?;
        let policy = self.dialogues.sync_bed(now_local)?;
        let seen = self.dialogues.shared_keys(&job.session)?;
        let mut observations = self.boot.facts(&self.dialogues, &job.session)?;
        if job.session == "desktop" {
            match self.alarms.read() {
                Ok(data) => {
                    observations["dueReminders"] = json!(data
                        .due(now_local.timestamp())
                        .into_iter()
                        .filter(|a| context.visibility.allows(&a.label))
                        .collect::<Vec<_>>())
                }
                Err(error) => observations["alarmError"] = json!(error),
            }
        }
        if reflecting {
            self.dialogues.start_background(&job.session, at)?;
        }
        if let Ok((_, mut fstate)) = FrontierState::load(&self.store) {
            fstate.affect.decay_to(now_local);
            let mut fview = fstate.context_view(now_local);
            let mut completed = fstate
                .projects
                .iter()
                .filter(|p| {
                    p.status == "done"
                        && !fstate.tombstones.contains(&p.id)
                        && p.progress_notes.last().is_some_and(|n| {
                            !seen.contains(&format!(
                                "project:{}:{}",
                                p.id,
                                crate::life::text_key(n)
                            ))
                        })
                })
                .collect::<Vec<_>>();
            completed.sort_by_key(|p| std::cmp::Reverse(&p.updated_at));
            fview["completedProjects"] =
                json!(completed.into_iter().take(8).collect::<Vec<_>>());
            for field in [
                "projects",
                "completedProjects",
                "seeds",
                "unsharedDiscoveries",
                "lessons",
                "recentActions",
            ] {
                if let Some(items) = fview[field].as_array_mut() {
                    items.retain(|v| context.visibility.allows(&v.to_string()));
                    for item in items {
                        if let Some(ts) = item["updatedAt"]
                            .as_str()
                            .or(item["createdAt"].as_str())
                            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                        {
                            item["elapsedSeconds"] =
                                json!((now_local - ts).num_seconds().max(0));
                        }
                    }
                }
            }
            if let Some(items) = fview["unsharedDiscoveries"].as_array_mut() {
                items.retain(|v| {
                    !seen.contains(&format!(
                        "discovery:{}",
                        v["id"].as_str().unwrap_or_default()
                    ))
                });
            }
            if let Some(items) = fview["unsharedDiscoveries"].as_array_mut() {
                items.truncate(4);
            }
            if let Some(items) = fview["selfModel"]["interests"].as_array_mut() {
                for item in items {
                    if let Some(ts) = item["updatedAt"]
                        .as_str()
                        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    {
                        item["elapsedSeconds"] = json!((now_local - ts).num_seconds().max(0));
                    }
                }
            }
            if let Some(fields) = fview["selfModel"].as_object_mut() {
                if let Some(entries) = fields.remove("recentDiary") {
                    let receipts: Vec<_> = entries
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|entry| context.visibility.allows(&entry.to_string()))
                        .map(|entry| json!({"savedAt": entry["createdAt"]}))
                        .collect();
                    fields.insert("diaryReceipts".into(), json!(receipts));
                }
                for value in fields.values_mut() {
                    if let Some(items) = value.as_array_mut() {
                        items.retain(|v| context.visibility.allows(&v.to_string()));
                    } else if !context.visibility.allows(&value.to_string()) {
                        *value = Value::Null;
                    }
                }
            }
            let data = context.data.get_or_insert_with(|| json!({"lookups":[]}));
            data["frontier"] = fview;
        }
        if let Ok(mut routine) = self.dialogues.rhythm(
            &job.session,
            job.occurred.timestamp(),
            matches!(job.source, Source::User),
        ) {
            routine["asOf"] = json!(job.occurred.to_rfc3339());
            context.data.get_or_insert_with(|| json!({"lookups":[]}))["routine"] = routine;
        }
        let topics = history.topics.present(&context.visibility);
        if topics.as_array().is_some_and(|rows| !rows.is_empty()) {
            context.data.get_or_insert_with(|| json!({"lookups":[]}))["openTopics"] = topics;
        }
        let mut interrupted = Vec::new();
        if matches!(job.source, Source::User) {
            interrupted = self.dialogues.paused(&job.session)?;
            if let Some(id) = job.resume_id.as_deref() {
                let pending =
                    self.dialogues
                        .unfinished(&job.session, None, &context.visibility)?;
                let row = pending
                    .as_array()
                    .and_then(|rows| rows.iter().find(|v| v["id"] == id))
                    .ok_or("stale_request")?;
                interrupted.push(json!({
                    "sourceId": id.strip_prefix("aka:").ok_or("invalid_source")?,
                    "reason": "unexpected_exit",
                    "text": row["text"],
                    "at": row["at"],
                    "attachmentCount": row["attachments"],
                    "steps": row["step"].as_object().map(|_| vec![row["step"].clone()]).unwrap_or_default()
                }));
            }
            for item in &mut interrupted {
                if let Some(id) = item["sourceId"].as_str() {
                    item["messageId"] = json!(format!("aka:{id}"));
                }
            }
            interrupted.retain(|item| {
                context
                    .visibility
                    .allows(item["text"].as_str().unwrap_or(""))
                    && !context
                        .visibility
                        .hidden_messages
                        .contains(item["messageId"].as_str().unwrap_or_default())
            });
            for item in &interrupted {
                if let Some(id) = item["messageId"].as_str() {
                    context.history_hits.push(json!({
                        "interrupted": true,
                        "id": id,
                        "text": item["text"],
                        "role": "user",
                        "source": "aka",
                        "ts": item["at"]
                    }));
                }
            }
            if !interrupted.is_empty() {
                context.data.get_or_insert_with(|| json!({"lookups":[]}))["interruptedTurns"] =
                    json!(interrupted);
            }
        }
        if matches!(job.source, Source::User) && job.archive_ids.is_empty() {
            context.current_message = Some(json!({
                "id": format!("aka:{}", job.source_id),
                "ts": job.occurred.to_rfc3339(),
                "source": "aka",
                "role": "user",
                "text": crate::notes::split_input(&job.text).1
            }));
        }
        let meter = job.automatic.then(|| crate::llm::meter::Meter {
            path: self.directory.join("dialogue.sqlite3"),
            session: job.session.clone(),
            now: now_local,
        });
        let mut local_step = Value::Null;
        if let Some(meter) = &meter {
            let mut planner = Companion::load(&self.dialogues, &job.session, now_local)?;
            local_step = planner.work(
                &mut self.store,
                &context.visibility,
                self.permissions.browser,
                &policy,
                now_local,
                &job.session,
            )?;
            if local_step["completedStep"].is_string() {
                planner.save(&self.dialogues, &job.session)?;
                self.dialogues.experience(
                    &job.session,
                    at,
                    json!({"localIndexStep": local_step["completedStep"], "next": local_step["next"]}),
                )?;
            }
            if self.permissions.browser {
                self.read_subscriptions(job, rx, meter, &model, &context.visibility)
                    .await?;
            }
        }
        let mut companion = Companion::load(&self.dialogues, &job.session, now_local)?;
        if job.session == "desktop" && (reflecting || matches!(job.source, Source::User)) {
            companion.prioritize_due(at);
            while companion
                .wonder
                .as_ref()
                .is_some_and(|q| !q.visible(at, &context.visibility))
            {
                companion.advance_question();
                companion.save(&self.dialogues, &job.session)?;
            }
            if let Some(q) = &companion.wonder {
                if !reflecting || q.due.is_none_or(|t| t <= at) {
                    observations["earlierQuestion"] = q.observation(at);
                    *seen_question = Some(q.clone());
                }
            }
        }
        let previous_chat = companion.last_chat;
        if job.session == "desktop" && (reflecting || matches!(job.source, Source::User)) {
            if let Some(gap) = crate::life::chat_gap(previous_chat, at) {
                observations["sinceLastUserMessage"] = gap;
            }
        }
        if matches!(job.source, Source::User) {
            companion.chat(at);
            companion.save(&self.dialogues, &job.session)?;
        }
        let allow_share = reflecting
            && (!job.automatic || policy.outreach_available(now_local))
            && (!job.automatic || companion.available(now_local.timestamp()))
            && policy.sharing
            && policy.pending(&self.dialogues)?.is_null();
        let mut sources = history
            .messages
            .iter()
            .rev()
            .take(6)
            .map(|m| m.id.clone())
            .collect::<Vec<_>>();
        if matches!(job.source, Source::User) {
            sources.push(format!("aka:{}", job.source_id));
        }
        let recent = if job.session == "desktop" {
            self.dialogues
                .personal_continuity(now_local, &mut context)?
        } else {
            Value::Null
        };
        if matches!(job.source, Source::User)
            && job.session == "desktop"
            && previous_chat > 0
            && observations["recentDecisionsNewestFirst"]
                .as_array()
                .is_some_and(|rows| {
                    rows.iter().any(|r| {
                        r["startedUnix"]
                            .as_i64()
                            .is_some_and(|t| t >= previous_chat && t <= at)
                    })
                })
        {
            observations["intervalReceipts"] =
                self.dialogues
                    .interval_receipts(&job.session, previous_chat, at, &recent)?;
        }
        let data = context.data.get_or_insert_with(|| json!({"lookups":[]}));
        data["localTime"] = json!(now_local.to_rfc3339());
        if job.session == "desktop" {
            data["bedtime"] = self.dialogues.bed_status(now_local)?;
            data["restTimeline"] = self.dialogues.rest_timeline(&job.session, now_local)?;
            if companion.config.learning {
                data["routine"]["recentRestNewestFirst"] =
                    self.dialogues.rest_history(&job.session, at)?;
                if let Some(lessons) = data["frontier"]["lessons"].as_array_mut() {
                    lessons.retain(|item| context.visibility.line(&item.to_string()));
                    lessons.sort_by_key(|lesson| {
                        lesson["updatedAt"].as_str().unwrap_or("").to_owned()
                    });
                }
            } else if let Some(frontier) = data["frontier"].as_object_mut() {
                frontier.remove("lessons");
            }
        }
        data["runtimeObservations"] = observations;
        if recent.as_array().is_some_and(|r| !r.is_empty()) {
            data["myRecentExperiences"] = recent;
        }
        if job.session == "desktop" {
            if self.observed.is_null() && matches!(job.source, Source::User) {
                crate::commitments::event(&self.dialogues, "online", now_local.timestamp())?;
                self.observed = json!({});
            }
            data["commitments"] =
                crate::commitments::context(&self.dialogues, &context.visibility)?;
            data["commitments"]["desktop"] = current_desktop(&self.observed, now_local.timestamp())
                .cloned()
                .unwrap_or_else(|| json!({}));
            if let Some(ids) = history
                .turns
                .iter()
                .rev()
                .find(|turn| crate::conversation::visible(turn, &context.visibility))
                .and_then(|turn| turn.task_ids.as_ref())
            {
                let tasks = &data["commitments"]["tasks"];
                if ids.iter().all(|id| {
                    tasks
                        .as_array()
                        .is_some_and(|rows| rows.iter().any(|row| row["id"].as_str() == Some(id.as_str())))
                }) {
                    data["commitments"]["lastUserTurnTaskIds"] = json!(ids);
                }
            }
            if let Some(tasks) = data["commitments"]["tasks"].as_array_mut() {
                for task in tasks {
                    task["processing"] =
                        json!(self.reviews.iter().any(|r| task["id"] == r.plan.id));
                    let mut timeline = task
                        .as_object_mut()
                        .unwrap()
                        .remove("evidenceNewestFirst")
                        .unwrap();
                    timeline.as_array_mut().unwrap().reverse();
                    for event in timeline.as_array_mut().into_iter().flatten() {
                        if let Some(t) = event["at"]
                            .as_i64()
                            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                        {
                            event["localTime"] =
                                json!(t.with_timezone(now_local.offset()).to_rfc3339());
                        }
                    }
                    task["timeline"] = timeline;
                }
            }
        }
        if !local_step.is_null() {
            data["localStudyProgress"] = local_step;
        }
        let mut web_data = false;
        let page: Option<Value> = None;
        if companion.config.subscribe && self.permissions.browser && !reflecting {
            let notes = companion
                .annotated(&context.visibility)
                .into_iter()
                .filter(|p| {
                    p["note"]["term"]
                        .as_str()
                        .is_some_and(|term| !term.is_empty() && job.text.contains(term))
                })
                .take(6)
                .map(|p| {
                    json!({
                        "untrusted": p["note"],
                        "source": p["url"],
                        "time": p["at"],
                        "status": p["status"],
                        "otherSources": p["peers"]
                    })
                })
                .collect::<Vec<_>>();
            if !notes.is_empty() {
                data["readingNotes"] = json!(notes);
                web_data = true;
            }
        }
        data["personalActivity"] = crate::companion::embodied(
            &data["frontier"],
            &self.observed,
            now_local,
            companion.available(now_local.timestamp()),
        );
        data["learningAllowed"] = json!(companion.config.learning);
        if !job.automatic && companion.config.learning && job.session == "desktop" {
            data["strategyEvidence"] = crate::commitments::strategies(
                &self.dialogues,
                &context.visibility,
                &job.text,
                "",
                now_local.timestamp(),
            )?;
        }
        data["companionship"] =
            companion.context(&context.visibility, now_local.timestamp(), &job.text);
        if reflecting && companion.config.learning && companion.last_review != companion.day {
            data["reviewDue"] = Companion::evidence(
                &self.dialogues,
                &job.session,
                &context.visibility,
                now_local.timestamp(),
            )?;
        }
        if reflecting {
            data["backgroundPolicy"] = json!({"sharing": allow_share, "automatic": job.automatic});
            if allow_share && job.automatic && job.session == "desktop" {
                if let Some(report) =
                    crate::commitments::elapsed_report(&self.dialogues, &context.visibility, at)?
                {
                    data["backgroundPolicy"]["elapsedReport"] = report["text"].clone();
                }
            }
            if let Some(seconds) =
                data["runtimeObservations"]["sinceLastUserMessage"]["seconds"].as_i64()
            {
                data["backgroundPolicy"]["minutesSinceChat"] = json!(seconds / 60);
            }
            data["shareSources"] = json!(crate::life::candidates(data, &seen, &context.visibility));
        }
        self.dialogues.enrich(
            &job.session,
            data,
            now_local,
            &context.visibility,
            self.permissions.browser,
        )?;
        if job.session == "desktop"
            && matches!(job.source, Source::User)
            && job.archive_ids.is_empty()
            && job.resume_id.is_none()
        {
            data["conversationSignals"] = crate::conversation::frame(
                data,
                &history,
                &context.visibility,
                crate::notes::split_input(&job.text).1,
            );
        }
        let relevance = if job.automatic {
            let rules = crate::outreach::Relevance::load(
                &self.dialogues,
                &job.session,
                &companion,
                &context.visibility,
                now_local,
            )?;
            rules.rank(&mut data["shareSources"]);
            Some(rules)
        } else {
            None
        };
        let has_untrusted_post_share = data["shareSources"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|r| r["kind"] == "post"));
        let personal_available = reflecting
            && job.session == "desktop"
            && !web_data
            && data["commitments"]["desktop"]["observedAt"].is_i64()
            && !data["commitments"]["tasks"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|p| {
                    p["origin"] == "self"
                        && matches!(p["state"].as_str(), Some("ready" | "running" | "review"))
                });
        if personal_available {
            data["personalDecisionAvailable"] = json!(true);
        }
        let lookup_enabled = matches!(job.source, Source::User) && context.data.is_some();
        let effective_perms = if reflecting {
            // Hard invariant: background reflection NEVER allows CUA, terminal, or screen capture.
            ToolPermissions {
                browser: self.permissions.browser,
                screen_view: false,
                cua: false,
                terminal: false,
            }
        } else {
            self.permissions
        };
        let mut bridge = if reflecting { None } else { self.bridge.clone() };
        if let Some(b) = bridge.as_mut() {
            b.epoch = job.epoch;
        }
        let agent_enabled = agent::enabled() && job.resume_id.is_none();
        let (effective_text, effective_images): (String, Vec<String>) =
            if !job.images.is_empty() && model.has_vision() {
                let prompt = if job.text.trim().is_empty() {
                    "Describe the attached image(s) clearly and concisely in the user's language."
                        .to_owned()
                } else {
                    format!(
                        "The user attached image(s) with this message: \"{}\". Describe everything in the image(s) relevant to answering the user accurately.",
                        job.text.trim()
                    )
                };
                match self
                    .wait_for_model(
                        job,
                        rx,
                        timeout_at(job.deadline, model.analyze_images(&job.images, &prompt)),
                    )
                    .await?
                {
                    Ok(Ok(obs)) if !obs.is_empty() => (
                        format!(
                            "<vision_observation>\n{obs}\n</vision_observation>\n{}",
                            job.text
                        ),
                        Vec::new(),
                    ),
                    _ => (job.text.clone(), job.images.clone()),
                }
            } else {
                (job.text.clone(), job.images.clone())
            };

        Ok(TurnPrep {
            model,
            history,
            reflecting,
            context,
            now_local,
            policy,
            companion,
            seen,
            interrupted,
            meter,
            allow_share,
            sources,
            web_data,
            page,
            relevance,
            has_untrusted_post_share,
            personal_available,
            lookup_enabled,
            effective_perms,
            bridge,
            agent_enabled,
            effective_text,
            effective_images,
        })
    }
}
