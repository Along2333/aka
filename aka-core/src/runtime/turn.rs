use super::turn_commit::TurnCommit;
use super::turn_context::TurnPrep;
use super::turn_reflection::{ReflectionCtx, ReflectionOutcome};
use super::turn_tools::{Pending, ToolLoop, ToolOutcome};
use super::*;

// Reuse visible evidence without copying raw tool arguments or screen contents.
fn action_evidence(ctx: &crate::mind::Context, draft: &str, attempts: &[Value]) -> Value {
    let data = ctx.data.as_ref().unwrap_or(&Value::Null);
    let recent: Vec<_> = data["myRecentExperiences"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["toolReceipts"].is_array())
        .take(8)
        .collect();
    json!({
        "draft": draft,
        "agency":data["agency"],
        "alarmDisplayReceipts":data["alarmDisplayReceipts"],
        "pendingAtLastAlarmQuery":data["pendingAtLastAlarmQuery"],
        "authoredLessons":data["frontier"]["lessons"].as_array().into_iter().flatten().rev().take(3).collect::<Vec<_>>(),
        "savedSources":data["handoffs"].as_array().into_iter().flatten()
            .map(|r|json!({"id":r["id"],"verification":r["verification"],"source":r["source"]})).collect::<Vec<_>>(),
        "reportedMemories":data["companionship"].as_array().into_iter().flatten()
            .filter(|r|r["kind"] == "memory").take(5).collect::<Vec<_>>(),
        "historicalMessages":ctx.history_hits.iter().filter(|m|ctx.visibility.line(&m.to_string())
            && !ctx.visibility.hidden_messages.contains(m["id"].as_str().unwrap_or("")))
            .take(6).map(|m|json!({"role":m["role"],"at":m["ts"],"excerpt":m["text"].as_str()
                .unwrap_or_default().chars().take(180).collect::<String>()})).collect::<Vec<_>>(),
        "localTime": data["localTime"],
        "automaticSnapshot": data["bedtime"],
        "restTimeline": data["restTimeline"],
        "lastRestMode": data["routine"]["lastRestMode"],
        "recentIntervals": data["routine"]["intervals"],
        "previousReceipts": recent,
        "thisTurn": attempts,
        "sinceLastChat": data["runtimeObservations"]["intervalReceipts"]
    })
}

