//! Passive article data only. Publisher groups come from profile settings, never from a page.
use crate::{companion::State, journal::Visibility, reading::address, Reply};
use reqwest::Url;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};

fn structured(value: &Value, depth: usize) -> Option<(&str, &str)> {
    if depth > 7 {
        return None;
    }
    if let Some(rows) = value.as_array() {
        return rows.iter().take(12).find_map(|v| structured(v, depth + 1));
    }
    if !value.is_object() {
        return None;
    }
    for field in ["articleBody", "content_text", "bodyText"] {
        if let Some(body) = value[field].as_str().filter(|s| !s.trim().is_empty()) {
            let title = value["headline"]
                .as_str()
                .or_else(|| value["title"].as_str())
                .unwrap_or("");
            return Some((title, body));
        }
    }
    for k in [
        "@graph",
        "article",
        "items",
        "props",
        "pageProps",
        "data",
        "post",
        "mainEntity",
    ] {
        if let Some(s) = value.get(k).and_then(|v| structured(v, depth + 1)) {
            return Some(s);
        }
    }
    None
}
pub fn dynamic(raw: &str) -> Option<(String, String)> {
    let decode = |s: &str| {
        let value = serde_json::from_str::<Value>(s).ok()?;
        let (title, body) = structured(&value, 0)?;
        Some((title.to_owned(), body.to_owned()))
    };
    if raw.trim_start().starts_with(['{', '[']) {
        return decode(raw);
    }
    let lower = raw.to_ascii_lowercase();
    let mut pos = 0;
    while let Some(i) = lower[pos..].find("<script") {
        let start = pos + i;
        let a = start + lower[start..].find('>')? + 1;
        let b = a + lower[a..].find("</script>")?;
        pos = b + 9;
        let tag = lower[start..a].replace('\'', "\"");
        if tag.contains("type=\"application/ld+json\"") || tag.contains("type=\"application/json\"")
        {
            if let Some(data) = decode(&raw[a..b]) {
                return Some(data);
            }
        }
    }
    None
}
fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
fn digest(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn fingerprints(s: &str) -> Vec<u64> {
    let normal = norm(s);
    let chars = normal.chars().collect::<Vec<_>>();
    let mut grams = BTreeSet::new();
    for w in chars.windows(6) {
        let id = w.iter().fold(14695981039346656037u64, |v, c| {
            (v ^ (*c as u64)).wrapping_mul(1099511628211)
        });
        grams.insert(id);
    }
    grams.into_iter().take(128).collect()
}
pub fn article(url: &Url, raw: &str, text: &str, title: &str, format: &str) -> Reply {
    if text.chars().count() < 30 {
        return Err("no_article");
    }
    let lower = raw.to_lowercase();
    let derivative = [
        "转载",
        "转自",
        "摘自",
        "原文链接",
        "原文地址",
        "来源：",
        "来源:",
        "搬运",
        "引用自",
        "原载",
        "首发于",
        "内容来自",
        "source:",
        "original_url",
        "canonicalurl",
        "canonical_url",
        "自己的笔记",
        "大肥鱼笔记",
        "repost",
        "syndicat",
        "republished",
        "originally published",
        "isBasedOn",
        "sameAs",
        "source_url",
        "sourceurl",
        "via:",
        "via ",
        "originalurl",
        "reprinted",
        "original source",
        "aka-note",
    ]
    .iter()
    .any(|s| lower.contains(&s.to_lowercase()))
        || lower.split("<link").skip(1).any(|rest| {
            let tag = rest.split('>').next().unwrap_or_default();
            if !tag.contains("canonical") {
                return false;
            }
            let target = tag
                .split_once("href")
                .and_then(|(_, v)| v.trim_start().strip_prefix('='))
                .and_then(|v| {
                    v.trim_start()
                        .trim_start_matches(['\'', '"'])
                        .split(['\'', '"', ' ', '\n', '\t'])
                        .next()
                })
                .and_then(|v| url.join(v).ok());
            target.is_none_or(|t| t.host_str() != url.host_str())
        });
    let hash = digest(&norm(text));
    Ok(
        json!({"ok":true,"url":url.as_str(),"title":title,"article":text,
        "key":format!("read:{}",digest(&format!("{}\0{}",url,hash))),
        "origin":{"format":format,"hash":hash,"grams":fingerprints(text),"derivative":derivative}}),
    )
}
fn site(url: &str) -> Option<String> {
    let u = address(url).ok()?;
    let parts = u
        .domain()?
        .trim_end_matches('.')
        .split('.')
        .rev()
        .collect::<Vec<_>>();
    let count = if parts.first()?.len() == 2 && parts.get(1)?.len() <= 3 {
        3
    } else {
        2
    };
    Some(
        parts
            .get(..count)?
            .iter()
            .rev()
            .copied()
            .collect::<Vec<_>>()
            .join("."),
    )
}
fn independent(a: &Value, b: &Value) -> bool {
    if a["publisher"] == b["publisher"]
        || a["site"] == b["site"]
        || a["origin"]["hash"] == b["origin"]["hash"]
    {
        return false;
    }
    let left = norm(a["note"]["quote"].as_str().unwrap_or(""));
    let right = norm(b["note"]["quote"].as_str().unwrap_or(""));
    if left.contains(&right) || right.contains(&left) {
        return false;
    }
    let grams = |n: &Value| {
        n["origin"]["grams"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .collect::<HashSet<_>>()
    };
    let x = grams(a);
    let y = grams(b);
    let min = x.len().min(y.len());
    min >= 16 && x.intersection(&y).count() * 100 < min * 45
}
fn grounded(n: &Value) -> bool {
    let q = n["note"]["quote"].as_str().unwrap_or("");
    n["corrected"] != true
        && n["origin"]["derivative"] == false
        && n["origin"]["hash"].is_string()
        && n["site"].is_string()
        && n["publisher"].is_string()
        && n["note"]["kind"] == "slang"
        && ["term", "context", "note"].iter().all(|k| {
            n["note"][*k]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty() && q.contains(s))
        })
}
impl State {
    pub fn annotated(&self, v: &Visibility) -> Vec<Value> {
        if !self.config.subscribe {
            return vec![];
        }
        let mut rows = vec![];
        for n in &self.notes {
            let Some(url) = n["url"].as_str() else {
                continue;
            };
            if !self.config.urls.iter().any(|u| u == url) || !v.line(&n.to_string()) {
                continue;
            }
            let mut row = n.clone();
            row["site"] = json!(site(url));
            row["publisher"] = json!(self
                .config
                .publishers
                .iter()
                .filter_map(|p| p.split_once('|'))
                .find_map(|(u, name)| (u.trim() == url).then(|| norm(name))));
            rows.push(row);
        }
        let mut result = vec![];
        for (i, a) in rows.iter().enumerate() {
            let mut out = a.clone();
            let mut peers = vec![];
            let mut conflict = false;
            let n = &a["note"];
            if n["kind"] == "slang" && n["term"].is_string() {
                for (j, b) in rows.iter().enumerate() {
                    if i == j
                        || b["note"]["kind"] != "slang"
                        || b["note"]["term"] != n["term"]
                        || b["note"]["context"] != n["context"]
                    {
                        continue;
                    }
                    if b["note"]["note"] != n["note"] {
                        conflict = true;
                        peers.push(json!({"url":b["url"],"relation":"different"}));
                    } else if grounded(a) && grounded(b) && independent(a, b) {
                        peers.push(json!({"url":b["url"],"relation":"supports"}));
                    }
                }
            }
            out["status"] = json!(if conflict {
                "conflict"
            } else if a["corrected"] == true {
                "corrected"
            } else if !peers.is_empty() {
                "corroborated"
            } else {
                "uncertain"
            });
            out["peers"] = json!(peers.into_iter().take(8).collect::<Vec<_>>());
            if let Some(o) = out["origin"].as_object_mut() {
                o.remove("grams");
            }
            result.push(out);
        }
        result
    }
}
