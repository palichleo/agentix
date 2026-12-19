use super::Draft;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Supervision {
    last_edit: String,
    last_error: String,
    edited_here: bool,
    // These limits are per run. A manual resume gets a fresh chance to finish.
    #[serde(skip)]
    idle: usize,
    #[serde(skip)]
    reasoning: String,
    #[serde(skip)]
    next_check: usize,
    #[serde(skip)]
    previous: HashSet<String>,
    #[serde(skip)]
    similar: usize,
    #[serde(skip)]
    looping: bool,
}

impl Supervision {
    pub fn restart(&mut self, resume: bool) {
        let last_edit = std::mem::take(&mut self.last_edit);
        let last_error = if resume {
            std::mem::take(&mut self.last_error)
        } else {
            String::new()
        };
        *self = Self {
            last_edit,
            last_error,
            edited_here: resume && self.edited_here,
            ..Default::default()
        };
    }

    pub fn edited(&mut self, path: &str, detail: &str) {
        let last_edit = if detail.is_empty() || fake_call(detail) {
            path
        } else {
            detail
        };
        *self = Self {
            last_edit: last_edit.chars().take(360).collect(),
            edited_here: true,
            ..Default::default()
        };
    }

    pub fn failed(&mut self, tool: &str, message: &str) {
        self.last_error = format!("{tool} · {message}").chars().take(180).collect();
    }

    pub fn checkpoint(&self) -> String {
        let mut note = String::new();
        if !self.last_edit.is_empty() {
            note.push_str(&format!(
                "Dernière écriture effective · {}\n",
                self.last_edit
            ));
        }
        if !self.last_error.is_empty() {
            note.push_str(&format!("Dernière erreur observée · {}\n", self.last_error));
        }
        note
    }

    pub fn exhausted(&self) -> bool {
        // Also bounds turns made entirely of unknown, refused or malformed tools.
        self.idle >= 12 || self.similar >= 2
    }

    fn observe(&mut self, fragment: &str) -> bool {
        if self.looping {
            return false;
        }
        let left = 32_768usize.saturating_sub(self.reasoning.len());
        self.reasoning
            .push_str(&fragment[..fragment.floor_char_boundary(left)]);
        if self.reasoning.len() < self.next_check {
            return false;
        }
        self.next_check = self.reasoning.len() + 256;
        let lower = self.reasoning.to_lowercase();
        let words: Vec<_> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let mut phrases = HashMap::new();
        for phrase in words.windows(4) {
            let count = phrases.entry(phrase).or_insert(0);
            *count += 1;
            if *count >= 10 {
                self.looping = true;
                break;
            }
        }
        self.looping |= words.len() >= 120 && phrases.len() * 2 < words.len();
        self.looping
    }

    fn start_step(&mut self) {
        // Compare vocabulary across generations, ignoring order, case and punctuation.
        let terms: HashSet<_> = self
            .reasoning
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| s.len() >= 4)
            .map(str::to_owned)
            .collect();
        // A retry of the final report must not reopen the tools.
        if self.similar < 2 {
            if terms.len() >= 32
                && terms.intersection(&self.previous).count() * 5
                    >= terms.union(&self.previous).count() * 4
            {
                self.similar += 1;
            } else {
                self.similar = 0;
            }
        }
        self.previous = terms;
        self.reasoning.clear();
        self.next_check = 512;
        self.looping = false;
        self.idle += 1;
    }
}

fn tool_envelope(value: &Value) -> bool {
    if let Some(items) = value.as_array() {
        return items.iter().any(tool_envelope);
    }
    value.get("tool_calls").is_some()
        || value.get("function_call").is_some()
        || value.get("function").is_some_and(tool_envelope)
        || (value["tool"].is_string() || value["name"].is_string())
            && (value.get("args").is_some() || value.get("arguments").is_some())
}

pub(super) fn fake_call(text: &str) -> bool {
    let text = text.trim();
    // Markers some chat templates leave in plain text when the server does not parse them.
    if ["<tool_call>", "[TOOL_CALLS]", "<|tool_call", "<function="]
        .iter()
        .any(|marker| text.contains(marker))
    {
        return true;
    }
    text.match_indices('{').take(64).any(|(start, _)| {
        serde_json::Deserializer::from_str(&text[start..])
            .into_iter::<Value>()
            .next()
            .is_some_and(|v| v.is_ok_and(|value| tool_envelope(&value)))
    })
}

impl Draft {
    pub fn start_step(&mut self) {
        self.tracker.supervision.start_step();
    }

    pub fn observe_reasoning(&mut self, fragment: &str) -> bool {
        self.tracker.supervision.observe(fragment)
    }

    // Before the agent can execute a tool batch or commit an answer to memory.
    pub fn check_step(&self, answer: Option<&str>) -> Value {
        if self.tracker.supervision.looping {
            return json!({"retry":"reasoning"});
        }
        let Some(text) = answer else {
            return json!({"ok":true});
        };
        let changes = self.changes();
        let lower = text.to_lowercase().replace('’', "'");
        let edits = [
            "j'ai modifié",
            "j'ai ajouté",
            "j'ai corrigé",
            "j'ai supprimé",
            "j'ai remplacé",
            "modification effectuée",
            "modifications effectuées",
        ];
        let claims_edit = edits.iter().any(|s| lower.contains(s));
        let claims_test = lower.split(['.', '!', '\n']).any(|sentence| {
            let sentence = sentence.trim_start_matches([' ', '-', '*']);
            [
                "tests réussis",
                "les tests passent",
                "les tests sont passés",
                "tous les tests passent",
                "j'ai testé",
                "j'ai exécuté les tests",
            ]
            .iter()
            .any(|s| sentence.starts_with(s))
        });
        let wrong_file = edits
            .iter()
            .filter_map(|verb| lower.split_once(verb))
            .any(|(_, rest)| {
                let first = rest
                    .trim_start_matches([' ', '*', '`'])
                    .split([' ', '`', '*', ',', '\n'])
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches('.');
                first.contains('/')
                    && super::eligible(first)
                    && !changes.iter().any(|path| path.eq_ignore_ascii_case(first))
            });
        if text.trim().is_empty()
            || fake_call(text)
            || claims_edit
                && (changes.is_empty() || !self.tracker.supervision.edited_here || wrong_file)
            || !self.tested && claims_test
        {
            return json!({"retry":"answer"});
        }
        let status = if changes.is_empty() {
            "Aucune différence avec les sources.".to_owned()
        } else {
            let files = changes
                .iter()
                .take(5)
                .copied()
                .collect::<Vec<_>>()
                .join(", ");
            let more = if changes.len() > 5 { "…" } else { "" };
            let tests = if self.tested {
                "Tests validés."
            } else {
                "Tests non validés pour cette révision."
            };
            format!("Brouillon · {files}{more} · {tests}")
        };
        json!({"text":format!("{}\n\n{status}",text.trim())})
    }
}
