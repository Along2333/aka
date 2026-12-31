//! A turn owns its tool budget, retries and staged writes until the final reply.
use super::turn_context::TurnPrep;
use super::*;
use crate::model::ToolCall;
use generation::Round;

mod batch;
mod dispatch;
mod execute;
mod generation;

pub(super) enum ToolOutcome {
    Reply(String),
    Done(Value),
}
enum BatchResult {
    Next,
    Reply(String),
    Done(Value),
}

#[derive(Default)]
pub(super) struct Pending {
    pub diary_receipt: Option<String>,
    pub entry: Option<crate::journal::Entry>,
    pub topic_changes: Option<crate::topics::Changes>,
    pub pending_plan: Option<crate::commitments::Plan>,
    pub batch: Vec<crate::commitments::Plan>,
    pub turn_traces: Vec<(String, String)>,
    pub local_receipt: bool,
}

#[derive(Default)]
struct Progress {
    mounted_perms: ToolPermissions,
    extra_messages: Vec<Value>,
    requested_tool: Option<String>,
    rounds: usize,
    nudges: usize,
    has_open_step: bool,
    agent_steps: usize,
    tool_limit_noticed: bool,
    timeout_retried: bool,
    format_retries: usize,
    reply_contract: Option<Value>,
    repaired_args: bool,
    work: crate::work::Plan,
    can_revisit: bool,
    repaired_group: bool,
    repaired_plan: bool,
    corrected_reference: bool,
    correction_only: bool,
    constrained_answer: bool,
}

pub(super) struct ToolLoop<'a> {
    job: &'a Job,
    rx: &'a mut mpsc::Receiver<Inbox>,
    attempts: &'a mut Vec<Value>,
    at: i64,
    seen_question: Option<&'a crate::companion::Wonder>,
    pub prep: TurnPrep,
    pub started: i64,
    pub continuity: bool,
    pub review_actions: bool,
    pub hold_draft: bool,
    pub pending: Pending,
    step_limit: usize,
    can_plan: bool,
    state: Progress,
}

impl<'a> ToolLoop<'a> {
    pub(super) fn new(
        job: &'a Job,
        rx: &'a mut mpsc::Receiver<Inbox>,
        attempts: &'a mut Vec<Value>,
        at: i64,
        seen_question: Option<&'a crate::companion::Wonder>,
        prep: TurnPrep,
    ) -> Self {
        let TurnPrep {
            reflecting,
            agent_enabled,
            ref policy,
            has_untrusted_post_share,
            web_data,
            ..
        } = prep;
        let started = chrono::Utc::now().timestamp();
        let step_limit = if reflecting {
            agent::FOCUS_STEPS
        } else {
            agent::MAX_AGENT_STEPS
        };
        let can_plan = job.session == "desktop"
            && matches!(job.source, Source::User)
            && job.archive_ids.is_empty()
            && job.resume_id.is_none()
            && agent_enabled;
        let can_revisit =
            can_plan && policy.session == "desktop" && policy.seconds > 0 && !has_untrusted_post_share && !web_data;
        // The desktop host buffers drafts. Standalone clients retain their streaming contract.
        let review_actions = job.session == "desktop"
            && agent_enabled
            && job.archive_ids.is_empty()
            && std::env::var_os("AKA_MANAGED_HOST").is_some();
        let hold_draft = review_actions && matches!(job.source, Source::User);
        let continuity = job.session == "desktop" && job.archive_ids.is_empty();
        Self {
            job,
            rx,
            attempts,
            at,
            seen_question,
            prep,
            started,
            continuity,
            review_actions,
            hold_draft,
            step_limit,
            can_plan,
            state: Progress {
                can_revisit,
                ..Default::default()
            },
            pending: Pending::default(),
        }
    }
}

