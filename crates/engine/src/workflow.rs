//! Task transitions and persistence. The host only runs the selected agent.
use crate::journal::{Event, Journal, Result};
use crate::registry::Registry;
use crate::tasks::{Engine, Job, ThinkingMode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    input_tokens: u64,
    output_tokens: u64,
    first_text_ms: Option<u64>,
    output_tokens_per_second: Option<f64>,
}

#[derive(Serialize)]
pub struct Prepared {
    pub job: Job,
    pub events: Vec<Event>,
}

enum Phase {
    Queued { input: String, allow_code: bool },
    Preparing,
    Running,
    Finalizing,
}

struct Run {
    session: String,
    started: Instant,
    phase: Phase,
}

impl Run {
    fn event(&self, id: &str, at: u64, kind: &str, payload: Value) -> Event {
        Event {
            session_id: self.session.clone(),
            task_id: id.to_owned(),
            kind: kind.to_owned(),
            at,
            payload,
        }
    }

    fn elapsed(&self) -> u128 {
        self.started.elapsed().as_millis()
    }
}

pub struct Workflow<J> {
    pub journal: J,
    engine: Engine,
    runs: HashMap<String, Run>,
}

impl<J: Journal> Workflow<J> {
    pub fn new(journal: J) -> Self {
        Self {
            journal,
            engine: Engine::default(),
            runs: HashMap::new(),
        }
    }

    pub fn registry(&mut self) -> &mut Registry {
        &mut self.engine.registry
    }

    pub fn create(
        &mut self,
        id: String,
        session: String,
        input: String,
        allow_code: bool,
        at: u64,
    ) -> Result<Vec<Event>> {
        if id.is_empty() || self.runs.contains_key(&id) || session.trim().is_empty() {
            return Err("Session ou identifiant de tâche invalide".into());
        }
        let bytes = input.len();
        let run = Run {
            session,
            started: Instant::now(),
            phase: Phase::Queued { input, allow_code },
        };
        let events = vec![
            run.event(&id, at, "UserMessageReceived", json!({"bytes": bytes})),
            run.event(&id, at, "TaskCreated", json!({})),
        ];
        self.journal.commit(&events, None)?;
        self.runs.insert(id, run);
        Ok(events)
    }

    pub fn prepare(
        &mut self,
        id: &str,
        persona: &str,
        now: u64,
        thinking: ThinkingMode,
    ) -> Result<Prepared> {
        let run = self.runs.get_mut(id).ok_or("Tâche absente ou terminée")?;
        let Phase::Queued { input, allow_code } = &mut run.phase else {
            return Err("Tâche déjà préparée".into());
        };
        let input = std::mem::take(input);
        let allow_code = *allow_code;
        run.phase = Phase::Preparing;
        let plan = self.engine.begin(id.to_owned(), input, allow_code)?;
        let candidates = self.journal.candidates(&run.session, &plan.query, now)?;
        let job = self
            .engine
            .dispatch(id, candidates, now, persona, thinking)?;
        let events = vec![
            run.event(id, now, "IntentDetected", json!({"intent": job.agent})),
            run.event(
                id,
                now,
                "TaskStarted",
                json!({"agent": job.agent,"model": job.model.id}),
            ),
            run.event(
                id,
                now,
                "MemoryRetrieved",
                json!({
                    "ids": job.context.ids,"estimatedTokens": job.context.estimated_tokens
                }),
            ),
        ];
        self.journal.commit(&events, None)?;
        run.phase = Phase::Running;
        Ok(Prepared { job, events })
    }

    fn running(&self, id: &str) -> Result<&Run> {
        self.runs
            .get(id)
            .filter(|r| matches!(r.phase, Phase::Running))
            .ok_or_else(|| "Tâche non déléguée ou terminée".into())
    }

    pub fn progress(&mut self, id: &str, stage: String, at: u64) -> Result<Vec<Event>> {
        let events =
            vec![
                self.running(id)?
                    .event(id, at, "TaskProgressUpdated", json!({"stage":stage})),
            ];
        self.journal.commit(&events, None)?;
        Ok(events)
    }

    // Journaling only. The host decides the outcome, never the engine.
    pub fn permission(
        &mut self,
        id: &str,
        tool: String,
        permission: String,
        at: u64,
    ) -> Result<Vec<Event>> {
        let events = vec![self.running(id)?.event(
            id,
            at,
            "PermissionRequested",
            json!({"tool": tool, "permission": permission}),
        )];
        self.journal.commit(&events, None)?;
        Ok(events)
    }

    pub fn complete(
        &mut self,
        id: &str,
        text: String,
        usage: Option<Usage>,
        at: u64,
    ) -> Result<Vec<Event>> {
        let run = self.running(id)?;
        let mut payload = json!({"durationMs":run.elapsed()});
        if let Some(usage) = usage {
            payload["inputTokens"] = json!(usage.input_tokens);
            payload["outputTokens"] = json!(usage.output_tokens);
            if let Some(ms) = usage.first_text_ms {
                payload["firstTextMs"] = json!(ms);
            }
            if let Some(rate) = usage.output_tokens_per_second.filter(|rate| *rate > 0.0) {
                payload["outputTokensPerSecond"] = json!(rate);
            }
        }
        let completed = run.event(id, at, "TaskCompleted", payload);
        let turn = self.engine.finish(id, text, at)?;
        let run = self.runs.get_mut(id).ok_or("Tâche absente ou terminée")?;
        run.phase = Phase::Finalizing;
        let updated = run.event(
            id,
            at,
            "MemoryUpdated",
            json!({
                "ids":[turn.question.id,turn.answer.id]
            }),
        );
        let events = vec![updated, completed];
        // Keep the run until the database confirms the answer and all its sources.
        self.journal.commit(&events, Some(&turn))?;
        self.runs.remove(id);
        Ok(events)
    }

    pub fn terminate(&mut self, id: &str, failure: Option<String>, at: u64) -> Result<Vec<Event>> {
        let run = self.runs.remove(id).ok_or("Tâche absente ou terminée")?;
        self.engine.release(id);
        let event = match failure {
            Some(reason) => run.event(
                id,
                at,
                "TaskFailed",
                json!({"durationMs":run.elapsed(),"reason": reason}),
            ),
            None => run.event(id, at, "TaskCancelled", json!({"durationMs":run.elapsed()})),
        };
        self.journal.commit(std::slice::from_ref(&event), None)?;
        Ok(vec![event])
    }
}
