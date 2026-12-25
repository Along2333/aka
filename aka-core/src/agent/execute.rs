use super::*;

#[allow(clippy::too_many_arguments)]
pub async fn execute_tool(
    name: &str,
    args: &Value,
    bridge: Option<&ToolBridge>,
    perms: ToolPermissions,
    mind: &mut Mind,
    store: &mut Store,
    alarms: &mut AlarmStore,
    context: &mut Context,
) -> (String, Option<String>) {
    if let Some(b) = bridge {
        let notify = match name {
            "memory_remember"
            | "memory_plan"
            | "lesson_record"
            | "lesson_revise"
            | "boundary_set"
            | "self_model_update"
            | "project_update"
            | "curiosity_seed" => Some(("记笔记中…", "jot-note")),
            "memory_search" => Some(("翻找记忆中…", "ponder")),
            _ => None,
        };
        if let Some((status, act)) = notify {
            let _ = b
                .call("pet_notify", &json!({ "status": status, "act": act }))
                .await;
        }
    }
    let result = match name {
        "get_time" => match store.local_time(chrono::Utc::now()) {
            Ok(lt) => json!({
                "ok": true,
                "localTime": lt.to_rfc3339(),
                "weekday": lt.format("%A").to_string()
            }),
            Err(e) => json!({ "ok": false, "error": e }),
        },
        "web_fetch" => {
            if !perms.browser {
                json!({ "ok": false, "error": "browser_tool_disabled" })
            } else {
                let url = args["url"].as_str().unwrap_or("");
                run_web_fetch(url).await
            }
        }
        "workspace_catalog" => crate::workspace::catalog(store,&context.visibility,args["query"].as_str().unwrap_or(""),None,args["offset"].as_u64().unwrap_or(0) as usize,false,"").unwrap_or_else(|e|json!({"error":e})),
        "game_glossary" => match glossary(store, context, args) {
            Ok(result) => result,
            Err(error) => json!({"ok":false,"error":error}),
        },
        "memory_search" => {
            let query = args["query"].as_str().unwrap_or("").trim();
            if query.is_empty() {
                json!({ "ok": false, "error": "missing_query" })
            } else {
                let scope = args["scope"].as_str().unwrap_or("all");
                let req = json!({ "op": "search", "query": query, "scope": scope });
                match serde_json::from_value(req)
                    .map_err(|_| "invalid_memory_request")
                    .and_then(|r| mind.follow_up(store, context, r))
                {
                    Ok(()) => {
                        let latest = context
                            .data
                            .as_ref()
                            .and_then(|d| d["lookups"].as_array())
                            .and_then(|a| a.last())
                            .cloned()
                            .unwrap_or_else(|| json!([]));
                        json!({ "ok": true, "results": latest })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "memory_remember" => {
            let text = args["text"].as_str().unwrap_or("").trim().to_owned();
            if text.is_empty() {
                json!({ "ok": false, "error": "empty_text" })
            } else {
                let saved = (|| -> crate::Reply {
                    if context.data.as_ref().is_some_and(|d| d.get("selectedHistory").is_some()) {
                        return Err("archive_selection_read_only");
                    }
                    if context.history_hits.iter().any(|m|m["interrupted"]!=true) && args.get("quote").is_none() {
                        return Err("missing_memory_evidence");
                    }
                    let message = if let Some(id) = args.get("messageId") {
                        Some(context.history_hits.iter().find(|m| m["id"] == *id)
                            .ok_or("unknown_history_source")?)
                    } else if let Some(q)=args["quote"].as_str().filter(|q|context.current_message.as_ref().is_some_and(|m|!m["text"].as_str().unwrap_or_default().contains(*q))) {
                        Some(crate::transcript::interrupted_quote(&context.history_hits,q)?)
                    } else {
                        context.current_message.as_ref()
                    };
                    let source = match (message, args.get("quote")) {
                        (Some(m), Some(q)) => Some(crate::transcript::evidence(m, q.as_str().ok_or("invalid_memory_evidence")?)?),
                        (_, Some(_)) => return Err("invalid_memory_evidence"),
                        (_, None) if args.get("messageId").is_some() => return Err("missing_memory_evidence"),
                        (Some(m), None) if m["text"].as_str().is_some_and(|s|s.contains(&text)) && text.chars().count() <= 180 =>
                            Some(crate::transcript::evidence(m, &text)?),
                        (Some(m), None) => Some(json!({"type":"aka.chat","origin":"aka","role":"user",
                            "messageId":m["id"],"occurredAt":m["ts"],"evidence":"inference"})),
                        (None,None) => None,
                    };
                    mind.apply_sourced(store, Action::Remember { text, supersedes:None }, Some(context.revision),source)
                })();
                match saved {
                    Ok(saved) => {
                        if let Some(id) = saved["saved"]["id"].as_str() {
                            context.saved_ids.push(id.to_owned());
                        }
                        if let Ok(rev) = store.revision() {
                            context.revision = rev;
                        }
                        json!({ "ok": true, "saved": saved })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "memory_plan" => {
            let text = args["text"].as_str().unwrap_or("").trim().to_owned();
            if text.is_empty() {
                json!({ "ok": false, "error": "empty_text" })
            } else {
                match mind.apply(
                    store,
                    Action::Plan {
                        text,
                        kind: Default::default(),
                    },
                    None,
                ) {
                    Ok(saved) => {
                        if let Ok(rev) = store.revision() {
                            context.revision = rev;
                        }
                        json!({ "ok": true, "saved": saved })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "memory_plan_list" => match mind.apply(store, Action::Plans {}, None) {
            Ok(plans) => json!({ "ok": true, "plans": plans }),
            Err(e) => json!({ "ok": false, "error": e }),
        },
        "memory_plan_update" => {
            let id = args["id"].as_str().unwrap_or("").trim().to_owned();
            let status = match args["status"].as_str().unwrap_or("") {
                "active" => Some(PlanStatus::Active),
                "paused" => Some(PlanStatus::Paused),
                "done" => Some(PlanStatus::Done),
                "dropped" => Some(PlanStatus::Dropped),
                _ => None,
            };
            let note = args["note"]
                .as_str()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            match (id.is_empty(), status) {
                (false, Some(st)) => match mind.apply(
                    store,
                    Action::Update {
                        id,
                        status: st,
                        note,
                    },
                    None,
                ) {
                    Ok(updated) => {
                        if let Ok(rev) = store.revision() {
                            context.revision = rev;
                        }
                        json!({ "ok": true, "updated": updated })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                _ => json!({ "ok": false, "error": "invalid_plan_update" }),
            }
        }
        "alarm_set" => {
            let label = args["label"].as_str().unwrap_or("");
            let after_seconds = args["after_seconds"].as_i64();
            let at = args["at"].as_str();
            match store.local_time(chrono::Utc::now()) {
                Ok(now_local) => match alarms.set(label, after_seconds, at, now_local) {
                    Ok(alarm) => json!({ "ok": true, "alarm": alarm }),
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "alarm_list" => json!({ "ok": true, "alarms": alarms.list() }),
        "alarm_cancel" => {
            let id = args["id"].as_str().unwrap_or("").trim();
            if id.is_empty() {
                json!({ "ok": false, "error": "missing_alarm_id" })
            } else {
                match alarms.cancel(id) {
                    Ok(removed) => json!({ "ok": true, "cancelled": removed }),
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "boundary_set" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    let tw = match (args["time_from"].as_str(), args["time_until"].as_str()) {
                        (Some(f), Some(u)) if !f.trim().is_empty() && !u.trim().is_empty() => {
                            Some(TimeWindow {
                                from: f.trim().to_owned(),
                                until: u.trim().to_owned(),
                            })
                        }
                        _ => None,
                    };
                    match st.upsert_boundary(
                        args["topic"].as_str().unwrap_or(""),
                        args["rule"].as_str().unwrap_or(""),
                        args["scope"].as_str().unwrap_or("proactive"),
                        args["valid_from"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
                        args["valid_until"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
                        tw,
                        args["source_quote"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
                        args["supersedes"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
                        now,
                    ) {
                        Ok(b) => match st.commit(store, rev) {
                            Ok(new_rev) => {
                                context.revision = new_rev;
                                json!({ "ok": true, "boundary": b, "revision": new_rev })
                            }
                            Err(e) => json!({ "ok": false, "error": e }),
                        },
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "frontier_forget" => {
            let id = args["id"].as_str().unwrap_or("").trim();
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    let removed = st.forget_item(id);
                    match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "forgotten": removed, "id": id, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "self_affect_update" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    st.update_affect(
                        args["valence"].as_f64().map(|v| v as f32),
                        args["arousal"].as_f64().map(|v| v as f32),
                        args["energy"].as_f64().map(|v| v as f32),
                        args["mood_label"].as_str().map(str::to_owned),
                        args["current_focus"].as_str().map(str::to_owned),
                        args["cause"].as_str().map(str::to_owned),
                        now,
                    );
                    match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "affect": st.affect, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "self_model_update" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    let mut updated = Vec::new();
                    if let Some(n) = args["self_narrative"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        st.self_model.self_narrative = n.to_owned();
                        updated.push("self_narrative");
                    }
                    if let Some(r) = args["relationship_stance"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        st.self_model.relationship_stance = r.to_owned();
                        updated.push("relationship_stance");
                    }
                    let origin = args["origin_experience"].as_str().unwrap_or("");
                    if let (Some(t), Some(s)) = (args["aesthetic_topic"].as_str(), args["aesthetic_statement"].as_str()) {
                        if st.upsert_self_trait("aesthetic", t, s, origin, now).is_ok() {
                            updated.push("aesthetic");
                        }
                    }
                    if let (Some(t), Some(s)) = (args["opinion_topic"].as_str(), args["opinion_statement"].as_str()) {
                        if st.upsert_self_trait("opinion", t, s, origin, now).is_ok() {
                            updated.push("opinion");
                        }
                    }
                    if let Some(it) = args["interest_topic"].as_str().filter(|s| !s.trim().is_empty()) {
                        let phase = args["interest_phase"].as_str().unwrap_or("spark");
                        let note = args["interest_note"].as_str().unwrap_or("");
                        if st.upsert_interest(it, phase, note, (!origin.trim().is_empty()).then(|| origin.to_owned()), now).is_ok() {
                            updated.push("interest");
                        }
                    }
                    if let Some(dt) = args["diary_text"].as_str().filter(|s| !s.trim().is_empty()) {
                        if st.add_diary(dt, None, now).is_ok() {
                            updated.push("diary");
                        }
                    }
                    match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "updated": updated, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "lesson_record" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            let cert = match args["certainty"].as_str().unwrap_or("candidate") {
                "supported" => Certainty::Supported,
                _ => Certainty::Candidate,
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => match st.record_lesson(
                    args["situation"].as_str().unwrap_or(""),
                    args["insight"].as_str().unwrap_or(""),
                    cert,
                    args["evidence"].as_str().map(str::to_owned),
                    args["supersedes"].as_str().map(str::to_owned),
                    now,
                ) {
                    Ok(lesson) => match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "lesson": lesson, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "lesson_revise" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            let cert = match args["certainty"].as_str().unwrap_or("narrowed") {
                "candidate" => Certainty::Candidate,
                "supported" => Certainty::Supported,
                "retracted" => Certainty::Retracted,
                _ => Certainty::Narrowed,
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => match st.revise_lesson(
                    args["id"].as_str().unwrap_or(""),
                    cert,
                    args["narrowed_situation"].as_str().map(str::to_owned),
                    args["revised_insight"].as_str().map(str::to_owned),
                    args["counterexample"].as_str().map(str::to_owned),
                    args["evidence"].as_str().map(str::to_owned),
                    now,
                ) {
                    Ok(lesson) => match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "lesson": lesson, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "project_update" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => match st.upsert_project(
                    args["id"].as_str(),
                    args["title"].as_str().unwrap_or(""),
                    args["motivation"].as_str().unwrap_or(""),
                    if args["status"]=="done" && args["steps"].is_array() {"active"} else {args["status"].as_str().unwrap_or("active")},
                    args["progress_note"].as_str().map(str::to_owned),
                    args["next_step"].as_str().map(str::to_owned),
                    now,
                ) {
                    Ok(mut project) => {
                        if !context.visibility.allows(&args.to_string()) || args.get("steps").is_some_and(|v| !v.is_array() || v.as_array().is_some_and(Vec::is_empty)) {
                            return (json!({"ok":false,"error":"invalid_project_step"}).to_string(),None);
                        }
                        if let Some(raw_steps) = args.get("steps").filter(|v| v.is_array()) {
                            match serde_json::from_value::<Vec<crate::frontier::ProjectStep>>(raw_steps.clone()) {
                                Ok(steps) => {
                                    let allowed = steps.iter().all(|s| {
                                        context.visibility.allows(&s.title)
                                            && s.done_criteria.as_deref().is_none_or(|c| context.visibility.allows(c))
                                            && s.note.as_deref().is_none_or(|n| context.visibility.allows(n))
                                    });
                                    if !allowed {
                                        return (json!({ "ok": false, "error": "invalid_project_step" }).to_string(), None);
                                    }
                                    let explicit_next = args["next_step"]
                                        .as_str()
                                        .is_some_and(|s| !s.trim().is_empty());
                                    match st.set_project_steps(&project.id, steps, !explicit_next, now) {
                                        Ok(updated) => project = updated,
                                        Err(e) => return (json!({ "ok": false, "error": e }).to_string(), None),
                                    }
                                }
                                Err(_) => return (json!({ "ok": false, "error": "invalid_project_step" }).to_string(), None),
                            }
                        }
                        if args["status"]=="done" && args["steps"].is_array() {
                            match st.upsert_project(Some(&project.id),"","","done",None,None,now){
                                Ok(updated)=>project=updated,
                                Err(e)=>return (json!({"ok":false,"error":e}).to_string(),None),
                            }
                        }
                        match st.commit(store, rev) {
                            Ok(new_rev) => {
                                context.revision = new_rev;
                                json!({ "ok": true, "project": project, "revision": new_rev })
                            }
                            Err(e) => json!({ "ok": false, "error": e }),
                        }
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "curiosity_seed" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            let act = args["action"].as_str().unwrap_or("add_seed");
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    let res = if act == "add_discovery" {
                        st.add_discovery(
                            args["seed_id"].as_str().map(str::to_owned),
                            args["title"].as_str().unwrap_or(""),
                            args["summary"].as_str().unwrap_or(""),
                            args["source_url"].as_str().map(str::to_owned),
                            now,
                        )
                        .map(|d| json!({ "ok": true, "discovery": d }))
                    } else {
                        st.add_seed(
                            args["topic"].as_str().unwrap_or(""),
                            args["origin"].as_str().unwrap_or(""),
                            now,
                        )
                        .map(|s| json!({ "ok": true, "seed": s }))
                    };
                    match res {
                        Ok(mut payload) => match st.commit(store, rev) {
                            Ok(new_rev) => {
                                context.revision = new_rev;
                                payload["revision"] = json!(new_rev);
                                payload
                            }
                            Err(e) => json!({ "ok": false, "error": e }),
                        },
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "pet_ask" => match bridge {
            Some(b) => match b.call(name, args).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e }),
            },
            None => json!({ "ok": false, "error": "pet_bridge_unavailable" }),
        },
        "pet_look_screen" | "pet_capture_window" | "cua_zoom" | "cua_windows" => {
            if !perms.screen_view {
                json!({ "ok": false, "error": "screen_view_disabled" })
            } else {
                match bridge {
                    Some(b) => match b.call(name, args).await {
                        Ok(v) => v,
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    None => json!({ "ok": false, "error": "pet_bridge_unavailable" }),
                }
            }
        }
        "cua_terminal" => {
            if !perms.terminal {
                json!({ "ok": false, "error": "terminal_disabled" })
            } else {
                let command = args["command"].as_str().unwrap_or("").trim().to_owned();
                if command.is_empty() {
                    json!({ "ok": false, "error": "missing_command" })
                } else {
                    let cwd = args["cwd"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    let timeout_secs = args["timeout_secs"]
                        .as_u64()
                        .unwrap_or(15)
                        .clamp(1, 30);
                    if let Some(b) = bridge {
                        let _ = b
                            .call(
                                "pet_notify",
                                &json!({
                                    "status": "正在执行终端命令…",
                                    "act": "type-comment"
                                }),
                            )
                            .await;
                    }
                    run_terminal_command(&command, cwd.as_deref(), timeout_secs).await
                }
            }
        }
        "cua_controls" if !perms.screen_view || !perms.cua => {
            json!({"ok":false,"error":"desktop_permissions_required"})
        }
        cua_tool if cua_tool.starts_with("cua_") => {
            if !perms.cua {
                json!({ "ok": false, "error": "cua_disabled" })
            } else {
                match bridge {
                    Some(b) => match b.call(cua_tool, args).await {
                        Ok(v) => v,
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    None => json!({ "ok": false, "error": "cua_bridge_unavailable" }),
                }
            }
        }
        "douyin_transcribe" => {
            if !perms.browser {
                json!({ "ok": false, "error": "browser_tool_disabled" })
            } else {
                match bridge {
                    Some(b) => match b.call("douyin_transcribe", args).await {
                        Ok(v) => v,
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    None => json!({ "ok": false, "error": "browser_bridge_unavailable" }),
                }
            }
        }
        browser_tool if browser_tool.starts_with("browser_") => {
            if !perms.browser {
                json!({ "ok": false, "error": "browser_tool_disabled" })
            } else {
                match bridge {
                    Some(b) => {
                        if browser_tool == "browser_open" {
                            let raw = args["url"].as_str().unwrap_or("");
                            if let Err(code) = validate_public_url(raw, true) {
                                json!({ "ok": false, "error": code })
                            } else {
                                match b.call(browser_tool, args).await {
                                    Ok(v) => v,
                                    Err(e) => json!({ "ok": false, "error": e }),
                                }
                            }
                        } else {
                            match b.call(browser_tool, args).await {
                                Ok(v) => v,
                                Err(e) => json!({ "ok": false, "error": e }),
                            }
                        }
                    }
                    None => json!({ "ok": false, "error": "browser_bridge_unavailable" }),
                }
            }
        }
        _ => json!({ "ok": false, "error": "unknown_tool" }),
    };

    let mut result = result;
    let image = result
        .as_object_mut()
        .and_then(|o| o.remove("image_data_url"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|s| s.starts_with("data:image/"));

    let serialized = result.to_string();
    if name=="browser_snapshot"{return (serialized,image)}
    (truncate_chars(&serialized, MAX_TOOL_OUTPUT_CHARS), image)
}
