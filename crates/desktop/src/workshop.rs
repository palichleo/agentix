//! Only the desktop owns the draft. Model calls never receive filesystem handles.
use crate::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use uuid::Uuid;

mod context_memory;
mod recovery;
mod supervision;
pub use recovery::Context;

type Tree = BTreeMap<String, String>;

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Preview {
    Message { message: String },
    Reasoning { reasoning: String },
    Writing { name: String, args: String },
}

impl Preview {
    pub fn display(self) -> Value {
        match self {
            Self::Message { message } => json!({"kind":"workText","text":message}),
            Self::Reasoning { reasoning } => json!({"kind":"reasoning","text":reasoning}),
            Self::Writing { name, args } => {
                // Close a partial string for display only. Never deserialize as a Request.
                let parse = |s: &str| serde_json::from_str::<Value>(s);
                let Ok(fields) = parse(&args)
                    .or_else(|_| parse(&format!("{args}\"}}")))
                    .or_else(|_| parse(&format!("{args}}}")))
                else {
                    return Value::Null;
                };
                let field = if name == "replace_text" {
                    "new"
                } else {
                    "content"
                };
                let selecting =
                    field == "new" && !fields["old"].is_null() && fields[field].is_null();
                let text = fields[if selecting { "old" } else { field }]
                    .as_str()
                    .unwrap_or_default();
                let path = fields["path"].as_str().unwrap_or_default();
                json!({"kind":"writing","path":&path[..path.floor_char_boundary(180)],"text":text,
                    "selecting":selecting})
            }
        }
    }
}

fn changed_lines(path: &str, before: Option<&str>, after: Option<&str>) -> Value {
    let lines = |s: &str| s.split('\n').count();
    let old = before.unwrap_or_default();
    let new = after.unwrap_or_default();
    let start = old
        .split('\n')
        .zip(new.split('\n'))
        .take_while(|(a, b)| a == b)
        .count();
    let end = old
        .rsplit('\n')
        .zip(new.rsplit('\n'))
        .take(lines(old).min(lines(new)).saturating_sub(start))
        .take_while(|(a, b)| a == b)
        .count();
    let excerpt = |s: &str| {
        s.split('\n')
            .skip(start)
            .take(lines(s) - start - end)
            .collect::<Vec<_>>()
            .join("\n")
    };
    json!({"path":path,"line":start+1,"removed":excerpt(old),"added":excerpt(new)})
}

pub const CANDIDATE: &str = "essai";

pub fn base(root: &Path) -> &Path {
    if root.file_name().and_then(|v| v.to_str()) == Some(CANDIDATE)
        && let Some(atelier) = root.parent()
        && atelier.file_name().and_then(|v| v.to_str()) == Some("atelier")
        && let Some(data) = atelier.parent()
        && data.file_name().and_then(|v| v.to_str()) == Some("data")
        && let Some(parent) = data.parent()
        && parent.join("data/atelier").join(CANDIDATE) == root
    {
        return parent;
    }
    root
}
pub fn preview() -> bool {
    std::env::args().nth(1).as_deref() == Some("--preview")
}
const MAX_FILE: usize = 256 * 1024;
const MAX_TREE: usize = 8 * 1024 * 1024;
const DIRS: [&str; 7] = [
    "apps", "crates", "packages", "scripts", "config", "tests", "docs",
];
const ROOT_FILES: [&str; 9] = [
    "Cargo.toml",
    "Cargo.lock",
    "package.json",
    "package-lock.json",
    "tsconfig.json",
    "tsconfig.base.json",
    "rustfmt.toml",
    "README.md",
    "AGENTS.md",
];

fn eligible(path: &str) -> bool {
    if ROOT_FILES.contains(&path) {
        return true;
    }
    let Some((dir, _)) = path.split_once('/') else {
        return false;
    };
    if !DIRS.contains(&dir) || path.len() > 180 {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".local.json") {
        return false;
    }
    if dir == "config" && path != "config/defaults.json" && !lower.ends_with(".example.json") {
        return false;
    }
    if !matches!(
        lower.rsplit('.').next(),
        Some(
            "ts" | "js"
                | "mjs"
                | "css"
                | "html"
                | "rs"
                | "sql"
                | "md"
                | "ps1"
                | "json"
                | "toml"
                | "svg"
        )
    ) {
        return false;
    }
    lower.split('/').all(|segment| {
        let stem = segment.split('.').next().unwrap_or("");
        !stem.is_empty()
            && !segment.ends_with('.')
            && !matches!(
                stem,
                "con"
                    | "prn"
                    | "aux"
                    | "nul"
                    | "dist"
                    | "target"
                    | "node_modules"
                    | "data"
                    | "secrets"
            )
            && !(stem.len() == 4
                && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.as_bytes()[3].is_ascii_digit())
            && segment
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    })
}

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

fn snapshot(root: &Path) -> Result<Tree> {
    fn collect(root: &Path, rel: &str, tree: &mut Tree, remaining: &mut usize) -> Result<()> {
        for entry in fs::read_dir(root.join(rel))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            let key = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if rel.is_empty()
                && !DIRS.contains(&name.as_str())
                && !ROOT_FILES.contains(&name.as_str())
            {
                continue;
            }
            if name.starts_with('.')
                || matches!(
                    name.as_str(),
                    "target" | "dist" | "node_modules" | "data" | "secrets"
                )
            {
                continue;
            }
            let meta = entry.metadata()?;
            if linked(&meta) {
                continue;
            }
            if meta.is_dir() {
                collect(root, &key, tree, remaining)?;
            } else if meta.is_file() && eligible(&key) {
                if meta.len() > MAX_FILE as u64 {
                    return Err(format!("Source trop volumineuse • {key}").into());
                }
                let content = fs::read_to_string(entry.path())?;
                *remaining = remaining
                    .checked_sub(content.len())
                    .ok_or("Projet trop grand")?;
                tree.insert(key, content);
            }
        }
        Ok(())
    }
    let mut files = Tree::new();
    let mut remaining = MAX_TREE;
    collect(root, "", &mut files, &mut remaining)?;
    if !files.contains_key("Cargo.toml") || !files.contains_key("package.json") {
        return Err("Projet incomplet".into());
    }
    Ok(files)
}

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "args",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Request {
    ListFiles {},
    SearchCode {
        query: String,
    },
    ReadLines {
        path: String,
        start: String,
    },
    RestoreRead {
        #[serde(rename = "ref")]
        id: String,
    },
    ReadFile {
        path: String,
    },
    ReplaceText {
        path: String,
        old: String,
        new: String,
    },
    WriteFile {
        path: String,
        content: String,
    },
    DeleteFile {
        path: String,
    },
    TestReport {},
}

