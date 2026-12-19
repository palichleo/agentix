//! SQLite storage. No model or network code runs inside a transaction.
use assistant_engine::context::Candidate;
use assistant_engine::episode::{Source, Turn};
use assistant_engine::journal::{Event, Journal, Result, note_topic};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use serde::Serialize;
use std::{collections::HashSet, fs, path::Path, time::Duration};
use uuid::Uuid;

const FIELDS: &str = "m.id, m.content, m.category, m.source, m.verified, m.created_at, m.topic";
const VALID: &str =
    "m.session=?1 AND m.created_at<=?2 AND (m.valid_until IS NULL OR m.valid_until>?2)";
const DESCENDANTS: &str = "WITH RECURSIVE affected(id) AS (
    SELECT id FROM memories WHERE session=?1 AND id=?2
    UNION
    SELECT m.id FROM sources s JOIN affected a ON s.original=a.id
    JOIN memories m ON m.id=s.derived WHERE m.session=?1
)";

#[derive(Debug, Serialize)]
pub struct Revision {
    #[serde(flatten)]
    pub memory: Candidate,
    pub supersedes: Option<String>,
}

fn decode(row: &Row<'_>) -> rusqlite::Result<Candidate> {
    Ok(Candidate {
        id: row.get("id")?,
        content: row.get("content")?,
        category: row.get("category")?,
        source: row.get("source")?,
        verified: row.get("verified")?,
        created_at: row.get("created_at")?,
        topic: row.get("topic")?,
        lexical_rank: None,
    })
}

pub struct SqliteJournal(Connection);

#[derive(Debug, Serialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
}

