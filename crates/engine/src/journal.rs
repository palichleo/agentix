use crate::{context::Candidate, episode::Turn};
use serde::Serialize;
use serde_json::Value;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub session_id: String,
    pub task_id: String,
    pub at: u64,
    #[serde(rename = "type")]
    pub kind: String,
    pub payload: Value,
}

// The planner can recall candidates and record episodes, never confirm a fact.
pub trait Journal {
    fn candidates(&mut self, session: &str, query: &str, now: u64) -> Result<Vec<Candidate>>;
    fn commit(&mut self, events: &[Event], turn: Option<&Turn>) -> Result<()>;
}

pub fn note_topic(key: &str, content: &str) -> Result<String> {
    let topic = key.trim().to_lowercase();
    if topic.is_empty() || topic.len() > 128 || content.trim().is_empty() || content.len() > 4096 {
        return Err("Note vide ou trop longue".into());
    }
    Ok(topic)
}
