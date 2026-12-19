use crate::{
    Input, Result,
    bridge::{Bridge, Output, gpu},
    markdown,
    workshop::{self, Draft},
};
use assistant_engine::tasks::ThinkingMode;
use assistant_memory::SqliteJournal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    Simulation,
    Llama,
    Deepseek,
    Qwen4,
    Qwen4Q3,
    Nemochonk,
    Haru,
}

impl Model {
    // Keep room for the default system prompt and template under the engine's
    // conservative one-byte-per-token admission check.
    pub fn message_bytes(self) -> usize {
        match self {
            Self::Nemochonk => 88_000,
            _ => 32_768,
        }
    }

    pub fn supports_workshop(self) -> bool {
        !matches!(self, Self::Simulation | Self::Haru)
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Simulation => "simulation",
            Self::Llama => "llama",
            Self::Deepseek => "deepseek",
            Self::Qwen4 => "qwen4",
            Self::Qwen4Q3 => "qwen4q3",
            Self::Nemochonk => "nemochonk",
            Self::Haru => "haru",
        }
    }
    fn profile(self, root: &Path) -> Option<Value> {
        let file = workshop::base(root).join(format!("config/{}.local.json", self.id()));
        serde_json::from_slice(&fs::read(file).ok()?).ok()
    }

    fn vision(self, root: &Path) -> bool {
        matches!(self, Self::Qwen4 | Self::Qwen4Q3 | Self::Nemochonk)
            && self.profile(root).is_some_and(|p| {
                p["mmproj"].as_str().is_some_and(|path| {
                    Path::new(path).is_absolute()
                        && !path.starts_with(r"\\")
                        && !path.starts_with("//")
                        && Path::new(path).is_file()
                })
            })
    }

    fn live_enabled(self, root: &Path) -> bool {
        self == Self::Haru && self.profile(root).is_some_and(|p| p["liveEnabled"] == true)
    }

    fn installed(self, root: &Path) -> bool {
        if self == Self::Simulation {
            return true;
        }
        let Some(profile) = self.profile(root) else {
            return false;
        };
        let present = |v: &Value| {
            v.as_str().is_some_and(|s| {
                let path = Path::new(s);
                path.is_absolute()
                    && !s.starts_with(r"\\")
                    && !s.starts_with("//")
                    && path.is_file()
            })
        };
        if self == Self::Haru {
            present(&profile["executable"])
                && present(&profile["file"])
                && profile
                    .get("voice")
                    .is_none_or(|voice| present(&voice["file"]))
        } else {
            present(&profile["server"]) && present(&profile["file"])
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Page {
    Chat,
    Voice,
    Memory,
    Models,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    Ready,
    New,
    Open {
        id: String,
    },
    Page {
        page: Page,
    },
    Select {
        model: Model,
        page: Page,
    },
    Ask {
        text: String,
        image: Option<String>,
        #[serde(default)]
        thinking: ThinkingMode,
    },
    Develop {
        text: String,
        image: Option<String>,
        #[serde(default)]
        thinking: ThinkingMode,
    },
    Resume {
        revision: String,
        #[serde(default)]
        thinking: ThinkingMode,
    },
    Review {},
    Discard {
        revision: String,
    },
    Apply {
        revision: String,
        confirmed: bool,
    },
    TestVersion {
        revision: String,
        confirmed: bool,
    },
    TryVersion {
        revision: String,
        confirmed: bool,
    },
    Activate {
        revision: String,
        confirmed: bool,
    },
    Call {},
    Preview {},
    Stop,
    Gpu,
    Remember {
        topic: String,
        text: String,
    },
    Forget {
        id: String,
        confirmed: bool,
    },
    Delete {
        id: String,
        confirmed: bool,
    },
}

struct View {
    page: Page,
    chat: Model,
    id: String,
}

impl Default for View {
    fn default() -> Self {
        Self {
            page: Page::Chat,
            chat: Model::Simulation,
            id: new_id(),
        }
    }
}
fn new_id() -> String {
    format!("desktop/{}", Uuid::new_v4())
}

impl View {
    fn model(&self) -> Model {
        if self.page == Page::Voice {
            Model::Haru
        } else {
            self.chat
        }
    }
    fn choose(&mut self, model: Model, page: Page) -> Result<()> {
        match page {
            Page::Chat if model != Model::Haru => self.chat = model,
            Page::Voice if model == Model::Haru => {}
            _ => return Err("Ce modèle ne gère pas ce mode.".into()),
        }
        self.page = page;
        Ok(())
    }
}

pub struct Desktop<F> {
    root: PathBuf,
    db_path: PathBuf,
    db: SqliteJournal,
    activity: crate::activity::Activity,
    view: View,
    worker: Option<Bridge>,
    serial: u64,
    busy: bool,
    draft: markdown::Draft,
    proposal: Option<Draft>,
    editing: Option<Draft>,
    building: bool,
    tx: Sender<Input>,
    emit: F,
}

impl<F: Fn(Value)> Desktop<F> {
    pub fn open(root: PathBuf, tx: Sender<Input>, emit: F) -> Result<Self> {
        let config: Value = serde_json::from_slice(&fs::read(root.join("config/defaults.json"))?)?;
        let db_path = if workshop::preview() {
            root.join("data/memory/preview.sqlite")
        } else {
            workshop::base(&root).join(config["database"].as_str().ok_or("Base locale absente")?)
        };
        Self::with_database(root, db_path, tx, emit)
    }

    fn with_database(root: PathBuf, db_path: PathBuf, tx: Sender<Input>, emit: F) -> Result<Self> {
        let db = SqliteJournal::open(&db_path)?;
        Ok(Self {
            root,
            db_path,
            db,
            activity: Default::default(),
            view: View::default(),
            worker: None,
            serial: 0,
            busy: false,
            draft: markdown::Draft::default(),
            proposal: None,
            editing: None,
            building: false,
            tx,
            emit,
        })
    }

    fn refresh(&self) -> Result<()> {
        let at = now();
        let mut history = match self.view.page {
            Page::Chat => self.db.timeline(&self.view.id, at)?,
            Page::Memory => self.db.notes(&self.view.id, at)?,
            _ => Vec::new(),
        };
        history.reverse();
        let entries = history
            .iter()
            .map(|revision| {
                let mut entry = json!(revision);
                let memory = &revision.memory;
                if self.view.page == Page::Chat && !memory.verified && memory.source == "assistant"
                {
                    entry["markdown"] = json!(markdown::parse(&memory.content));
                }
                entry
            })
            .collect::<Vec<_>>();
        (self.emit)(
            json!({"kind":"state","session":self.view.id,"page":self.view.page,
                "model":self.view.model(),
                "contextTokens":self.view.chat.profile(&self.root).and_then(|p| p["contextTokens"].as_u64()),
                "messageBytes":self.view.chat.message_bytes(),
                "recent":self.db.recent("desktop/",at)?,"entries":entries,
                "loaded":self.worker.as_ref().map(|w|w.model),"busy":self.busy,
                "hasDraft":self.proposal.is_some(),
                "changes":self.proposal.as_ref().map_or(0,|p|p.changes().len()),
                "building":self.building,"preview":workshop::preview()
            }),
        );
        Ok(())
    }

    fn release(&mut self) {
        self.activity.finish(&self.db, &self.emit);
        if let Some(draft) = self.editing.take() {
            self.proposal = Some(draft);
        }
        self.draft = markdown::Draft::default();
        if let Some(worker) = self.worker.take() {
            (self.emit)(json!({"kind":"status","text":"Fermeture de la session…"}));
            drop(worker);
        }
        self.busy = false;
    }

    fn prepare_image(&mut self, image: Option<&str>) -> Result<()> {
        if let Some(data) = image {
            if !self.view.model().vision(&self.root) {
                return Err("Choisis un modèle avec vision locale.".into());
            }
            if data.len() > 4_194_304
                || !data.starts_with("data:image/jpeg;base64,/9j/")
                || !data.is_ascii()
            {
                return Err("Image locale invalide ou trop grande.".into());
            }
            if self.worker.as_ref().is_some_and(|w| !w.vision) {
                self.release();
            }
        }
        Ok(())
    }

    fn launch(&mut self, request: Value) -> Result<()> {
        let model = self.view.model();
        if self.worker.as_ref().is_some_and(|w| w.model != model) {
            self.release();
        }
        if self.worker.is_none() {
            self.serial += 1;
            self.worker = Some(Bridge::start(
                &self.root,
                &self.db_path,
                &self.view.id,
                model,
                self.serial,
                self.tx.clone(),
            )?);
        }
        if request["image"].is_string() {
            self.worker.as_mut().unwrap().vision = true;
        }
        if let Err(err) = self.worker.as_mut().unwrap().send(&request) {
            self.release();
            return Err(err);
        }
        self.busy = true;
        self.draft = markdown::Draft::default();
        (self.emit)(json!({
            "kind":"start","text":request["text"],"image":request["image"],
            "workshop":request["op"] == "develop"
        }));
        Ok(())
    }

    fn action(&mut self, action: Action) -> Result<()> {
        if self.building && !matches!(action, Action::Ready | Action::Gpu | Action::Review {}) {
            return Err("Vérification en cours.".into());
        }
        if self.busy && !matches!(action, Action::Stop | Action::Gpu | Action::Ready) {
            return Err("Arrête d’abord la session en cours.".into());
        }
        match action {
            Action::Ready => {
                if self.busy {
                    self.release();
                }
                if !workshop::preview()
                    && self.proposal.is_none()
                    && self.db_path != Path::new(":memory:")
                {
                    match Draft::restore(&self.root) {
                        Ok(Some((draft, id, model))) => {
                            self.release();
                            self.view.id = id;
                            self.view.choose(model, Page::Chat)?;
                            self.proposal = Some(draft);
                        }
                        Err(e) => (self.emit)(json!({"kind":"error","text":e.to_string()})),
                        Ok(None) => (),
                    }
                }
                let name = env::var("USERNAME").unwrap_or_default();
                let installed = [
                    Model::Simulation,
                    Model::Llama,
                    Model::Deepseek,
                    Model::Qwen4,
                    Model::Qwen4Q3,
                    Model::Nemochonk,
                    Model::Haru,
                ]
                .into_iter()
                .filter(|model| model.installed(&self.root))
                .collect::<Vec<_>>();
                let vision = installed
                    .iter()
                    .filter(|m| m.vision(&self.root))
                    .collect::<Vec<_>>();
                (self.emit)(
                    json!({"kind":"init","vision":vision,"name":name,"installed":installed,
                    "liveEnabled": Model::Haru.live_enabled(&self.root)}),
                );
                self.present()?;
                self.restore_activity()?;
                return self.action(Action::Gpu);
            }
            Action::Gpu => {
                let selected = self
                    .worker
                    .as_ref()
                    .map_or(&[][..], |w| w.gpu_indices.as_slice());
                (self.emit)(json!({"kind":"gpu","gpus":gpu(&self.root, selected)}));
                return Ok(());
            }
            Action::Page { page } => self.view.page = page,
            Action::New => {
                if self.proposal.is_some() {
                    return Err("Termine ou abandonne le brouillon dans l’atelier.".into());
                }
                self.release();
                self.view.id = new_id();
                self.view.page = Page::Chat;
            }
            Action::Open { id } => {
                if self.proposal.is_some() {
                    return Err("Termine ou abandonne le brouillon dans l’atelier.".into());
                }
                if !self
                    .db
                    .recent("desktop/", now())?
                    .iter()
                    .any(|session| session.id == id)
                {
                    return Err("Discussion indisponible.".into());
                }
                self.release();
                self.view.id = id;
                self.view.page = Page::Chat;
                self.refresh()?;
                return self.restore_activity();
            }
            Action::Select { model, page } => {
                if !model.installed(&self.root) {
                    return Err("Profil absent ou incomplet dans config/.".into());
                }
                self.view.choose(model, page)?;
                if self.worker.as_ref().is_some_and(|w| w.model != model) {
                    self.release();
                }
            }
            Action::Resume { revision, thinking } => {
                let text = self
                    .checked(&revision, true)?
                    .prompt()
                    .ok_or("Aucune opération à reprendre")?
                    .to_owned();
                let image = self.checked(&revision, true)?.image();
                return self.action(Action::Develop {
                    text,
                    image,
                    thinking,
                });
            }
            Action::Develop {
                text,
                image,
                thinking,
            } => {
                if workshop::preview()
                    || !self.view.model().supports_workshop()
                    || self.view.page != Page::Chat
                    || text.trim().is_empty()
                    || text.len() > self.view.model().message_bytes()
                {
                    return Err(
                        "Sélectionne un modèle local en discussion et précise la modification."
                            .into(),
                    );
                }
                self.prepare_image(image.as_deref())?;
                let mut draft = match &self.proposal {
                    Some(d) => d.clone(),
                    None => Draft::open(&self.root)?,
                };
                draft.begin(&self.view.id, self.view.model(), text.trim());
                draft.set_thinking(thinking);
                draft.attach(image.clone());
                if self.db_path != Path::new(":memory:") {
                    draft.save(&self.root)?;
                }
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|w| w.model != self.view.model())
                {
                    self.release();
                }
                self.editing = Some(draft);
                if let Err(e) = self.launch(
                    json!({"op":"develop","text":text.trim(),"image":image,"thinking":thinking}),
                ) {
                    self.release();
                    self.present()?;
                    return Err(e);
                }
                return Ok(());
            }
            Action::Review {} => return self.review(),
            Action::Discard { revision } => {
                let base = workshop::base(&self.root).to_owned();
                self.checked(&revision, true)?;
                workshop::clear_candidate(&base)?;
                self.checked(&revision, true)?.clear_save(&self.root)?;
                self.proposal = None;
                (self.emit)(json!({"kind":"closedReview"}));
            }
            Action::TestVersion {
                ref revision,
                confirmed,
            }
            | Action::Apply {
                ref revision,
                confirmed,
            } => {
                let quick = matches!(action, Action::Apply { .. });
                if quick && !self.checked(revision, confirmed)?.quick() {
                    return Err("Compilation complète requise".into());
                }
                let root = self.root.clone();
                let dir = self.checked(revision, confirmed)?.materialize(&root)?;
                let build_id = self.checked(revision, confirmed)?.revision.clone();
                self.release();
                let tx = self.tx.clone();
                let draft = self.proposal.as_mut().unwrap();
                draft.tested = false;
                draft.report.clear();
                self.building = true;
                std::thread::spawn(move || {
                    let (ok, msg) = if quick {
                        workshop::prepare_quick(&root, &dir)
                    } else {
                        workshop::build(&dir)
                    }
                    .unwrap_or_else(|e| (false, e.to_string()));
                    let _ = tx.send(Input::Built(build_id, ok, msg, quick));
                });
            }
            Action::TryVersion {
                ref revision,
                confirmed,
            }
            | Action::Activate {
                ref revision,
                confirmed,
            } => {
                let base = workshop::base(&self.root).to_owned();
                let draft = self.checked(revision, confirmed)?.clone();
                if !draft.tested {
                    return Err("Teste d’abord cette version.".into());
                }
                draft.verify(&self.root)?;
                if matches!(action, Action::TryVersion { .. }) {
                    workshop::launch_candidate(&base)?;
                } else {
                    let quick = draft.quick();
                    workshop::commit(&draft, &self.root, quick)?;
                    draft.install(&self.root)?;
                    self.proposal = None;
                    if quick {
                        (self.emit)(json!({"kind":"reload"}));
                    } else {
                        workshop::restart_helper(&base)?;
                        (self.emit)(
                            json!({"kind":"version","text":"Version activée. Ferme cette fenêtre : elle sera remplacée et relancée automatiquement."}),
                        );
                    }
                }
            }
            Action::Ask {
                text,
                image,
                thinking,
            } => {
                if self.view.page != Page::Chat
                    || text.trim().is_empty()
                    || text.len() > self.view.model().message_bytes()
                {
                    return Err("Message vide ou trop long.".into());
                }
                self.prepare_image(image.as_deref())?;
                return self.launch(
                    json!({"op":"ask","text":text.trim(),"image":image,"thinking":thinking}),
                );
            }
            Action::Call {} | Action::Preview {} => {
                if self.view.page != Page::Voice {
                    return Err("Ouvre d’abord le mode vocal.".into());
                }
                let preview = matches!(action, Action::Preview {});
                if !Model::Haru.live_enabled(&self.root) {
                    return Err("Haru FP16 est en pause. Le micro reste coupé.".into());
                }
                if !Model::Haru.installed(&self.root) {
                    return Err("Profil vocal absent ou incomplet.".into());
                }
                let op = if preview { "preview" } else { "voice" };
                return self.launch(json!({"op":op}));
            }
            Action::Stop => {
                self.release();
                return self.present();
            }
            Action::Remember { topic, text } => {
                self.db
                    .remember(&self.view.id, &topic, text.trim(), now(), "semantic")?;
                (self.emit)(json!({"kind":"saved"}));
            }
            Action::Forget { id, confirmed } => {
                if !confirmed
                    || !self
                        .db
                        .notes(&self.view.id, now())?
                        .iter()
                        .any(|note| note.memory.id == id)
                {
                    return Err("Confirmation requise.".into());
                }
                self.db.forget(&self.view.id, &id)?;
                (self.emit)(json!({"kind":"saved"}));
            }
            Action::Delete { id, confirmed } => {
                if !confirmed {
                    return Err("Confirmation requise.".into());
                }
                let current = id == self.view.id;
                if current && self.proposal.is_some() {
                    return Err("Termine ou abandonne le brouillon dans l’atelier.".into());
                }
                if !current
                    && !self
                        .db
                        .recent("desktop/", now())?
                        .iter()
                        .any(|session| session.id == id)
                {
                    return Err("Discussion indisponible.".into());
                }
                if current {
                    self.release();
                }
                self.db.delete_session(&id)?;
                if current {
                    self.view.id = new_id();
                    self.view.page = Page::Chat;
                }
                (self.emit)(json!({"kind":"deleted","id":id}));
            }
        }
        self.refresh()
    }

    fn checked(&self, revision: &str, confirmed: bool) -> Result<&Draft> {
        self.proposal
            .as_ref()
            .filter(|p| confirmed && !workshop::preview() && p.revision == revision)
            .ok_or_else(|| "Confirmation absente ou brouillon périmé.".into())
    }
    fn restore_activity(&self) -> Result<()> {
        let session = &self.view.id;
        (self.emit)(json!({"kind":"archiveStart","session":session}));
        self.db.visit_workshop(session, now(), |item| {
            (self.emit)(json!({"kind":"archiveItem","session":session,"item":item}));
        })?;
        (self.emit)(json!({"kind":"archiveEnd","session":session}));
        Ok(())
    }

    fn present(&self) -> Result<()> {
        self.refresh()?;
        if let Some(draft) = &self.proposal {
            (self.emit)(draft.card(&self.root));
        }
        Ok(())
    }

    fn review(&self) -> Result<()> {
        let draft = self.proposal.as_ref().ok_or("Aucun brouillon.")?;
        (self.emit)(json!({"kind":"review","draft":draft.review()}));
        Ok(())
    }
    pub fn handle(&mut self, input: Input) -> Result<()> {
        let (kind, text) = match input {
            Input::Ui(action) => return self.action(action),
            Input::Built(revision, ok, msg, quick) => {
                if !self.building {
                    return Ok(());
                }
                self.building = false;
                let base = workshop::base(&self.root).to_owned();
                let Some(draft) = self
                    .proposal
                    .as_ref()
                    .filter(|draft| draft.revision == revision)
                    .cloned()
                else {
                    return self.refresh();
                };
                if let Some(current) = &mut self.proposal {
                    current.report = msg;
                    current.tested = false;
                }
                if ok {
                    match draft.verify(&self.root) {
                        Ok(()) if quick => match workshop::commit(&draft, &self.root, true) {
                            Ok(()) => {
                                draft.install(&self.root)?;
                                self.proposal = None;
                                (self.emit)(json!({"kind":"reload"}));
                                return Ok(());
                            }
                            Err(e) => {
                                let _ = workshop::clear_candidate(&base);
                                if let Some(current) = &mut self.proposal {
                                    current.report.push_str(&format!("\n{e}"));
                                }
                            }
                        },
                        Ok(()) => {
                            if let Some(current) = &mut self.proposal {
                                current.tested = true;
                            }
                        }
                        Err(e) => {
                            if let Some(current) = &mut self.proposal {
                                current.report.push_str(&format!("\n{e}"));
                            }
                        }
                    }
                } else if let Err(e) = workshop::clear_candidate(&base)
                    && let Some(current) = &mut self.proposal
                {
                    current.report.push_str(&format!("\n{e}"));
                }
                self.refresh()?;
                if let Some(draft) = &self.proposal {
                    (self.emit)(draft.card(&self.root));
                }
                return Ok(());
            }
            Input::FromWorker(token, output) => {
                let Some(worker) = self.worker.as_mut().filter(|w| w.token == token) else {
                    return Ok(());
                };
                match output {
                    Output::WorkshopTask(task) => {
                        if let Some(prompt) = self.editing.as_ref().and_then(Draft::prompt) {
                            match self.db.begin_workshop(&self.view.id, &task, prompt, now()) {
                                Ok(()) => self.activity.begin(task),
                                Err(e) => (self.emit)(json!({"kind":"error",
                                    "text":format!("Historique Atelier indisponible · {e}")})),
                            }
                        }
                        return Ok(());
                    }
                    Output::Preview(preview) => {
                        if self.busy
                            && let Some(draft) = self.editing.as_mut()
                        {
                            if let workshop::Preview::Reasoning { reasoning } = &preview
                                && draft.observe_reasoning(reasoning)
                            {
                                worker.send(&json!({"op":"stopThinking"}))?;
                                self.activity.publish(
                                    &self.db,
                                    &self.emit,
                                    json!({"kind":"tool","title":"Réflexion répétitive"}),
                                );
                                self.activity.publish(&self.db, &self.emit, json!({"kind":"toolResult","failed":true,"detail":"Génération écartée avant exécution des outils."}));
                            }
                            let event = preview.display();
                            if !event.is_null() {
                                self.activity.publish(&self.db, &self.emit, event);
                            }
                        }
                        return Ok(());
                    }
                    output @ (Output::Tool(_) | Output::Context(_) | Output::CheckStep { .. }) => {
                        let draft = self.editing.as_mut().ok_or("Atelier fermé.")?;
                        let publish = |event| self.activity.publish(&self.db, &self.emit, event);
                        let response = (|| -> Result<()> {
                            let result = match output {
                                Output::Context(ctx) => {
                                    draft.start_step();
                                    let plan = draft.context(ctx)?;
                                    publish(json!({"kind":"workStep"}));
                                    if plan["finish"] == true {
                                        publish(
                                            json!({"kind":"tool","title":"Fin de l’exploration"}),
                                        );
                                        publish(
                                            json!({"kind":"toolResult","failed":false,"detail":"Limite sans progrès atteinte. Bilan demandé sans nouvel outil."}),
                                        );
                                    }
                                    if plan["drop"].as_u64().unwrap_or_default() > 0 {
                                        publish(
                                            json!({"kind":"tool","title":"Compression du contexte"}),
                                        );
                                        publish(
                                            json!({"kind":"toolResult","failed":false,"detail":format!("{} échanges résumés · brouillon conservé",plan["drop"])}),
                                        );
                                    }
                                    plan
                                }
                                Output::CheckStep { answer } => {
                                    let verdict = draft.check_step(answer.as_deref());
                                    if verdict["retry"] == "answer" {
                                        publish(json!({"kind":"tool","title":"Bilan écarté"}));
                                        publish(
                                            json!({"kind":"toolResult","failed":true,"detail":"Appel écrit en texte ou bilan incompatible avec le brouillon."}),
                                        );
                                    }
                                    verdict
                                }
                                Output::Tool(request) => {
                                    let result = draft.guarded_call(request, &publish);
                                    if self.db_path != Path::new(":memory:") {
                                        draft.save(&self.root)?;
                                    }
                                    result?
                                }
                                _ => unreachable!(),
                            };
                            worker.send(&json!({"op":"toolResult","result":result}))
                        })();
                        if response.is_err() {
                            self.release();
                            self.present()?;
                        }
                        return response;
                    }
                    Output::Metrics {
                        cached,
                        prompt,
                        generated,
                        rate,
                    } => {
                        if self.busy
                            && let Some(used) = cached
                                .checked_add(prompt)
                                .and_then(|n| n.checked_add(generated))
                        {
                            (self.emit)(json!({
                                "kind":"metrics", "used":used, "rate":rate.filter(|r| *r > 0.0)
                            }));
                        }
                        return Ok(());
                    }
                    Output::Device(indices) => {
                        worker.gpu_indices = indices;
                        return self.action(Action::Gpu);
                    }
                    Output::Done => {
                        self.activity.finish(&self.db, &self.emit);
                        self.busy = false;
                        if let Some(mut draft) = self.editing.take() {
                            let saved = if self.db_path != Path::new(":memory:") {
                                draft.finish(&self.root)
                            } else {
                                Ok(())
                            };
                            self.proposal =
                                (!draft.changes().is_empty() || saved.is_err()).then_some(draft);
                            self.present()?;
                            return saved;
                        }
                        if self.view.page == Page::Voice {
                            self.release();
                        }
                        return self.refresh();
                    }
                    Output::Error(message) => {
                        self.release();
                        self.present()?;
                        ("error", message)
                    }
                    Output::Status(text) => ("status", text),
                    Output::VoiceProfile(text) => ("voiceProfile", text),
                    Output::Delta(text) if self.view.page == Page::Chat => {
                        if let Some(parts) = self.draft.push(&text) {
                            (self.emit)(json!({"kind":"markdown","parts":parts}));
                        }
                        return Ok(());
                    }
                    Output::Reply(text) if self.view.page == Page::Chat => {
                        (self.emit)(json!({"kind":"markdown","parts":markdown::parse(&text)}));
                        self.draft = markdown::Draft::default();
                        return Ok(());
                    }
                    Output::Delta(text) => ("delta", text),
                    Output::Heard(text) => ("heard", text),
                    Output::Reply(text) => ("reply", text),
                }
            }
            Input::Close => {
                self.activity.finish(&self.db, &self.emit);
                return Ok(());
            }
        };
        (self.emit)(json!({"kind":kind,"text":text}));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Local Q3 benchmark on a disposable snapshot"]
    fn bench_context_q3() -> Result<()> {
        let project = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let _ = env::var("BENCH_SOURCE")?;
        let mut copy = Draft::open(project)?;
        copy.call(
            json!({"tool":"write_file","args":{"path":"docs/benchmark.md","content":"Test isolé"}}),
        )?;
        let root = copy.materialize(project)?;
        println!("root {}", root.display());
        let (ok, msg) = workshop::prepare_quick(project, &root)?;
        assert!(ok, "{msg}");
        for file in [
            "apps/cli/dist/workshop.js",
            "packages/inference/dist/llama.js",
            "packages/inference/dist/chat.js",
        ] {
            fs::copy(project.join(file), root.join(file))?;
        }
        let chat = root.join("packages/inference/dist/chat.js");
        let code=fs::read_to_string(&chat)?.replace("let usage;","let lastTiming; let usage;").replace("const packet = record(parsed);","const packet = record(parsed);lastTiming=packet.timings??lastTiming;").replace("return { text, toolCalls, usage };","console.log(JSON.stringify({kind:\u{27}status\u{27},text:JSON.stringify([usage,lastTiming])}));return { text, toolCalls, usage };").replace("model: request.model,","seed: 42, temperature: 0, model: request.model,").replace("const choices = response['choices'];","console.log(JSON.stringify({kind:'status',text:JSON.stringify([response.usage,response.timings])}));const choices = response['choices'];");
        fs::write(chat, code)?;
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = Desktop::with_database(
            root.clone(),
            root.join("data/test.sqlite"),
            tx,
            |v: Value| {
                if v["kind"] == "tool" {
                    println!("{}", v["title"])
                }
            },
        )?;
        app.view.choose(Model::Qwen4Q3, Page::Chat)?;
        let start = std::time::Instant::now();
        app.action(Action::Develop { thinking: Default::default(),text:"Dans apps/view/style.css ralentis uniquement swell de 7.3s à 10.2s et motes-flicker de 9s à 12s. Pour contrôler le périmètre, lis avec read_file apps/view/src/view.ts, apps/view/index.html et apps/view/style.css avant de modifier. Fais le premier changement avec replace_text puis relis style.css pour vérifier, fais ensuite le second avec replace_text puis relis style.css et vérifie. Réponds en une phrase.".into(),image:None})?;
        let mut ready = start;
        while app.busy {
            let input = rx.recv_timeout(std::time::Duration::from_secs(240))?;
            match &input {
                Input::FromWorker(_, Output::Device(_)) => ready = std::time::Instant::now(),
                Input::FromWorker(_, Output::Status(t) | Output::Reply(t) | Output::Error(t)) => {
                    println!("{t}")
                }
                _ => (),
            }
            app.handle(input)?;
        }
        println!("elapsed {:?} loaded {:?}", start.elapsed(), ready.elapsed());
        let draft = app.proposal.as_ref().unwrap();
        assert_eq!(draft.prompt(), None);
        assert_eq!(draft.changes(), vec!["apps/view/style.css"]);
        assert_eq!(
            draft.review()["files"][0]["after"],
            fs::read_to_string(root.join("apps/view/style.css"))?
                .replace("swell 7.3s", "swell 10.2s")
                .replace("motes-flicker 9s", "motes-flicker 12s")
        );
        Ok(())
    }

    #[test]
    #[ignore = "Requires compiled Workshop TypeScript. No GPU or model."]
    fn workshop_restarts_after_a_long_interrupted_run() {
        let project = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let root = project.join("target").join(Uuid::new_v4().to_string());
        fs::create_dir_all(root.join("apps/cli/dist")).unwrap();
        fs::write(root.join("Cargo.toml"), "").unwrap();
        fs::write(root.join("package.json"), r#"{"type":"module"}"#).unwrap();
        let script=r#"
            import {pathToFileURL} from 'node:url'
            import {createInterface} from 'node:readline'
            const {Workshop}=await import(pathToFileURL(MODULE))
            const emit=(kind,text)=>console.log(JSON.stringify({kind,text}))
            const workshop=new Workshop(emit)
            workshop.active=true
            let count=0,compact=false,checks=0
            const provider={engine:'test', async step({messages,tools},execution){
                if(count===0) {
                    execution.onPreview({reasoning:'Test local'})
                    execution.onPreview({message:'Début'})
                    execution.onPreview({name:'write_file',args:'{"path":"apps/progress.ts","content":"aperçu'})
                }
                const summary=messages[1].content
                if(count===0 && summary.includes('apps/progress.ts')){
                    count++
                    return {toolCalls:[{id:'check',name:'read_file',arguments:'{"path":"apps/progress.ts"}'}]}
                }
                if(messages.at(-1).tool_call_id==='check'){
                    if(messages.at(-1).content!=='130')throw Error('wrong checkpoint')
                    if(++checks===1){
                        execution.onPreview({reasoning:'Pourquoi répéter la même question ? '.repeat(40)})
                        await new Promise((_,reject)=>execution.signal.addEventListener('abort',()=>reject(execution.signal.reason),{once:true}))
                    }
                    if(checks===2)return {text:'{"tool":"delete_file","args":{"path":"apps/progress.ts"}}',toolCalls:[]}
                    if(tools.length || checks!==3)throw Error('unsafe report')
                    return {text:'Terminé',toolCalls:[]}
                }
                if(summary.includes('Journal technique'))compact=true
                if(count===130)throw Error(compact?'interruption simulée':'missing compression')
                count++
                return {toolCalls:[{id:String(count),name:'write_file',arguments:JSON.stringify({path:'apps/progress.ts',content:String(count)})}]}
            }}
            const agent=workshop.agent(provider,{})
            createInterface({input:process.stdin}).on('line',line=>{
                const msg=JSON.parse(line)
                if(msg.op==='toolResult')return workshop.receive(msg.result)
                if(msg.op==='stopThinking')return workshop.stopThinking()
                emit('workshopTask',crypto.randomUUID())
                agent.run({model:{engine:'test',contextTokens:12000,outputTokens:2000},user:msg.text,system:'Test'},
                  {signal:new AbortController().signal,progress(){},confirm:async()=>true})
                  .then(result=>result.text.includes('Tests non validés')?emit('done'):emit('error','missing status'),err=>emit('error',err.message))
            })
        "#.replace("MODULE",&json!(project.join("apps/cli/dist/workshop.js")).to_string());
        fs::write(root.join("apps/cli/dist/desktop.js"), script).unwrap();
        let events = std::cell::RefCell::new(Vec::new());
        for attempt in 0..2 {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut app =
                Desktop::with_database(root.clone(), root.join("data/test.sqlite"), tx, |v| {
                    events.borrow_mut().push(v)
                })
                .unwrap();
            app.action(Action::Ready).unwrap();
            if attempt == 0 {
                app.view.choose(Model::Qwen4Q3, Page::Chat).unwrap();
                app.action(Action::Develop {
                    thinking: Default::default(),
                    image: None,
                    text: "Test".into(),
                })
                .unwrap();
            } else {
                assert!(app.worker.is_none());
                let d = app.proposal.as_ref().unwrap();
                assert_eq!(d.prompt(), Some("Test"));
                let archived = events
                    .borrow()
                    .iter()
                    .filter(|e| e["kind"] == "archiveItem")
                    .map(|e| e["item"].clone())
                    .collect::<Vec<_>>();
                assert_eq!(archived[0]["complete"], false);
                assert!(
                    archived
                        .iter()
                        .any(|e| e["kind"] == "reasoning" && e["text"] == "Test local")
                );
                assert!(archived.iter().any(|e| e["change"]["added"] == "130"));
                app.action(Action::Resume {
                    thinking: Default::default(),
                    revision: d.revision.clone(),
                })
                .unwrap();
            }
            while app.busy {
                app.handle(rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap())
                    .unwrap();
            }
            let d = app.proposal.as_ref().unwrap();
            assert_eq!(d.review()["files"][0]["after"], "130");
            for kind in ["reasoning", "workText", "writing"] {
                assert!(events.borrow().iter().any(|e| e["kind"] == kind));
            }
            if attempt == 0 {
                assert!(
                    events
                        .borrow()
                        .iter()
                        .any(|e| e["text"] == "interruption simulée")
                );
            } else {
                assert_eq!(d.prompt(), None);
                for title in ["Réflexion répétitive", "Bilan écarté"] {
                    assert!(events.borrow().iter().any(|e| e["title"] == title));
                }
                app.action(Action::Discard {
                    revision: d.revision.clone(),
                })
                .unwrap();
                assert!(Draft::restore(&root).unwrap().is_none());
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "Requires the installed Q3 and local CSS customization"]
    fn qwen_q3_resumes_orbit_after_stop() -> Result<()> {
        let project = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let source = project;
        let path = "apps/view/style.css";
        let original = fs::read_to_string(source.join(path))?;
        assert!(original.contains("@keyframes swell"));
        let mut copy = Draft::open(source)?;
        copy.call(json!({"tool":"write_file","args":{"path":"docs/essai-reprise.md","content":"Essai local isolé."}}))?;
        let root = copy.materialize(source)?;
        println!("Dossier de test {}", root.display());
        let (ok, msg) = workshop::prepare_quick(source, &root)?;
        assert!(ok, "{msg}");
        let prompt = "Retravaille uniquement dans apps/view/style.css la respiration de la boule centrale d’accueil. Remplace uniquement @keyframes swell par une respiration asymétrique subtile, échelle entre 1 et 1.018 et luminosité douce. Ne touche ni aux particules ni au mode vocal. Vérifie le résultat via search_code et termine brièvement.";
        let mut checkpoint = None;
        let mut session = String::new();
        let started = std::time::Instant::now();
        for attempt in 0..2 {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut app = Desktop::with_database(
                root.clone(),
                root.join("data/test.sqlite"),
                tx,
                |v: Value| {
                    if matches!(
                        v["kind"].as_str(),
                        Some("error" | "status" | "tool" | "toolResult")
                    ) {
                        println!(
                            "+{}s {}",
                            started.elapsed().as_secs(),
                            v.to_string().chars().take(350).collect::<String>()
                        );
                    }
                },
            )?;
            app.action(Action::Ready)?;
            if let Some(ref saved) = checkpoint {
                assert!(app.worker.is_none());
                assert_eq!(app.view.id, session);
                assert_eq!(app.view.model(), Model::Qwen4Q3);
                let d = app.proposal.as_ref().ok_or("Brouillon absent")?;
                assert_eq!(d.prompt(), Some(prompt));
                assert_eq!(&d.review(), saved);
                println!("Même session, révision et contenu après réouverture. Reprise.");
                app.action(Action::Resume {
                    thinking: Default::default(),
                    revision: d.revision.clone(),
                })?;
            } else {
                app.view.choose(Model::Qwen4Q3, Page::Chat)?;
                session = app.view.id.clone();
                app.action(Action::Develop {
                    thinking: Default::default(),
                    image: None,
                    text: prompt.into(),
                })?;
            }
            while app.busy {
                let input = rx.recv_timeout(std::time::Duration::from_secs(240))?;
                if let Input::FromWorker(_, Output::Reply(text)) = &input {
                    println!("Qwen : {text}");
                }
                app.handle(input)?;
                if attempt == 0
                    && let Some(d) = &app.editing
                    && !d.changes().is_empty()
                {
                    assert_eq!(d.changes(), vec![path]);
                    let saved = d.review();
                    fs::write(
                        root.join("interruption.css"),
                        saved["files"][0]["after"].as_str().unwrap(),
                    )?;
                    checkpoint = Some(saved);
                    println!("Arrêt après la première écriture. Révision {}", d.revision);
                    app.action(Action::Stop)?;
                    assert!(!app.busy && app.worker.is_none());
                }
            }
            if attempt == 0 {
                assert!(checkpoint.is_some());
                drop(app);
                std::thread::sleep(std::time::Duration::from_secs(2));
            } else {
                let d = app.proposal.as_ref().ok_or("Aucune proposition finale")?;
                assert_eq!(d.prompt(), None);
                assert_eq!(d.changes(), vec![path]);
                let review = d.review();
                let css = review["files"][0]["after"].as_str().unwrap();
                fs::write(root.join("final.css"), css)?;
                let saved = checkpoint.as_ref().unwrap()["files"][0]["after"]
                    .as_str()
                    .unwrap();
                for key in ["@keyframes swell"] {
                    let find = |s: &str| {
                        s.lines()
                            .find(|line| line.starts_with(key))
                            .unwrap()
                            .to_owned()
                    };
                    assert_ne!(find(css), find(&original));
                    if find(saved) != find(&original) {
                        assert_eq!(find(saved), find(css));
                    }
                }
                assert_ne!(css, saved);
            }
        }
        assert_eq!(fs::read_to_string(source.join(path))?, original);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Requires WebView2, compiled UI, installed Q3 vision and available GPU"]
    fn qwen_reads_pasted_picture_in_workshop() -> Result<()> {
        reads_pasted_picture(Model::Qwen4Q3)
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Requires WebView2, compiled UI, local NemoChonk and two available GPUs"]
    fn nemochonk_reads_pasted_picture_in_chat() -> Result<()> {
        reads_pasted_picture(Model::Nemochonk)
    }

    #[cfg(windows)]
    fn reads_pasted_picture(model: Model) -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap()
            .to_owned();
        let action = crate::window::pasted_image(&root, model)?;
        assert!(matches!(
            (model, &action),
            (Model::Qwen4Q3, Action::Develop { image: Some(_), .. })
                | (Model::Nemochonk, Action::Ask { image: Some(_), .. })
        ));
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = Desktop::with_database(root, PathBuf::from(":memory:"), tx, |e: Value| {
            if matches!(e["kind"].as_str(), Some("error" | "gpu")) {
                println!("{e}");
            }
        })?;
        app.action(Action::Select {
            model,
            page: Page::Chat,
        })?;
        app.action(action)?;
        let mut reply = String::new();
        while app.busy {
            let input = rx.recv_timeout(std::time::Duration::from_secs(200))?;
            if let Input::FromWorker(_, Output::Reply(text)) = &input {
                reply = text.to_lowercase();
            }
            app.handle(input)?;
        }
        println!("{reply}");
        let left = if model == Model::Nemochonk {
            assert_eq!(app.worker.as_ref().unwrap().gpu_indices.len(), 2);
            "triangle"
        } else {
            "carr"
        };
        assert!(
            reply.contains("vert")
                && reply.contains("orange")
                && reply.contains(left)
                && (reply.contains("cercle") || reply.contains("disque") || reply.contains("rond"))
        );
        assert!(app.proposal.is_none());
        Ok(())
    }

    #[test]
    #[ignore = "Requires the installed local Q3, loopback and an available GPU"]
    fn qwen_edits_real_sources_in_memory() {
        edits_real_sources_in_memory(Model::Qwen4Q3);
    }

    #[test]
    #[ignore = "Requires local NemoChonk, loopback and two available GPUs"]
    fn nemochonk_edits_real_sources_in_memory() {
        edits_real_sources_in_memory(Model::Nemochonk);
    }

    fn edits_real_sources_in_memory(model: Model) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap()
            .to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app =
            Desktop::with_database(root.clone(), PathBuf::from(":memory:"), tx, |e: Value| {
                if matches!(e["kind"].as_str(), Some("error" | "status")) {
                    println!("{}", e["text"])
                }
            })
            .unwrap();
        app.view.choose(model, Page::Chat).unwrap();
        let path = "apps/view/style.css";
        let original = fs::read_to_string(root.join(path)).unwrap();
        app.action(Action::Develop { thinking: Default::default(), image:None, text:"Dans apps/view/style.css, modifie uniquement la variable --lav en #54c4ab avec replace_text. Laisse la modification dans le brouillon.".into()}).unwrap();
        let mut reports = 0;
        while app.busy {
            let event = rx
                .recv_timeout(std::time::Duration::from_secs(180))
                .unwrap();
            if matches!(
                &event,
                Input::FromWorker(_, Output::Metrics { rate: Some(_), .. })
            ) {
                reports += 1;
            }
            app.handle(event).unwrap();
        }
        assert!(reports > 1);
        assert_eq!(app.worker.as_ref().unwrap().model, model);
        assert_eq!(fs::read_to_string(root.join(path)).unwrap(), original);
        let proposal = app.proposal.as_ref().expect("aucune modification");
        assert_eq!(proposal.changes(), vec![path]);
        assert!(
            proposal.review()["files"][0]["after"]
                .as_str()
                .unwrap()
                .contains("#54c4ab")
        );
        assert!(!proposal.tested);
    }
    #[test]
    fn notes_switch_sessions_and_stale_events_have_no_effect() {
        use std::{cell::RefCell, sync::mpsc};
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir_all(root.join("config")).unwrap();
        fs::write(
            root.join("config/defaults.json"),
            r#"{"database":"test.sqlite"}"#,
        )
        .unwrap();
        let (tx, _) = mpsc::channel();
        let events = RefCell::new(Vec::new());
        let mut app = Desktop::open(root.clone(), tx, |message| {
            events.borrow_mut().push(message)
        })
        .unwrap();
        let id = app.view.id.clone();
        assert!(app.action(Action::Call {}).is_err());
        assert!(app.action(Action::Preview {}).is_err());
        app.view.choose(Model::Haru, Page::Voice).unwrap();
        assert!(app.action(Action::Call {}).is_err());
        assert!(app.action(Action::Preview {}).is_err());
        app.view.page = Page::Chat;
        app.action(Action::Remember {
            topic: "Boisson".into(),
            text: "Thé".into(),
        })
        .unwrap();
        let note = app.db.notes(&id, now()).unwrap().remove(0).memory.id;
        app.action(Action::New).unwrap();
        assert!(
            app.action(Action::Forget {
                id: note.clone(),
                confirmed: true
            })
            .is_err()
        );
        app.action(Action::Open { id }).unwrap();
        assert!(
            app.action(Action::Forget {
                id: note.clone(),
                confirmed: false
            })
            .is_err()
        );
        app.action(Action::Forget {
            id: note,
            confirmed: true,
        })
        .unwrap();
        assert_eq!(events.borrow().last().unwrap()["recent"], json!([]));
        let count = events.borrow().len();
        app.handle(Input::FromWorker(0, Output::Delta("ancien".into())))
            .unwrap();
        assert_eq!(events.borrow().len(), count);
        drop(app);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deleting_a_discussion_removes_its_data_and_resets_the_current_view() {
        use std::{cell::RefCell, sync::mpsc};
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir_all(root.join("config")).unwrap();
        fs::write(
            root.join("config/defaults.json"),
            r#"{"database":"test.sqlite"}"#,
        )
        .unwrap();
        fs::write(root.join("Cargo.toml"), "[workspace]").unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        let (tx, _) = mpsc::channel();
        let events = RefCell::new(Vec::new());
        let mut app = Desktop::open(root.clone(), tx, |message| {
            events.borrow_mut().push(message)
        })
        .unwrap();

        let first = app.view.id.clone();
        app.action(Action::Remember {
            topic: "Boisson".into(),
            text: "Thé".into(),
        })
        .unwrap();
        app.db
            .begin_workshop(&first, "t1", "brouillon", now())
            .unwrap();
        app.db
            .save_step("t1", 1, &json!({"kind":"reasoning","text":"privé"}))
            .unwrap();
        app.action(Action::New).unwrap();
        let second = app.view.id.clone();
        app.action(Action::Remember {
            topic: "Ville".into(),
            text: "Lyon".into(),
        })
        .unwrap();

        assert!(
            app.action(Action::Delete {
                id: first.clone(),
                confirmed: false
            })
            .is_err()
        );
        assert_eq!(app.db.notes(&first, now()).unwrap().len(), 1);

        app.action(Action::Delete {
            id: first.clone(),
            confirmed: true,
        })
        .unwrap();
        assert_eq!(app.view.id, second);
        assert!(app.db.notes(&first, now()).unwrap().is_empty());
        assert!(app.db.events(&first).unwrap().is_empty());
        let mut steps = Vec::new();
        app.db
            .visit_workshop(&first, now(), |item| steps.push(item))
            .unwrap();
        assert!(steps.is_empty());
        assert_eq!(app.db.notes(&second, now()).unwrap().len(), 1);
        assert!(
            events
                .borrow()
                .iter()
                .any(|event| event["kind"] == "deleted" && event["id"] == first)
        );
        let state = events.borrow().last().cloned().unwrap();
        assert_eq!(state["kind"], "state");
        let recent = state["recent"].as_array().unwrap();
        assert!(recent.iter().all(|s| s["id"] != first));
        assert!(recent.iter().any(|s| s["id"] == second));

        app.proposal = Some(Draft::open(&root).unwrap());
        assert!(
            app.action(Action::Delete {
                id: second.clone(),
                confirmed: true
            })
            .is_err()
        );
        app.proposal = None;
        app.view.page = Page::Chat;
        app.action(Action::Delete {
            id: second.clone(),
            confirmed: true,
        })
        .unwrap();
        assert_ne!(app.view.id, second);
        assert_eq!(app.view.page, Page::Chat);
        assert!(app.db.notes(&second, now()).unwrap().is_empty());
        assert!(app.db.recent("desktop/", now()).unwrap().is_empty());
        assert!(
            app.action(Action::Delete {
                id: second,
                confirmed: true
            })
            .is_err()
        );
        drop(app);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn closing_flushes_last_fragments_and_reopening_only_reads_them() {
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        let file = root.join("journal.sqlite");
        let session = new_id();
        let (tx, _) = std::sync::mpsc::channel();
        {
            let mut app =
                Desktop::with_database(root.clone(), file.clone(), tx.clone(), |_| {}).unwrap();
            app.db
                .begin_workshop(&session, "a", "demande", now())
                .unwrap();
            app.activity.begin("a".into());
            for value in [
                json!({"kind":"writing","path":"x","text":"a"}),
                json!({"kind":"writing","path":"x","text":"abc"}),
                json!({"kind":"reasoning","text":"une "}),
                json!({"kind":"reasoning","text":"suite"}),
            ] {
                app.activity.publish(&app.db, &app.emit, value);
            }
            app.handle(Input::Close).unwrap();
        }
        let events = std::cell::RefCell::new(Vec::new());
        {
            let mut app = Desktop::with_database(root.clone(), file, tx, |event| {
                if event["kind"] == "archiveItem" {
                    events.borrow_mut().push(event["item"].clone());
                }
            })
            .unwrap();
            app.action(Action::Open { id: session }).unwrap();
            assert!(!app.busy && app.worker.is_none() && app.editing.is_none());
        }
        let items = events.borrow();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["complete"], false);
        assert_eq!(items[1]["text"], "abc");
        assert_eq!(items[2]["text"], "une suite");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn workshop_follows_the_selected_local_model() {
        let mut view = View::default();
        assert!(!view.model().supports_workshop());
        for model in [
            Model::Llama,
            Model::Deepseek,
            Model::Nemochonk,
            Model::Qwen4,
            Model::Qwen4Q3,
        ] {
            view.choose(model, Page::Chat).unwrap();
            assert!(view.model().supports_workshop());
            view.choose(Model::Haru, Page::Voice).unwrap();
            assert!(!view.model().supports_workshop());
            view.page = Page::Chat;
            assert_eq!(view.model(), model);
        }
    }

    #[test]
    fn separate_text_and_voice_selection_and_offline_default() {
        let mut v = View::default();
        assert_eq!(v.model(), Model::Simulation);
        assert!(v.choose(Model::Simulation, Page::Voice).is_err());
        assert!(v.choose(Model::Llama, Page::Voice).is_err());
        assert!(v.choose(Model::Deepseek, Page::Voice).is_err());
        assert!(v.choose(Model::Qwen4, Page::Voice).is_err());
        v.choose(Model::Qwen4, Page::Chat).unwrap();
        assert_eq!(v.model().id(), "qwen4");
        assert_eq!(serde_json::to_value(v.model()).unwrap(), "qwen4");
        assert!(v.choose(Model::Qwen4Q3, Page::Voice).is_err());
        v.choose(Model::Qwen4Q3, Page::Chat).unwrap();
        assert_eq!(serde_json::to_value(v.model()).unwrap(), "qwen4q3");
        assert!(v.choose(Model::Nemochonk, Page::Voice).is_err());
        v.choose(Model::Nemochonk, Page::Chat).unwrap();
        assert_eq!(serde_json::to_value(v.model()).unwrap(), "nemochonk");
        assert!(v.choose(Model::Haru, Page::Chat).is_err());
        v.choose(Model::Deepseek, Page::Chat).unwrap();
        v.choose(Model::Haru, Page::Voice).unwrap();
        assert_eq!(v.model(), Model::Haru);
        assert_eq!(v.chat, Model::Deepseek);
    }
    #[test]
    fn only_a_confirmed_revision_can_be_built_or_activated() {
        let (tx, _) = std::sync::mpsc::channel();
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        fs::write(root.join("Cargo.toml"), "").unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        let mut app =
            Desktop::with_database(root.clone(), PathBuf::from(":memory:"), tx, |_| {}).unwrap();
        assert!(
            app.action(Action::Develop {
                thinking: Default::default(),
                image: None,
                text: "Test".into()
            })
            .is_err()
        );
        let mut draft = Draft::open(&root).unwrap();
        draft
            .call(json!({"tool":"write_file","args":{"path":"apps/test.ts","content":"// test"}}))
            .unwrap();
        let revision = draft.revision.clone();
        let candidate = draft.materialize(&root).unwrap();
        assert!(candidate.is_dir());
        app.proposal = Some(draft.clone());
        assert!(
            app.action(Action::TestVersion {
                revision: revision.clone(),
                confirmed: false
            })
            .is_err()
        );
        assert!(
            app.action(Action::TestVersion {
                revision: "périmé".into(),
                confirmed: true
            })
            .is_err()
        );
        assert!(
            app.action(Action::Activate {
                revision: revision.clone(),
                confirmed: true
            })
            .is_err()
        );
        app.editing = Some(draft);
        app.busy = true;
        app.action(Action::Stop).unwrap();
        assert!(app.editing.is_none());
        assert_eq!(app.proposal.as_ref().unwrap().revision, revision);
        app.action(Action::Discard { revision }).unwrap();
        assert!(app.proposal.is_none());
        assert!(!candidate.exists());
        assert!(!root.join("data/atelier/active").exists());
        fs::remove_dir_all(root).unwrap();
    }

    fn quick_fixture() -> (PathBuf, Draft, PathBuf) {
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir_all(root.join("apps/view")).unwrap();
        fs::write(root.join("Cargo.toml"), "[workspace]").unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::write(root.join("apps/view/style.css"), "body{color:red}").unwrap();
        let mut draft = Draft::open(&root).unwrap();
        draft
            .call(json!({"tool":"replace_text","args":{"path":"apps/view/style.css","old":"red","new":"blue"}}))
            .unwrap();
        let dir = draft.materialize(&root).unwrap();
        let binary = dir
            .join("target/debug")
            .join(format!("assistant-desktop{}", std::env::consts::EXE_SUFFIX));
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(&binary, b"fixture").unwrap();
        fs::create_dir_all(dir.join("apps/view/dist")).unwrap();
        fs::write(dir.join("apps/view/dist/view.js"), "compiled").unwrap();
        (root, draft, dir)
    }

    #[test]
    fn quick_acceptance_promotes_the_candidate_and_emits_reload() {
        use std::{cell::RefCell, sync::mpsc};
        let (root, draft, dir) = quick_fixture();
        let (tx, _) = mpsc::channel();
        let events = RefCell::new(Vec::new());
        let mut app =
            Desktop::with_database(root.clone(), PathBuf::from(":memory:"), tx, |event| {
                events.borrow_mut().push(event)
            })
            .unwrap();
        let revision = draft.revision.clone();
        app.proposal = Some(draft);
        app.building = true;
        app.handle(Input::Built(revision, true, "ok".into(), true))
            .unwrap();
        assert!(app.proposal.is_none());
        assert!(!app.building);
        assert!(!dir.exists());
        assert_eq!(
            fs::read_to_string(root.join("apps/view/style.css")).unwrap(),
            "body{color:blue}"
        );
        assert_eq!(
            fs::read_to_string(root.join("apps/view/dist/view.js")).unwrap(),
            "compiled"
        );
        assert!(
            events
                .borrow()
                .iter()
                .any(|event| event["kind"] == "reload")
        );
        assert_eq!(fs::read_dir(root.join("data/atelier")).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_verification_removes_the_candidate_and_keeps_the_report() {
        use std::sync::mpsc;
        let (root, draft, dir) = quick_fixture();
        let (tx, _) = mpsc::channel();
        let mut app =
            Desktop::with_database(root.clone(), PathBuf::from(":memory:"), tx, |_| {}).unwrap();
        let revision = draft.revision.clone();
        app.proposal = Some(draft);
        app.building = true;
        app.handle(Input::Built(revision, false, "échec simulé".into(), false))
            .unwrap();
        assert!(!dir.exists());
        let draft = app.proposal.as_ref().unwrap();
        assert!(!draft.tested);
        assert!(draft.report.contains("échec simulé"));
        assert_eq!(
            fs::read_to_string(root.join("apps/view/style.css")).unwrap(),
            "body{color:red}"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn no_shell_or_tool_commands_in_ipc() {
        for mode in ["instant", "medium", "high", "ultra"] {
            assert!(
                serde_json::from_value::<Action>(json!({"op":"ask","text":"x","thinking":mode}))
                    .is_ok()
            );
        }
        assert!(serde_json::from_value::<Action>(json!({"op":"preview"})).is_ok());
        assert!(serde_json::from_value::<Action>(json!({"op":"call"})).is_ok());
        assert!(
            serde_json::from_value::<Action>(
                json!({"op":"delete","id":"desktop/x","confirmed":true})
            )
            .is_ok()
        );
        for value in [
            json!({"op":"delete","id":"desktop/x"}),
            json!({"op":"delete","id":"desktop/x","confirmed":true,"force":true}),
            json!({"op":"code"}),
            json!({"op":"testVersion","revision":"a"}),
            json!({"op":"activate","revision":"a","confirmed":true,"path":"app.exe"}),
            json!({"op":"develop","text":"x","confirmed":true}),
            json!({"op":"write_file","path":"apps/test.ts"}),
            json!({"op":"call","file":"externe.wav"}),
            json!({"op":"preview","file":"externe.wav"}),
            json!({"op":"ask","text":"x","allowCode":true}),
            json!({"op":"ask","text":"x","thinking":"unlimited"}),
            json!({"op":"develop","text":"x","thinking":-1}),
            json!({"op":"forget","id":"abc"}),
            json!({"op":"select","model":"../../bad","page":"chat"}),
        ] {
            assert!(serde_json::from_value::<Action>(value).is_err());
        }
    }
}