impl SqliteJournal {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let mut db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(3))?;
        db.execute_batch("PRAGMA foreign_keys=ON;")?;
        let version =
            |db: &Connection| db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0));
        match version(&db)? {
            0 | 1 => {
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                // Another process may have migrated while we waited for the lock.
                match version(&tx)? {
                    0 | 1 => tx.execute_batch(include_str!("schema.sql"))?,
                    2 => (),
                    _ => return Err("Version de mémoire non prise en charge".into()),
                }
                tx.commit()?;
            }
            2 => (),
            _ => return Err("Version de mémoire non prise en charge".into()),
        }
        db.execute_batch("PRAGMA journal_mode=WAL;")?;
        db.execute_batch(include_str!("workshop.sql"))?;
        Ok(Self(db))
    }

    pub fn begin_workshop(
        &mut self,
        session: &str,
        task: &str,
        prompt: &str,
        at: u64,
    ) -> Result<()> {
        let tx = self.write(session, at)?;
        tx.execute(
            "INSERT INTO workshop_runs(session,task,prompt,started) VALUES(?,?,?,?)",
            (session, task, prompt, at),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_step(&self, task: &str, position: u64, event: &serde_json::Value) -> Result<()> {
        self.0
            .prepare_cached(
                "INSERT INTO workshop_steps(task,position,payload) VALUES(?,?,?)
             ON CONFLICT(task,position) DO UPDATE SET payload=excluded.payload",
            )?
            .execute((task, position, event.to_string()))?;
        Ok(())
    }

    pub fn visit_workshop(
        &self,
        session: &str,
        at: u64,
        mut send: impl FnMut(serde_json::Value),
    ) -> Result<()> {
        let mut runs = self.0.prepare_cached(
            "SELECT w.task, coalesce(w.prompt,q.content), w.answer IS NOT NULL
             FROM workshop_runs w LEFT JOIN memories q ON q.id=w.question AND q.session=w.session
             LEFT JOIN memories a ON a.id=w.answer AND a.session=w.session
             WHERE w.session=?1 AND w.started<=?2 AND (w.answer IS NULL OR
                 (q.created_at<=?2 AND a.created_at<=?2 AND (q.valid_until IS NULL OR q.valid_until>?2)
                  AND (a.valid_until IS NULL OR a.valid_until>?2)))
             ORDER BY w.started,w.rowid",
        )?;
        let mut steps = self
            .0
            .prepare_cached("SELECT payload FROM workshop_steps WHERE task=? ORDER BY position")?;
        let mut rows = runs.query((session, at))?;
        while let Some(row) = rows.next()? {
            let prompt: String = row.get(1)?;
            let complete: bool = row.get(2)?;
            send(serde_json::json!({"kind":"run","prompt":prompt,"complete":complete}));
            let mut items = steps.query([row.get::<_, String>(0)?])?;
            while let Some(item) = items.next()? {
                send(serde_json::from_str(&item.get::<_, String>(0)?)?);
            }
        }
        Ok(())
    }

    fn write(&mut self, session: &str, at: u64) -> Result<Transaction<'_>> {
        if session.trim().is_empty() {
            return Err("Session vide".into());
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT OR IGNORE INTO sessions(id,created_at) VALUES(?,?)",
            (session, at),
        )?;
        Ok(tx)
    }

    pub fn remember(
        &mut self,
        session: &str,
        key: &str,
        content: &str,
        at: u64,
        category: &str,
    ) -> Result<String> {
        let topic = note_topic(key, content)?;
        let tx = self.write(session, at)?;
        let previous = tx
            .query_row(
                "SELECT id,content,category FROM memories
            WHERE session=? AND topic=? AND valid_until IS NULL",
                (session, &topic),
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        let prior = if let Some((id, old, kind)) = previous {
            if old == content && kind == category {
                tx.commit()?;
                return Ok(id);
            }
            tx.execute(
                &format!(
                    "{DESCENDANTS} UPDATE memories SET valid_until=?3
                WHERE id IN (SELECT id FROM affected) AND valid_until IS NULL"
                ),
                (session, &id, at),
            )?;
            Some(id)
        } else {
            None
        };
        let id = Uuid::new_v4().to_string();
        tx.execute("INSERT INTO memories(id,session,content,category,source,verified,created_at,topic,supersedes)
            VALUES(?,?,?,?,'user',1,?,?,?)", params![id,session,content,category,at,topic,prior])?;
        tx.commit()?;
        Ok(id)
    }

    pub fn forget(&mut self, session: &str, id: &str) -> Result<usize> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let count = tx.execute(
            &format!(
                "{DESCENDANTS} DELETE FROM memories
            WHERE id IN (SELECT id FROM affected)"
            ),
            (session, id),
        )?;
        tx.commit()?;
        Ok(count)
    }

    /// Deletes a whole conversation: memories, events, workshop history and
    /// its session row in one transaction. Other sessions are untouched.
    pub fn delete_session(&mut self, session: &str) -> Result<bool> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists = tx
            .query_row("SELECT 1 FROM sessions WHERE id=?1", [session], |_| {
                Ok(())
            })
            .optional()?
            .is_some();
        if !exists {
            return Ok(false);
        }
        tx.execute(
            "DELETE FROM workshop_steps WHERE task IN
                (SELECT task FROM workshop_runs WHERE session=?1)",
            [session],
        )?;
        tx.execute("DELETE FROM workshop_runs WHERE session=?1", [session])?;
        tx.execute("DELETE FROM events WHERE session=?1", [session])?;
        tx.execute("DELETE FROM memories WHERE session=?1", [session])?;
        tx.execute("DELETE FROM sessions WHERE id=?1", [session])?;
        tx.commit()?;
        Ok(true)
    }

    pub fn timeline(&self, session: &str, at: u64) -> Result<Vec<Revision>> {
        self.revisions(session, at, false)
    }

    pub fn notes(&self, session: &str, at: u64) -> Result<Vec<Revision>> {
        self.revisions(session, at, true)
    }

    fn revisions(&self, session: &str, at: u64, notes: bool) -> Result<Vec<Revision>> {
        let selection = if notes {
            "AND m.verified=1 AND m.topic IS NOT NULL"
        } else {
            ""
        };
        let limit = if notes { -1 } else { 50 };
        let mut stmt = self.0.prepare_cached(&format!(
            "SELECT {FIELDS}, m.supersedes FROM memories m
            WHERE {VALID} {selection} ORDER BY m.created_at DESC, m.rowid DESC LIMIT ?3"
        ))?;
        let rows = stmt.query_map((session, at, limit), |r| {
            Ok(Revision {
                memory: decode(r)?,
                supersedes: r.get("supersedes")?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Titles are derived from valid user input, so forgetting a message also
    /// removes it from navigation. No separate copy of the input is retained.
    pub fn recent(&self, prefix: &str, at: u64) -> Result<Vec<SessionSummary>> {
        let mut stmt = self.0.prepare_cached(
            "WITH inputs AS (
              SELECT session,rowid,created_at,verified,topic,content
              FROM memories WHERE instr(session,?1)=1 AND source='user'
                AND created_at<=?2 AND (valid_until IS NULL OR valid_until>?2)
              UNION ALL
              SELECT session,rowid,started,0,NULL,prompt FROM workshop_runs
              WHERE instr(session,?1)=1 AND answer IS NULL AND started<=?2
            ), visible AS (
              SELECT session, rowid, created_at, verified, topic, content,
                     ROW_NUMBER() OVER (PARTITION BY session ORDER BY verified,created_at,rowid) AS n,
                     MAX(created_at) OVER (PARTITION BY session) AS updated
              FROM inputs
            ) SELECT session,substr(coalesce(topic,content),1,80)
              FROM visible WHERE n=1 ORDER BY updated DESC,rowid DESC LIMIT 50",
        )?;
        let rows = stmt.query_map((prefix, at), |row| {
            Ok(SessionSummary {
                id: row.get(0)?,
                title: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn events(&self, session: &str) -> Result<Vec<Event>> {
        let mut stmt = self.0.prepare_cached(
            "SELECT task,at,type,payload FROM events
            WHERE session=? ORDER BY sequence DESC LIMIT 200",
        )?;
        let mut rows = stmt.query([session])?;
        let mut events = Vec::new();
        while let Some(row) = rows.next()? {
            events.push(Event {
                task_id: row.get(0)?,
                session_id: session.to_owned(),
                at: row.get(1)?,
                kind: row.get(2)?,
                payload: serde_json::from_str(&row.get::<_, String>(3)?)?,
            });
        }
        events.reverse();
        Ok(events)
    }
}

impl Journal for SqliteJournal {
    fn candidates(&mut self, session: &str, query: &str, now: u64) -> Result<Vec<Candidate>> {
        // Both searches must see the same revisions, even with another writer.
        let tx = self.0.transaction()?;
        let mut items = Vec::new();
        if !query.is_empty() {
            let mut stmt = tx.prepare_cached(&format!("SELECT {FIELDS} FROM recall
                JOIN memories m ON m.rowid=recall.rowid
                WHERE recall MATCH ?3 AND {VALID} AND length(CAST(m.content AS BLOB))<=4096
                ORDER BY m.verified DESC, bm25(recall,1.0,2.0), m.created_at DESC, m.rowid DESC LIMIT 20"))?;
            for (i, row) in stmt.query_map((session, now, query), decode)?.enumerate() {
                let mut hit = row?;
                hit.lexical_rank = Some(i as u32);
                items.push(hit);
            }
        }
        {
            let mut stmt = tx.prepare_cached(&format!(
                "SELECT {FIELDS} FROM memories m WHERE {VALID}
                AND m.category IN ('working','episodic') AND m.created_at>=?3
                AND length(CAST(m.content AS BLOB))<=4096
                ORDER BY m.created_at DESC, m.rowid DESC LIMIT 4"
            ))?;
            for row in stmt.query_map((session, now, now.saturating_sub(1_800_000)), decode)? {
                let recent = row?;
                if !items.iter().any(|m| m.id == recent.id) {
                    items.push(recent);
                }
            }
        }
        tx.commit()?;
        Ok(items)
    }

    fn commit(&mut self, events: &[Event], turn: Option<&Turn>) -> Result<()> {
        let first = events.first().ok_or("Transaction vide")?;
        let session = &first.session_id;
        let tx = self.write(session, first.at)?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO events(session,task,at,type,payload) VALUES(?,?,?,?,?)",
            )?;
            for event in events {
                if event.session_id != *session || event.task_id != first.task_id {
                    return Err("Transaction incohérente".into());
                }
                insert.execute(params![
                    session,
                    event.task_id,
                    event.at,
                    event.kind,
                    event.payload.to_string()
                ])?;
            }
        }
        if let Some(turn) = turn {
            store_turn(&tx, session, turn)?;
            // Completed runs share the turn's prompt and deletion lifecycle.
            tx.execute(
                "UPDATE workshop_runs SET prompt=NULL,question=?,answer=? WHERE session=? AND task=?",
                (&turn.question.id, &turn.answer.id, session, &first.task_id),
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn store_turn(tx: &Transaction<'_>, session: &str, turn: &Turn) -> Result<()> {
    if turn.question.source != Source::User
        || turn.answer.source != Source::Assistant
        || turn.question.verified
        || turn.answer.verified
        || turn.answer.created_at < turn.question.created_at
    {
        return Err("Épisode ou provenance invalide".into());
    }
    let mut insert = tx.prepare_cached(
        "INSERT INTO memories(id,session,content,category,source,verified,created_at)
        VALUES(?,?,?,'episodic',?,0,?)",
    )?;
    for (item, role) in [(&turn.question, "user"), (&turn.answer, "assistant")] {
        insert.execute(params![
            item.id,
            session,
            item.content,
            role,
            item.created_at
        ])?;
    }
    let mut link = tx.prepare_cached("INSERT INTO sources(derived,original)
        SELECT ?,id FROM memories WHERE id=? AND session=? AND created_at<=? AND valid_until IS NULL")?;
    let mut seen = HashSet::new();
    for id in std::iter::once(&turn.question.id).chain(&turn.sources) {
        if seen.insert(id)
            && (id == &turn.answer.id
                || link.execute(params![
                    turn.answer.id,
                    id,
                    session,
                    turn.question.created_at
                ])? != 1)
        {
            return Err("Source mémoire invalidée".into());
        }
    }
    Ok(())
}
