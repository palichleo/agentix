use assistant_engine::episode::{Episode, Source, Turn};
use assistant_engine::journal::{Event, Journal, Result};
use assistant_memory::SqliteJournal;
use serde_json::json;
use std::path::Path;

fn journal() -> SqliteJournal {
    SqliteJournal::open(Path::new(":memory:")).unwrap()
}

fn event() -> Event {
    Event {
        session_id: "s".into(),
        task_id: "t".into(),
        kind: "TaskCompleted".into(),
        at: 100,
        payload: json!({"durationMs":1}),
    }
}

fn turn(source: &str, suffix: &str) -> Turn {
    let episode = |role: &str, source, text: &str| Episode {
        id: format!("{role}{suffix}"),
        content: text.into(),
        source,
        category: "episodic",
        verified: false,
        created_at: 100,
        lexical_rank: None,
    };
    Turn {
        question: episode("q", Source::User, "Quel est mon GPU ?"),
        answer: episode("a", Source::Assistant, "Tu as une 4070."),
        sources: vec![source.into()],
    }
}

#[test]
fn workshop_survives_reopen_without_entering_recall_and_follows_forgetting() -> Result<()> {
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut db = SqliteJournal::open(&path)?;
    let source = db.remember("s", "gpu", "4070", 1, "semantic")?;
    db.begin_workshop("s", "t", "demande temporaire", 20)?;
    let mut writer = SqliteJournal::open(&path)?;
    writer.begin_workshop("desktop/other", "u", "brouillon", 21)?;
    let secret = json!({"kind":"reasoning","text":"détailprivé"});
    db.save_step("t", 1, &secret)?;
    writer.save_step("u", 1, &json!({"kind":"workText","text":"autre"}))?;
    writer.commit(&[event()], Some(&turn(&source, "")))?;
    drop(writer);
    drop(db);
    let mut db = SqliteJournal::open(&path)?;
    let mut steps = Vec::new();
    db.visit_workshop("s", 101, |item| steps.push(item))?;
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["complete"], true);
    assert_eq!(steps[0]["prompt"], "Quel est mon GPU ?");
    assert_eq!(steps[1], secret);
    assert!(db.candidates("s", "\"détailprivé\"", 2_000_000)?.is_empty());
    assert_eq!(db.recent("desktop/", 101)?[0].title, "brouillon");
    db.remember("s", "gpu", "3090", 150, "semantic")?;
    db.visit_workshop("s", 151, |_| panic!("réponse invalidée"))?;
    db.forget("s", "q")?;
    db.visit_workshop("s", 101, |_| panic!("historique oublié"))?;
    drop(db);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn accented_recall_obeys_session_snapshot_and_recency() -> Result<()> {
    let mut db = journal();
    let id = db.remember("s", "lieu", "Été à Nancy", 25, "semantic")?;
    db.commit(&[event()], Some(&turn(&id, "")))?;
    assert_eq!(db.candidates("s", "\"ete\"", 50)?[0].id, id);
    assert!(db.candidates("autre", "\"ete\"", 50)?.is_empty());
    assert!(db.candidates("s", "\"ete\"", 24)?.is_empty());
    assert_eq!(db.candidates("s", "", 101)?.len(), 2);
    assert!(db.candidates("s", "", 2_000_000)?.is_empty());
    assert_eq!(db.events("s")?[0].payload, event().payload);
    assert!(!db.timeline("s", 101)?[0].memory.verified);
    Ok(())
}

