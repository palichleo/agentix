use serde::Serialize;

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    User,
    Assistant,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub id: String,
    pub source: Source,
    pub content: String,
    pub category: &'static str,
    pub verified: bool,
    pub created_at: u64,
    pub lexical_rank: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct Turn {
    pub question: Episode,
    pub answer: Episode,
    pub sources: Vec<String>,
}

impl Turn {
    // IDs encode provenance. Neither the provider nor a retrieved message supplies them.
    pub(crate) fn new(
        task_id: &str,
        question: String,
        answer: String,
        sources: Vec<String>,
        started: u64,
        finished: u64,
    ) -> Self {
        let episode = |role: &str, source, content, created_at| Episode {
            id: format!("{task_id}.{role}"),
            source,
            content,
            category: "episodic",
            verified: false,
            created_at,
            lexical_rank: None,
        };
        Self {
            question: episode("user", Source::User, question, started),
            answer: episode(
                "assistant",
                Source::Assistant,
                answer,
                finished.max(started),
            ),
            sources,
        }
    }
}
