use crate::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::Write,
    net::TcpListener,
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(serde::Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Request {
    Warm {
        id: String,
    },
    Transcribe {
        id: String,
        pcm: String,
    },
    Cancel,
    #[serde(skip)]
    Close,
}

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Server {
    child: Process,
    url: String,
    key: String,
}
fn hidden(path: &str) -> Command {
    let mut c = Command::new(path);
    c.creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

impl Server {
    fn launch() -> Result<Self> {
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let key = uuid::Uuid::new_v4().to_string();
        let n = thread::available_parallelism().map_or(1, usize::from);
        let child = hidden("F:/Moodix/Conversations/engines/dictation/b12977-cpu/llama-server.exe")
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--api-key",
                &key,
                "--offline",
                "--parallel",
                "1",
                "--ctx-size",
                "4096",
                "--threads",
                &(n / 2).clamp(1, 8).to_string(),
                "--threads-batch",
                &((7 * n + 5) / 10).to_string(),
                "--model",
                "F:/Moodix/Modeles/dictation/Qwen3-ASR-1.7B-Q8_0.gguf",
                "--mmproj",
                "F:/Moodix/Modeles/dictation/mmproj-Qwen3-ASR-1.7B-BF16.gguf",
                "--gpu-layers",
                "0",
                "--no-mmproj-offload",
                "--no-webui",
                "--no-warmup",
                "--log-disable",
            ])
            .spawn()
            .map_err(|_| "Serveur CPU de Moodix introuvable.")?;
        Ok(Self {
            child: Process(child),
            url: format!("http://127.0.0.1:{port}"),
            key,
        })
    }
    fn curl(&self, path: &str) -> Command {
        let mut cmd = hidden("C:/Windows/System32/curl.exe");
        cmd.args([
            "-q",
            "--noproxy",
            "*",
            "-fsS",
            "-H",
            &format!("Authorization: Bearer {}", self.key),
            &format!("{}{path}", self.url),
        ]);
        cmd
    }
    fn ready(&mut self) -> Result<bool> {
        if self.child.0.try_wait()?.is_some() {
            return Err("Échec du moteur CPU. Vérifie les fichiers de dictée de Moodix.".into());
        }
        Ok(self
            .curl("/health")
            .args(["--max-time", "1"])
            .status()?
            .success())
    }
    fn transcribe(&self, audio: &[u8]) -> Result<Process> {
        let mut child = Process(
            self.curl("/v1/audio/transcriptions")
                .args([
                    "--max-time",
                    "180",
                    "-F",
                    "model=dictation",
                    "-F",
                    "response_format=json",
                    "-F",
                    "language=fr",
                    "-F",
                    "prompt=Aroula, Haru, Moodix, MiMo, DeepSeek, Qwen, LoRA",
                    "-F",
                    "file=@-;filename=dictee.wav;type=audio/wav",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        child.0.stdin.take().unwrap().write_all(audio)?;
        Ok(child)
    }
}

fn wav(encoded: &str) -> Result<Vec<u8>> {
    if encoded.len() > 5120000 {
        return Err("Deux minutes maximum.".into());
    }
    let pcm = STANDARD.decode(encoded)?;
    if pcm.len() < 8000
        || pcm.len() % 2 != 0
        || !pcm
            .chunks_exact(2)
            .any(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > 64)
    {
        return Err("Aucune parole détectée. Vérifie ton micro.".into());
    }
    let len = pcm.len() as u32;
    let mut data = b"RIFF".to_vec();
    data.extend((36 + len).to_le_bytes());
    data.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data");
    data.extend(len.to_le_bytes());
    data.extend(pcm);
    Ok(data)
}

fn result(child: &mut Process) -> Result<String> {
    if !child.0.wait()?.success() {
        return Err("La transcription locale a échoué.".into());
    }
    let reply: Value = serde_json::from_reader(child.0.stdout.take().unwrap())?;
    let text = latin_seul(&texte_propre(reply["text"].as_str().unwrap_or_default()));
    if text.is_empty() {
        return Err("Aucune parole reconnue.".into());
    }
    Ok(text)
}

pub fn start(
    emit: impl Fn(Value) + Send + 'static,
) -> (mpsc::Sender<Request>, Option<thread::JoinHandle<()>>) {
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let mut server: Option<Server> = None;
        let mut active: Option<String> = None;
        let mut pending = None;
        let mut job: Option<Process> = None;
        let mut since = Instant::now();
        let mut ready = false;
        loop {
            let delay = if job.is_some() || (server.is_some() && !ready) {
                Duration::from_millis(100)
            } else {
                Duration::from_secs(300)
            };
            let request = rx.recv_timeout(delay);
            let tick = || -> Result<Option<String>> {
                match request {
                    Ok(Request::Warm { id }) => {
                        active = Some(id);
                        since = Instant::now();
                        pending = None;
                        if job.take().is_some() {
                            server = None;
                        }
                        if server.is_none() {
                            ready = false;
                            server = Some(Server::launch()?);
                        }
                    }
                    Ok(Request::Transcribe { id, pcm })
                        if active.as_ref() == Some(&id) && job.is_none() =>
                    {
                        pending = Some(wav(&pcm)?);
                    }
                    Ok(Request::Cancel) => {
                        active = None;
                        pending = None;
                        if job.take().is_some() {
                            server = None;
                        }
                    }
                    Ok(Request::Close) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Ok(None);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) if delay.as_secs() == 300 => {
                        server = None;
                        active = None;
                    }
                    _ => {}
                }
                if let Some(engine) = server.as_mut() {
                    if !ready {
                        if since.elapsed().as_secs() > 90 {
                            return Err("Chargement de la dictée trop long.".into());
                        }
                        ready = engine.ready()?;
                    }
                    if ready && let Some(audio) = pending.take() {
                        job = Some(engine.transcribe(&audio)?);
                    }
                    if let Some(process) = job.as_mut()
                        && process.0.try_wait()?.is_some()
                    {
                        return result(process).map(Some);
                    }
                }
                Ok(Some(String::new()))
            };
            let outcome = tick();
            match outcome {
                Ok(None) => break,
                Ok(Some(ref text)) if text.is_empty() => continue,
                _ => {}
            }
            job = None;
            pending = None;
            if outcome.is_err() {
                server = None;
            }
            if let Some(id) = active.take() {
                let packet = match outcome {
                    Ok(text) => json!({"kind":"dictation","id":id,"text":text}),
                    Err(err) => json!({"kind":"dictation","id":id,"error":err.to_string()}),
                };
                emit(packet);
            }
        }
    });
    (tx, Some(handle))
}

