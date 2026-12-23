//! A turn-local work list. Only independent public reads may run together.
use crate::{agent,model::ToolCall};
use serde_json::{json,Value};

pub fn schema()->Value {
    json!({"type":"function","function":{
        "name":"work_plan",
        "description":"Show a compact plan for work in this turn. Give 2-6 short public step labels in the user's language and the 1-based current step. Send alongside the first useful tools, then update current alongside later tools. Omit steps to reuse the list. No private reasoning, secrets or claims of completion. This never schedules future work.",
        "parameters":{"type":"object","additionalProperties":false,"required":["current"],"properties":{
            "steps":{"type":"array","minItems":2,"maxItems":6,"items":{"type":"string","maxLength":36}},
            "current":{"type":"integer","minimum":1,"maximum":6}
        }}
    }})
}

#[derive(Default)]
pub struct Plan {
    steps:Vec<String>,
    current:usize,
}

impl Plan {
    pub fn update(&mut self,args:&Value)->Value {
        let mut candidate=self.steps.clone();
        if let Some(raw)=args.get("steps"){
            let Ok(labels)=serde_json::from_value::<Vec<String>>(raw.clone()) else{return json!({"error":"invalid_steps"})};
            if !(2..=6).contains(&labels.len()) || labels.iter().any(|s|s.trim().is_empty()||s.chars().count()>36||s.chars().any(char::is_control)){
                return json!({"error":"invalid_steps"});
            }
            candidate=labels;
        }
        let index=args["current"].as_u64().unwrap_or_default() as usize;
        if index==0 || index>candidate.len(){return json!({"error":"invalid_current"})}
        self.steps=candidate;
        self.current=index;
        json!({"ok":true,"steps":self.steps,"current":index,"displayOnly":true})
    }
    pub fn label(&self)->Option<String>{
        let current=self.steps.get(self.current.checked_sub(1)?)?;
        Some(format!("{}/{} · {}",self.current,self.steps.len(),current))
    }
}

// Keep one result per original call id even when two reads target the same URL.
pub fn read_group(calls:&[ToolCall])->usize {
    calls.iter().take(3).take_while(|c|c.name=="web_fetch").count()
}

async fn gather<F,Fut>(urls:&[&str],fetch:F)->Vec<String>
where F:Fn(String)->Fut,Fut:std::future::Future<Output=Value>{
    let mut unique=Vec::new();
    let mut order=Vec::new();
    for url in urls{
        let index=unique.iter().position(|u|u==url).unwrap_or_else(||{unique.push(*url);unique.len()-1});
        order.push(index);
    }
    let read=|i:usize| {let unique=&unique;let fetch=&fetch;async move {
        if let Some(url)=unique.get(i){
            let mut v=fetch((*url).to_string()).await;
            // Preserve valid JSON and provenance when the page contains many escapes.
            while v.to_string().chars().count()>agent::MAX_TOOL_OUTPUT_CHARS{
                let Some(text)=v["text"].as_str().filter(|s|!s.is_empty()) else{
                    return json!({"ok":false,"error":"oversize_receipt"}).to_string()
                };
                v["text"]=json!(text.chars().take(text.chars().count()*3/4).collect::<String>());
                v["truncated"]=json!(true);
            }
            v.to_string()
        }else{String::new()}
    }};
    let (a,b,c)=tokio::join!(read(0),read(1),read(2));
    let results=[a,b,c];
    order.into_iter().map(|i|results[i].clone()).collect()
}

pub async fn fetch_group(calls:&[ToolCall])->Vec<String>{
    let urls=calls.iter().map(|c|c.arguments["url"].as_str().unwrap_or_default()).collect::<Vec<_>>();
    gather(&urls,|url|async move{agent::run_web_fetch(&url).await}).await
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn invalid_updates_do_not_discard_the_current_step(){
        let mut p=Plan::default();
        p.update(&json!({"steps":["查资料","核对"],"current":1}));
        assert!(p.update(&json!({"current":3}))["error"].is_string());
        assert_eq!(p.label().unwrap(),"1/2 · 查资料");
        p.update(&json!({"current":2}));
        assert_eq!(p.label().unwrap(),"2/2 · 核对");
    }
    #[tokio::test]
    async fn reads_overlap_deduplicate_and_return_in_order(){
        let barrier=tokio::sync::Barrier::new(2);
        let results=tokio::time::timeout(std::time::Duration::from_secs(2),
            gather(&["a","b","a"],|url|{let b=&barrier;async move{
                b.wait().await;
                json!({"url":url,"text":"\"".repeat(9000)})
            }})).await.unwrap();
        assert_eq!(results[0],results[2]);
        for (i,url) in ["a","b","a"].iter().enumerate(){
            let receipt:Value=serde_json::from_str(&results[i]).unwrap();
            assert_eq!(receipt["url"],*url);
            assert_eq!(receipt["truncated"],true);
            assert!(results[i].len()<=agent::MAX_TOOL_OUTPUT_CHARS);
        }
    }
}
