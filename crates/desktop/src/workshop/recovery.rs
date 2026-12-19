use super::{Draft, Tree, linked, storage};
use crate::{Model, Result};
use assistant_engine::tasks::ThinkingMode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    path::Path,
};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Context {
    groups: Vec<usize>,
    fixed: usize,
    room: usize,
    used: usize,
    force: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Tracker {
    #[serde(default)]
    pub(super) memory: super::context_memory::Memory,
    pub session: String,
    pub model: Option<Model>,
    pub prompt: String,
    #[serde(default)]
    image: Option<String>,
    pub interrupted: bool,
    recent: VecDeque<String>,
    #[serde(default)]
    signatures: VecDeque<u64>,
    #[serde(default)]
    warnings: usize,
    #[serde(default)]
    failures: usize,
    #[serde(default)]
    reads: VecDeque<String>,
    #[serde(default)]
    exploration: usize,
    #[serde(default)]
    pub(super) supervision: super::supervision::Supervision,
    #[serde(skip)]
    thinking: ThinkingMode,
    #[serde(skip)]
    stamp: Option<String>,
}

const FAILURE_BURST: usize = 8;
const REPEATED_READ: usize = 4;
const READ_WINDOW: usize = 24;

#[derive(Serialize, Deserialize)]
struct Save {
    stamp: String,
    base: Tree,
    changes: std::collections::BTreeMap<String, Option<String>>,
    tracker: Tracker,
    revision: String,
}

fn locked<T>(root: &Path, action: impl FnOnce(&Path, Option<Save>) -> Result<T>) -> Result<T> {
    let dir = storage(root)?;
    let path = dir.join("brouillon.json");
    let guard = dir.join("brouillon.lock");
    for file in [&path, &guard] {
        if let Ok(meta) = fs::symlink_metadata(file)
            && (linked(&meta) || !meta.is_file() || meta.len() > 104_857_600)
        {
            return Err("Sauvegarde de l’atelier invalide".into());
        }
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(guard)?;
    file.try_lock()
        .map_err(|e| format!("Verrou de sauvegarde indisponible · {e}"))?;
    let previous = if path.try_exists()? {
        Some(serde_json::from_slice(&fs::read(&path)?)?)
    } else {
        None
    };
    action(&path, previous)
}

impl Draft {
    fn adaptive(&self) -> bool {
        !cfg!(test) || std::env::var_os("BENCH_RAW_READS").is_none()
    }

    pub fn begin(&mut self, session: &str, model: Model, prompt: &str) {
        let resume = self.tracker.interrupted
            && self.tracker.session == session
            && self.tracker.model == Some(model)
            && self.tracker.prompt == prompt;
        if !self.tracker.prompt.is_empty() && self.tracker.prompt != prompt {
            self.record("Demande précédente", &self.tracker.prompt.clone(), false);
        }
        if self.adaptive() {
            self.schedule_index(prompt);
        }
        self.tracker.session = session.to_owned();
        self.tracker.model = Some(model);
        self.tracker.prompt = prompt.to_owned();
        self.tracker.interrupted = true;
        self.tracker.supervision.restart(resume);
        if !resume {
            self.tracker.signatures.clear();
            self.tracker.warnings = 0;
            self.tracker.failures = 0;
            self.tracker.reads.clear();
            self.tracker.exploration = 0;
        }
    }

    pub fn set_thinking(&mut self, mode: ThinkingMode) {
        self.tracker.thinking = mode;
        // A manual resume may need further tools after an exhausted run.
        if self.tracker.exploration >= 2 * self.read_interval() {
            self.tracker.exploration = self.read_interval();
        }
    }

    pub fn attach(&mut self, image: Option<String>) {
        self.tracker.image = image;
    }
    pub fn image(&self) -> Option<String> {
        self.tracker.image.clone()
    }

    pub fn prompt(&self) -> Option<&str> {
        self.tracker.interrupted.then_some(&self.tracker.prompt)
    }

    pub fn finish(&mut self, root: &Path) -> Result<()> {
        self.tracker.interrupted = false;
        self.tracker.image = None;
        if self.changes().is_empty() {
            self.clear_save(root)
        } else {
            self.save(root)
        }
    }

    pub fn save(&mut self, root: &Path) -> Result<()> {
        locked(root, |path, previous| {
            if previous.as_ref().map(|s| s.stamp.as_str()) != self.tracker.stamp.as_deref() {
                return Err("Brouillon modifié dans une autre fenêtre. Sauvegarde annulée.".into());
            }
            let stamp = Uuid::new_v4();
            let saved = Save {
                stamp: stamp.to_string(),
                base: self.base.clone(),
                tracker: self.tracker.clone(),
                revision: self.revision.clone(),
                changes: self
                    .changes()
                    .into_iter()
                    .map(|p| (p.to_owned(), self.files.get(p).cloned()))
                    .collect(),
            };
            let temp = path.with_file_name(format!("{stamp}.tmp"));
            let write = || -> Result<()> {
                let mut file = fs::File::create_new(&temp)?;
                file.write_all(&serde_json::to_vec(&saved)?)?;
                file.sync_all()?;
                drop(file);
                fs::rename(&temp, path)?;
                Ok(())
            };
            if let Err(e) = write() {
                let _ = fs::remove_file(temp);
                return Err(e);
            }
            self.tracker.stamp = Some(stamp.to_string());
            Ok(())
        })
    }

    pub fn clear_save(&self, root: &Path) -> Result<()> {
        self.settle(root, || Ok(()))
    }

    pub fn install(&self, root: &Path) -> Result<()> {
        self.settle(root, || Ok(()))
    }

    fn settle(&self, root: &Path, action: impl FnOnce() -> Result<()>) -> Result<()> {
        if self.tracker.stamp.is_none() {
            return action();
        }
        locked(root, |path, previous| {
            if previous.as_ref().map(|s| s.stamp.as_str()) != self.tracker.stamp.as_deref() {
                return Err("Cette sauvegarde a changé dans une autre fenêtre.".into());
            }
            action()?;
            fs::remove_file(path)?;
            Ok(())
        })
    }

    pub fn restore(root: &Path) -> Result<Option<(Self, String, Model)>> {
        if !root.join("data/atelier/brouillon.json").try_exists()? {
            return Ok(None);
        }
        locked(root, |_, saved| {
            let Some(saved) = saved else { return Ok(None) };
            let mut draft = Self::open(root)?;
            let changed = draft.base != saved.base;
            if changed && (!saved.tracker.interrupted || !saved.changes.is_empty()) {
                return Err("Sources modifiées depuis la sauvegarde. Brouillon conservé dans data/atelier/brouillon.json.".into());
            }
            let tracker = saved.tracker;
            let model = tracker.model.ok_or("Profil de reprise absent")?;
            if !model.supports_workshop()
                || tracker
                    .session
                    .strip_prefix("desktop/")
                    .is_none_or(|id| Uuid::parse_str(id).is_err())
                || tracker.prompt.trim().is_empty()
                || tracker.prompt.len() > model.message_bytes()
                || Uuid::parse_str(&saved.revision).is_err()
            {
                return Err("Reprise invalide".into());
            }
            if changed {
                // No edits to replay. Old reads and their references are now stale.
                draft.begin(&tracker.session, model, &tracker.prompt);
                draft.attach(tracker.image);
                draft.tracker.stamp = Some(saved.stamp);
                return Ok(Some((draft, tracker.session, model)));
            }
            for (path, content) in saved
                .changes
                .iter()
                .filter(|(_, v)| v.is_none())
                .chain(saved.changes.iter().filter(|(_, v)| v.is_some()))
            {
                let request = if let Some(content) = content {
                    json!({"tool":"write_file","args":{"path":path,"content":content}})
                } else {
                    json!({"tool":"delete_file","args":{"path":path}})
                };
                draft.call(request)?;
            }
            let session = tracker.session.clone();
            draft.revision = saved.revision;
            draft.tracker = tracker;
            draft.tracker.stamp = Some(saved.stamp);
            Ok(Some((draft, session, model)))
        })
    }

    pub fn context(&self, ctx: Context) -> Result<Value> {
        // Tokenized groups plus a reserve for chat framing and the journal.
        let image_tokens = if self.tracker.image.is_some() {
            1536
        } else {
            0
        };
        let budget = ctx
            .room
            .min(16_777_216)
            .saturating_sub(ctx.fixed.saturating_add(2048 + image_tokens));
        if budget < 512 {
            return Err("Demande trop longue pour le contexte disponible".into());
        }
        let total = ctx.groups.iter().fold(0usize, |a, n| a.saturating_add(*n));
        let compact =
            ctx.force || total > budget * 8 / 10 || ctx.used > ctx.room.saturating_mul(8) / 10;
        let finish = self.tracker.exploration >= 2 * self.read_interval()
            || self.tracker.supervision.exhausted();
        let direct = finish || self.tracker.exploration >= self.read_interval();
        let mut checkpoint = self.tracker.supervision.checkpoint();
        let changes = self.changes();
        if !checkpoint.is_empty() || !changes.is_empty() {
            checkpoint.push_str(&format!(
                "Différences actuelles · {} fichier(s) · {}\n",
                changes.len(),
                changes
                    .iter()
                    .take(5)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let allowance = (budget / 4).min(4096);
        checkpoint.truncate(checkpoint.floor_char_boundary(allowance.min(1024)));
        if !compact && !ctx.groups.is_empty() {
            return Ok(json!({"drop":0,"summary":checkpoint,"finish":finish,"direct":direct}));
        }
        let mut summary = checkpoint;
        if !self.tracker.recent.is_empty() || !changes.is_empty() {
            let note = self.recall_note();
            let max_note = (allowance / 4).min(allowance.saturating_sub(summary.len()));
            summary.push_str(&note[..note.floor_char_boundary(max_note)]);
            for item in self.tracker.recent.iter().rev() {
                if super::supervision::fake_call(item) {
                    continue;
                }
                let left = allowance.saturating_sub(summary.len() + 1);
                if left == 0 {
                    break;
                }
                summary.push_str(&item[..item.floor_char_boundary(left)]);
                summary.push('\n');
            }
        }
        let mut remaining = if ctx.force {
            total.min(budget) / 3
        } else {
            (budget / 2).max(ctx.groups.last().copied().unwrap_or(0).min(budget * 3 / 4))
        };
        let mut drop = ctx.groups.len();
        for size in ctx.groups.iter().rev() {
            if *size > remaining {
                break;
            }
            remaining -= size;
            drop -= 1;
        }
        Ok(json!({"drop":drop,"summary":summary,"finish":finish,"direct":direct}))
    }

    pub(super) fn record(&mut self, title: &str, detail: &str, failed: bool) {
        while self.tracker.recent.len() >= 24 {
            self.tracker.recent.pop_front();
        }
        let status = if failed { "Erreur" } else { "Résultat" };
        self.tracker.recent.push_back(format!(
            "{title} · {status} · {}",
            detail.chars().take(180).collect::<String>()
        ));
    }

    pub fn guarded_call(&mut self, request: Value, emit: &impl Fn(Value)) -> Result<Value> {
        let tool = request["tool"].as_str().unwrap_or_default();
        if self.tracker.exploration >= 2 * self.read_interval()
            && !matches!(tool, "write_file" | "replace_text" | "delete_file")
        {
            return Ok(
                json!({"warning":"Limite de lecture atteinte. Utilise les résultats disponibles."}),
            );
        }
        let mut result = self.activity(request.clone(), emit);
        if self.adaptive()
            && request["tool"] == "read_file"
            && let Some(text) = result.as_str()
            && let Some(path) = request["args"]["path"].as_str()
        {
            let compressed = self.compress_read(path, text);
            if compressed != text {
                self.record("Lecture indexée", &compressed, false);
            }
            result = json!(compressed);
        }
        if tool == "search_code"
            && let Some(hits) = result.as_array_mut()
        {
            for hit in hits {
                if hit["text"]
                    .as_str()
                    .is_some_and(super::supervision::fake_call)
                {
                    hit["text"] = json!(
                        "Exemple d’appel dans les sources. Consulter cette ligne avec read_lines si nécessaire."
                    );
                }
            }
        }
        let failed = result.get("error").is_some();
        if failed {
            self.tracker.failures += 1;
        } else {
            self.tracker.failures = 0;
        }
        if !failed
            && matches!(tool, "write_file" | "replace_text" | "delete_file")
            && result["unchanged"] != true
        {
            self.tracker.reads.clear();
            self.tracker.exploration = 0;
            let path = request["args"]["path"].as_str().unwrap_or_default();
            self.tracker.supervision.edited(
                path,
                self.tracker
                    .recent
                    .back()
                    .map(String::as_str)
                    .unwrap_or_default(),
            );
        } else if !failed {
            self.tracker.exploration = self.tracker.exploration.saturating_add(1);
        } else {
            self.tracker
                .supervision
                .failed(tool, result["error"].as_str().unwrap_or_default());
        }
        let mut repeated_read = false;
        if !failed && matches!(tool, "read_file" | "read_lines" | "restore_read") {
            let key = match tool {
                "restore_read" => request["args"]["ref"]
                    .as_str()
                    .and_then(|id| self.reference_path(id)),
                "read_lines" => request["args"]["path"].as_str().map(|path| {
                    format!(
                        "{path}#{}",
                        request["args"]["start"].as_str().unwrap_or_default()
                    )
                }),
                _ => request["args"]["path"].as_str().map(str::to_owned),
            };
            if let Some(key) = key {
                let reads = &mut self.tracker.reads;
                reads.push_back(key.clone());
                while reads.len() > READ_WINDOW {
                    reads.pop_front();
                }
                repeated_read = reads.iter().filter(|item| **item == key).count() >= REPEATED_READ;
            }
        }
        let mut hash = DefaultHasher::new();
        request.to_string().hash(&mut hash);
        for path in self.changes() {
            path.hash(&mut hash);
            self.files.get(path).hash(&mut hash);
        }
        let log = &mut self.tracker.signatures;
        log.push_back(hash.finish());
        if log.len() > 32 {
            log.pop_front();
        }
        let items = log.make_contiguous();
        let repeated = (1..=8).any(|n| {
            items.len() >= 3 * n
                && items
                    .iter()
                    .rev()
                    .take(2 * n)
                    .eq(items.iter().rev().skip(n).take(2 * n))
        });
        let burst = self.tracker.failures >= FAILURE_BURST;
        if repeated || repeated_read || burst {
            self.tracker.warnings += 1;
            let text = if burst {
                "Échecs répétés sans progrès. Vérifie les arguments ou change de stratégie."
            } else if repeated_read {
                "Relecture répétée sans progrès. Utilise le résultat déjà obtenu ou cherche une autre piste."
            } else {
                "Boucle sans progrès. Change de stratégie, utilise une recherche ciblée ou termine avec le blocage."
            };
            self.record("Boucle détectée", text, true);
            emit(json!({"kind":"tool","title":"Boucle détectée"}));
            emit(json!({"kind":"toolResult","detail":text,"failed":true}));
            if self.tracker.warnings >= 3 {
                return Err(
                    "Boucle persistante sans progrès. Reprends le brouillon ou précise ta demande."
                        .into(),
                );
            }
            return Ok(json!({"warning":text,"result":result}));
        }
        self.tracker.warnings = 0;
        // Distinct successful searches can also delay action. Keep the result and
        // allow a read-only conclusion, without treating this as a failed tool.
        let interval = self.read_interval();
        let reads = self.tracker.exploration;
        if !failed && reads > 0 && reads.is_multiple_of(interval) {
            let warning = format!(
                "{reads} lectures sans modification. Utilise les résultats disponibles. Si la demande est comprise, réalise la prochaine modification demandée ou réponds maintenant. Sinon, cible uniquement l’information manquante ou précise le blocage."
            );
            return Ok(json!({"warning":warning,"result":result}));
        }
        Ok(result)
    }

    fn read_interval(&self) -> usize {
        match self.tracker.thinking {
            ThinkingMode::Instant => 8,
            ThinkingMode::Medium => 16,
            ThinkingMode::High => 32,
            ThinkingMode::Ultra => 48,
        }
    }
}