impl Runtime {
    pub(super) async fn run_tools(
        &mut self,
        turn: &mut ToolLoop<'_>,
        trace: &mut crate::model::GenerationTrace,
    ) -> Result<ToolOutcome, &'static str> {
        let job = turn.job;
        let mut reads = 0;
        let mut reconsidered = false;
        let reply = 'response: loop {
            if turn.continuity {
                self.refresh_agency(&mut turn.prep.context)?;
            }
            if turn.state.agent_steps == 0
                && reads == 0
                && job.session == "desktop"
                && matches!(job.source, Source::User)
                && job.images.is_empty()
                && job.archive_ids.is_empty()
                && job.resume_id.is_none()
            {
                if let Some(receipt) = self
                    .dialogues
                    .bed_request(crate::notes::split_input(&job.text).1, turn.prep.now_local)?
                {
                    turn.pending.local_receipt = true;
                    break receipt;
                }
            }
            self.controls(job, turn.rx)?;
            // Refuse to send stale history again on a subsequent tool round.
            if self.store.revision()? != turn.prep.context.revision {
                return Err("revision_conflict");
            }
            let Some(Round {
                model_turn,
                held,
                spoken,
                can_report,
                can_check,
            }) = self.generate_round(turn, trace).await?
            else {
                continue;
            };
            let reply = match model_turn {
                ModelTurn::ToolCalls {
                    assistant_message,
                    calls,
                } => {
                    match self
                        .handle_batch(turn, assistant_message, calls, can_report, can_check)
                        .await?
                    {
                        BatchResult::Next => continue,
                        BatchResult::Reply(text) => break text,
                        BatchResult::Done(value) => return Ok(ToolOutcome::Done(value)),
                    }
                }
                ModelTurn::Reply(reply) if turn.state.reply_contract.is_some() => {
                    let mut contract = turn.state.reply_contract.take().unwrap();
                    contract["text"] = json!(reply);
                    turn.state.constrained_answer = true;
                    break 'response agent::checked_reply(&contract).map_err(|_| "invalid_model_response")?;
                }
                ModelTurn::Reply(reply) => reply,
            };
            if job.automatic
                && turn.prep.reflecting
                && turn.state.rounds == 1
                && !turn.prep.web_data
                && turn.prep.page.is_none()
                && turn.prep.agent_enabled
            {
                if let Ok(choice) = serde_json::from_str::<Value>(&reply) {
                    if choice["action"] == "tools" {
                        turn.state.requested_tool =
                            Some(choice["name"].as_str().ok_or("invalid_reflection")?.to_owned());
                        turn.state
                            .extra_messages
                            .push(json!({"role":"assistant","content":reply}));
                        turn.state
                            .extra_messages
                            .push(json!({"role":"user","content":"按需使用所选工具，或直接作决定。"}));
                        continue;
                    }
                }
            }
            if turn.hold_draft && !turn.pending.local_receipt {
                let parsed = serde_json::from_str::<Value>(&reply).ok();
                if turn.state.extra_messages.is_empty() && !turn.prep.web_data && !reconsidered {
                    if let Some(text) = parsed
                        .as_ref()
                        .filter(|v| v.as_object().is_some_and(|o| o.len() == 1))
                        .and_then(|v| v["socialReply"].as_str())
                        .filter(|s| !s.trim().is_empty() && !s.contains(['\0', '[', ']']))
                    {
                        break 'response text.to_owned();
                    }
                }
                let draft = match parsed.as_ref() {
                    Some(v) if v["socialReply"].is_string() => v["socialReply"].as_str(),
                    Some(v) if v["reply"].is_string() => v["reply"].as_str(),
                    Some(v)
                        if ["memory_request", "commitment", "activity_record"]
                            .iter()
                            .any(|k| v.get(k).is_some()) =>
                    {
                        None
                    }
                    _ => Some(reply.as_str()),
                };
                if let Some(text) = draft {
                    let checked = self
                        .check_draft(job, turn.rx, &turn.prep.context, text, turn.attempts, None)
                        .await;
                    if matches!(checked, Err("action_review_unavailable" | "model_timeout"))
                        || (reconsidered && checked == Ok(false))
                    {
                        if let Some(receipt) = crate::agency::receipt(turn.attempts, &turn.prep.context) {
                            turn.pending.local_receipt = true;
                            break 'response receipt;
                        }
                    }
                    if !checked? {
                        if reconsidered {
                            return Err("unverified_action");
                        }
                        reconsidered = true;
                        // A retry after any execution is text-only. No operation can be replayed.
                        turn.state.correction_only = turn.state.correction_only
                            || turn.state.extra_messages.iter().any(|m| m["role"] == "tool")
                            || turn.prep.web_data;
                        turn.state.extra_messages.push(json!({"role":"assistant","name":"draft",
                            "content":json!({"draft":reply,"delivered":false}).to_string()}));
                        turn.state.extra_messages.push(json!({"role":"user","content":if turn.state.correction_only {
                            "Correct the unsupported claim using the receipts. Respond in plain text only. No further operations."
                        }else{crate::model_text::RECONSIDER}}));
                        continue;
                    }
                    if turn.state.correction_only || parsed.as_ref().is_some_and(|v| v["socialReply"].is_string()) {
                        break 'response text.to_owned();
                    }
                } else if turn.state.correction_only {
                    return Err("unverified_action");
                }
            }
            let mut missing_work = false;
            if turn.prep.personal_available
                && turn.prep.page.is_none()
                && !turn.prep.web_data
                && reply.trim_start().starts_with('{')
            {
                if let Ok(d) = serde_json::from_str::<Value>(&reply) {
                    if d["action"] == "plan" && d["steps"].is_array() {
                        missing_work = !self
                            .writing_ready(
                                job,
                                turn.rx,
                                &d,
                                turn.pending.diary_receipt.as_deref(),
                                turn.prep.meter.as_ref(),
                                turn.prep.context.revision,
                            )
                            .await?;
                        if missing_work && (turn.state.nudges >= 2 || turn.state.agent_steps >= turn.step_limit) {
                            return Err("writing_not_verified");
                        }
                    }
                }
            }
            let pending_draft = !turn.hold_draft
                && turn.can_plan
                && !turn.pending.local_receipt
                && !spoken
                && !turn.prep.web_data
                && turn.pending.pending_plan.is_none()
                && !reply.trim_start().starts_with('{')
                && crate::model_text::unfinished(&reply);
            if pending_draft && (turn.state.nudges >= 2 || turn.state.agent_steps >= turn.step_limit) {
                turn.pending.local_receipt = true;
                break 'response "这一步还没有落实，也没有登记为后续安排。".into();
            }
            if turn.state.nudges < 2
                && turn.state.agent_steps < turn.step_limit
                && turn.prep.page.is_none()
                && !turn.prep.web_data
                && (!spoken || turn.prep.reflecting)
                && !turn.pending.local_receipt
            {
                let decision = serde_json::from_str::<Value>(&reply).unwrap_or_default();
                let repair = turn.prep.personal_available
                    && decision["action"] == "plan"
                    && decision["steps"].is_array()
                    && crate::commitments::repair_reason(
                        &self.dialogues,
                        &decision,
                        &turn.prep.context.visibility,
                        turn.pending.diary_receipt.is_some(),
                        chrono::Utc::now().timestamp(),
                    )
                    .is_some();
                let open_step_stall = !turn.hold_draft
                    && !turn.prep.reflecting
                    && turn.prep.agent_enabled
                    && turn.state.has_open_step
                    && turn.state.agent_steps > 0
                    && job.archive_ids.is_empty()
                    && job.resume_id.is_none()
                    && !reply.trim_start().starts_with('{')
                    && reply.trim().chars().count() < 96
                    && !reply.contains(['？', '?']);
                let promised = pending_draft || open_step_stall;
                if repair || promised || missing_work {
                    turn.state
                        .extra_messages
                        .push(json!({"role":"assistant","content":reply}));
                    let nudge_text = if promised {
                        crate::model_text::FINISH
                    } else {
                        crate::model_text::REPAIR_ACTIVITY
                    };
                    turn.state
                        .extra_messages
                        .push(json!({"role":"user","content":nudge_text}));
                    turn.state.nudges += 1;
                    turn.state.agent_steps += 1;
                    continue;
                }
            }
            if turn.prep.web_data && !turn.prep.reflecting && reply.trim_start().starts_with('{') {
                let value = serde_json::from_str::<Value>(&reply).map_err(|_| "read_only_content")?;
                break value["reply"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("read_only_content")?
                    .to_owned();
            }
            if !turn.prep.reflecting && reply.trim_start().starts_with('{') {
                let parsed = serde_json::from_str::<Value>(&reply);
                if parsed.is_err()
                    && (reply.contains("\"memory\"")
                        || reply.contains("\"memory_request\"")
                        || reply.contains("\"topics\""))
                {
                    return Err("invalid_memory_entry");
                }
                if let Ok(mut value) = parsed {
                    if let Some(id) = value["activity_record"]["id"].as_str().filter(|_| can_report) {
                        turn.pending.local_receipt = true;
                        break crate::commitments::activity_record(
                            &self.dialogues,
                            &turn.prep.context.visibility,
                            id,
                            turn.prep.now_local.offset(),
                        )?;
                    }
                    if let Some(args) = value.get("commitment") {
                        if turn.pending.pending_plan.is_some() {
                            return Err("invalid_task_source");
                        }
                        if job.session != "desktop"
                            || !matches!(job.source, Source::User)
                            || job.resume_id.is_some()
                            || !job.archive_ids.is_empty()
                            || turn.prep.web_data
                        {
                            return Err("invalid_task_source");
                        }
                        turn.pending.local_receipt = true;
                        match self.prepare_commitment(job, args, &turn.prep.context.visibility) {
                            Ok((mut p, msg)) => {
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
                                    break "文字尚未核验，未登记书写活动。".into();
                                }
                                p.link_writing(turn.pending.diary_receipt.clone())?;
                                turn.pending.pending_plan = Some(p);
                                break msg;
                            }
                            Err(e) => break format!("这次安排没有保存（{e}）。请确认目标、时间和允许的操作。"),
                        }
                    }
                    if let Some(request) = value.as_object_mut().and_then(|o| o.remove("memory_request")) {
                        if !turn.prep.lookup_enabled || value.get("memory").is_some() {
                            return Err("invalid_memory_request");
                        }
                        if reads >= 2 {
                            return Err("memory_read_limit");
                        }
                        if request["op"] == "history_search" {
                            let mut args = request;
                            args.as_object_mut().unwrap().remove("op");
                            let result = self
                                .dialogues
                                .search_history(
                                    &self.directory,
                                    &job.session,
                                    args,
                                    &turn.prep.context.visibility,
                                    &mut turn.prep.context.history_hits,
                                )
                                .unwrap_or_else(|error| json!({"error":error}));
                            turn.prep.context.data.as_mut().unwrap()["lookups"]
                                .as_array_mut()
                                .unwrap()
                                .push(result);
                            reads += 1;
                            continue;
                        }
                        let request = serde_json::from_value(request).map_err(|_| "invalid_memory_request")?;
                        self.mind.follow_up(&self.store, &mut turn.prep.context, request)?;
                        reads += 1;
                        continue;
                    }
                    if let Some(changes) = value.as_object_mut().and_then(|o| o.remove("topics")) {
                        if !matches!(job.source, Source::User) || !job.archive_ids.is_empty() {
                            return Err("topics_unavailable");
                        }
                        let spoken = value["reply"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
                            .ok_or("invalid_topic_reply")?;
                        turn.pending.topic_changes = Some(serde_json::from_value(changes).unwrap_or_default());
                        if value.get("memory").is_none() {
                            break spoken.to_owned();
                        }
                    }
                    if value.get("memory").is_some() {
                        if !job.archive_ids.is_empty() {
                            return Err("archive_write_denied");
                        }
                        let written: WrittenReply =
                            serde_json::from_value(value).map_err(|_| "invalid_memory_entry")?;
                        if written.reply.trim().is_empty() || written.reply.contains('\0') {
                            return Err("invalid_memory_entry");
                        }
                        turn.pending.entry = Some(written.memory);
                        break written.reply;
                    }
                }
            }
            if !held.is_empty() {
                send(json!({"v":VERSION,"id":job.id,"delta":held}))?
            }
            break reply;
        };
        if turn.state.constrained_answer
            && turn.hold_draft
            && !self
                .check_draft(job, turn.rx, &turn.prep.context, &reply, turn.attempts, None)
                .await?
        {
            return Err("unverified_action");
        }
        Ok(ToolOutcome::Reply(reply))
    }
}
