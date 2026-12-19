use super::Draft;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, OnceLock},
};

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: u64,
    path: String,
    text: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Memory {
    entries: VecDeque<Entry>,
    serial: u64,
    #[serde(skip)]
    index: Arc<OnceLock<BTreeMap<String, (String, String)>>>,
    #[serde(skip)]
    terms: Vec<String>,
}

fn extract(text: &str, terms: &[String]) -> String {
    let lines: Vec<_> = text.lines().collect();
    let mut ranked = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let lower = line.to_lowercase();
        let score = terms
            .iter()
            .filter(|term| lower.contains(term.as_str()))
            .count();
        if score > 0 {
            ranked.push((std::cmp::Reverse(score), i));
        }
    }
    ranked.sort();
    let mut selected = BTreeSet::new();
    for (_, i) in ranked.into_iter().take(10) {
        selected.extend(i.saturating_sub(2)..(i + 3).min(lines.len()));
    }
    if selected.is_empty() {
        selected.extend(0..lines.len().min(6));
    }
    let mut out = String::new();
    for i in selected {
        let line = lines[i];
        if out.len() + line.len() > 4200 {
            continue;
        }
        out.push_str(&format!("{} | {}\n", i + 1, line));
    }
    out
}

impl Draft {
    pub(super) fn schedule_index(&mut self, prompt: &str) {
        let terms: Vec<_> = prompt
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
            .filter(|t| {
                t.len() >= 4
                    && !matches!(
                        *t,
                        "dans"
                            | "pour"
                            | "avec"
                            | "avant"
                            | "après"
                            | "apps"
                            | "view"
                            | "fichier"
                            | "ligne"
                            | "texte"
                            | "style"
                            | "html"
                            | "read_file"
                    )
            })
            .take(48)
            .map(String::from)
            .collect();
        let memory = &mut self.tracker.memory;
        memory.terms = terms.clone();
        let index = Arc::new(OnceLock::new());
        memory.index = index.clone();
        let files: Vec<_> = self
            .files
            .iter()
            .filter(|(_, t)| t.len() > 6000)
            .map(|(p, t)| (p.clone(), t.clone()))
            .collect();
        let _ = std::thread::Builder::new()
            .name("atelier-index".into())
            .spawn(move || {
                let mut map = BTreeMap::new();
                for (p, t) in files {
                    if Arc::strong_count(&index) == 1 {
                        return;
                    }
                    let summary = extract(&t, &terms);
                    map.insert(p, (t, summary));
                }
                let _ = index.set(map);
            });
    }

    pub(super) fn compress_read(&mut self, path: &str, text: &str) -> String {
        let mem = &mut self.tracker.memory;
        let prior = mem
            .entries
            .iter()
            .find(|e| e.path == path && e.text == text);
        if let Some(e) = prior {
            return format!(
                "Inchangé · {path} · restore_read ref={} pour le texte exact.",
                e.id
            );
        }
        mem.serial += 1;
        let id = mem.serial;
        while mem.entries.iter().map(|e| e.text.len()).sum::<usize>() + text.len() > 2 * 1024 * 1024
            || mem.entries.len() >= 64
        {
            mem.entries.pop_front();
        }
        mem.entries.push_back(Entry {
            id,
            path: path.into(),
            text: text.into(),
        });
        if text.len() <= 6000 {
            return text.into();
        }
        let excerpt = mem
            .index
            .get()
            .and_then(|m| m.get(path))
            .filter(|(old, _)| old == text)
            .map(|(_, excerpt)| excerpt.clone())
            .unwrap_or_else(|| extract(text, &mem.terms));
        format!(
            "Extraits ciblés · {path} · restore_read ref={id} pour le fichier complet. Les numéros ne font pas partie du code.\n{excerpt}"
        )
    }

    pub(super) fn reference_path(&self, id: &str) -> Option<String> {
        let id = id.parse::<u64>().ok()?;
        self.tracker
            .memory
            .entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.path.clone())
    }

    pub(super) fn recall(&self, id: &str) -> crate::Result<serde_json::Value> {
        let id = id.parse::<u64>()?;
        let e = self
            .tracker
            .memory
            .entries
            .iter()
            .find(|e| e.id == id)
            .ok_or("Lecture expirée, utilise read_lines")?;
        if self.files.get(&e.path) == Some(&e.text) {
            Ok(serde_json::json!(e.text))
        } else {
            Ok(serde_json::json!({"archive":e.text,"path":e.path,"obsolete":true}))
        }
    }

    pub(super) fn recall_note(&self) -> String {
        let mut out = String::new();
        let m = &self.tracker.memory;
        for e in m
            .entries
            .iter()
            .rev()
            .filter(|e| self.files.get(&e.path) == Some(&e.text))
            .take(5)
        {
            out.push_str(&format!("{} · restore_read ref={}\n", e.path, e.id));
            if out.len() < 500
                && let Some((_, excerpt)) = m
                    .index
                    .get()
                    .and_then(|map| map.get(&e.path))
                    .filter(|(text, _)| text == &e.text)
            {
                out.push_str(&excerpt[..excerpt.floor_char_boundary(320)]);
                out.push('\n');
            }
        }
        out
    }
}
