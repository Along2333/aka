//! Run a reviewed call, record its receipt and refresh the evidence visible to the next round.
use super::*;
impl Runtime {
    pub(super) async fn execute_call(
        &mut self,
        turn: &mut ToolLoop<'_>,
        mut call: ToolCall,
        attempt: crate::agency::Attempt,
        activity: Option<&str>,
        remaining: &[ToolCall],
        reads_ready: &mut VecDeque<String>,
        tool_images: &mut Vec<(String, String)>,
    ) -> Result<(), &'static str> {
        let job = turn.job;
        if matches!(job.source, Source::User) {
            self.dialogues
                .track_step(&job.session, &job.source_id, &call.name, None)?;
        }
        let mut diary_rejected = false;
        if call.name == "self_model_update" && call.arguments["diary_text"].is_string() {
            if turn.continuity {
                self.refresh_agency(&mut turn.prep.context)?;
            }
            let facts = turn.prep.context.data.as_ref().unwrap_or(&Value::Null);
            let review = json!({"draft":call.arguments["diary_text"],"time":facts["localTime"],"observations":facts["commitments"],"routine":facts["routine"],"current":turn.prep.context.current_message,
                                "agency":facts["agency"],"alarmDisplayReceipts":facts["alarmDisplayReceipts"],"privateExperiences":facts["myRecentExperiences"],"affect":facts["frontier"]["affect"],
                                "previousQuestion":facts["runtimeObservations"]["earlierQuestion"],
                                "recentUserMessages":turn.prep.history.turns.iter().rev().filter(|past|matches!(past.source,Source::User)&&past.references.iter().all(|id|turn.prep.context.visibility.active.contains(id))&&past.memory_id.as_ref().is_none_or(|id|turn.prep.context.visibility.active.contains(id))&&turn.prep.context.visibility.allows(&past.text)).take(3).map(|past|past.text.chars().take(400).collect::<String>()).collect::<Vec<_>>()});
            let check = timeout_at(
                job.deadline,
                turn.prep.model.review_diary(review, turn.prep.meter.as_ref()),
            );
            if !self.wait_for_model(job, turn.rx, check).await?.unwrap_or(false) {
                diary_rejected = true;
                let fields = call.arguments.as_object_mut().unwrap();
                fields.remove("diary_text");
                if fields.is_empty() {
                    let output = json!({"ok":false,"error":"diary_not_verified","saved":false});
                    turn.attempts.push(attempt.finish(
                        &self.dialogues,
                        &output,
                        self.store.local_time(chrono::Utc::now())?,
                    )?);
                    turn.state
                        .extra_messages
                        .push(json!({"role":"tool","tool_call_id":call.id,"content":output.to_string()}));
                    return Ok(());
                }
            }
            if self.store.revision()? != turn.prep.context.revision {
                return Err("revision_conflict");
            }
        }
        let tool_start = chrono::Utc::now().timestamp();
        let (mut output, image) = if call.name == "web_fetch"
            && !turn.prep.reflecting
            && turn.prep.effective_perms.browser
            && turn.state.mounted_perms.browser
        {
            if reads_ready.is_empty() {
                let mut group = vec![call.clone()];
                let count = crate::work::read_group(remaining).min(2).min(
                    remaining
                        .iter()
                        .take_while(|c| c.arguments.get("pursuing").is_none())
                        .count(),
                );
                group.extend_from_slice(&remaining[..count]);
                let batch = timeout_at(job.deadline, crate::work::fetch_group(&group));
                *reads_ready = self
                    .wait_for_model(job, turn.rx, batch)
                    .await?
                    .map_err(|_| "model_timeout")?
                    .into();
                self.controls(job, turn.rx)?;
                if self.store.revision()? != turn.prep.context.revision {
                    return Err("revision_conflict");
                }
            }
            (reads_ready.pop_front().ok_or("missing_read_receipt")?, None)
        } else {
            timeout_at(
                job.deadline,
                agent::execute_tool(
                    &call.name,
                    &call.arguments,
                    turn.prep.bridge.as_ref(),
                    turn.prep.effective_perms,
                    &mut self.mind,
                    &mut self.store,
                    &mut self.alarms,
                    &mut turn.prep.context,
                    attempt.intention(),
                    activity,
                ),
            )
            .await
            .map_err(|_| "model_timeout")?
        };
        if self.permissions.browser && call.name == "game_glossary" && call.arguments["action"] == "search" {
            let query = call.arguments["query"].as_str().unwrap_or("").to_lowercase();
            let extra = Companion::load(&self.dialogues, &job.session, turn.prep.now_local)?
                .glossary(&turn.prep.context.visibility);
            if !extra.is_empty() {
                if let Ok(mut receipt) = serde_json::from_str::<Value>(&output) {
                    receipt["subscriptionEntries"] = json!(extra
                        .lines()
                        .filter(|l| l.to_lowercase().contains(&query))
                        .take(10)
                        .collect::<Vec<_>>());
                    if receipt["subscriptionEntries"].as_array().is_some_and(|a| !a.is_empty()) {
                        turn.prep.web_data = true
                    }
                    output = receipt.to_string();
                }
            }
        }
        if diary_rejected {
            let mut receipt: Value = serde_json::from_str(&output).map_err(|_| "invalid_receipt")?;
            receipt["diary"] = "not_verified".into();
            output = receipt.to_string();
        }
        let receipt: Value = serde_json::from_str(&output).unwrap_or(Value::Null);
        if receipt["ok"] == true && call.name == "memory_remember" {
            let refreshed = self.mind.context(&mut self.store, &job.text)?;
            turn.prep.context.visibility = refreshed.visibility;
            if let (Some(data), Some(mut new)) = (turn.prep.context.data.as_mut(), refreshed.data) {
                for key in ["memories", "handoffs"] {
                    data[key] = new[key].take();
                }
            }
            if let Some(old) = receipt["saved"]["saved"]["supersedes"].as_str() {
                turn.prep.context.saved_ids.retain(|id| id != old);
                if let Some(data) = turn.prep.context.data.as_mut() {
                    for lookup in data["lookups"].as_array_mut().into_iter().flatten() {
                        for key in ["memories", "handoffs"] {
                            if let Some(rows) = lookup[key].as_array_mut() {
                                rows.retain(|r| r["id"] != old);
                            }
                        }
                    }
                    data["companionship"] = Companion::load(&self.dialogues, &job.session, turn.prep.now_local)?
                        .context(&turn.prep.context.visibility, turn.at, &job.text);
                }
            }
        }
        if receipt["ok"] == true && matches!(call.name.as_str(), "project_update" | "lesson_record" | "lesson_revise") {
            let key = if call.name == "project_update" {
                "projects"
            } else {
                "lessons"
            };
            let mut current = FrontierState::load(&self.store)?.1.context_view(turn.prep.now_local);
            if let Some(items) = current[key].as_array_mut() {
                items.retain(|row| turn.prep.context.visibility.line(&row.to_string()));
                items.sort_by_key(|row| row["updatedAt"].as_str().unwrap_or("").to_owned());
                if let Some(data) = turn.prep.context.data.as_mut() {
                    data["frontier"][key] = current[key].take();
                }
            }
        }
        if call.name == "self_affect_update" && receipt["ok"] == true && receipt["affect"].is_object() {
            let affect = &receipt["affect"];
            if turn.prep.context.visibility.line(&affect.to_string()) {
                if let Some(data) = turn.prep.context.data.as_mut() {
                    data["frontier"]["affect"] = affect.clone();
                    data["personalActivity"] = crate::companion::embodied(
                        &data["frontier"],
                        &self.observed,
                        turn.prep.now_local,
                        turn.prep.companion.available(turn.at),
                    );
                }
                if job.session == "desktop" {
                    self.dialogues.experience(&job.session,turn.at,json!({"felt":affect["moodLabel"],
                                        "causeThen":affect["cause"],"references":turn.prep.context.references(),"sources":turn.prep.sources}))?;
                }
            }
        }
        if call.name == "project_update" && receipt["ok"] == true {
            turn.state.has_open_step = call.arguments["steps"]
                .as_array()
                .is_some_and(|steps| steps.iter().any(|s| s["status"].as_str() == Some("in_progress")));
        }
        if call.name == "self_model_update"
            && receipt["ok"] == true
            && receipt["updated"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == "diary"))
        {
            let (_, st) = FrontierState::load(&self.store)?;
            turn.pending.diary_receipt = st
                .self_model
                .diary
                .last()
                .filter(|e| Some(e.text.as_str()) == call.arguments["diary_text"].as_str().map(str::trim))
                .map(|e| e.id.clone());
        }
        turn.attempts
            .push(attempt.finish(&self.dialogues, &receipt, self.store.local_time(chrono::Utc::now())?)?);
        if matches!(job.source, Source::User) {
            self.dialogues
                .track_step(&job.session, &job.source_id, &call.name, receipt["ok"].as_bool())?;
        }
        if call.name.starts_with("browser_") || call.name.starts_with("cua_") || call.name == "web_fetch" {
            turn.state.can_revisit = false;
        }
        self.controls(job, turn.rx)?;
        if call.name == "browser_snapshot" && self.permissions.browser && matches!(job.source, Source::User) {
            self.dialogues.observe_post(
                &job.session,
                &receipt,
                turn.prep.now_local,
                &turn.prep.context.visibility,
            );
        }
        if call.name == "browser_snapshot" {
            // Only the bridge can attest that no page was evaluated.
            turn.prep.web_data =
                receipt != json!({"ok":false,"error":"browser_not_open","noPage":true}) || image.is_some();
            let mut public = receipt.clone();
            if let Some(obj) = public.as_object_mut() {
                obj.remove("article");
            }
            output = public.to_string().chars().take(agent::MAX_TOOL_OUTPUT_CHARS).collect();
        }
        if receipt["error"] == "user_takeover" {
            return Err("user_takeover");
        }
        if let Some(kind) = crate::routine::tool_kind(&call.name) {
            self.dialogues
                .record_interval(&job.session, kind, tool_start, chrono::Utc::now().timestamp());
        }
        if let Some(img) = image {
            if turn.prep.model.has_vision() {
                let focus = call.arguments["focus"].as_str().unwrap_or("").trim();
                let meta: Value = serde_json::from_str(&output).unwrap_or_else(|_| json!({}));
                let rect_hint = if !meta["window_rect"].is_null() {
                    format!("Window screen rect: {}.", meta["window_rect"])
                } else if !meta["region"].is_null() {
                    format!("Captured screen region: {}.", meta["region"])
                } else {
                    String::new()
                };
                let vision_prompt = if focus.is_empty() {
                    format!(
                        "Screenshot from `{}`. {} Describe what is visible and read key text.",
                        call.name, rect_hint
                    )
                } else {
                    format!(
                                        "Screenshot from `{}`. {} Focus: {}. Give exact desktop screen (x, y) center coordinates if locating a clickable element.",
                                        call.name, rect_hint, focus
                                    )
                };
                match self
                    .wait_for_model(
                        job,
                        turn.rx,
                        timeout_at(job.deadline, turn.prep.model.analyze_images(&[img], &vision_prompt)),
                    )
                    .await?
                {
                    Ok(Ok(analysis)) => {
                        if let Ok(mut v) = serde_json::from_str::<Value>(&output) {
                            if let Some(obj) = v.as_object_mut() {
                                obj.insert("visual_analysis".into(), json!(analysis));
                                output = v.to_string();
                            }
                        }
                    }
                    Ok(Err(err)) => {
                        if let Ok(mut v) = serde_json::from_str::<Value>(&output) {
                            if let Some(obj) = v.as_object_mut() {
                                obj.insert("vision_error".into(), json!(err));
                                output = v.to_string();
                            }
                        }
                    }
                    Err(_) => {
                        if let Ok(mut v) = serde_json::from_str::<Value>(&output) {
                            if let Some(obj) = v.as_object_mut() {
                                obj.insert("vision_error".into(), json!("vision_timeout"));
                                output = v.to_string();
                            }
                        }
                    }
                }
            } else {
                tool_images.push((call.name.clone(), img));
            }
        }
        if let Some(trace) = summarize_tool_trace(&call.name, &call.arguments, &output) {
            turn.pending.turn_traces.push(trace);
        }
        turn.state.extra_messages.push(json!({
            "role": "tool",
            "tool_call_id": call.id,
            "content": output
        }));
        Ok(())
    }
}