#[test]
fn revisions_preserve_history_and_invalidate_indirect_answers() -> Result<()> {
    let mut db = journal();
    let id = db.remember("s", " GPU ", "4070", 20, "semantic")?;
    assert_eq!(db.remember("s", "gpu", "4070", 30, "semantic")?, id);
    db.commit(&[event()], Some(&turn(&id, "")))?;
    db.commit(&[event()], Some(&turn("a", "2")))?;
    let new = db.remember("s", "gpu", "3090", 150, "semantic")?;
    let found = db.candidates("s", "\"gpu\"", 2_000_000)?;
    assert_eq!(found[0].id, new);
    assert_eq!(found[0].topic.as_deref(), Some("gpu"));
    assert_eq!(db.timeline("s", 149)?.len(), 5);
    let at = db.timeline("s", 150)?;
    assert_eq!(at[0].supersedes.as_ref(), Some(&id));
    assert_eq!(at.len(), 3);
    assert!(at.iter().all(|r| r.memory.source == "user"));
    assert!(
        db.candidates("s", "\"4070\"", 151)?
            .iter()
            .all(|c| c.id != id)
    );
    assert!(db.remember("s", "gpu", "autre", 149, "semantic").is_err());
    assert_eq!(db.timeline("s", 151)?[0].memory.id, new);
    Ok(())
}

#[test]
fn forgetting_is_recursive_session_scoped_and_never_revives_old_revisions() -> Result<()> {
    let mut db = journal();
    db.remember("s", "GPU", "ancienne", 10, "semantic")?;
    let id = db.remember("s", "GPU", "4070", 20, "semantic")?;
    db.commit(&[event()], Some(&turn(&id, "")))?;
    db.commit(&[event()], Some(&turn("a", "2")))?;
    assert_eq!(db.forget("autre", &id)?, 0);
    assert_eq!(db.forget("s", &id)?, 3);
    let history = db.timeline("s", 101)?;
    assert_eq!(
        history
            .iter()
            .map(|r| r.memory.id.as_str())
            .collect::<Vec<_>>(),
        ["q2", "q"]
    );
    assert!(db.candidates("s", "\"4070\"", 2_000_000)?.is_empty());
    assert!(db.timeline("s", 50)?.is_empty());
    assert_eq!(db.timeline("s", 15)?[0].memory.content, "ancienne");
    Ok(())
}

