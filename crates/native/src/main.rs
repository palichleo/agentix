mod audio;
mod gguf;
mod hardware;

use assistant_engine::journal::Result;
use assistant_engine::registry::Model;
use assistant_engine::tasks::ThinkingMode;
use assistant_engine::workflow::{Usage, Workflow};
use assistant_memory::SqliteJournal;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
struct Request {
    id: u64,
    command: Value,
}

#[derive(Deserialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    Open {
        path: PathBuf,
        models: Vec<Model>,
    },
    Register {
        model: Box<Model>,
    },
    Unregister {
        model_id: String,
        engine: Option<String>,
    },
    Models,
    Create {
        task_id: String,
        session_id: String,
        input: String,
        allow_code: bool,
    },
    Prepare {
        task_id: String,
        persona: String,
        #[serde(default)]
        thinking: ThinkingMode,
    },
    Progress {
        task_id: String,
        stage: String,
    },
    Permission {
        task_id: String,
        tool: String,
        permission: String,
    },
    Complete {
        task_id: String,
        text: String,
        usage: Option<Usage>,
    },
    Terminate {
        task_id: String,
        failure: Option<String>,
    },
    Remember {
        session_id: String,
        key: String,
        content: String,
        at: Option<u64>,
        category: String,
    },
    Forget {
        session_id: String,
        id: String,
    },
    Timeline {
        session_id: String,
        at: Option<u64>,
    },
    Events {
        session_id: String,
    },
}

type App = Workflow<SqliteJournal>;

fn execute(app: &mut Option<App>, command: Value) -> Result<Value> {
    // Invalid commands still have a request ID. Don't echo private request fields.
    let action: Action = serde_json::from_value(command).map_err(|_| "Commande native invalide")?;
    if let Action::Open { path, models } = action {
        if app.is_some() {
            return Err("Mémoire déjà ouverte".into());
        }
        let mut workflow = Workflow::new(SqliteJournal::open(&path)?);
        for model in models {
            workflow.registry().register(model)?;
        }
        *app = Some(workflow);
        return Ok(Value::Null);
    }

    let app = app.as_mut().ok_or("Mémoire fermée")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
    Ok(match action {
        Action::Open { .. } => unreachable!(),
        Action::Register { model } => json!(app.registry().register(*model)?),
        Action::Unregister { model_id, engine } => {
            json!(app.registry().unregister(&model_id, engine.as_deref())?)
        }
        Action::Models => json!(app.registry().models().collect::<Vec<_>>()),
        Action::Create {
            task_id,
            session_id,
            input,
            allow_code,
        } => json!(app.create(task_id, session_id, input, allow_code, now)?),
        Action::Prepare {
            task_id,
            persona,
            thinking,
        } => json!(app.prepare(&task_id, &persona, now, thinking)?),
        Action::Progress { task_id, stage } => json!(app.progress(&task_id, stage, now)?),
        Action::Permission {
            task_id,
            tool,
            permission,
        } => json!(app.permission(&task_id, tool, permission, now)?),
        Action::Complete {
            task_id,
            text,
            usage,
        } => json!(app.complete(&task_id, text, usage, now)?),
        Action::Terminate { task_id, failure } => json!(app.terminate(&task_id, failure, now)?),
        Action::Remember {
            session_id,
            key,
            content,
            at,
            category,
        } => json!(app.journal.remember(
            &session_id,
            &key,
            &content,
            at.unwrap_or(now),
            &category
        )?),
        Action::Forget { session_id, id } => json!(app.journal.forget(&session_id, &id)?),
        Action::Timeline { session_id, at } => {
            json!(app.journal.timeline(&session_id, at.unwrap_or(now))?)
        }
        Action::Events { session_id } => json!(app.journal.events(&session_id)?),
    })
}

fn main() -> io::Result<()> {
    // A cold GPU driver should never stall the task loop or the CPU report.
    match std::env::args().nth(1).as_deref() {
        Some("tune") => {
            let samples = serde_json::from_str(&std::env::args().nth(2).unwrap_or_default())?;
            let best = assistant_engine::hardware::fastest_draft(&samples)
                .ok_or_else(|| io::Error::other("Mesures MTP invalides"))?;
            println!("{best}");
            return Ok(());
        }
        Some("audio") => {
            let path = std::env::args_os()
                .nth(2)
                .ok_or_else(|| io::Error::other("WAV absent"))?;
            let tail_ms = std::env::args()
                .nth(3)
                .map(|ms| ms.parse::<u32>())
                .transpose()
                .map_err(|_| io::Error::other("Durée audio invalide"))?;
            println!("{}", audio::inspect(std::fs::File::open(path)?, tail_ms)?);
            return Ok(());
        }
        Some("system") => {
            println!("{}", hardware::system());
            return Ok(());
        }
        Some("hardware") => {
            let margin = std::env::args()
                .nth(2)
                .and_then(|v| v.parse().ok())
                .unwrap_or(1024);
            let required = std::env::args().nth(3).and_then(|v| v.parse().ok());
            let preferred = std::env::args()
                .nth(4)
                .filter(|v| v != "auto")
                .map(|v| v.parse())
                .transpose()
                .map_err(|_| io::Error::other("Index GPU invalide"))?;
            let layout = match (std::env::args().nth(5), std::env::args_os().nth(6)) {
                (None, None) => hardware::Layout::Single,
                (Some(n), Some(mib)) if n == "pair" => hardware::Layout::Pair(
                    mib.to_string_lossy()
                        .parse()
                        .map_err(|_| io::Error::other("Budget GPU invalide"))?,
                    std::env::args()
                        .nth(7)
                        .map(|s| serde_json::from_str(&s))
                        .transpose()?
                        .unwrap_or_else(|| vec![(0, 0)]),
                ),
                (Some(n), Some(file)) => hardware::Layout::Experts(
                    n.parse()
                        .map_err(|_| io::Error::other("Contexte invalide"))?,
                    PathBuf::from(file),
                ),
                _ => return Err(io::Error::other("Placement incomplet")),
            };
            match hardware::gpu(margin, required, preferred, layout) {
                Ok(devices) => println!("{devices}"),
                Err(error) => println!("{}", json!({"gpus":[], "warning":error})),
            }
            return Ok(());
        }
        _ => (),
    }

    let mut app = None;
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let response = match serde_json::from_str::<Request>(&line?) {
            Ok(req) => match execute(&mut app, req.command) {
                Ok(result) => json!({"id": req.id, "result": result}),
                Err(error) => json!({"id": req.id, "error": error.to_string()}),
            },
            Err(e) => {
                json!({"error": format!("Requête native invalide (ligne {}, colonne {})", e.line(), e.column())})
            }
        };
        writeln!(out, "{response}")?;
        out.flush()?;
    }
    Ok(())
}
