use assistant_memory::SqliteJournal;
use std::path::Path;

#[test]
fn older_notes_remain_available_after_fifty_entries() {
    let mut db = SqliteJournal::open(Path::new(":memory:")).unwrap();
    for i in 0..55 {
        db.remember(
            "desktop/test",
            &format!("note-{i}"),
            "valeur",
            i,
            "semantic",
        )
        .unwrap();
    }
    assert_eq!(db.timeline("desktop/test", 55).unwrap().len(), 50);
    assert_eq!(db.notes("desktop/test", 55).unwrap().len(), 55);
}

#[test]
fn recent_titles_follow_the_visible_revision_and_session_scope() {
    let mut db = SqliteJournal::open(Path::new(":memory:")).unwrap();
    db.remember("desktop/a", "langue", "Français", 1, "semantic")
        .unwrap();
    db.remember("desktop/b", "préférences", "Thé", 2, "semantic")
        .unwrap();
    let id = db
        .remember("desktop/a", "langue", "Allemand", 3, "semantic")
        .unwrap();
    db.remember("other", "privé", "Test", 4, "semantic")
        .unwrap();
    let before = db.recent("desktop/", 2).unwrap();
    assert_eq!(before.len(), 2);
    assert_eq!(before[0].id, "desktop/b");
    let after = db.recent("desktop/", 4).unwrap();
    assert_eq!(after[0].id, "desktop/a");
    assert_eq!(after[0].title, "langue");
    db.forget("desktop/a", &id).unwrap();
    assert_eq!(db.recent("desktop/", 4).unwrap().len(), 1);
}