#[test]
fn deleting_a_session_removes_every_trace_and_preserves_other_sessions() -> Result<()> {
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    {
        let mut db = SqliteJournal::open(&path)?;
        let note = db.remember("desktop/a", "GPU", "4070 secret", 10, "semantic")?;
        db.begin_workshop("desktop/a", "task-a", "brouillon secret", 11)?;
        db.save_step(
            "task-a",
            1,
            &json!({"kind":"reasoning","text":"étape privée"}),
        )?;
        db.commit(
            &[Event {
                session_id: "desktop/a".into(),
                task_id: "t".into(),
                kind: "TaskCompleted".into(),
                at: 12,
                payload: json!({"x":1}),
            }],
            Some(&turn(&note, "")),
        )?;
        db.remember("desktop/b", "lieu", "Lyon", 20, "semantic")?;
        db.begin_workshop("desktop/b", "task-b", "autre brouillon", 21)?;
        assert!(!db.candidates("desktop/a", "\"secret\"", 2_000_000)?.is_empty());
        assert!(db.delete_session("desktop/a")?);
        assert!(!db.delete_session("desktop/a")?);
        assert!(db.timeline("desktop/a", 100)?.is_empty());
        assert!(db.notes("desktop/a", 100)?.is_empty());
        assert!(db.events("desktop/a")?.is_empty());
        assert!(db.candidates("desktop/a", "\"secret\"", 2_000_000)?.is_empty());
        let mut steps = Vec::new();
        db.visit_workshop("desktop/a", 100, |item| steps.push(item))?;
        assert!(steps.is_empty());
        let recent = db.recent("desktop/", 100)?;
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].id, "desktop/b");
        assert_eq!(
            db.candidates("desktop/b", "\"lyon\"", 200)?[0].content,
            "Lyon"
        );
        let mut kept = Vec::new();
        db.visit_workshop("desktop/b", 100, |item| kept.push(item))?;
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0]["prompt"], "autre brouillon");
    }
    let raw = rusqlite::Connection::open(&path)?;
    let sessions: u64 = raw.query_row(
        "SELECT count(*) FROM sessions WHERE id='desktop/a'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(sessions, 0);
    for table in ["memories", "events", "workshop_runs"] {
        let count: u64 = raw.query_row(
            &format!("SELECT count(*) FROM {table} WHERE session='desktop/a'"),
            [],
            |r| r.get(0),
        )?;
        assert_eq!(count, 0, "{table}");
    }
    let steps: u64 = raw.query_row(
        "SELECT count(*) FROM workshop_steps WHERE task='task-a'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(steps, 0);
    raw.execute_batch("INSERT INTO recall(recall) VALUES('integrity-check');")?;
    drop(raw);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn stale_foreign_or_future_sources_roll_back_events_and_turn() -> Result<()> {
    let mut db = journal();
    let stale = db.remember("s", "gpu", "4070", 20, "semantic")?;
    db.remember("s", "gpu", "3090", 90, "semantic")?;
    let foreign = db.remember("other", "gpu", "3050", 20, "semantic")?;
    let future = db.remember("s", "lieu", "Nancy", 110, "semantic")?;
    for id in [stale, foreign, future] {
        let err = db.commit(&[event()], Some(&turn(&id, ""))).unwrap_err();
        assert!(err.to_string().contains("invalidée"));
        assert_eq!(db.timeline("s", 100)?.len(), 1);
        assert!(db.events("s")?.is_empty());
    }
    Ok(())
}

#[test]
fn neither_an_episode_nor_a_broken_batch_can_create_a_verified_note() -> Result<()> {
    let mut db = journal();
    let id = db.remember("s", "GPU", "4070", 20, "semantic")?;
    let mut data = turn(&id, "");
    data.answer.verified = true;
    assert!(db.commit(&[event()], Some(&data)).is_err());
    data.answer.verified = false;
    data.answer.source = Source::User;
    assert!(db.commit(&[event()], Some(&data)).is_err());
    let other = Event {
        session_id: "other".into(),
        ..event()
    };
    assert!(db.commit(&[event(), other], None).is_err());
    assert!(db.commit(&[], None).is_err());
    assert!(db.events("s")?.is_empty());
    assert_eq!(db.timeline("s", 100)?.len(), 1);
    Ok(())
}

#[test]
fn confirmed_note_survives_thirty_similar_questions() -> Result<()> {
    let mut db = journal();
    let id = db.remember(
        "s",
        "projet",
        "Le projet Atlas utilise Rust et TypeScript.",
        10,
        "semantic",
    )?;
    for i in 0..30 {
        let mut data = turn(&id, &i.to_string());
        data.question.content = "Quels langages utilise Atlas ?".into();
        db.commit(&[event()], Some(&data))?;
    }
    let found = db.candidates("s", "\"atlas\" OR \"langages\" OR \"utilise\"", 3_000_000)?;
    assert_eq!(found[0].id, id);
    assert_eq!(found.len(), 20);
    assert_eq!(found[19].lexical_rank, Some(19));
    assert_eq!(db.timeline("s", 3_000_000)?.len(), 50);
    Ok(())
}

#[test]
fn note_limits_count_utf8_bytes_and_failed_revisions_leave_no_gap() -> Result<()> {
    let mut db = journal();
    let id = db.remember("s", "clé", &"é".repeat(2048), 10, "procedural")?;
    assert!(
        db.remember("s", "clé", &"é".repeat(2049), 11, "procedural")
            .is_err()
    );
    assert!(
        db.remember("s", &"é".repeat(65), "test", 12, "semantic")
            .is_err()
    );
    assert!(db.remember("s", "clé", "   ", 13, "semantic").is_err());
    assert!(db.remember("s", "clé", "non", 14, "unknown").is_err());
    assert_eq!(db.timeline("s", 15)?[0].memory.id, id);
    Ok(())
}
