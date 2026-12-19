use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const MAX_RECALL: usize = 6;
const MAX_CONTEXT_BYTES: usize = 4096;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub content: String,
    pub topic: Option<String>,
    pub source: String,
    pub category: String,
    pub verified: bool,
    pub created_at: u64,
    pub lexical_rank: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    pub ids: Vec<String>,
    // Included once in the prepared prompt. Only a short excerpt is useful to the offline UI.
    #[serde(skip_serializing)]
    pub data: String,
    pub excerpt: Option<String>,
    pub estimated_tokens: usize,
}

// Limit token count and quote each term: user input must never become FTS syntax.
pub fn query_for(text: &str) -> String {
    let mut seen = HashSet::new();
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.chars().count() > 1 || s.chars().all(|c| c.is_numeric()))
        .map(|s| s.chars().take(64).collect::<String>().to_lowercase())
        .filter(|s| !STOP_WORDS.contains(&s.as_str()))
        .filter(|s| seen.insert(s.clone()))
        .take(16)
        .map(|s| format!("\"{s}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

const STOP_WORDS: &[&str] = &[
    "", "de", "en", "le", "la", "les", "une", "un", "des", "est", "et", "je", "que", "quel",
    "quelle", "pour", "mon", "ma", "mes", "du", "sur", "the", "is",
];

fn score(c: &Candidate, now: u64) -> i64 {
    let lexical = c.lexical_rank.map_or(0, |i| 120 - i64::from(i.min(20)) * 4);
    let minutes = now.saturating_sub(c.created_at) / 60_000;
    let recency = 30 - minutes.min(30) as i64;
    let reliability = if c.verified && c.source == "user" {
        40
    } else {
        0
    };
    lexical + recency + reliability
}

pub fn select(mut items: Vec<Candidate>, now: u64, budget: usize) -> Context {
    // At most one byte per estimated token, including JSON punctuation.
    let budget = budget.min(MAX_CONTEXT_BYTES);
    items.sort_by_key(|c| std::cmp::Reverse((score(c, now), c.created_at)));
    let mut data = String::new();
    let mut ids = Vec::new();
    let mut excerpt = None;
    let mut seen = HashSet::new();
    for c in items {
        if ids.len() == MAX_RECALL {
            break;
        }
        if c.content.len() > budget || c.created_at > now {
            continue;
        }
        let normalized = c
            .content
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let key = (c.topic.clone(), normalized);
        if key.1.is_empty() || seen.contains(&key) {
            continue;
        }
        let line = serde_json::json!({
            "source": c.source, "category": c.category, "content": c.content, "topic": c.topic,
            "verified": c.verified && c.source == "user", "time": c.created_at
        })
        .to_string();
        if data.len() + line.len() + 1 > budget {
            continue;
        }
        if ids.is_empty() {
            excerpt = Some(c.content.chars().take(180).collect());
        }
        seen.insert(key);
        data.push_str(&line);
        data.push('\n');
        ids.push(c.id);
    }
    Context {
        ids,
        estimated_tokens: data.len(),
        data,
        excerpt,
    }
}