impl Runtime {
    pub(super) fn refresh_agency(&mut self, ctx: &mut crate::mind::Context) -> Result<(), &'static str> {
        self.mind.refresh(&mut self.store)?;
        let plans = self.mind.intentions(&ctx.visibility);
        let active: Vec<_> = plans
            .iter()
            .filter(|p| p["status"] == "active")
            .map(|p| json!({"id":p["id"],"kind":p["kind"],"summary":p["summary"],"note":p["note"]}))
            .collect();
        let current = ctx.data.as_ref().unwrap_or(&Value::Null);
        let view = crate::agency::project(
            &self.dialogues,
            &self.alarms,
            ctx,
            plans,
            &current["commitments"],
            &current["frontier"],
            chrono::Utc::now().timestamp(),
        )?;
        if let Some(data) = ctx.data.as_mut() {
            data["intentions"] = json!(active);
            data["alarmDisplayReceipts"] = view.displays;
            data["agency"] = view.agency;
        }
        Ok(())
    }

    pub(super) async fn check_draft(
        &mut self,
        job: &Job,
        rx: &mut mpsc::Receiver<Inbox>,
        context: &crate::mind::Context,
        text: &str,
        attempts: &[Value],
        meter: Option<&crate::llm::meter::Meter>,
    ) -> Result<bool, &'static str> {
        let model = self.model.clone()?;
        let evidence = action_evidence(context, text, attempts);
        let check = timeout_at(job.deadline, model.review_action(evidence, meter));
        let verdict = self.wait_for_model(job, rx, check).await?;
        self.controls(job, rx)?;
        if self.store.revision()? != context.revision {
            return Err("revision_conflict");
        }
        match verdict {
            Ok(Ok(pass)) => Ok(pass),
            _ if matches!(job.source, Source::Reflection) => Ok(false),
            Ok(Err(err)) => Err(err),
            Err(_) => Err("model_timeout"),
        }
    }

    pub(super) fn prepare_commitment(
        &self,
        job: &Job,
        args: &Value,
        visibility: &crate::journal::Visibility,
    ) -> Result<(crate::commitments::Plan, String), &'static str> {
        let (mut plan, receipt) = crate::commitments::prepare(
            &self.dialogues,
            args,
            crate::notes::split_input(&job.text).1,
            &job.source_id,
            chrono::Utc::now().timestamp(),
            visibility,
        )?;
        if args["steps"][0]["kind"] == "elapsed_on_say"
            && matches!(args["op"].as_str(), None | Some("create" | "replace"))
        {
            plan.since = job.occurred.timestamp();
        }
        Ok((plan, receipt))
    }

    pub(super) async fn turn(&mut self, job: Job, rx: &mut mpsc::Receiver<Inbox>) -> Reply {
        let mut attempts = Vec::new();
        let at = chrono::Utc::now().timestamp();
        self.dialogues.observe_life(at)?;
        let mut trace = crate::model::GenerationTrace::default();
        trace.stage = "before_request";
        let mut seen_question = None;
        let result = self
            .run_turn(&job, rx, &mut attempts, at, &mut trace, &mut seen_question)
            .await;
        let end = chrono::Utc::now().timestamp();
        if matches!(job.source, Source::Reflection) && !matches!(result, Err("idle_blocked")) {
            let outcome = match &result {
                Ok(v) if v["deliveryId"].is_string() => "queued",
                Ok(v) => v["action"].as_str().unwrap_or("silent"),
                Err("cancelled" | "interrupted" | "revision_conflict") => "interrupted",
                Err(_) => "failed",
            };
            self.dialogues.finish_background(&job.session, at, end, outcome)?;
            if let Ok(now) = self.store.local_time(chrono::Utc::now()) {
                if let Ok(mut st) = Companion::load(&self.dialogues, &job.session, now) {
                    let detail = match &result {
                        Err(code) if outcome == "failed" => trace.failure(code),
                        Ok(v) if outcome == "silent" => v["reason"].as_str().unwrap_or("unknown").to_owned(),
                        _ => String::new(),
                    };
                    let voluntary = outcome == "silent"
                        && matches!(
                            detail.as_str(),
                            "chosen" | "rest" | "nothing_new" | "waiting" | "revisit" | "recent" | "busy"
                        );
                    if result.is_ok() && (outcome != "silent" || voluntary) {
                        if let Some(q) = &seen_question {
                            st.finish_question(q);
                        }
                    }
                    if outcome != "queued" && !voluntary {
                        let link = result
                            .as_ref()
                            .ok()
                            .and_then(|v| v["projectId"].as_str().or_else(|| v["saved"].as_str()));
                        self.dialogues.experience(
                            &job.session,
                            end,
                            json!({"outcome":outcome,"cause":detail,"link":link}),
                        )?;
                    }
                    st.record(now, outcome, &detail);
                    let _ = st.save(&self.dialogues, &job.session);
                }
            }
        }
        self.dialogues.observe_life(end)?;
        if self.model.is_ok() && self.store.revision().is_ok_and(|r| r > 0) {
            let _ = crate::recovery::snapshot(&self.store, &self.directory, true);
        }
        if matches!(job.source, Source::User)
            && job.archive_ids.is_empty()
            && matches!(result, Err("interrupted" | "paused" | "user_takeover"))
        {
            self.dialogues.pause(
                &job.session,
                &json!({
                    "text": crate::notes::split_input(&job.text).1, "at":job.occurred.to_rfc3339(),
                    "sourceId":job.source_id, "attachmentCount":job.images.len(), "steps":attempts,
                    "reason":result.as_ref().unwrap_err(),
                }),
            )?;
        }
        if matches!(job.source, Source::User) && result.is_err() {
            if let Err(code) = &result {
                if !matches!(*code, "cancelled" | "interrupted" | "paused" | "user_takeover") {
                    if let Ok(now) = self.store.local_time(chrono::Utc::now()) {
                        if let Ok(mut st) = Companion::load(&self.dialogues, &job.session, now) {
                            st.record(now, "foreground_failure", &trace.failure(code));
                            let _ = st.save(&self.dialogues, &job.session);
                        }
                    }
                }
            }
            self.dialogues.finish_input(&job.session, &job.source_id)?;
        } else if matches!(job.source, Source::User) && job.session == "desktop" {
            let now = self.store.local_time(chrono::Utc::now())?;
            let mut st = Companion::load(&self.dialogues, &job.session, now)?;
            if let Some(q) = seen_question.as_ref().filter(|q| q.due.is_none()) {
                st.finish_question(q);
                st.save(&self.dialogues, &job.session)?;
            }
        }
        result
    }

    pub(super) async fn read_subscriptions(
        &mut self,
        job: &Job,
        rx: &mut mpsc::Receiver<Inbox>,
        meter: &crate::llm::meter::Meter,
        model: &Model,
        v: &crate::journal::Visibility,
    ) -> Result<(), &'static str> {
        let t = meter.now;
        let s = &job.session;
        let mut st = Companion::load(&self.dialogues, s, t)?;
        if !st.config.subscribe || st.calls >= st.config.calls || st.tokens >= st.config.tokens {
            return Ok(());
        }
        let version = st.version;
        if st.config.only_idle && !self.boot.observed_idle(st.idle_at, t.timestamp()) {
            return Ok(());
        }
        let pending = st.pending_study(v).is_some();
        if st.reading_queue.is_empty() && !pending {
            st.reading_queue = st.queue(t.timestamp());
            if !st.reading_queue.is_empty() {
                st.save(&self.dialogues, s)?;
            }
        }
        let urls = if pending { vec![] } else { st.reading_queue.clone() };
        for url in urls {
            let now = self.store.local_time(chrono::Utc::now())?;
            if job.deadline.saturating_duration_since(Instant::now()).as_secs() < 20
                || self.dialogues.policy()?.blocked(now)
                || now.date_naive() != t.date_naive()
            {
                break;
            }
            if !st.config.urls.contains(&url)
                || st.config.only_idle && !self.boot.observed_idle(st.idle_at, now.timestamp())
            {
                return Ok(());
            }
            let res = self
                .wait_for_model(
                    job,
                    rx,
                    timeout_at(Instant::now() + Duration::from_secs(9), crate::reading::fetch(&url)),
                )
                .await?;
            st = Companion::load(&self.dialogues, s, t)?;
            if st.version != version
                || !self.permissions.browser
                || self
                    .dialogues
                    .policy()?
                    .blocked(self.store.local_time(chrono::Utc::now())?)
                || st.reading_queue.first() != Some(&url)
            {
                return Err("cancelled");
            }
            st.reading_queue.remove(0);
            match res {
                Ok(Ok(item)) if v.line(&item.to_string()) => {
                    st.received(item, t);
                }
                _ => st.record(t, "read_failed", ""),
            }
            st.save(&self.dialogues, s)?;
        }
        if st.studied < 2
            && st.config.learning
            && job.deadline.saturating_duration_since(Instant::now()).as_secs() >= 20
        {
            let now = self.store.local_time(chrono::Utc::now())?;
            if now.date_naive() != t.date_naive()
                || self.dialogues.policy()?.blocked(now)
                || st.config.only_idle && !self.boot.observed_idle(st.idle_at, now.timestamp())
            {
                return Ok(());
            }
            if let Some(page) = st.pending_study(v) {
                st.studied += 1;
                if let Some(item) = st.pages.iter_mut().find(|p| p["key"] == page["key"]) {
                    item["attempted"] = json!(st.day)
                }
                st.save(&self.dialogues, s)?;
                let result = self
                    .wait_for_model(job, rx, timeout_at(job.deadline, model.study(&page, meter)))
                    .await?;
                st = Companion::load(&self.dialogues, s, t)?;
                if st.version != version
                    || !self.permissions.browser
                    || self
                        .dialogues
                        .policy()?
                        .blocked(self.store.local_time(chrono::Utc::now())?)
                {
                    return Err("cancelled");
                }
                if let Ok(Ok(note)) = result {
                    if v.line(&note.to_string()) && st.study(&page["key"], &note, t).is_ok() {
                        let mut captured = page.clone();
                        captured["subscription"] = json!(true);
                        self.dialogues.observe_post(s, &captured, t, v);
                        st.save(&self.dialogues, s)?;
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) async fn writing_ready(
        &mut self,
        job: &Job,
        rx: &mut mpsc::Receiver<Inbox>,
        proposal: &Value,
        receipt: Option<&str>,
        meter: Option<&crate::llm::meter::Meter>,
        revision: i64,
    ) -> Result<bool, &'static str> {
        if !proposal["steps"].as_array().is_some_and(|steps| {
            steps
                .iter()
                .any(|s| s["kind"] == "pose" && matches!(s["value"].as_str(), Some("write-diary" | "jot-note")))
        }) {
            return Ok(true);
        }
        let Some(id) = receipt else { return Ok(false) };
        let (rev, st) = FrontierState::load(&self.store)?;
        if revision != rev {
            return Err("revision_conflict");
        }
        let Some(entry) = st.self_model.diary.iter().find(|e| e.id == id) else {
            return Ok(false);
        };
        let goal = ["goal", "text", "quote"]
            .iter()
            .find_map(|k| proposal[*k].as_str().filter(|s| !s.trim().is_empty()));
        let input = json!({"goal":goal,"savedText":entry.text});
        let model = self.model.clone()?;
        let check = timeout_at(job.deadline, model.review_work(input, meter));
        let ok = self.wait_for_model(job, rx, check).await?.unwrap_or(false);
        if self.store.revision()? != revision {
            return Err("revision_conflict");
        }
        Ok(ok)
    }

    async fn run_turn(
        &mut self,
        job: &Job,
        rx: &mut mpsc::Receiver<Inbox>,
        attempts: &mut Vec<Value>,
        at: i64,
        trace: &mut crate::model::GenerationTrace,
        seen_question: &mut Option<crate::companion::Wonder>,
    ) -> Reply {
        if Instant::now() >= job.deadline {
            return Err("model_timeout");
        }
        let prep = self.prepare_turn(job, rx, at, seen_question).await?;
        let mut tools = ToolLoop::new(job, rx, attempts, at, seen_question.as_ref(), prep);
        let reply = match self.run_tools(&mut tools, trace).await? {
            ToolOutcome::Done(result) => return Ok(result),
            ToolOutcome::Reply(reply) => reply,
        };
        let ToolLoop {
            prep,
            started,
            continuity,
            review_actions,
            hold_draft,
            pending,
            ..
        } = tools;
        let Pending {
            diary_receipt,
            entry,
            topic_changes,
            pending_plan,
            batch,
            turn_traces,
            local_receipt,
        } = pending;
        let TurnPrep {
            model,
            history,
            reflecting,
            context,
            now_local,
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
            ..
        } = prep;
        if reflecting {
            self.dialogues
                .record_interval(&job.session, "reflection", started, chrono::Utc::now().timestamp());
        }
        let (reply, evidence) = if reflecting {
            match self
                .resolve_reflection(
                    &reply,
                    ReflectionCtx {
                        job,
                        model: &model,
                        history: &history,
                        context: &context,
                        now_local,
                        seen: &seen,
                        meter: meter.as_ref(),
                        relevance: relevance.as_ref(),
                        page: page.as_ref(),
                        web_data,
                        has_untrusted_post_share,
                        allow_share,
                        personal_available,
                        continuity,
                        review_actions,
                        sources: &sources,
                        attempts,
                        turn_traces: &turn_traces,
                        diary_receipt,
                        started,
                        at,
                    },
                    rx,
                )
                .await?
            {
                ReflectionOutcome::Done(result) => return Ok(result),
                ReflectionOutcome::Speak { text, evidence } => (text, evidence),
            }
        } else {
            (reply, Value::Null)
        };
        self.commit_turn(
            job,
            TurnCommit {
                reply,
                evidence,
                reflecting,
                history,
                context,
                now_local,
                interrupted,
                sources,
                relevance,
                entry,
                topic_changes,
                pending_plan,
                batch,
                turn_traces,
                local_receipt,
                hold_draft,
                started,
            },
            trace,
        )
    }
}
