//! Validate the whole batch before executing tools or staging commitments.
use super::*;
impl Runtime {
    pub(super) async fn handle_batch(
        &mut self,
        turn: &mut ToolLoop<'_>,
        assistant_message: Value,
        calls: Vec<ToolCall>,
        can_report: bool,
        can_check: bool,
    ) -> Result<BatchResult, &'static str> {
        let job = turn.job;
        // External text can inform an opinion, never authorize another operation.
        if turn.prep.page.is_some() {
            return Ok(BatchResult::Done(
                json!({"action":"silent","reason":"untrusted_web_read_only"}),
            ));
        }
        if turn.state.agent_steps >= turn.step_limit {
            return Err("tool_limit");
        }
        if turn.prep.reflecting && calls.len() != 1 && calls.iter().any(|c| c.name == "web_fetch") {
            turn.state.extra_messages.push(assistant_message);
            for call in calls {
                turn.state
                    .extra_messages
                    .push(json!({"role":"tool","tool_call_id":call.id,
                                "content":json!({"ok":false,"error":"read_alone","executed":false}).to_string()}));
            }
            turn.state.agent_steps += 1;
            return Ok(BatchResult::Next);
        }
        if calls.iter().any(|call| !call.arguments.is_object()) {
            if turn.state.repaired_args {
                return Err("invalid_model_response");
            }
            turn.state.repaired_args = true;
            // Reject the entire batch before any effects, so a repair cannot repeat a write.
            turn.state.extra_messages.push(assistant_message);
            for call in calls {
                let error = if call.arguments.is_object() {
                    "batch_not_executed"
                } else {
                    "invalid_arguments"
                };
                turn.state.extra_messages.push(json!({"role":"tool","tool_call_id":call.id,
                                "content":json!({"ok":false,"error":error,"executed":false,
                                  "hint":"Nothing in this batch ran. Resubmit with a JSON object for each call."}).to_string()}));
            }
            turn.state.agent_steps += 1;
            return Ok(BatchResult::Next);
        }
        let mixed = |name: &str| calls.iter().any(|c| c.name == name) && calls.iter().any(|c| c.name != name);
        let mixed_report = can_report && mixed("activity_record");
        if job.session == "desktop"
            && matches!(job.source, Source::User)
            && job.resume_id.is_none()
            && job.archive_ids.is_empty()
            && !turn.prep.web_data
            && (mixed_report || mixed("commitment"))
        {
            if turn.state.repaired_group || turn.state.agent_steps + 1 >= turn.step_limit {
                return Ok(BatchResult::Reply("这组操作需要分开提交，本批没有执行。".into()));
            }
            turn.state.repaired_group = true;
            turn.state.extra_messages.push(assistant_message);
            for call in &calls {
                turn.state.extra_messages.push(json!({"role":"tool","tool_call_id":call.id,
                                "content":json!({"ok":false,"executed":false,
                                    "error":if mixed_report {"mixed_activity_record_batch"} else {"mixed_commitment_batch"},
                                    "instruction":if mixed_report {"Nothing ran. Request activity records separately."} else {"Nothing in this batch ran. Separate independent tools from commitments. For a private activity call commitment op self alone without quote. A current fact can accompany the final reply as JSON {\"reply\":\"...\",\"memory\":{\"summary\":\"...\",\"quote\":\"...\"}}. For delegated goals group only create calls with exact user quotes and put future searches inside their steps."}}).to_string()}));
            }
            turn.state.agent_steps += 1;
            return Ok(BatchResult::Next);
        }
        if turn.state.reply_contract.is_some() || calls.iter().any(|c| c.name == "checked_reply") {
            if calls.first().is_none_or(|c| c.name != "checked_reply") {
                return Err("invalid_model_response");
            }
            if !can_check || calls.len() != 1 {
                return Err("invalid_reply_source");
            }
            let mut contract = turn
                .state
                .reply_contract
                .take()
                .unwrap_or_else(|| calls[0].arguments.clone());
            if !contract.is_object() {
                return Err("invalid_model_response");
            }
            contract["text"] = calls[0].arguments["text"].clone();
            match agent::checked_reply(&contract) {
                Ok(text) => {
                    turn.state.constrained_answer = true;
                    return Ok(BatchResult::Reply(text));
                }
                Err(reason) if turn.state.format_retries == 0 && turn.state.agent_steps + 1 < turn.step_limit => {
                    turn.state.reply_contract = Some(contract);
                    turn.state.format_retries += 1;
                    turn.state.agent_steps += 1;
                    turn.state.extra_messages.push(assistant_message);
                    turn.state.extra_messages.push(json!({"role":"tool","tool_call_id":calls[0].id,
                                    "content":json!({"error":reason,"instruction":"Correct the answer to satisfy the original constraint. Do not repeat any actions."}).to_string()}));
                    return Ok(BatchResult::Next);
                }
                Err(_) => return Err("invalid_model_response"),
            }
        }
        if calls.iter().any(|c| c.name == "activity_record") {
            if !can_report || calls.len() > 12 || calls.iter().any(|c| c.name != "activity_record") {
                return Err("invalid_task_source");
            }
            turn.state.extra_messages.push(assistant_message);
            let mut records = Vec::new();
            let mut has_evidence = false;
            for call in &calls {
                let id = call.arguments["id"].as_str().unwrap_or_default();
                let timeline = call.arguments["timeline"] == true;
                let content = match crate::commitments::activity_report(
                    &self.dialogues,
                    &turn.prep.context.visibility,
                    id,
                    turn.prep.now_local.offset(),
                    timeline,
                ) {
                    Ok((record, verified)) => {
                        has_evidence |= verified;
                        records.push(record.clone());
                        json!({"ok":true,"record":record})
                    }
                    Err("unknown_task") => json!({"ok":false,"error":"unknown_task"}),
                    Err(e) => return Err(e),
                };
                turn.state
                    .extra_messages
                    .push(json!({"role":"tool","tool_call_id":call.id,"content":content.to_string()}));
            }
            if has_evidence && records.len() == calls.len() {
                if calls.iter().any(|c| c.arguments["includeInterval"] == true) {
                    if let Some(rows) = turn
                        .prep
                        .context
                        .data
                        .as_ref()
                        .and_then(|d| d["runtimeObservations"]["intervalReceipts"]["实际记录"].as_array())
                    {
                        records.extend(rows.iter().filter_map(Value::as_str).map(str::to_owned));
                    }
                }
                turn.pending.local_receipt = true;
                return Ok(BatchResult::Reply(records.join("\n\n")));
            }
            turn.state.agent_steps += 1;
            return Ok(BatchResult::Next);
        }
        let mut private_plan = None;
        if let Some(activity) = calls.iter().find(|c| c.name == "personal_activity") {
            if !turn.prep.personal_available || turn.prep.web_data {
                return Err("invalid_task_source");
            }
            let args = &activity.arguments;
            let proposal =
                json!({"action":"plan","text":args["goal"],"steps":args["steps"],"intentionId":args["intentionId"]});
            if calls.len() == 1 {
                let mut problem = crate::commitments::repair_reason(
                    &self.dialogues,
                    &proposal,
                    &turn.prep.context.visibility,
                    turn.pending.diary_receipt.is_some(),
                    chrono::Utc::now().timestamp(),
                );
                if problem.is_none()
                    && !self
                        .writing_ready(
                            job,
                            turn.rx,
                            &proposal,
                            turn.pending.diary_receipt.as_deref(),
                            turn.prep.meter.as_ref(),
                            turn.prep.context.revision,
                        )
                        .await?
                {
                    problem = Some("saved_text_does_not_fulfill_goal");
                }
                if let Some(reason) = problem {
                    if turn.state.nudges >= 2 {
                        return Err(reason);
                    }
                    turn.state.extra_messages.push(assistant_message);
                    turn.state.extra_messages.push(json!({"role":"tool","tool_call_id":activity.id,"content":json!({"error":reason,"saved":false}).to_string()}));
                    turn.state
                        .extra_messages
                        .push(json!({"role":"user","content":crate::model_text::REPAIR_ACTIVITY}));
                    turn.state.nudges += 1;
                    turn.state.agent_steps += 1;
                    return Ok(BatchResult::Next);
                }
                return Ok(BatchResult::Reply(proposal.to_string()));
            }
            if calls.iter().filter(|c| c.name == "personal_activity").count() != 1
                || calls.iter().any(|c| {
                    !matches!(
                        c.name.as_str(),
                        "daily_reflection" | "self_model_update" | "personal_activity" | "project_update"
                    )
                })
            {
                if turn.state.nudges >= 2 {
                    return Err("invalid_task_source");
                }
                turn.state.extra_messages.push(assistant_message);
                for c in &calls {
                    turn.state.extra_messages.push(json!({"role":"tool","tool_call_id":c.id,"content":"Mixed batch rejected. Nothing executed. Resubmit permitted calls separately."}));
                }
                turn.state.nudges += 1;
                turn.state.agent_steps += 1;
                return Ok(BatchResult::Next);
            }
            private_plan = Some(proposal);
        }
        if calls.iter().any(|c| c.name == "commitment") {
            if job.session != "desktop"
                || !matches!(job.source, Source::User)
                || job.resume_id.is_some()
                || !job.archive_ids.is_empty()
                || turn.prep.web_data
            {
                return Err("invalid_task_source");
            }
            if calls.len() > 1 {
                if turn.pending.pending_plan.is_some()
                    || calls.len() > 12
                    || calls.iter().any(|c| {
                        c.name != "commitment"
                            || match c.arguments.get("op") {
                                Some(op) => op != "create",
                                None => c.arguments.get("id").is_some(),
                            }
                    })
                {
                    return Err("invalid_task_source");
                }
                let mut receipts = Vec::new();
                for c in &calls {
                    match self.prepare_commitment(job, &c.arguments, &turn.prep.context.visibility) {
                        Ok((mut p, msg)) => {
                            if !self
                                .writing_ready(
                                    job,
                                    turn.rx,
                                    &c.arguments,
                                    turn.pending.diary_receipt.as_deref(),
                                    turn.prep.meter.as_ref(),
                                    turn.prep.context.revision,
                                )
                                .await?
                            {
                                turn.pending.batch.clear();
                                turn.pending.local_receipt = true;
                                return Ok(BatchResult::Reply("文字尚未核验，这组安排没有保存。".into()));
                            }
                            p.link_writing(turn.pending.diary_receipt.clone())?;
                            receipts.push(msg);
                            turn.pending.batch.push(p);
                        }
                        Err(e) => {
                            turn.pending.batch.clear();
                            if !turn.state.repaired_plan && turn.state.agent_steps + 1 < turn.step_limit {
                                turn.state.repaired_plan = true;
                                turn.state.agent_steps += 1;
                                turn.state.extra_messages.push(assistant_message);
                                for item in &calls {
                                    let detail = json!({"error":e,"invalidCall":c.id,
                                                    "instruction":"Nothing was saved. Repair and resubmit all independent create calls together. Use exact quotes and no invented waits.",
                                                    "guidance":crate::model_text::REPAIR_TASK});
                                    turn.state.extra_messages.push(
                                        json!({"role":"tool","tool_call_id":item.id,"content":detail.to_string()}),
                                    );
                                }
                                return Ok(BatchResult::Next);
                            }
                            return Ok(BatchResult::Reply(
                                "这组任务没有保存，请核对任务内容和执行条件。".into(),
                            ));
                        }
                    }
                }
                turn.pending.local_receipt = true;
                return Ok(BatchResult::Reply(receipts.join("\n")));
            }
            if turn.pending.pending_plan.is_some() {
                turn.state.extra_messages.push(assistant_message);
                turn.state.extra_messages.push(json!({
                                "role": "tool",
                                "tool_call_id": calls[0].id,
                                "content": json!({"ok": true, "pendingCommit": true, "instruction": "Already staged in this turn. Finish the reply to commit it."}).to_string()
                            }));
                turn.state.agent_steps += 1;
                return Ok(BatchResult::Next);
            }
            turn.pending.local_receipt = true;
            match self.prepare_commitment(job, &calls[0].arguments, &turn.prep.context.visibility) {
                Ok((mut p, msg)) => {
                    let args = &calls[0].arguments;
                    if !self
                        .writing_ready(
                            job,
                            turn.rx,
                            args,
                            turn.pending.diary_receipt.as_deref(),
                            turn.prep.meter.as_ref(),
                            turn.prep.context.revision,
                        )
                        .await?
                    {
                        if turn.state.nudges >= 2 {
                            return Ok(BatchResult::Reply("文字尚未核验，未登记书写活动。".into()));
                        }
                        turn.state.extra_messages.push(assistant_message);
                        turn.state.extra_messages.push(json!({"role":"tool","tool_call_id":calls[0].id,"content":"Writing not verified. Save the actual text with self_model_update diary_text before scheduling."}));
                        turn.state.nudges += 1;
                        turn.state.agent_steps += 1;
                        turn.pending.local_receipt = false;
                        return Ok(BatchResult::Next);
                    }
                    p.link_writing(turn.pending.diary_receipt.clone())?;
                    turn.pending.pending_plan = Some(p);
                    if args["op"] == "self" {
                        turn.pending.local_receipt = false;
                        turn.state.extra_messages.push(assistant_message);
                        turn.state.extra_messages.push(json!({
                                        "role": "tool",
                                        "tool_call_id": calls[0].id,
                                        "content": json!({
                                            "ok": true,
                                            "saved": false,
                                            "pendingCommit": true,
                                            "instruction": "Your activity passed validation. It will be saved with your final reply. Do not repeat the call."
                                        }).to_string()
                                    }));
                        turn.state.agent_steps += 1;
                        return Ok(BatchResult::Next);
                    }
                    return Ok(BatchResult::Reply(msg));
                }
                Err("personal_activity_pending") if turn.state.agent_steps < turn.step_limit => {
                    turn.pending.local_receipt = false;
                    turn.state.correction_only = true;
                    turn.state.agent_steps += 1;
                    turn.state.extra_messages.push(assistant_message);
                    let result = json!({"ok":false,"saved":false,"error":"personal_activity_pending",
                                    "existing":turn.prep.context.data.as_ref().map(|d| &d["commitments"]["tasks"])});
                    turn.state
                        .extra_messages
                        .push(json!({"role":"tool","tool_call_id":calls[0].id,"content":result.to_string()}));
                    return Ok(BatchResult::Next);
                }
                Err("missing_user_quote")
                    if !turn.state.corrected_reference && turn.state.agent_steps + 1 < turn.step_limit =>
                {
                    turn.state.corrected_reference = true;
                    turn.pending.local_receipt = false;
                    turn.state.agent_steps += 1;
                    let reason = crate::commitments::missing_reference(
                        &calls[0].arguments,
                        crate::notes::split_input(&job.text).1,
                    );
                    turn.state.extra_messages.push(assistant_message);
                    turn.state
                        .extra_messages
                        .push(json!({"role":"tool","tool_call_id":calls[0].id,"content":reason.to_string()}));
                    return Ok(BatchResult::Next);
                }
                Err(e @ ("incomplete_delivery" | "invalid_step_time" | "invalid_steps" | "unsupported_step"))
                    if !turn.state.repaired_plan && turn.state.agent_steps + 1 < turn.step_limit =>
                {
                    turn.state.repaired_plan = true;
                    turn.pending.local_receipt = false;
                    turn.state.agent_steps += 1;
                    turn.state.extra_messages.push(assistant_message);
                    turn.state.extra_messages.push(json!({"role":"tool","tool_call_id":calls[0].id,"content":json!({"error":e,"guidance":crate::model_text::REPAIR_TASK}).to_string()}));
                    return Ok(BatchResult::Next);
                }
                Err(e) => {
                    return Ok(BatchResult::Reply(format!(
                        "这次安排没有保存（{e}）。请确认目标、时间和允许的操作。"
                    )))
                }
            }
        }
        turn.state.extra_messages.push(assistant_message);
        if let Some(done) = self.dispatch_calls(turn, calls, private_plan.is_some()).await? {
            return Ok(BatchResult::Done(done));
        }
        if let Some(plan) = private_plan {
            if crate::commitments::repair_reason(
                &self.dialogues,
                &plan,
                &turn.prep.context.visibility,
                turn.pending.diary_receipt.is_some(),
                chrono::Utc::now().timestamp(),
            )
            .is_none()
                && self
                    .writing_ready(
                        job,
                        turn.rx,
                        &plan,
                        turn.pending.diary_receipt.as_deref(),
                        turn.prep.meter.as_ref(),
                        turn.prep.context.revision,
                    )
                    .await?
            {
                return Ok(BatchResult::Reply(plan.to_string()));
            }
            turn.state
                .extra_messages
                .push(json!({"role":"user","content":crate::model_text::REPAIR_ACTIVITY}));
        }
        turn.state.agent_steps += 1;
        Ok(BatchResult::Next)
    }
}
