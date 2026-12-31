use super::*;

impl State {
    pub fn host(
        db: &Dialogues,
        s: &str,
        a: &Value,
        t: LocalTime,
        v: &Visibility,
        browser: bool,
    ) -> Reply {
        let mut st = Self::load(db, s, t)?;
        let id = a["key"].as_str().unwrap_or("");
        match a["op"].as_str().unwrap_or("get") {
            "get" => {}
            "save" => {
                let mut c: Config = serde_json::from_value(a["config"].clone()).map_err(|_| BAD)?;
                if !matches!(c.mode.as_str(), "adaptive" | "quiet" | "normal" | "lively")
                    || c.calls > 200
                    || c.tokens > 10000000
                    || c.model.len() > 128
                    || c.model.chars().any(char::is_control)
                    || !(1..=12).contains(&c.visits)
                    || !(1..=5).contains(&c.pages)
                    || c.urls.len() > 25
                {
                    return Err(BAD);
                }
                for list in [&c.prefer_topics,&c.avoid_topics]{
                    if list.len()>32 || list.iter().any(|s|!s.chars().any(char::is_alphanumeric)||s.chars().count()>40||s.chars().any(char::is_control)){return Err(BAD)}
                }
                for url in &mut c.urls {
                    *url = crate::reading::address(url)?.to_string()
                }
                if c.publishers.len()>25{return Err(BAD)}
                let mut declared=std::collections::HashSet::new();
                let mut publishers=vec![];
                for line in &c.publishers{
                    let (u,group)=line.split_once('|').ok_or(BAD)?;
                    let url=crate::reading::address(u.trim())?.to_string();
                    if !c.urls.contains(&url){continue}
                    if !declared.insert(url.clone())||group.chars().count()>48||!group.chars().any(char::is_alphanumeric)||group.contains('|')||group.chars().any(char::is_control){return Err(BAD)}
                    publishers.push(format!("{} | {}",url,group.trim()));
                }
                c.publishers=publishers;
                if c.subscribe && (!browser || c.urls.is_empty()) {
                    return Err("check_sources");
                }
                if !c.subscribe || st.config.urls != c.urls {
                    st.pages.clear();
                    st.reading_queue.clear();
                    st.cursor = 0;
                }
                st.notes
                    .retain(|n| c.subscribe && c.urls.iter().any(|u| n["url"] == *u));
                st.version += 1;
                st.config = c;
            }
            "dropNote" | "fixNote" => {
                let n = st.notes.iter_mut().find(|n| n["key"] == id).ok_or(BAD)?;
                if a["op"] == "fixNote" {
                    n["note"]["note"] = json!(field(a, "value", 180)?);
                    n["corrected"] = json!(true);
                } else {
                    st.notes.retain(|n| n["key"] != id);
                    st.pages.retain(|n| n["key"] != id);
                    st.skipped.push(id.to_string());
                }
                st.version += 1;
            }
            "pause" => {
                st.quiet_until =
                    t.timestamp() + a["minutes"].as_i64().unwrap_or(60).clamp(0, 1440) * 60
            }
            "resumeLearning" => st.muted.clear(),
            "withdraw" => {
                let source = field(a, "source", 160)?;
                let r = st
                    .rows
                    .iter_mut()
                    .find(|r| r["key"] == id && r["explicit"] != true)
                    .ok_or(BAD)?;
                let sources = r["sources"].as_array_mut().ok_or(BAD)?;
                if !sources.iter().any(|p| p["source"] == source) {
                    return Err(BAD);
                }
                sources.retain(|p| p["source"] != source);
                st.withdrawn.push(json!({"key":id,"source":source}));
                if !recount(r, v) {
                    st.rows.retain(|r| r["key"] != id);
                }
            }
            "remove" if st.rows.iter().any(|r| r["key"] == id) => st.remove(id),
            "approve" | "edit" => {
                let r = st.rows.iter_mut().find(|r| r["key"] == id).ok_or(BAD)?;
                if !recount(r, v) {
                    return Err(BAD);
                }
                if a["op"] == "edit" {
                    let prior = json!({"value":r["value"],"source":r["source"],"day":r["day"]});
                    if let Some(h) = r["history"].as_array_mut() {
                        h.insert(0, prior);
                        h.truncate(5);
                    }
                    r["value"] = json!(field(a, "value", 180)?);
                    r["edited"] = json!(true);
                }
                r["active"] = json!(true);
                r["explicit"] = json!(true);
                r["at"] = json!(t.timestamp());
                r["day"] = json!(st.day);
            }
            _ => return Err(BAD),
        }
        if a["op"] != "get" {
            st.save(db, s)?
        }
        let mut view = json!(st);
        view.as_object_mut().unwrap().remove("wonder");
        view.as_object_mut().unwrap().remove("later");
        view.as_object_mut().unwrap().remove("agenda");
        view.as_object_mut().unwrap().remove("skipped");
        view.as_object_mut().unwrap().remove("withdrawn");
        view["rows"] = json!(st.visible(v));
        view["muted"] = json!(st.muted.len());
        view["browser"] = json!(browser);
        view["now"] = json!(t.timestamp());
        view["notes"]=if browser{json!(st.annotated(v))}else{json!([])};
        view.as_object_mut().unwrap().remove("pages");
        view.as_object_mut().unwrap().remove("readingQueue");
        Ok(view)
    }
}
