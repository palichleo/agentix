use crate::Result;
use assistant_memory::SqliteJournal;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Activity(RefCell<Option<Recording>>);

struct Recording {
    task: String,
    position: u64,
    pending: Value,
    saved: Instant,
}

impl Recording {
    fn flush(&mut self, db: &SqliteJournal) -> Result<()> {
        if !self.pending.is_null() {
            db.save_step(&self.task, self.position, &self.pending)?;
            self.saved = Instant::now();
        }
        Ok(())
    }

    fn record(&mut self, db: &SqliteJournal, event: &Value) -> Result<()> {
        let kind = event["kind"].as_str().unwrap_or_default();
        if self.pending["kind"] == kind && matches!(kind, "reasoning" | "workText" | "writing") {
            // Text arrives in deltas, writing previews replace the preceding snapshot.
            if kind == "writing" {
                self.pending = event.clone();
            } else if let Value::String(text) = &mut self.pending["text"] {
                text.push_str(event["text"].as_str().unwrap_or_default());
            }
            if self.saved.elapsed() >= Duration::from_millis(500) {
                self.flush(db)?;
            }
        } else {
            self.flush(db)?;
            self.position += 1;
            if matches!(kind, "reasoning" | "workText" | "writing") {
                self.pending = event.clone();
                self.flush(db)?;
            } else {
                self.pending = Value::Null;
                db.save_step(&self.task, self.position, event)?;
            }
        }
        Ok(())
    }
}

impl Activity {
    pub fn begin(&mut self, task: String) {
        *self.0.get_mut() = Some(Recording {
            task,
            position: 0,
            pending: Value::Null,
            saved: Instant::now(),
        });
    }

    pub fn publish(&self, db: &SqliteJournal, emit: &impl Fn(Value), event: Value) {
        let mut active = self.0.borrow_mut();
        if let Some(recording) = active.as_mut()
            && let Err(error) = recording.record(db, &event)
        {
            *active = None;
            emit(json!({"kind":"error","text":format!("Historique Atelier incomplet · {error}")}));
        }
        emit(event);
    }

    pub fn finish(&mut self, db: &SqliteJournal, emit: &impl Fn(Value)) {
        if let Some(mut recording) = self.0.get_mut().take()
            && let Err(error) = recording.flush(db)
        {
            emit(
                json!({"kind":"error","text":format!("Sauvegarde de l’activité impossible · {error}")}),
            );
        }
    }
}