// Nettoyage repris de Moodix, moodix-engines/src/dictee.rs.
fn texte_propre(texte: &str) -> String {
    let mut reste = texte.trim_start();
    if reste.len() > 8
        && reste
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("language"))
        && reste[8..].starts_with(char::is_whitespace)
    {
        let apres = reste[8..].trim_start();
        let langue = apres
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(apres.len());
        let suite = apres[langue..].trim_start();
        if langue > 0
            && suite.len() >= 10
            && suite
                .get(..10)
                .is_some_and(|s| s.eq_ignore_ascii_case("<asr_text>"))
        {
            reste = &suite[10..];
        }
    }
    let sans = remplacer_sans_casse(&remplacer_sans_casse(reste, "<asr_text>"), "</asr_text>");
    sans.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn remplacer_sans_casse(texte: &str, motif: &str) -> String {
    let bas = texte.to_ascii_lowercase();
    let mut sortie = String::new();
    let mut position = 0;
    while let Some(trouve) = bas[position..].find(motif) {
        sortie.push_str(&texte[position..position + trouve]);
        position += trouve + motif.len();
    }
    sortie.push_str(&texte[position..]);
    sortie
}
fn latin_seul(texte: &str) -> String {
    let asiatique = |c: char| {
        matches!(c as u32,
            0x2E80..=0x2FDF | 0x3005 | 0x3007 | 0x3021..=0x3029 | 0x3038..=0x303B | 0x3040..=0x30FF | 0x3131..=0x318F
            | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF
            | 0xFF66..=0xFFDC | 0x1100..=0x11FF | 0x20000..=0x3FFFF | 0x31F0..=0x31FF | 0x1B000..=0x1B16F)
    };
    let ponctuation = |c: char| matches!(c, '。' | '、' | '，' | '！' | '？') || c.is_whitespace();
    let mut sortie = String::new();
    let mut caracteres = texte.chars().peekable();
    while let Some(c) = caracteres.next() {
        if asiatique(c) {
            while caracteres.peek().is_some_and(|suivant| asiatique(*suivant)) {
                caracteres.next();
            }
            while caracteres
                .peek()
                .is_some_and(|suivant| ponctuation(*suivant))
            {
                caracteres.next();
            }
            sortie.push(' ');
        } else {
            sortie.push(c);
        }
    }
    sortie.split_whitespace().collect::<Vec<_>>().join(" ")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audio_and_text() {
        assert!(wav(&STANDARD.encode([0; 8000])).is_err());
        let data = wav(&STANDARD.encode([1; 8000])).unwrap();
        assert_eq!(data.len(), 8044);
        assert_eq!(&data[36..40], b"data");
        assert_eq!(
            texte_propre("Language French<asr_text> Ça  marche !</asr_text>"),
            "Ça marche !"
        );
        assert_eq!(texte_propre("Salut à bientôt"), "Salut à bientôt");
    }
    #[test]
    #[ignore = "Serveur CPU Moodix et échantillon PCM local"]
    fn local_cpu() {
        let (tx, rx) = mpsc::channel();
        let (cmd, handle) = start(move |v| tx.send(v).unwrap());
        cmd.send(Request::Warm { id: "1".into() }).unwrap();
        cmd.send(Request::Transcribe {
            id: "1".into(),
            pcm: STANDARD.encode(std::fs::read(std::env::var("DICTATION_PCM").unwrap()).unwrap()),
        })
        .unwrap();
        let reply = rx.recv_timeout(Duration::from_secs(120)).unwrap();
        cmd.send(Request::Close).unwrap();
        handle.unwrap().join().unwrap();
        println!("{reply}");
        assert!(reply["text"].is_string());
    }
}
