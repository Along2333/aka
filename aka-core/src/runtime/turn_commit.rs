//! Turn finalization & persistence: appends history/transcript entries,
//! queues proactive shares, commits memory/commitment batches, and emits final stream deltas.

use super::*;
use crate::transcript::Message;

pub(super) struct TurnCommit {
    pub reply: String,
    pub evidence: Value,
    pub reflecting: bool,
    pub history: History,
    pub context: crate::mind::Context,
    pub now_local: crate::notes::LocalTime,
    pub interrupted: Vec<Value>,
    pub sources: Vec<String>,
    pub relevance: Option<crate::outreach::Relevance>,
    pub entry: Option<crate::journal::Entry>,
    pub topic_changes: Option<crate::topics::Changes>,
    pub pending_plan: Option<crate::commitments::Plan>,
    pub batch: Vec<crate::commitments::Plan>,
    pub turn_traces: Vec<(String, String)>,
    pub local_receipt: bool,
    pub hold_draft: bool,
    pub started: i64,
}

impl Runtime {
    pub(super) fn commit_turn(
        &mut self,
        job: &Job,
        mut tc: TurnCommit,
        trace: &mut crate::model::GenerationTrace,
    ) -> Reply {
        let text = match job.source {
            Source::User => {
                let clean = crate::notes::split_input(&job.text).1.to_owned();
                if job.images.is_empty() {
                    clean
                } else {
                    format!("{clean} [附带 {} 张图片]", job.images.len())
                }
            }
            Source::Reflection => String::new(),
            Source::Desktop => job.text.clone(),
        };
        let documents = if let Some(entry) = &tc.entry {
            Some(self.mind.prepare(
                entry,
                Origin {
                    id: &job.source_id,
                    source: job.source,
                    input: if matches!(job.source, Source::User) {
                        crate::notes::split_input(&job.text).1
                    } else {
                        &text
                    },
                    occurred: job.occurred,
                    recorded: self.store.local_time(chrono::Utc::now())?,
                    revision: tc.context.revision,
                    turn: tc.history.revision + 1,
                },
                &tc.context,
            )?)
        } else {
            None
        };
        let delivery = job.automatic.then(|| uuid::Uuid::new_v4().to_string());
        let elapsed_preview = tc
            .context
            .data
            .as_ref()
            .and_then(|d| d["backgroundPolicy"]["elapsedReport"].as_str());
        let report = if elapsed_preview.is_some() {
            crate::commitments::elapsed_report(
                &self.dialogues,
                &tc.context.visibility,
                chrono::Utc::now().timestamp(),
            )?
        } else {
            None
        };
        let reply = if let Some(item) = &report {
            let stamp = item["text"].as_str().unwrap();
            let body = tc
                .reply
                .trim()
                .trim_start_matches("$elapsed")
                .trim_start_matches(elapsed_preview.unwrap())
                .trim();
            let combined = if body.is_empty() {
                stamp.to_owned()
            } else {
                format!("{stamp}\n{body}")
            };
            if combined.len() > 4096
                || !tc.context.visibility.allows(&combined)
                || tc
                    .relevance
                    .as_ref()
                    .is_some_and(|rules| rules.blocked(&combined))
            {
                return Ok(
                    json!({"action":"silent","reason":"boundary","blockedByBoundary":true}),
                );
            }
            combined
        } else if elapsed_preview.is_some() {
            return Ok(json!({"action":"silent","reason":"source_removed"}));
        } else {
            tc.reply
        };
        let references = tc.context.references();
        let share = if tc.reflecting {
            let id = delivery
                .clone()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let text_key = crate::life::text_key(&reply);
            let key = tc.evidence["key"].as_str().unwrap_or(&text_key);
            let mut receipt = json!({
                "id": id,
                "key": key,
                "textKey": text_key,
                "session": job.session,
                "reply": reply,
                "pending": job.automatic,
                "references": references,
                "sources": tc.sources,
                "evidence": tc.evidence,
                "topicKey": tc.evidence["topicKey"],
                "proposedAt": tc.now_local.timestamp(),
                "preferenceKey": tc.relevance.as_ref().map(|r| &r.fingerprint)
            });
            if let Some(item) = report {
                receipt["elapsedReport"] = item;
            }
            Some(receipt)
        } else {
            None
        };
        let memory_id = tc.entry.as_ref().map(|_| job.source_id.clone());
        let mut lines: Vec<&str> = tc
            .interrupted
            .iter()
            .filter_map(|i| i["text"].as_str())
            .collect();
        lines.push(&text);
        let text = lines.join("\n");
        let wrapped = tc.local_receipt || tc.topic_changes.is_some();
        if let Some(changes) = tc.topic_changes {
            let mut sources = tc.context.saved_ids.clone();
            sources.extend(memory_id.iter().cloned());
            tc.history.topics.apply(
                changes,
                &text,
                &reply,
                &job.occurred.to_rfc3339(),
                &sources,
            );
        }
        if matches!(job.source, Source::User) {
            for part in &tc.interrupted {
                let id = part["sourceId"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                tc.history.messages.push(Message {
                    id: format!("aka:{id}"),
                    role: "user",
                    ts: part["at"].as_str().map(str::to_owned),
                    text: part["text"].as_str().unwrap_or_default().to_owned(),
                    images: part["attachmentCount"].as_u64().unwrap_or(0),
                });
            }
            tc.history.messages.push(Message {
                id: format!("aka:{}", job.source_id),
                role: "user",
                ts: Some(job.occurred.to_rfc3339()),
                text: crate::notes::split_input(&job.text).1.to_owned(),
                images: job.images.len() as u64,
            });
        }
        tc.history.messages.push(Message {
            id: format!(
                "reply:{}",
                if tc.reflecting {
                    uuid::Uuid::new_v4().to_string()
                } else {
                    job.source_id.clone()
                }
            ),
            role: "assistant",
            ts: Some(self.store.local_time(chrono::Utc::now())?.to_rfc3339()),
            text: reply.clone(),
            images: 0,
        });
        let receipts = (matches!(job.source, Source::User) && job.session == "desktop")
            .then(|| tc.pending_plan.iter().chain(tc.batch.iter()).collect::<Vec<_>>());
        tc.history.append(Turn {
            replied_at: tc.history.messages.last().and_then(|m| m.ts.clone()),
            delivery_id: delivery.clone(),
            task_ids: receipts
                .as_ref()
                .map(|plans| plans.iter().map(|p| p.id.clone()).collect()),
            references,
            memory_id,
            source: job.source,
            text,
            reply: reply.clone(),
        });
        let mut response = json!({"session": job.session, "reply": reply});
        if let Some(plans) = receipts {
            response["taskReceipts"] = json!(plans
                .iter()
                .map(|p| json!({"id": p.id, "state": p.state}))
                .collect::<Vec<_>>());
        }
        if let Some(receipt) = share {
            trace.stage = "enqueue";
            let Some(rev) = self.dialogues.reserve_share(
                &job.session,
                chrono::Utc::now().timestamp(),
                &receipt,
                (!job.automatic).then_some(&tc.history),
            )?
            else {
                return Ok(json!({"action":"silent","reason":"already_shared"}));
            };
            response["revision"] = json!(if job.automatic {
                tc.history.revision
            } else {
                rev
            });
            response["evidence"] = tc.evidence;
        } else if let Some(docs) = documents {
            let result = self.store.commit_with_activity(
                tc.context.revision,
                docs,
                Some((&job.session, &tc.history)),
                tc.pending_plan.as_ref(),
            )?;
            response["revision"] = result["sessionRevision"].clone();
            response["memory"] = json!({"id": job.source_id, "revision": result["revision"]});
            if job.stream {
                send(json!({"v":VERSION,"id":job.id,"delta":reply}))?;
            }
        } else {
            response["revision"] = json!(if let Some(p) = tc.pending_plan {
                crate::commitments::commit(&self.dialogues, &tc.history, &p)?
            } else if !tc.batch.is_empty() {
                crate::commitments::commit_many(&self.dialogues, &tc.history, &tc.batch)?
            } else {
                self.dialogues.save(&job.session, &tc.history)?
            });
            if job.stream && (wrapped || tc.hold_draft) {
                send(json!({"v":VERSION,"id":job.id,"delta":reply}))?;
            }
        }
        flush_recent_actions(&mut self.store, &tc.turn_traces, tc.now_local);
        if !tc.reflecting {
            let kind = if matches!(job.source, Source::User) {
                "chat"
            } else {
                "interaction"
            };
            self.dialogues.record_interval(
                &job.session,
                kind,
                tc.started,
                chrono::Utc::now().timestamp(),
            );
        }
        if let Some(id) = delivery {
            response["deliveryId"] = json!(id);
        }
        if tc.reflecting {
            response["action"] = json!("say");
        }
        Ok(response)
    }
}
