use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    Conversation,
    Coding,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub engine: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub languages: Vec<String>,
    pub capabilities: Vec<Intent>,
    pub context_tokens: usize,
    pub output_tokens: usize,
    pub priority: i32,
    pub streaming: bool,
    pub tools: Option<bool>,
    pub reasoning: Option<bool>,
    pub full_duplex: Option<bool>,
    pub quantization: Option<String>,
    pub estimated_mib: Option<u64>,
    pub measured_mib: Option<u64>,
    pub hardware: Vec<String>,
}

#[derive(Default)]
pub struct Registry(BTreeMap<(String, String), Model>);

impl Registry {
    pub fn register(&mut self, model: Model) -> Result<(), String> {
        if model.id.trim().is_empty()
            || model.engine.trim().is_empty()
            || model.capabilities.is_empty()
            || model.inputs.is_empty()
            || model.outputs.is_empty()
            || model.output_tokens == 0
            || model.context_tokens.saturating_sub(model.output_tokens) < 256
        {
            return Err("Déclaration de modèle invalide".into());
        }
        let key = (model.engine.clone(), model.id.clone());
        if self.0.contains_key(&key) {
            return Err("Identifiant de modèle déjà enregistré".into());
        }
        self.0.insert(key, model);
        Ok(())
    }

    pub fn unregister(&mut self, id: &str, engine: Option<&str>) -> Result<bool, String> {
        let mut matches = self
            .0
            .keys()
            .filter(|(backend, name)| name == id && engine.is_none_or(|value| value == backend));
        let Some(key) = matches.next().cloned() else {
            return Ok(false);
        };
        if matches.next().is_some() {
            return Err("Modèle ambigu, préciser le moteur".into());
        }
        Ok(self.0.remove(&key).is_some())
    }

    pub fn models(&self) -> impl Iterator<Item = &Model> {
        self.0.values()
    }

    pub fn select(&self, intent: Intent) -> Result<&Model, String> {
        self.models()
            .filter(|m| {
                m.capabilities.contains(&intent)
                    && m.inputs.iter().any(|x| x == "text")
                    && m.outputs.iter().any(|x| x == "text")
            })
            .max_by_key(|m| m.priority)
            .ok_or_else(|| format!("Aucun modèle configuré pour {intent:?}"))
    }
}
