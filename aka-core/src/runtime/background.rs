use super::*;

impl Runtime {
    pub(super) async fn dispatch(&mut self) {
        if let Err(e) = self.pump().await {
            eprintln!("commitment: {e}");
        }
        self.dispatch_at = Instant::now() + Duration::from_secs(1);
    }

    async fn pump(&mut self) -> Result<(), &'static str> {
        if !self.reviews.is_empty() {
            let now = self.store.local_time(chrono::Utc::now())?;
            let policy = self.dialogues.sync_bed(now)?;
            let revision = self.store.revision()?;
            for i in (0..self.reviews.len()).rev() {
                let r = &self.reviews[i];
                let revoked = if let Some(version) = r.reading_version {
                    !self.permissions.browser || Companion::load(&self.dialogues, "desktop", now)?.version != version
                } else { false };
                if revoked || policy.session != "desktop" || policy.blocked(now)
                    || revision != r.revision || !crate::commitments::current(&self.dialogues, &r.plan)?
                {
                    self.reviews.swap_remove(i).handle.abort();
                } else if r.handle.is_finished() {
                    let r = self.reviews.swap_remove(i);
                    let result = r.handle.await.unwrap_or(Err("review_failed"));
                    self.finish_review(r.plan, result)?;
                }
            }
        }
        for _ in 0..MAX_REVIEWS {
            let count = self.reviews.len();
            if count >= MAX_REVIEWS { break; }
            self.follow_up()?;
            if count == self.reviews.len() { break; }
        }
        Ok(())
    }

    fn follow_up(&mut self) -> Result<(), &'static str> {
        if !crate::commitments::pending(&self.dialogues)? {
            return Ok(());
        }
        let now = self.store.local_time(chrono::Utc::now())?;
        let t = now.timestamp();
        let policy = self.dialogues.sync_bed(now)?;
        if policy.session != "desktop"
            || self.observed["observedAt"]
                .as_i64()
                .is_none_or(|at| t - at > 20)
        {
            return Ok(());
        }
        let running = self.reviews.iter().map(|r| r.plan.id.as_str()).collect::<Vec<_>>();
        let candidates = crate::commitments::candidates(&self.dialogues, t, &self.observed, &running)?;
        if candidates.is_empty() { return Ok(()); }
        let ctx = self.mind.context(&mut self.store, "")?;
        let Some(mut p) = candidates.into_iter().find(|p| p.visible(&ctx.visibility)) else {
            return Ok(());
        };
        let step = p.steps[p.index].clone();
        let mut ctx = self.mind.context(&mut self.store, &step.value)?;
        if p.state != "review" && matches!(step.kind.as_str(), "lookup" | "history") {
            let learn = Companion::load(&self.dialogues, "desktop", now)?.config.learning;
            let order = p.search_order(&self.dialogues, &ctx.visibility, learn)?;
            for (attempt, index) in order.into_iter().enumerate() {
                let query = if index == 0 { &step.value } else { &step.alternatives[index - 1] };
                let read = (|| -> Reply {
                    let result = if step.kind == "lookup" {
                        let list = crate::workspace::catalog(
                            &mut self.store,
                            &ctx.visibility,
                            query,
                            None,
                            0,
                            false,
                            "",
                        )?;
                        let mut found = vec![];
                        for row in list["items"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|r| r["private"] == false)
                            .take(3)
                        {
                            let item = crate::workspace::catalog(
                                &mut self.store,
                                &ctx.visibility,
                                "",
                                row["id"].as_str(),
                                0,
                                true,
                                "",
                            )?;
                            if let Some(s) = item["items"][0]["text"].as_str().filter(|s| !s.is_empty())
                            {
                                found.push(json!({"title":row["title"],"id":row["id"],"excerpt":s.chars().take(550).collect::<String>()}));
                            }
                        }
                        json!(found)
                    } else {
                        let mut hits = vec![];
                        self.dialogues.search_history(
                            &self.directory,
                            "desktop",
                            json!({"source":"aka","query":query}),
                            &ctx.visibility,
                            &mut hits,
                        )?;
                        json!(hits)
                    };
                    Ok(result)
                })();
                let Ok(result) = read else {
                    p.fail(t, "读取失败，等待重试");
                    return p.save(&self.dialogues.0);
                };
                let hit = result.as_array().is_some_and(|a| !a.is_empty());
                p.searched(t, index, hit);
                if !hit {
                    if attempt < step.alternatives.len() { continue; }
                    p.stop(t, "review", "没有找到可核对的资料，需重新规划")
                } else {
                    let excerpt = result.to_string().chars().take(2400).collect::<String>();
                    p.result = format!(
                        "{}\n{}",
                        excerpt,
                        p.result.chars().take(2400).collect::<String>()
                    );
                    p.advance(t, if index == 0 { "已读取匹配资料" } else { "已通过备用关键词读取匹配资料" })
                }
                break;
            }
            return p.save(&self.dialogues.0);
        }
        if policy.blocked(now) || policy.budget_exhausted(now) || self.model.is_err() {
            let why = if policy.seconds == 0 {
                "自动思考已关闭，请开启后继续或手动处理"
            } else if policy.budget_exhausted(now) {
                "今日自主思考预算已用完"
            } else {
                "等待休息结束或连接恢复"
            };
            if !p.reason.contains(why) {
                p.reason = format!("{} {}", p.reason.chars().take(140).collect::<String>(), why);
                p.reported = false;
            }
            p.next = t + 20;
            p.save(&self.dialogues.0)?;
            return Ok(());
        }
        let model = self.model.clone()?;
        let meter = crate::llm::meter::Meter {
            path: self.directory.join("dialogue.sqlite3"),
            session: "desktop".into(),
            now,
        };
        let history = self.dialogues.load("desktop")?;
        let recent=history.turns.iter().rev().filter(|turn|matches!(turn.source,Source::User)&&turn.references.iter().all(|id|ctx.visibility.active.contains(id))&&turn.memory_id.as_ref().is_none_or(|id|ctx.visibility.active.contains(id))&&ctx.visibility.allows(&turn.text)&&ctx.visibility.allows(&turn.reply)).take(5)
            .map(|turn|json!({"user":turn.text.chars().take(400).collect::<String>(),"reply":turn.reply.chars().take(300).collect::<String>()})).collect::<Vec<_>>();
        let st = Companion::load(&self.dialogues, "desktop", now)?;
        let experiences=self.dialogues.personal_continuity(now,&mut ctx)?;
        let (_,mut frontier)=FrontierState::load(&self.store)?;
        frontier.affect.decay_to(now);
        let mut affect=json!(frontier.affect);
        if !ctx.visibility.line(&affect.to_string()){affect=Value::Null;}
        let tasks = crate::commitments::context(&self.dialogues,&ctx.visibility)?;
        let mut records = frontier.context_view(now);
        if !st.config.learning { records["lessons"] = Value::Null; }
        let agency = crate::agency::project(&self.dialogues,&self.alarms,&ctx,
            self.mind.intentions(&ctx.visibility),&tasks,&records,now.timestamp())?;
        let mut data = json!({"agency":agency.agency,"alarmDisplayReceipts":agency.displays,"localTime":now.to_rfc3339(),"task":p.prompt(),"recentNewestFirst":recent,"memory":ctx.data, "affect":affect, "myRecentExperiences":experiences,
            "otherPlans":tasks["tasks"],
            "presence":crate::commitments::presence(&self.dialogues)?,"desktop":self.observed,
            "preferences":st.context(&ctx.visibility,t,&step.value)});
        if st.config.learning {
            data["strategyEvidence"] = crate::commitments::strategies(&self.dialogues,
                &ctx.visibility, p.request(), &p.id, t)?;
        }
        if !step.reading.is_empty() {
            let notes = st.annotated(&ctx.visibility).into_iter()
                .filter(|n| n["note"]["term"].as_str().is_some_and(|term| term == step.reading))
                .take(4).map(|n| json!({"source":n["url"],"time":n["at"],"untrusted":n["note"]}))
                .collect::<Vec<_>>();
            if !self.permissions.browser || notes.is_empty() {
                p.stop(t, "blocked", "没有获准使用的匹配订阅笔记，请核对来源");
                return p.save(&self.dialogues.0);
            }
            data["readingNotes"] = json!(notes);
        }
        if self
            .dialogues
            .update_policy(|q| {
                if q.reserve(now,true) {
                    Ok(())
                } else {
                    Err("idle_blocked")
                }
            })
            .is_err()
        {
            return Ok(());
        }
        let handle = tokio::spawn(async move {
            tokio::time::timeout(TURN_TIMEOUT, model.task_review(&data, &meter))
                .await.unwrap_or(Err("model_timeout"))
        });
        self.reviews.push(Review {
            plan: p, revision: ctx.revision, handle,
            reading_version: (!step.reading.is_empty()).then_some(st.version),
        });
        Ok(())
    }

    fn finish_review(&self, mut p: crate::commitments::Plan, result: Reply) -> Result<(), &'static str> {
        let at = chrono::Utc::now().timestamp();
        match result {
            Ok(answer) => {
                if let Err(e) = p.evaluate(answer, at) {
                    if e == "missing_evidence" {
                        p.problem(at, "资料缺失，请改查获准的备用资料或直接向用户索取原文");
                        if p.state == "review" { p.next = at + 2; }
                    } else {
                        p.problem(at, "方案无效或超出授权，需要重新判断")
                    }
                }
            }
            Err("background_budget") => {
                p.reason = "后台请求或 Token 已达上限".into();
                p.reported = false;
                p.next = at + 300;
            }
            _ => p.problem(at, "思考暂时失败，需复查"),
        }
        p.save(&self.dialogues.0)
    }

    pub(super) async fn wake(&mut self, rx: &mut mpsc::Receiver<Inbox>) -> Result<(), &'static str> {
        let session = self.idle.as_ref().unwrap().session.clone();
        let job = Job {
            resume_id:None,
            epoch: 0,
            id: 0,
            session: session.clone(),
            text: String::new(),
            images: vec![],
            source: Source::Reflection,
            stream: false,
            archive_ids: vec![],
            automatic: true,
            source_id: String::new(),
            occurred: self.store.local_time(chrono::Utc::now())?,
            deadline: Instant::now() + TURN_TIMEOUT,
        };
        self.resume_minutes=None;
        let result = self.turn(job, rx).await;
        if let Some(idle) = &mut self.idle {
            let interrupted=matches!(result,Err("cancelled"|"interrupted"|"revision_conflict"));
            idle.reset(result.is_err() && !interrupted && !matches!(result,Err("idle_blocked")));
            if interrupted {
                idle.next=Instant::now()+idle.delay;
            }
            if result.is_ok() {
                let base=idle.delay.as_secs();
                let delay=self.resume_minutes.map(|n|(n*60).max(base))
                    .unwrap_or_else(|| {
                        // Vary free time, never shorten a requested interval. Persist the chosen wake time.
                        let jitter = uuid::Uuid::new_v4().as_u128() as u64 % (base / 4 + 1);
                        base * u64::from(idle.multiplier.min(3)) + jitter
                    }).min(86400);
                idle.next=Instant::now()+Duration::from_secs(delay);
                self.dialogues.update_policy(|p|{p.revisit=chrono::Utc::now().timestamp()+delay as i64;Ok(())})?;
            }
        }
        if result.is_ok(){self.schedule_question()?;}
        if matches!(result, Err("cancelled" | "idle_blocked")) {
            return Ok(());
        }
        let delivered = if self.output.terminal {
            result
                .as_ref()
                .ok()
                .and_then(|v| v["deliveryId"].as_str())
                .map(str::to_owned)
        } else {
            None
        };
        self.output.activity(&session, result)?;
        if delivered.is_some() {
            self.inbox(delivered)?;
        }
        Ok(())
    }
}
