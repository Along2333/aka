//! Select schemas for this round and retry generation only while the reply is held.
use super::*;

pub(super) struct Round {
    pub model_turn: ModelTurn,
    pub held: String,
    pub spoken: bool,
    pub can_report: bool,
    pub can_check: bool,
}

impl Runtime {
    pub(super) async fn generate_round(
        &mut self,
        turn: &mut ToolLoop<'_>,
        trace: &mut crate::model::GenerationTrace,
    ) -> Result<Option<Round>, &'static str> {
        let job = turn.job;
        // Hold JSON-shaped replies until we know whether they are private read requests.
        let mut held = String::new();
        let mut spoken = turn.prep.reflecting;
        let active_tools_owned = if !turn.prep.web_data
            && turn.prep.agent_enabled
            && turn.state.agent_steps < turn.step_limit
        {
            Some(agent::tool_definitions(
                self.bridge.is_some(),
                turn.prep.reflecting,
                turn.prep.effective_perms,
                turn.state.mounted_perms,
            ))
        } else {
            if !turn.prep.web_data
                && turn.prep.agent_enabled
                && !turn.state.extra_messages.is_empty()
                && !turn.state.tool_limit_noticed
            {
                turn.state.tool_limit_noticed = true;
                turn.state.extra_messages.push(json!({
                        "role": "user",
                        "content": "[System notice: Tool step limit reached. Do not call any more tools. Reply directly to the user in plain text based on what you already found.]"
                    }));
            }
            None
        };
        let mut active_tools_owned = active_tools_owned;
        if turn.state.can_revisit {
            if let Some(tools) = &mut active_tools_owned {
                tools.push(json!({"type":"function","function":{"name":"revisit",
                        "description":"给自己留一个稍后再想的问题。同题改期，空串取消当前疑问。到时只重新考虑，不执行指令或提醒用户。",
                        "parameters":{"type":"object","additionalProperties":false,"required":["question"],
                        "properties":{"question":{"type":"string"},"afterMinutes":{"type":"integer","minimum":1,"maximum":1440}}}}}));
            }
        }
        if job.session != "desktop" || !matches!(job.source, Source::User) || !job.archive_ids.is_empty() {
            if let Some(tools) = &mut active_tools_owned {
                tools.retain(|tool| tool["function"]["name"] != "commitment");
            }
        }
        if turn.prep.personal_available && !turn.prep.web_data {
            if let Some(tools) = &mut active_tools_owned {
                tools.push(json!({"type":"function","function":{
                        "name":"personal_activity","description":"Choose and start your own private desktop activity. The host persists, verifies and resumes these steps. Use alone after any local tools. Writing requires a reviewed self_model_update diary_text saved in this turn. Use pose with durationSeconds. Supported poses: stand, ponder, sleep, look, sip-tea, browse-read, write-diary, jot-note. Use an existing personal intention ID when applicable. No user task, messages, data access or external actions.",
                        "parameters":{"type":"object","additionalProperties":false,"required":["goal","steps"],"properties":{
                            "goal":{"type":"string"},"intentionId":{"type":"string"},
                            "steps":{"type":"array","minItems":1,"maxItems":16,"items":{"type":"object","required":["kind"],"properties":{
                                "kind":{"type":"string","enum":["pose","move","wait"]},"value":{"type":"string"},"durationSeconds":{"type":"integer","minimum":1},"until":{"type":"string"},"at":{"type":"string"},"when":{"type":"string","enum":["idle","awake","online"]}
                            }}}
                        }}
                    }}));
            }
        }
        let can_report = job.session == "desktop"
            && matches!(job.source, Source::User)
            && !turn.prep.web_data
            && job.resume_id.is_none()
            && job.archive_ids.is_empty()
            && turn
                .prep
                .context
                .data
                .as_ref()
                .is_some_and(|d| d["commitments"]["tasks"].as_array().is_some_and(|t| !t.is_empty()));
        if can_report {
            if let Some(tools) = &mut active_tools_owned {
                tools.push(json!({"type":"function","function":{
                        "name":"activity_record","description":"Return a saved result directly without repeating the work. Choose matching IDs from commitments.tasks. Request several records together when needed. Do not mix with other tools.",
                        "parameters":{"type":"object","required":["id"],"additionalProperties":false,"properties":{
                            "id":{"type":"string"},
                            "timeline":{"type":"boolean","description":"Include steps for questions about timing, progress, deviations or recovery."},
                            "includeInterval":{"type":"boolean","description":"Include observations since last chat if the user also asks about your time alone."}
                        }}
                    }}));
            }
        }
        if !turn.prep.companion.config.learning {
            if let Some(tools) = &mut active_tools_owned {
                tools.retain(|t| !matches!(t["function"]["name"].as_str(), Some("lesson_record" | "lesson_revise")));
            }
        }
        if job.session == "desktop"
            && matches!(job.source, Source::User)
            && turn.state.extra_messages.is_empty()
            && job.resume_id.is_none()
        {
            if let Some(tools) = &mut active_tools_owned {
                agent::defer_specialists(tools);
            }
        }
        let can_check = job.session == "desktop"
            && matches!(job.source, Source::User)
            && !turn.prep.web_data
            && !job.stream
            && job.resume_id.is_none();
        if can_check {
            if let Some(tools) = &mut active_tools_owned {
                tools.push(json!({"type":"function","function":{
                        "name":"checked_reply",
                        "description":"Deliver a final answer directly under an explicit format constraint. Use alone for strict JSON, one sentence, one line or a character limit. Supply exactly the requested text, without cues. Never schedules or executes actions.",
                        "parameters":{"type":"object","additionalProperties":false,"required":["text","format"],
                        "properties":{"text":{"type":"string"},"format":{"type":"string","enum":["json","sentence","line","text"]},"maxChars":{"type":"integer","minimum":1}}}
                    }}));
            }
        }
        if turn.state.reply_contract.is_some() {
            if let Some(tools) = &mut active_tools_owned {
                tools.retain(|t| t["function"]["name"] == "checked_reply");
            }
        }
        if turn.can_plan && turn.state.reply_contract.is_none() {
            if let Some(tools) = &mut active_tools_owned {
                tools.push(crate::work::schema());
            }
        }
        if turn.prep.reflecting && job.automatic {
            turn.state.rounds += 1;
            if turn.state.rounds > 3 {
                return Err("tool_limit");
            }
            if turn.state.extra_messages.last().is_some_and(|m| m["role"] == "tool") {
                turn.state
                    .extra_messages
                    .push(json!({"role":"user","content":crate::model_text::FINISH_FOCUS}));
            }
            if let Some(tools) = &mut active_tools_owned {
                if let Some(name) = turn.state.requested_tool.take() {
                    tools.retain(|t| t["function"]["name"] == name);
                    if tools.is_empty() {
                        return Err("invalid_reflection");
                    }
                } else if turn.state.rounds == 1 {
                    let mut names = Vec::new();
                    tools.retain(|t| {
                        let name = t["function"]["name"].as_str().unwrap_or_default();
                        if name == "get_time" {
                            return true;
                        }
                        names.push(name.to_string());
                        false
                    });
                    if !names.is_empty() {
                        turn.state.extra_messages.push(json!({"role":"user","content":format!("如确实需要其他工具，返回 {{\"action\":\"tools\",\"name\":\"工具名\"}} 查看其参数。可选 {}",names.join(","))}));
                    }
                } else {
                    tools.clear()
                }
            }
        }
        if turn.continuity {
            if let (Some(tools), Some(data)) = (&mut active_tools_owned, &turn.prep.context.data) {
                crate::agency::offer(tools, data);
            }
        }
        let active_tools = if turn.prep.page.is_some() || turn.state.correction_only {
            None
        } else {
            active_tools_owned.as_deref()
        };
        let model_turn = {
            let generation = turn.prep.model.generate(
                trace,
                &turn.prep.history,
                &turn.prep.context,
                job.source,
                &turn.prep.effective_text,
                &turn.prep.effective_images,
                &turn.state.extra_messages,
                turn.prep.meter.as_ref(),
                active_tools,
                job.stream && !turn.hold_draft,
                |text| {
                    if spoken {
                        return send(json!({"v":VERSION,"id":job.id,"delta":text}));
                    }
                    held.push_str(text);
                    if held.trim_start().is_empty() || held.trim_start().starts_with('{') {
                        return Ok(());
                    }
                    spoken = true;
                    send(json!({"v":VERSION,"id":job.id,"delta":std::mem::take(&mut held)}))
                },
            );
            let retryable = matches!(job.source, Source::User) && !turn.state.timeout_retried;
            let until = if retryable {
                job.deadline.min(Instant::now() + Duration::from_secs(40))
            } else {
                job.deadline
            };
            let response = self.wait_for_model(job, turn.rx, timeout_at(until, generation)).await;
            match response {
                Ok(Ok(Ok(turn))) => turn,
                Ok(Ok(Err("model_timeout"))) | Ok(Err(_))
                    if retryable && !spoken && Instant::now() + Duration::from_secs(2) < job.deadline =>
                {
                    turn.state.timeout_retried = true;
                    if let Ok(now) = self.store.local_time(chrono::Utc::now()) {
                        if let Ok(mut st) = Companion::load(&self.dialogues, &job.session, now) {
                            st.record(now, "foreground_retry", &trace.failure("model_timeout"));
                            let _ = st.save(&self.dialogues, &job.session);
                        }
                    }
                    self.wait_for_model(job, turn.rx, tokio::time::sleep(Duration::from_millis(400)))
                        .await?;
                    return Ok(None);
                }
                Ok(Ok(Err("invalid_model_response")))
                    if job.automatic
                        && turn.prep.reflecting
                        && trace.blank
                        && turn.state.rounds < 3
                        && turn.state.format_retries == 0 =>
                {
                    turn.state.format_retries += 1;
                    turn.state
                        .extra_messages
                        .push(json!({"role":"user","content":crate::model_text::RETRY_BLANK_FOCUS}));
                    return Ok(None);
                }
                Ok(Ok(Err("invalid_model_response")))
                    if !turn.prep.reflecting
                        && !turn.state.extra_messages.is_empty()
                        && turn.state.format_retries == 0 =>
                {
                    turn.state.format_retries += 1;
                    turn.state.agent_steps = turn.step_limit;
                    turn.state.tool_limit_noticed = true;
                    turn.state.extra_messages.push(json!({
                            "role": "user",
                            "content": "[System notice: Your previous turn had no visible plain-text reply. Do not call any tools or output markup; reply directly to the user in plain text based on the tool results above.]"
                        }));
                    return Ok(None);
                }
                Ok(Ok(Err(err))) => {
                    flush_recent_actions(&mut self.store, &turn.pending.turn_traces, turn.prep.now_local);
                    return Err(err);
                }
                Ok(Err(_)) => {
                    flush_recent_actions(&mut self.store, &turn.pending.turn_traces, turn.prep.now_local);
                    return Err("model_timeout");
                }
                Err(err) => {
                    flush_recent_actions(&mut self.store, &turn.pending.turn_traces, turn.prep.now_local);
                    return Err(err);
                }
            }
        };
        self.controls(job, turn.rx)?;
        if job.automatic {
            let policy = self.dialogues.policy()?;
            if policy.session != job.session || policy.blocked(self.store.local_time(chrono::Utc::now())?) {
                flush_recent_actions(&mut self.store, &turn.pending.turn_traces, turn.prep.now_local);
                return Err("cancelled");
            }
        }
        if self.store.revision()? != turn.prep.context.revision {
            return Err("revision_conflict");
        }
        trace.stage = if matches!(&model_turn, ModelTurn::ToolCalls { .. }) {
            "tool"
        } else {
            "decision"
        };
        Ok(Some(Round {
            model_turn,
            held,
            spoken,
            can_report,
            can_check,
        }))
    }
}
