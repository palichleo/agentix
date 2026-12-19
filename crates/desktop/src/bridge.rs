use crate::{Input, Model, Result};
use serde::Deserialize;
use serde_json::Value;
use std::{
    env,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::Sender,
    thread,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(tag = "kind", content = "text", rename_all = "camelCase")]
pub enum Output {
    WorkshopTask(String),
    Preview(crate::workshop::Preview),
    Tool(Value),
    Context(crate::workshop::Context),
    CheckStep {
        answer: Option<String>,
    },
    Status(String),
    Device(Vec<u32>),
    Metrics {
        cached: u64,
        prompt: u64,
        generated: u64,
        rate: Option<f64>,
    },
    VoiceProfile(String),
    Heard(String),
    Delta(String),
    Reply(String),
    Done,
    Error(String),
}

pub(crate) fn hidden(exe: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.env_clear();
    for key in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "TEMP",
        "TMP",
        "TMPDIR",
        "LANG",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "ASSISTANT_GPU",
        "ASSISTANT_GPU_MARGIN_MIB",
    ] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd
}

pub fn gpu(root: &Path, selected: &[u32]) -> Option<Vec<Value>> {
    let binary = root
        .join("target/debug")
        .join(format!("assistant-native{}", env::consts::EXE_SUFFIX));
    let out = hidden(binary).arg("hardware").output().ok()?;
    let devices: Value = serde_json::from_slice(&out.stdout).ok()?;
    let cards = devices["gpus"].as_array()?;
    if selected.is_empty() {
        return Some(vec![cards.first()?.clone()]);
    }
    selected
        .iter()
        .map(|&index| cards.iter().find(|gpu| gpu["index"] == index).cloned())
        .collect()
}

pub struct Bridge {
    child: Child,
    pub token: u64,
    pub model: Model,
    pub vision: bool,
    pub gpu_indices: Vec<u32>,
}

impl Bridge {
    pub fn start(
        root: &Path,
        db: &Path,
        session: &str,
        model: Model,
        token: u64,
        events: Sender<Input>,
    ) -> Result<Self> {
        let mut child = hidden("node")
            .current_dir(root)
            .args(["apps/cli/dist/desktop.js", model.id()])
            .env("ASSISTANT_SESSION", session)
            .env("ASSISTANT_DB", db)
            .env("ASSISTANT_PROFILE_ROOT", crate::workshop::base(root))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(
                |_| "Impossible de lancer Node.js. Vérifie l’installation et npm run build.",
            )?;
        let out = child.stdout.take().ok_or("Canal de sortie manquant")?;
        thread::spawn(move || {
            for line in BufReader::new(out)
                .lines()
                .map_while(std::result::Result::ok)
            {
                let Ok(event) = serde_json::from_str::<Output>(&line) else {
                    break;
                };
                if events.send(Input::FromWorker(token, event)).is_err() {
                    return;
                }
            }
            let _ = events.send(Input::FromWorker(
                token,
                Output::Error("Le processus local s’est arrêté.".into()),
            ));
        });
        Ok(Self {
            child,
            token,
            model,
            vision: false,
            gpu_indices: Vec::new(),
        })
    }

    pub fn send(&mut self, message: &Value) -> Result<()> {
        writeln!(
            self.child.stdin.as_mut().ok_or("Session fermée")?,
            "{message}"
        )?;
        Ok(())
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // EOF asks Node to abort, release the microphone, stop llama.cpp and close SQLite.
        drop(self.child.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