#[derive(Clone)]
pub struct Draft {
    tracker: recovery::Tracker,
    base: Tree,
    files: Tree,
    pub revision: String,
    pub tested: bool,
    pub report: String,
}
impl Draft {
    pub fn open(root: &Path) -> Result<Self> {
        let base = snapshot(root)?;
        Ok(Self {
            tracker: recovery::Tracker::default(),
            files: base.clone(),
            base,
            revision: Uuid::new_v4().to_string(),
            tested: false,
            report: String::new(),
        })
    }
    pub fn changes(&self) -> Vec<&str> {
        self.files
            .keys()
            .filter(|p| self.files.get(*p) != self.base.get(*p))
            .chain(self.base.keys().filter(|p| !self.files.contains_key(*p)))
            .map(String::as_str)
            .collect()
    }
    pub fn review(&self) -> Value {
        let changes = self
            .changes()
            .into_iter()
            .map(|path| {
                json!({
                    "path":path,"before":self.base.get(path),"after":self.files.get(path)
                })
            })
            .collect::<Vec<_>>();
        json!({"revision":self.revision,"files":changes,"report":self.report,"tested":self.tested})
    }
    pub fn activity(&mut self, request: Value, emit: &impl Fn(Value)) -> Value {
        fn clip(text: &str) -> String {
            let end = text.floor_char_boundary(600);
            if end < text.len() {
                format!("{}…", &text[..end])
            } else {
                text.to_owned()
            }
        }
        let args = &request["args"];
        let path = args["path"].as_str().unwrap_or_default().to_owned();
        let title = match request["tool"].as_str().unwrap_or_default() {
            "list_files" => "Inventaire des sources".to_owned(),
            "search_code" => format!(
                "Recherche de « {} »",
                clip(args["query"].as_str().unwrap_or_default())
            ),
            "read_lines" => format!(
                "Lecture · {path} · ligne {}",
                args["start"].as_str().unwrap_or_default()
            ),
            "restore_read" => "Restauration de la lecture".into(),
            "read_file" => format!("Lecture · {path}"),
            "write_file" => format!("Écriture · {path}"),
            "replace_text" => format!("Modification · {path}"),
            "delete_file" => format!("Suppression · {path}"),
            "test_report" => "Lecture du rapport de tests".to_owned(),
            _ => "Appel inconnu".to_owned(),
        };
        emit(json!({"kind":"tool","title":clip(&title)}));
        let before = self.files.get(&path).cloned();
        let result = self
            .call(request)
            .unwrap_or_else(|e| json!({"error":e.to_string()}));
        let detail = if let Some(error) = result["error"].as_str() {
            clip(error)
        } else if let Some(files) = result["files"].as_array() {
            format!(
                "{} fichiers\n{}",
                files.len(),
                files
                    .iter()
                    .take(6)
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        } else if let Some(hits) = result.as_array() {
            if hits.is_empty() {
                "Aucune occurrence".to_owned()
            } else {
                hits.iter()
                    .take(4)
                    .map(|h| {
                        format!(
                            "{} · {}  {}",
                            h["path"].as_str().unwrap_or_default(),
                            h["line"],
                            h["text"].as_str().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        } else if let Some(text) = result.as_str().or_else(|| result["latest"].as_str()) {
            if text.is_empty() {
                "Contenu vide".to_owned()
            } else {
                clip(text)
            }
        } else {
            let after = self.files.get(&path);
            let old = before.as_deref().unwrap_or_default();
            let new = after.map_or("", String::as_str);
            let line = old
                .split('\n')
                .zip(new.split('\n'))
                .take_while(|(a, b)| a == b)
                .count();
            let excerpt = |s: &str| {
                clip(
                    &s.split('\n')
                        .nth(line)
                        .unwrap_or_default()
                        .chars()
                        .take(600)
                        .collect::<String>(),
                )
            };
            if before.as_ref() == after {
                "Aucun changement".to_owned()
            } else {
                format!("Ligne {}\n− {}\n+ {}", line + 1, excerpt(old), excerpt(new))
            }
        };
        self.record(&clip(&title), &detail, result.get("error").is_some());
        let after = self.files.get(&path);
        let change = (before.as_ref() != after)
            .then(|| changed_lines(&path, before.as_deref(), after.map(String::as_str)));
        let display = match &result {
            Value::String(text) => text.clone(),
            Value::Array(hits) if !hits.is_empty() => hits
                .iter()
                .map(|h| {
                    format!(
                        "{} · {}\n{}",
                        h["path"].as_str().unwrap_or_default(),
                        h["line"],
                        h["text"].as_str().unwrap_or_default()
                    )
                })
                .collect::<Vec<_>>()
                .join("\n\n"),
            _ if result["files"].is_array() => result["files"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
            _ => result["latest"].as_str().unwrap_or(&detail).to_owned(),
        };
        emit(
            json!({"kind":"toolResult","detail":detail,"display":display,"failed":result.get("error").is_some(),
            "change":change,"changes":self.changes().len()}),
        );
        result
    }

    pub fn quick(&self) -> bool {
        self.changes().iter().all(|p| {
            !p.starts_with("crates/")
                && !p.ends_with(".rs")
                && !p.contains("tsconfig")
                && !matches!(
                    *p,
                    "Cargo.toml" | "Cargo.lock" | "package.json" | "package-lock.json"
                )
        })
    }

    pub fn card(&self, root: &Path) -> Value {
        let paths = self.changes();
        let mut card = json!({"kind":"proposal","resume":self.prompt(),"revision":self.revision,"paths":paths,"quick":self.quick(),"tested":self.tested,"report":self.report});
        if paths.iter().any(|p| p.starts_with("apps/view/")) {
            match self.preview_html(root) {
                Ok(html) => card["html"] = json!(html),
                Err(e) => card["issue"] = json!(e.to_string()),
            }
        }
        card
    }

    fn preview_html(&self, root: &Path) -> Result<String> {
        let source = |key: &str| {
            self.files
                .get(key)
                .ok_or_else(|| format!("Fichier absent · {key}"))
        };
        let ts = source("apps/view/src/view.ts")?;
        let script = if self.base.get("apps/view/src/view.ts") == Some(ts) {
            fs::read_to_string(root.join("apps/view/dist/view.js"))?
        } else {
            let mut child = crate::bridge::hidden("node")
                .current_dir(base(root))
                .args(["--input-type=commonjs", "-e", include_str!("preview.js")])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            child.stdin.take().unwrap().write_all(ts.as_bytes())?;
            let out = child.wait_with_output()?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).into_owned().into());
            }
            String::from_utf8(out.stdout)?
        };
        Ok(source("apps/view/index.html")?
            .replace("<!--orbit-->", &crate::orbit::illustration())
            .replace("/*style*/", source("apps/view/style.css")?)
            .replace("/*view*/", &script))
    }

    pub fn call(&mut self, raw: Value) -> Result<Value> {
        let req: Request =
            serde_json::from_value(raw).map_err(|_| "Outil ou arguments invalides")?;
        let (path, content) = match req {
            Request::ListFiles {} => {
                return Ok(
                    json!({"files":self.files.keys().collect::<Vec<_>>(),"changed":self.changes()}),
                );
            }
            Request::SearchCode { query } => {
                if query.trim().is_empty() {
                    return Err("Recherche vide".into());
                }
                let mut hits = Vec::new();
                for (path, text) in &self.files {
                    for (n, line) in text.lines().enumerate() {
                        if let Some(pos) = line.find(&query) {
                            let left = line.floor_char_boundary(pos.saturating_sub(96));
                            hits.push(json!({"path":path,"line":n+1,"text":line[left..].chars().take(240).collect::<String>()}));
                            if hits.len() >= 40 {
                                return Ok(json!(hits));
                            }
                        }
                    }
                }
                return Ok(json!(hits));
            }
            Request::TestReport {} => return Ok(json!({"latest":self.report})),
            Request::ReadLines { path, start } => {
                let text = self.files.get(&path).ok_or("Source absente du brouillon")?;
                let line = start
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| "read_lines attend un numéro de ligne entier dans start, par exemple « 1 ».")?
                    .checked_sub(1)
                    .ok_or("Numéro de ligne invalide")?;
                let mut excerpt = String::new();
                for (i, s) in text.lines().enumerate().skip(line).take(100) {
                    if excerpt.len() + s.len() > 12000 {
                        if excerpt.is_empty() {
                            excerpt.push_str(&s[..s.floor_char_boundary(12000)]);
                        }
                        excerpt.push_str(&format!(
                            "\n[Suite ligne {} · utilise search_code pour les lignes longues]",
                            i + 1
                        ));
                        break;
                    }
                    excerpt.push_str(s);
                    excerpt.push('\n');
                }
                return Ok(json!(excerpt));
            }
            Request::RestoreRead { id } => return self.recall(&id),
            Request::ReadFile { path } => {
                return Ok(json!(
                    self.files.get(&path).ok_or("Source absente du brouillon")?
                ));
            }
            Request::WriteFile { path, content } => (path, Some(content)),
            Request::DeleteFile { path } => {
                if !self.files.contains_key(&path) {
                    return Err("Source absente du brouillon".into());
                }
                (path, None)
            }
            Request::ReplaceText { path, old, new } => {
                let text = self.files.get(&path).ok_or("Source absente du brouillon")?;
                if old.is_empty() || text.matches(&old).take(2).count() != 1 {
                    return Err(
                        "Le texte recherché doit apparaître exactement une fois. Relis le fichier."
                            .into(),
                    );
                }
                let edited = text.replacen(&old, &new, 1);
                (path, Some(edited))
            }
        };
        if !eligible(&path)
            || self
                .base
                .keys()
                .chain(self.files.keys())
                .any(|p| p != &path && p.eq_ignore_ascii_case(&path))
        {
            return Err("Chemin de source interdit ou ambigu".into());
        }
        if self.files.get(&path) == content.as_ref() {
            return Ok(json!({"draft":true,"changed":self.changes(),"unchanged":true}));
        }
        if let Some(text) = content {
            if text.len() > MAX_FILE
                || text.contains('\0')
                || self.files.values().map(String::len).sum::<usize>() + text.len()
                    - self.files.get(&path).map_or(0, String::len)
                    > MAX_TREE
            {
                return Err("Source invalide ou trop volumineuse".into());
            }
            self.files.insert(path, text);
        } else {
            self.files.remove(&path);
        }
        self.revision = Uuid::new_v4().to_string();
        self.tested = false;
        Ok(json!({"draft":true,"changed":self.changes()}))
    }

    pub fn materialize(&self, root: &Path) -> Result<PathBuf> {
        if self.changes().is_empty() {
            return Err("Aucun changement à tester".into());
        }
        if snapshot(root)? != self.base {
            return Err(
                "Les sources ont changé sur disque. Abandonne le brouillon et recommence.".into(),
            );
        }
        let dir = candidate(root)?;
        clear_candidate_path(&dir)?;
        fs::create_dir(&dir)?;
        let result = (|| -> Result<()> {
            for (path, text) in &self.files {
                let file = dir.join(path);
                fs::create_dir_all(file.parent().unwrap())?;
                fs::File::create_new(file)?.write_all(text.as_bytes())?;
            }
            // Binary assets stay outside the editable text snapshot.
            if self.files.contains_key("crates/desktop/build.rs") {
                fs::File::create_new(dir.join("crates/desktop/assistant.ico"))?
                    .write_all(include_bytes!("../assistant.ico"))?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = fs::remove_dir_all(&dir);
            return Err(e);
        }
        Ok(dir)
    }
    pub fn verify(&self, root: &Path) -> Result<()> {
        let dir = candidate(root)?;
        if snapshot(root)? != self.base || snapshot(&dir)? != self.files || !binary(&dir).is_file()
        {
            return Err("Version modifiée ou incomplète. Relance les tests.".into());
        }
        Ok(())
    }
}

fn storage(base: &Path) -> Result<PathBuf> {
    let mut path = base.to_owned();
    for dir in ["data", "atelier"] {
        path.push(dir);
        if !path.try_exists()? {
            fs::create_dir(&path)?
        }
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_dir() || linked(&meta) {
            return Err("Dossier d’atelier indirect".into());
        }
    }
    Ok(path)
}
pub fn candidate(base: &Path) -> Result<PathBuf> {
    let path = storage(base)?.join(CANDIDATE);
    if path.try_exists()? {
        let meta = fs::symlink_metadata(&path)?;
        if linked(&meta) || !meta.is_dir() {
            return Err("Essai invalide".into());
        }
    }
    Ok(path)
}
fn binary(dir: &Path) -> PathBuf {
    dir.join("target/debug")
        .join(format!("assistant-desktop{}", std::env::consts::EXE_SUFFIX))
}
fn ensure_candidate_unlocked(dir: &Path) -> Result<()> {
    let lock = dir.join("essai.lock");
    if !lock.try_exists()? {
        return Ok(());
    }
    let meta = fs::symlink_metadata(&lock)?;
    if linked(&meta) || !meta.is_file() {
        return Err("Verrou d’essai invalide".into());
    }
    let file = fs::OpenOptions::new().read(true).write(true).open(lock)?;
    if file.try_lock().is_err() {
        return Err("Ferme la fenêtre d’essai avant de continuer.".into());
    }
    Ok(())
}
fn clear_candidate_path(dir: &Path) -> Result<()> {
    if !dir.try_exists()? {
        return Ok(());
    }
    let meta = fs::symlink_metadata(dir)?;
    if linked(&meta) || !meta.is_dir() {
        return Err("Essai invalide".into());
    }
    ensure_candidate_unlocked(dir)?;
    fs::remove_dir_all(dir).map_err(|_| "Ferme la fenêtre d’essai avant de continuer.".into())
}
pub fn clear_candidate(base: &Path) -> Result<()> {
    let dir = candidate(base)?;
    clear_candidate_path(&dir)
}
pub fn preview_lock(root: &Path) -> Result<fs::File> {
    let path = root.join("essai.lock");
    if let Ok(meta) = fs::symlink_metadata(&path)
        && (linked(&meta) || !meta.is_file())
    {
        return Err("Verrou d’essai invalide.".into());
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.try_lock()
        .map_err(|_| "Cet essai est déjà ouvert dans une autre fenêtre.".to_string())?;
    Ok(file)
}
pub fn launch_candidate(base: &Path) -> Result<()> {
    let dir = candidate(base)?;
    if !binary(&dir).is_file() {
        return Err("Essai absent. Relance les tests.".into());
    }
    drop(preview_lock(&dir)?);
    Command::new(binary(&dir))
        .current_dir(&dir)
        .arg("--preview")
        .spawn()?;
    Ok(())
}
pub fn restart_helper(base: &Path) -> Result<std::process::Child> {
    const SCRIPT: &str = r#"
const fs = require('node:fs'), path = require('node:path'), cp = require('node:child_process');
const root = process.env.ATELIER_ROOT, pid = Number(process.env.ATELIER_PID);
const dir = path.join(root, 'data', 'atelier', 'essai');
const pause = ms => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
const alive = p => { try { process.kill(p, 0); return true } catch { return false } };
for (let i = 0; alive(pid); i++) pause(100);
const ext = process.platform === 'win32' ? '.exe' : '';
const copy = (from, to) => {
  for (let i = 0; i < 200; i++) {
    try { fs.copyFileSync(from, to); return true } catch { pause(100) }
  }
  return false;
};
for (const name of ['assistant-desktop', 'assistant-native']) {
  const from = path.join(dir, 'target', 'debug', name + ext);
  const to = path.join(root, 'target', 'debug', name + ext);
  if (fs.existsSync(from)) copy(from, to);
}
for (let i = 0; i < 100 && fs.existsSync(dir); i++) {
  try { fs.rmSync(dir, { recursive: true, force: true }) } catch {}
  if (fs.existsSync(dir)) pause(100);
}
const exe = path.join(root, 'target', 'debug', 'assistant-desktop' + ext);
const child = cp.spawn(exe, [], { cwd: root, detached: true, stdio: 'ignore' });
child.unref();
"#;
    crate::bridge::hidden("node")
        .args(["--input-type=commonjs", "-e", SCRIPT])
        .env("ATELIER_ROOT", base)
        .env("ATELIER_PID", std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Redémarrage impossible · {e}").into())
}
fn target_path(root: &Path, rel: &str) -> Result<PathBuf> {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains('\\') || p.contains(':'))
    {
        return Err("Chemin de sortie invalide".into());
    }
    let mut path = root.to_owned();
    for (i, part) in parts.iter().enumerate() {
        path.push(part);
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if linked(&meta) {
                return Err("Chemin de sortie indirect".into());
            }
            if i + 1 < parts.len() && !meta.is_dir() {
                return Err("Chemin de sortie invalide".into());
            }
        }
    }
    Ok(path)
}
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or("Chemin de sortie invalide")?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".atelier-{}.tmp", Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut file = fs::File::create_new(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
fn collect_files(root: &Path, rel: &str, out: &mut Vec<(String, Vec<u8>)>) -> Result<()> {
    for entry in fs::read_dir(root.join(rel))? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if linked(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let child = format!("{rel}/{name}");
        if meta.is_dir() {
            collect_files(root, &child, out)?;
        } else if meta.is_file() {
            out.push((child.clone(), fs::read(root.join(&child))?));
        }
    }
    Ok(())
}
fn find_dist(root: &Path, rel: &str, depth: usize, out: &mut Vec<(String, Vec<u8>)>) -> Result<()> {
    if depth > 2 {
        return Ok(());
    }
    let dir = root.join(rel);
    if !dir.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if linked(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let child = format!("{rel}/{name}");
        if meta.is_dir() {
            if name == "dist" {
                collect_files(root, &child, out)?;
            } else {
                find_dist(root, &child, depth + 1, out)?;
            }
        }
    }
    Ok(())
}
fn collect_outputs(candidate: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    for top in ["apps", "packages", "tests"] {
        find_dist(candidate, top, 0, &mut out)?;
    }
    Ok(out)
}
pub(super) fn commit(draft: &Draft, root: &Path, quick: bool) -> Result<()> {
    let dir = candidate(root)?;
    ensure_candidate_unlocked(&dir)?;
    if snapshot(root)? != draft.base || snapshot(&dir)? != draft.files || !binary(&dir).is_file() {
        return Err("Version modifiée ou incomplète. Relance les tests.".into());
    }
    let mut ops: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    for path in draft.changes() {
        ops.push((
            path.to_owned(),
            draft.files.get(path).map(|text| text.as_bytes().to_vec()),
        ));
    }
    for (path, bytes) in collect_outputs(&dir)? {
        ops.push((path, Some(bytes)));
    }
    let mut backups: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
    let applied = (|| -> Result<()> {
        for (rel, after) in &ops {
            let target = target_path(root, rel)?;
            let before = if target.try_exists()? {
                Some(fs::read(&target)?)
            } else {
                None
            };
            backups.push((target.clone(), before));
            match after {
                Some(bytes) => write_atomic(&target, bytes)?,
                None => {
                    if target.try_exists()? {
                        fs::remove_file(&target)?;
                    }
                }
            }
        }
        Ok(())
    })();
    if let Err(e) = applied {
        for (target, before) in backups.into_iter().rev() {
            match before {
                Some(bytes) => {
                    let _ = write_atomic(&target, &bytes);
                }
                None => {
                    let _ = fs::remove_file(&target);
                }
            }
        }
        return Err(e);
    }
    if quick {
        fs::remove_dir_all(&dir)
            .map_err(|_| "Impossible de supprimer le dossier d’essai.".to_string())?;
    }
    Ok(())
}
pub fn prepare_quick(root: &Path, dir: &Path) -> Result<(bool, String)> {
    let output = crate::bridge::hidden("node")
        .current_dir(dir)
        .arg(base(root).join("node_modules/typescript/bin/tsc"))
        .arg("-b")
        .output()?;
    if !output.status.success() {
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return Ok((false, log.chars().take(6000).collect()));
    }
    for file in [
        "apps/view/index.html",
        "apps/view/style.css",
        "apps/view/dist/view.js",
        "apps/cli/dist/desktop.js",
    ] {
        if !dir.join(file).is_file() {
            return Err(format!("Fichier manquant · {file}").into());
        }
    }
    let target = dir.join("target/debug");
    fs::create_dir_all(&target)?;
    for name in ["assistant-desktop", "assistant-native"] {
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        fs::copy(root.join("target/debug").join(&file), target.join(file))?;
    }
    Ok((true, "TypeScript vérifié".into()))
}

pub fn build(dir: &Path) -> Result<(bool, String)> {
    let log = dir.join("verification.log");
    let file = fs::File::create_new(&log)?;
    let mut cmd = Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" });
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.env_clear();
    for name in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "HOME",
        "TMP",
        "TEMP",
        "TMPDIR",
        "LANG",
        "CARGO_HOME",
        "RUSTUP_HOME",
    ] {
        if let Some(v) = std::env::var_os(name) {
            cmd.env(name, v);
        }
    }
    let status = cmd
        .current_dir(dir)
        .args(["test", "--offline"])
        .env("CARGO_NET_OFFLINE", "true")
        .env("npm_config_offline", "true")
        .env("CARGO_PROFILE_DEV_DEBUG", "0")
        .env("CARGO_INCREMENTAL", "0")
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(file)
        .status()?;
    // This directory was created exclusively for this build. Keep the final
    // binaries, never traverse links or clean the running application's target.
    let target = dir.join("target");
    let debug = target.join("debug");
    if base(dir) != dir
        && [dir, &target, &debug]
            .iter()
            .all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !linked(&m)))
    {
        for name in ["build", "deps", "incremental", ".fingerprint"] {
            let path = debug.join(name);
            if fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir() && !linked(&m)) {
                let _ = fs::remove_dir_all(path);
            }
        }
    }
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(log)?;
    file.seek(SeekFrom::Start(file.metadata()?.len().saturating_sub(6000)))?;
    let mut tail = Vec::new();
    file.take(6000).read_to_end(&mut tail)?;
    Ok((
        status.success(),
        String::from_utf8_lossy(&tail).into_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap()
            .join("target")
            .join(Uuid::new_v4().to_string());
        fs::create_dir_all(root.join("apps/view")).unwrap();
        fs::create_dir_all(root.join("config")).unwrap();
        for (path, text) in [
            ("Cargo.toml", "[workspace]"),
            ("package.json", "{}"),
            ("apps/view/style.css", "body{color:red}"),
            ("config/test.local.json", "private"),
        ] {
            fs::write(root.join(path), text).unwrap();
        }
        root
    }

    #[test]
    fn nemochonk_restores_a_long_request_and_keeps_the_larger_tool_history() {
        let root = project();
        let mut draft = Draft::open(&root).unwrap();
        let prompt = "é".repeat(44_000);
        draft.begin(
            &format!("desktop/{}", Uuid::new_v4()),
            crate::Model::Nemochonk,
            &prompt,
        );
        draft.save(&root).unwrap();
        let (restored, _, model) = Draft::restore(&root).unwrap().unwrap();
        assert_eq!(model, crate::Model::Nemochonk);
        assert_eq!(restored.prompt(), Some(prompt.as_str()));
        let ctx = json!({"groups":[20000,20000,16000],"room":94208,"fixed":1000,"used":57000,"force":false});
        let plan = restored
            .context(serde_json::from_value(ctx).unwrap())
            .unwrap();
        assert_eq!(plan["drop"], 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn interrupted_read_only_task_can_restart_after_a_source_update() {
        let root = project();
        let session = format!("desktop/{}", Uuid::new_v4());
        let mut d = Draft::open(&root).unwrap();
        d.begin(&session, crate::Model::Nemochonk, "Change la couleur");
        d.guarded_call(
            json!({"tool":"read_file","args":{"path":"apps/view/style.css"}}),
            &|_| {},
        )
        .unwrap();
        d.save(&root).unwrap();
        fs::write(root.join("apps/view/style.css"), "new").unwrap();
        let (mut copy, id, _) = Draft::restore(&root).unwrap().unwrap();
        assert_eq!(id, session);
        assert_eq!(copy.prompt(), Some("Change la couleur"));
        assert_eq!(copy.files["apps/view/style.css"], "new");
        assert_ne!(copy.revision, d.revision);
        let ctx = json!({"groups":[],"room":12000,"fixed":200,"used":0,"force":false});
        assert_eq!(
            copy.context(serde_json::from_value(ctx).unwrap()).unwrap()["summary"],
            ""
        );
        copy.save(&root).unwrap();
        assert!(d.save(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn supervision_rejects_text_calls_and_checks_revision_before_commit() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        d.begin("s", crate::Model::Nemochonk, "Modifie la couleur");
        let path = "apps/view/style.css";
        let sample = json!({"tool":"replace_text","args":{"path":path,"old":"red","new":"blue"}});
        for text in [
            sample.to_string(),
            format!("Voici le résultat\n```json\n{sample}\n```"),
            r#"[{"function":{"name":"replace_text","arguments":"{}"}}]"#.to_owned(),
            r#"Je vérifie.[TOOL_CALLS]read_lines[ARGS]{"path":"config/defaults.json","start_line":1}"#
                .to_owned(),
            "J’ai modifié le fichier.".to_owned(),
        ] {
            assert_eq!(d.check_step(Some(&text))["retry"], "answer");
        }
        assert!(d.changes().is_empty());
        assert!(d.check_step(Some(r#"{"theme":"blue"}"#))["text"].is_string());
        d.guarded_call(sample, &|_| {}).unwrap();
        assert_eq!(
            d.check_step(Some("J’ai modifié `apps/view/index.html`."))["retry"],
            "answer"
        );
        assert_eq!(d.check_step(Some("Tests réussis."))["retry"], "answer");
        assert!(
            d.check_step(Some("Je ne peux pas garantir que les tests passent."))["text"]
                .is_string()
        );
        let accepted = d.check_step(Some("J'ai modifié apps/view/style.css."));
        assert!(
            accepted["text"]
                .as_str()
                .unwrap()
                .contains("Tests non validés")
        );
        d.begin("s", crate::Model::Nemochonk, "Ajoute un bouton");
        assert_eq!(
            d.check_step(Some("J'ai ajouté le bouton."))["retry"],
            "answer"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn source_examples_are_discoverable_without_echoing_calls() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        let sample =
            r#"example({"tool":"write_file","args":{"path":"apps/x.ts","content":"sample"}})"#;
        d.files.insert("apps/example.ts".into(), sample.to_owned());
        let found = d
            .guarded_call(
                json!({"tool":"search_code","args":{"query":"write_file"}}),
                &|_| {},
            )
            .unwrap();
        assert_eq!(found[0]["path"], "apps/example.ts");
        assert_eq!(found[0]["line"], 1);
        assert!(!found.to_string().contains("apps/x.ts"));
        let line = d
            .guarded_call(
                json!({"tool":"read_lines","args":{"path":"apps/example.ts","start":"1"}}),
                &|_| {},
            )
            .unwrap();
        assert_eq!(line.as_str().unwrap().trim(), sample);
        assert!(!d.files.contains_key("apps/x.ts"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reasoning_loop_interrupts_one_step_and_rejects_its_calls() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        d.start_step();
        let fragment = "Peut-être que ce n'est pas le premier, mais sur la deuxième carte ? ";
        let stops = (0..35).filter(|_| d.observe_reasoning(fragment)).count();
        assert_eq!(stops, 1);
        assert_eq!(d.check_step(None)["retry"], "reasoning");
        assert_eq!(d.check_step(Some("Terminé"))["retry"], "reasoning");
        d.start_step();
        assert!(!d.observe_reasoning("Je vérifie le changement."));
        assert_eq!(d.check_step(None)["ok"], true);
        let mut terms: Vec<_> = (0..60).map(|i| format!("terme{i}")).collect();
        for _ in 0..3 {
            d.start_step();
            terms.reverse();
            d.observe_reasoning(&terms.join(" "));
        }
        d.start_step();
        assert!(d.tracker.supervision.exhausted());
        assert!(
            !serde_json::to_string(&d.tracker)
                .unwrap()
                .contains("terme42")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn varied_exploration_ends_in_a_report_and_no_op_cannot_reset_it() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        let plan = |d: &Draft| {
            d.context(
                serde_json::from_value(
                    json!({"groups":[20],"room":12000,"fixed":200,"used":0,"force":false}),
                )
                .unwrap(),
            )
            .unwrap()
        };
        for n in 0..31 {
            d.guarded_call(
                json!({"tool":"search_code","args":{"query":format!("different{n}")}}),
                &|_| {},
            )
            .unwrap();
        }
        assert_eq!(plan(&d)["direct"], true);
        assert_eq!(plan(&d)["finish"], false);
        let rev = d.revision.clone();
        d.guarded_call(json!({"tool":"write_file","args":{"path":"apps/view/style.css","content":"body{color:red}"}}),&|_| {}).unwrap();
        assert_eq!(d.revision, rev);
        assert_eq!(plan(&d)["finish"], true);
        assert!(
            d.guarded_call(json!({"tool":"list_files","args":{}}), &|_| {})
                .unwrap()["warning"]
                .is_string()
        );
        assert!(d.changes().is_empty());
        d.guarded_call(json!({"tool":"write_file","args":{"path":"apps/example.ts","content":"const value = 2"}}),&|_| {}).unwrap();
        assert_eq!(plan(&d)["finish"], false);
        assert!(
            plan(&d)["summary"]
                .as_str()
                .unwrap()
                .contains("const value = 2")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn varied_reads_prompt_action_without_forcing_a_write() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        let search = |i| json!({"tool":"search_code","args":{"query":format!("probe{i}")}});
        for i in 0..15 {
            assert!(d.guarded_call(search(i), &|_| {}).unwrap()["warning"].is_null());
        }
        let warning = d.guarded_call(search(15), &|_| {}).unwrap();
        assert!(warning["warning"].is_string());
        assert!(warning.get("result").is_some());
        assert!(d.changes().is_empty());
        d.guarded_call(json!({"tool":"replace_text","args":{"path":"apps/view/style.css","old":"red","new":"blue"}}), &|_| {}).unwrap();
        assert!(d.guarded_call(search(16), &|_| {}).unwrap()["warning"].is_null());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recovery_restores_exact_draft_without_granting_approval() {
        let root = project();
        let session = format!("desktop/{}", Uuid::new_v4());
        let mut d = Draft::open(&root).unwrap();
        d.begin(&session, crate::Model::Qwen4Q3, "Modifie la couleur");
        d.attach(Some("data:image/jpeg;base64,/9j/2Q==".into()));
        d.save(&root).unwrap();
        let mut stale = d.clone();
        let write = json!({"tool":"replace_text","args":{"path":"apps/view/style.css","old":"red","new":"blue"}});
        d.guarded_call(write, &|_| {}).unwrap();
        d.tested = true;
        d.save(&root).unwrap();
        assert!(stale.save(&root).is_err());
        assert!(stale.clear_save(&root).is_err());
        let (mut copy, id, model) = Draft::restore(&root).unwrap().unwrap();
        assert_eq!(id, session);
        assert_eq!(model, crate::Model::Qwen4Q3);
        assert_eq!(copy.prompt(), Some("Modifie la couleur"));
        assert_eq!(
            copy.image().as_deref(),
            Some("data:image/jpeg;base64,/9j/2Q==")
        );
        assert_eq!(copy.files, d.files);
        assert!(!copy.tested);
        let plan = copy
            .context(
                serde_json::from_value(
                    json!({"groups":[],"room":12000,"fixed":200,"used":0,"force":false}),
                )
                .unwrap(),
            )
            .unwrap();
        assert!(plan["summary"].as_str().unwrap().contains("blue"));
        copy.finish(&root).unwrap();
        assert!(Draft::restore(&root).unwrap().unwrap().0.image().is_none());
        assert!(Draft::restore(&root).unwrap().unwrap().0.prompt().is_none());
        fs::write(root.join("apps/view/style.css"), "changed").unwrap();
        assert!(Draft::restore(&root).is_err());
        copy.clear_save(&root).unwrap();
        assert!(Draft::restore(&root).unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cycles_warn_then_stop_but_real_progress_is_unbounded() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        let read = json!({"tool":"read_file","args":{"path":"apps/view/style.css"}});
        for n in 0..180 {
            let write = json!({"tool":"write_file","args":{"path":"apps/view/style.css","content":n.to_string()}});
            d.guarded_call(write, &|_| {}).unwrap();
            assert_eq!(
                d.guarded_call(read.clone(), &|_| {}).unwrap(),
                n.to_string()
            );
        }
        let other = json!({"tool":"list_files","args":{}});
        for _ in 0..2 {
            d.guarded_call(other.clone(), &|_| {}).unwrap();
            d.guarded_call(read.clone(), &|_| {}).unwrap();
        }
        let warning = d.guarded_call(other.clone(), &|_| {}).unwrap();
        assert!(warning["warning"].is_string());
        d.guarded_call(read, &|_| {}).unwrap();
        assert!(d.guarded_call(other, &|_| {}).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn burst_of_failures_warns_then_stops() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        let expired =
            |n: usize| json!({"tool":"restore_read","args":{"ref":(900 + n).to_string()}});
        for n in 0..7 {
            let result = d.guarded_call(expired(n), &|_| {}).unwrap();
            assert!(result["error"].is_string());
        }
        let first = d.guarded_call(expired(7), &|_| {}).unwrap();
        assert!(first["warning"].is_string());
        let second = d.guarded_call(expired(8), &|_| {}).unwrap();
        assert!(second["warning"].is_string());
        assert!(d.guarded_call(expired(9), &|_| {}).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repeated_reads_of_same_path_warn_then_stop() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        d.guarded_call(
            json!({"tool":"read_file","args":{"path":"apps/view/style.css"}}),
            &|_| {},
        )
        .unwrap();
        let restore = |ref_id: &str| json!({"tool":"restore_read","args":{"ref":ref_id}});
        for ref_id in ["1", "01"] {
            let result = d.guarded_call(restore(ref_id), &|_| {}).unwrap();
            assert!(result["warning"].is_null());
        }
        let first = d.guarded_call(restore("001"), &|_| {}).unwrap();
        assert!(first["warning"].is_string());
        let second = d.guarded_call(restore("0001"), &|_| {}).unwrap();
        assert!(second["warning"].is_string());
        assert!(d.guarded_call(restore("00001"), &|_| {}).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn loop_counters_survive_a_resume_and_reset_for_a_new_request() {
        let root = project();
        let session = format!("desktop/{}", Uuid::new_v4());
        let mut d = Draft::open(&root).unwrap();
        d.begin(&session, crate::Model::Nemochonk, "Change la couleur");
        let read = json!({"tool":"read_file","args":{"path":"apps/view/style.css"}});
        let restore = |ref_id: &str| json!({"tool":"restore_read","args":{"ref":ref_id}});
        d.guarded_call(read.clone(), &|_| {}).unwrap();
        for ref_id in ["1", "01", "001"] {
            d.guarded_call(restore(ref_id), &|_| {}).unwrap();
        }
        d.save(&root).unwrap();
        let (mut copy, id, model) = Draft::restore(&root).unwrap().unwrap();
        copy.begin(&id, model, "Change la couleur");
        let continued = copy.guarded_call(restore("0001"), &|_| {}).unwrap();
        assert!(continued["warning"].is_string());
        assert!(copy.guarded_call(restore("00001"), &|_| {}).is_err());
        let mut fresh = Draft::open(&root).unwrap();
        fresh.begin(&session, crate::Model::Nemochonk, "Change la couleur");
        fresh.guarded_call(read.clone(), &|_| {}).unwrap();
        fresh.guarded_call(restore("1"), &|_| {}).unwrap();
        fresh.guarded_call(restore("01"), &|_| {}).unwrap();
        fresh.begin(&session, crate::Model::Nemochonk, "Autre demande");
        let unrelated = fresh.guarded_call(read, &|_| {}).unwrap();
        assert!(unrelated["warning"].is_null());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn context_keeps_complete_recent_groups_and_reacts_to_usage() {
        let root = project();
        let d = Draft::open(&root).unwrap();
        let plan = |groups: Vec<usize>, used: usize, force: bool| {
            d.context(
                serde_json::from_value(
                    json!({"groups":groups,"room":14000,"fixed":1000,"used":used,"force":force}),
                )
                .unwrap(),
            )
            .unwrap()["drop"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(plan(vec![1000, 2000], 0, false), 0);
        assert_eq!(plan(vec![9000, 2000, 1000], 0, false), 1);
        assert_eq!(plan(vec![4000, 2000], 12000, false), 1);
        assert_eq!(plan(vec![4000, 2000], 0, true), 1);
        assert_eq!(plan(vec![1000000], 0, false), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preview_is_plain_text_and_changes_cover_the_whole_edit() {
        let preview = Preview::Writing {
            name: "replace_text".into(),
            args: r#"{"path":"x.rs","old":"old","new":"a\nb"#.into(),
        };
        assert_eq!(
            preview.display(),
            json!({"kind":"writing","path":"x.rs","text":"a\nb","selecting":false})
        );
        let diff = changed_lines("x.rs", Some("a\nb\nc\nd"), Some("a\ne\nf\nd"));
        assert_eq!(diff["removed"], "b\nc");
        assert_eq!(diff["added"], "e\nf");
        assert_eq!(diff["line"], 2);
    }

    #[test]
    fn adaptive_reads_are_reversible_and_revision_aware() {
        let root = project();
        let path = "apps/view/style.css";
        let text = format!(
            "{}\nswell-target {{ color:blue }}",
            "/* padding */\n".repeat(900)
        );
        fs::write(root.join(path), &text).unwrap();
        let mut d = Draft::open(&root).unwrap();
        d.begin(
            &format!("desktop/{}", Uuid::new_v4()),
            crate::Model::Qwen4Q3,
            "swell-target",
        );
        let read = json!({"tool":"read_file","args":{"path":path}});
        let excerpt = d.guarded_call(read.clone(), &|_| {}).unwrap();
        assert!(excerpt.as_str().unwrap().contains("color:blue"));
        assert!(excerpt.as_str().unwrap().len() < 1000);
        assert!(
            d.guarded_call(read.clone(), &|_| {})
                .unwrap()
                .as_str()
                .unwrap()
                .contains("Inchangé")
        );
        let restore = json!({"tool":"restore_read","args":{"ref":"1"}});
        assert_eq!(d.call(restore.clone()).unwrap(), text);
        d.call(json!({"tool":"replace_text","args":{"path":path,"old":"blue","new":"red"}}))
            .unwrap();
        assert!(
            d.guarded_call(read, &|_| {})
                .unwrap()
                .as_str()
                .unwrap()
                .contains("color:red")
        );
        d.save(&root).unwrap();
        let mut saved = Draft::restore(&root).unwrap().unwrap().0;
        assert_eq!(saved.call(restore).unwrap()["obsolete"], true);
        assert!(saved.recall("999").is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn activity_describes_real_changes_and_errors() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        let events = std::cell::RefCell::new(Vec::new());
        let emit = |v: Value| events.borrow_mut().push(v);
        let request = json!({"tool":"replace_text","args":{"path":"apps/view/style.css","old":"red","new":"blue"}});
        d.activity(request.clone(), &emit);
        assert!(d.quick());
        d.activity(request, &emit);
        let log = events.borrow();
        assert_eq!(log.len(), 4);
        assert!(log[0]["title"].as_str().unwrap().contains("style.css"));
        assert_eq!(
            log[1]["detail"],
            "Ligne 1\n− body{color:red}\n+ body{color:blue}"
        );
        assert_eq!(log[3]["failed"], true);
        assert_eq!(log[1]["changes"], 1);
        assert_eq!(log[1]["change"]["added"], "body{color:blue}");
        assert!(log[3]["change"].is_null());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn paths_and_tools_cannot_escape_the_source_copy() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        let found = d
            .call(json!({"tool":"search_code","args":{"query":"color:red"}}))
            .unwrap();
        assert_eq!(found[0]["path"], "apps/view/style.css");
        assert_eq!(found[0]["line"], 1);
        for path in [
            "apps/../config/test.local.json",
            "apps/x/../../src.rs",
            "apps/C:foo.ts",
            "apps/CON.rs",
            "apps/x\\foo.ts",
            "config/test.local.json",
            "data/memory/assistant.sqlite",
            "scripts/.env",
            "tests/dist/index.js",
            "/etc/passwd",
            "apps/a.local.JSON",
            "apps/view/STYLE.css",
        ] {
            assert!(
                d.call(json!({"tool":"write_file","args":{"path":path,"content":"x"}}))
                    .is_err(),
                "{path}"
            );
        }
        assert!(
            d.call(json!({"tool":"read_file","args":{"path":"config/test.local.json"}}))
                .is_err()
        );
        assert!(d.call(json!({"tool":"activate","args":{}})).is_err());
        assert!(d.changes().is_empty());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn only_one_candidate_is_used_and_requires_unchanged_sources_and_fresh_tests() {
        let root = project();
        fs::create_dir_all(root.join("crates/desktop")).unwrap();
        fs::write(root.join("crates/desktop/build.rs"), "fn main() {}").unwrap();
        let mut d = Draft::open(&root).unwrap();
        let path = "apps/view/style.css";
        d.call(json!({"tool":"replace_text","args":{"path":path,"old":"red","new":"blue"}}))
            .unwrap();
        d.call(json!({"tool":"write_file","args":{"path":"crates/engine/src/new.rs","content":"// test"}})).unwrap();
        assert_eq!(d.changes().len(), 2);
        assert!(!d.quick());
        let dir = d.materialize(&root).unwrap();
        assert_eq!(dir, candidate(&root).unwrap());
        assert_eq!(base(&dir), root);
        assert_eq!(
            fs::read(dir.join("crates/desktop/assistant.ico")).unwrap(),
            include_bytes!("../assistant.ico").as_slice()
        );
        assert!(!dir.join("config/test.local.json").exists());
        assert_eq!(
            fs::read_to_string(root.join(path)).unwrap(),
            "body{color:red}"
        );
        assert_eq!(
            fs::read_to_string(dir.join(path)).unwrap(),
            "body{color:blue}"
        );
        let atelier = root.join("data/atelier");
        let entries = fs::read_dir(&atelier)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect::<Vec<_>>();
        assert_eq!(entries, vec![CANDIDATE.to_string()]);
        assert!(!atelier.join("active").exists());
        assert!(d.verify(&root).is_err());
        fs::create_dir_all(binary(&dir).parent().unwrap()).unwrap();
        fs::write(binary(&dir), b"fixture").unwrap();
        d.verify(&root).unwrap();
        fs::write(dir.join(path), "modified").unwrap();
        assert!(d.verify(&root).is_err());
        let dir = d.materialize(&root).unwrap();
        fs::create_dir_all(binary(&dir).parent().unwrap()).unwrap();
        fs::write(binary(&dir), b"fixture").unwrap();
        d.verify(&root).unwrap();
        d.tested = true;
        let revision = d.revision.clone();
        d.call(json!({"tool":"delete_file","args":{"path":path}}))
            .unwrap();
        assert!(!d.tested);
        assert_ne!(d.revision, revision);
        fs::write(root.join(path), "concurrent").unwrap();
        assert!(d.materialize(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn acceptance_merges_into_the_main_root_and_removes_the_candidate() {
        let root = project();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(root.join("docs/old.md"), "ancien").unwrap();
        let mut d = Draft::open(&root).unwrap();
        d.call(json!({"tool":"replace_text","args":{"path":"apps/view/style.css","old":"red","new":"blue"}}))
            .unwrap();
        d.call(json!({"tool":"write_file","args":{"path":"docs/new.md","content":"nouveau"}}))
            .unwrap();
        d.call(json!({"tool":"delete_file","args":{"path":"docs/old.md"}}))
            .unwrap();
        d.tested = true;
        let dir = d.materialize(&root).unwrap();
        fs::create_dir_all(binary(&dir).parent().unwrap()).unwrap();
        fs::write(binary(&dir), b"fixture").unwrap();
        fs::create_dir_all(dir.join("apps/view/dist")).unwrap();
        fs::write(dir.join("apps/view/dist/view.js"), "compiled").unwrap();
        d.verify(&root).unwrap();
        commit(&d, &root, true).unwrap();
        assert!(!dir.exists());
        assert_eq!(
            fs::read_to_string(root.join("apps/view/style.css")).unwrap(),
            "body{color:blue}"
        );
        assert_eq!(
            fs::read_to_string(root.join("docs/new.md")).unwrap(),
            "nouveau"
        );
        assert!(!root.join("docs/old.md").exists());
        assert_eq!(
            fs::read_to_string(root.join("apps/view/dist/view.js")).unwrap(),
            "compiled"
        );
        let atelier = root.join("data/atelier");
        assert_eq!(fs::read_dir(&atelier).unwrap().count(), 0);
        assert!(!atelier.join("active").exists());
        assert!(
            fs::read_dir(&atelier)
                .unwrap()
                .all(|e| Uuid::parse_str(&e.unwrap().file_name().to_string_lossy()).is_err())
        );
        let fresh = Draft::open(&root).unwrap();
        assert!(fresh.changes().is_empty());
        assert_eq!(
            fresh.files.get("apps/view/style.css").unwrap(),
            "body{color:blue}"
        );
        let mut next = Draft::open(&root).unwrap();
        next.call(json!({"tool":"replace_text","args":{"path":"apps/view/style.css","old":"blue","new":"green"}}))
            .unwrap();
        let next_dir = next.materialize(&root).unwrap();
        assert_eq!(next_dir, dir);
        assert_eq!(
            fs::read_to_string(next_dir.join("apps/view/style.css")).unwrap(),
            "body{color:green}"
        );
        assert_eq!(
            fs::read_to_string(root.join("apps/view/style.css")).unwrap(),
            "body{color:blue}"
        );
        clear_candidate(&root).unwrap();
        assert!(!next_dir.exists());
        assert_eq!(
            fs::read_to_string(root.join("apps/view/style.css")).unwrap(),
            "body{color:blue}"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn acceptance_rejects_concurrent_changes_and_the_preview_lock_blocks_cleanup() {
        let root = project();
        let mut d = Draft::open(&root).unwrap();
        d.call(json!({"tool":"replace_text","args":{"path":"apps/view/style.css","old":"red","new":"blue"}}))
            .unwrap();
        let dir = d.materialize(&root).unwrap();
        fs::create_dir_all(binary(&dir).parent().unwrap()).unwrap();
        fs::write(binary(&dir), b"fixture").unwrap();
        d.tested = true;
        let lock = preview_lock(&dir).unwrap();
        assert!(clear_candidate(&root).is_err());
        assert!(commit(&d, &root, true).is_err());
        assert_eq!(
            fs::read_to_string(root.join("apps/view/style.css")).unwrap(),
            "body{color:red}"
        );
        drop(lock);
        let lock = preview_lock(&dir).unwrap();
        drop(lock);
        fs::write(root.join("apps/view/style.css"), "concurrent").unwrap();
        assert!(commit(&d, &root, true).is_err());
        assert!(dir.exists());
        assert_eq!(
            fs::read_to_string(root.join("apps/view/style.css")).unwrap(),
            "concurrent"
        );
        clear_candidate(&root).unwrap();
        assert!(!dir.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "Requires prebuilt binaries and TypeScript"]
    fn quick_copy_reuses_native_binaries() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let mut d = Draft::open(root).unwrap();
        d.call(json!({"tool":"write_file","args":{"path":"apps/view/style.css","content":"body{color:blue}"}})).unwrap();
        let dir = d.materialize(root).unwrap();
        let (ok, msg) = prepare_quick(root, &dir).unwrap();
        assert!(ok, "{msg}");
        d.verify(root).unwrap();
        assert_eq!(
            fs::read(binary(root)).unwrap(),
            fs::read(binary(&dir)).unwrap()
        );
        clear_candidate(root).unwrap();
    }

    #[test]
    #[ignore = "Builds the full application in the disposable candidate directory"]
    fn build_independent_version() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let mut d = Draft::open(root).unwrap();
        d.call(json!({"tool":"write_file","args":{"path":"docs/atelier-test.md","content":"Copie de vérification."}})).unwrap();
        let dir = d.materialize(root).unwrap();
        println!("Copie {}", dir.display());
        let (ok, report) = build(&dir).unwrap();
        assert!(ok, "{report}");
        assert_eq!(snapshot(&dir).unwrap(), d.files);
        assert!(binary(&dir).is_file());
        clear_candidate(root).unwrap();
    }
}
