//! Rebuild the directory from visible documents for the current profile. No second content store.
use crate::{frontier::FrontierState, journal::Visibility, store::Store, Reply};
use serde_json::{json, Value};

pub fn catalog(
    store: &mut Store,
    view: &Visibility,
    query: &str,
    item: Option<&str>,
    offset: usize,
    host: bool,
    glossary:&str,
) -> Reply {
    let q = query.trim().to_lowercase();
    if q.len() > 720 {
        return Err("query_too_long");
    }
    let mut rows = vec![];
    let mut add = |id: String,
                   kind: &str,
                   title: &str,
                   source: &str,
                   at: &str,
                   text: &str,
                   tool: &str,
                   aliases: &str| {
        if item.is_some_and(|v| v != id)
            || !view.line(title)
            || !view.line(&id)
            || !view.line(source)
        {
            return;
        }
        let private = kind == "日记";
        let visible = if private && (!host || item.is_none()) {
            String::new()
        } else {
            view.filter(text)
        };
        if !text.is_empty() && !private && visible.trim().is_empty() {
            return;
        }
        let tags = format!("{title} {kind} {source} {at} {aliases}");
        if !q.is_empty()
            && !tags.to_lowercase().contains(&q)
            && !visible.to_lowercase().contains(&q)
        {
            return;
        }
        let mut row = json!({"id":id,"kind":kind,"title":title,"source":source,"updated":at,"tool":tool,"private":private});
        if item.is_some() && host {
            row["text"] = json!(visible.chars().skip(offset).take(4000).collect::<String>());
            row["more"] = json!(visible.chars().count() > offset.saturating_add(4000));
        }
        rows.push(row);
    };
    let (revision, mut docs) = store
        .context_documents(None)?
        .ok_or("catalog_unavailable")?;
    if !glossary.is_empty(){
        let key="workspace/partner/game-glossary.md";
        let extra=format!("\n## 订阅学习记录\n{glossary}");
        if let Some(d)=docs.iter_mut().find(|d|d.key==key){d.text.push_str(&extra)}else{docs.push(crate::store::Document{key:key.into(),text:extra});}
    }
    for d in docs {
        let k = d.key.as_str();
        if k == "intentions.json" {
            let plans = crate::intentions::Plans::parse(&d.text)?;
            let plans = serde_json::to_value(plans).map_err(|_| "invalid_plans")?;
            for p in plans["intentions"].as_array().into_iter().flatten() {
                if p["status"] == "dropped" {
                    continue;
                }
                add(
                    format!("plan:{}", p["id"].as_str().unwrap_or("")),
                    "计划",
                    p["summary"].as_str().unwrap_or(""),
                    k,
                    p["updatedAt"].as_str().unwrap_or(""),
                    &format!(
                        "{} {}",
                        p["status"].as_str().unwrap_or(""),
                        p["note"].as_str().unwrap_or("")
                    ),
                    "memory_plan_list",
                    "任务 共同计划 待办",
                );
            }
        } else if k == "workspace/partner/game-glossary.md" {
            add(
                k.into(),
                "词典",
                "游戏术语词典",
                k,
                "",
                &d.text,
                "game_glossary",
                "那本词典 游戏术语 黑话本 之前记黑话的那个本子 上次记的梗 梗词典 glossary",
            );
        } else if k.starts_with("workspace/")
            && !k.starts_with("workspace/ueca/")
            && !k.contains("/.")
            && (k.to_lowercase().ends_with(".md") || k.to_lowercase().ends_with(".txt"))
        {
            let (kind, title) = match k {
                "workspace/CONSTITUTION.md" => ("人格", "核心人格"),
                "workspace/PARTNER.md" => ("关系", "伙伴资料"),
                _ => ("笔记", k.rsplit('/').next().unwrap_or(k)),
            };
            add(
                k.into(),
                kind,
                title,
                k,
                "",
                &d.text,
                "memory_search",
                "学习笔记 资料",
            );
        }
    }
    let (current, st) = FrontierState::load(store)?;
    if current != revision {
        return Err("revision_conflict");
    }
    for d in st.self_model.diary.iter().rev() {
        if !st.tombstones.contains(&d.id) && view.line(&d.text) {
            add(
                format!("diary:{}", d.id),
                "日记",
                &d.date,
                "Frontier",
                &d.created_at,
                &d.text,
                "self_model_update",
                "私人日记",
            )
        }
    }
    for p in &st.projects {
        if !st.tombstones.contains(&p.id) && p.status != "abandoned" {
            add(
                format!("project:{}", p.id),
                "项目",
                &p.title,
                "Frontier",
                &p.updated_at,
                &format!(
                    "{}\n{}\n{}",
                    p.status,
                    p.progress_notes.join("\n"),
                    p.next_step
                ),
                "project_update",
                "任务 进度",
            )
        }
    }
    for d in &st.discoveries {
        if st.tombstones.contains(&d.id) {
            continue;
        }
        add(
            format!("discovery:{}", d.id),
            "发现",
            &d.title,
            "Frontier",
            &d.created_at,
            &d.summary,
            "curiosity_seed",
            "收藏 兴趣",
        );
    }
    for (key, title, tool) in [
        ("history", "聊天原话", "history_search"),
        ("routine", "作息记录", "routine_lookup"),
        ("memory", "共同记忆", "memory_search"),
    ] {
        add(key.into(), "检索", title, "当前档案", "", "", tool, "")
    }
    let total = rows.len();
    let start = if item.is_some() { 0 } else { offset };
    Ok(
        json!({"revision":revision,"total":total,"items":rows.into_iter().skip(start).take(20).collect::<Vec<Value>>() }),
    )
}
