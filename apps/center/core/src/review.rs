//! Centro de revisión: qué cambió (en el directorio principal o en la copia de cada agente),
//! aceptar o descartar archivo por archivo y hacer commit.
//!
//! SEGURIDAD: solo desde el propio PC. Las copias se eligen por el id de su tarea (nunca por una
//! ruta enviada por el cliente) y lo descartado se guarda antes en `.rodrios/descartados/`.

use axum::{
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use notify::{RecursiveMode, Watcher};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use crate::{
    api_error,
    auth::Client,
    git, now_ts,
    term::{deny, lock, path_key},
    AppState,
};

const MAX_DIFF: usize = 512 * 1024;
const MAX_FILES: usize = 300;

// ---------- Vigilancia de archivos ----------

type Watched = (PathBuf, Arc<AtomicU64>, notify::RecommendedWatcher);

#[derive(Default)]
pub struct Watchers(Mutex<HashMap<String, Watched>>);

/// Cambios que no interesan: dependencias, compilados y el interior de Git (salvo lo que
/// cambia al preparar o hacer un commit).
fn relevant(path: &Path) -> bool {
    let parts: Vec<_> = path.components().filter_map(|c| c.as_os_str().to_str()).collect();
    if parts.iter().any(|p| matches!(*p, "node_modules" | "target" | "dist" | ".venv" | "__pycache__")) {
        return false;
    }
    match parts.iter().position(|p| *p == ".git") {
        Some(i) => matches!(parts.get(i + 1..), Some(["index"] | ["HEAD"])),
        None => true,
    }
}

impl Watchers {
    /// Número que crece cada vez que cambia algo en la carpeta del proyecto.
    fn version(&self, id: &str, root: &Path) -> Option<u64> {
        let mut map = lock(&self.0);
        if map.get(id).is_none_or(|w| w.0 != root) {
            let counter = Arc::new(AtomicU64::new(1));
            let seen = counter.clone();
            let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                if !event.kind.is_access() && event.paths.iter().any(|p| relevant(p)) {
                    seen.fetch_add(1, Ordering::Relaxed);
                }
            })
            .ok()?;
            watcher.watch(root, RecursiveMode::Recursive).ok()?;
            map.insert(id.to_string(), (root.to_path_buf(), counter, watcher));
        }
        map.get(id).map(|w| w.1.load(Ordering::Relaxed))
    }

    pub fn forget(&self, id: &str) {
        lock(&self.0).remove(id);
    }
}

// ---------- Fuentes ----------

/// De dónde salen los cambios: el directorio principal o la copia de un agente.
struct Source {
    /// Carpeta del proyecto en esa copia.
    dir: PathBuf,
    /// Commit con el que comparar.
    base: String,
}

struct Ctx {
    project: PathBuf,
    state: AppState,
    id: String,
}

impl Ctx {
    fn new(state: AppState, client: &Client, id: String) -> Result<Self, Response> {
        if let Some(r) = deny(client) {
            return Err(r);
        }
        let project = state.terminals.project(&id).ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Proyecto no encontrado"))?;
        Ok(Self { project: PathBuf::from(project.path), state, id })
    }

    /// Copias de agentes de este proyecto que siguen en el disco: (id, nombre, raíz, base, rama).
    fn copies(&self) -> Vec<(String, String, PathBuf, String, String)> {
        let Some(project) = self.state.terminals.project(&self.id) else { return Vec::new() };
        let key = path_key(&project.path);
        lock(&self.state.terminals.tasks)
            .iter()
            .filter(|t| path_key(&t.project_path) == key && !t.worktree.is_empty() && Path::new(&t.worktree).exists())
            .map(|t| (t.id.clone(), t.agent_name.clone(), PathBuf::from(&t.worktree), t.base.clone(), t.branch.clone()))
            .collect()
    }

    fn source(&self, name: &str) -> Result<Source, String> {
        if name.is_empty() || name == "main" {
            return Ok(Source { dir: self.project.clone(), base: "HEAD".into() });
        }
        let (_, _, root, base, _) = self.copies().into_iter().find(|c| c.0 == name).ok_or("Esa copia ya no existe")?;
        Ok(Source { dir: inner(root, &git::prefix(&self.project)?), base })
    }
}

/// La carpeta del proyecto dentro de la copia de un agente.
fn inner(root: PathBuf, prefix: &str) -> PathBuf {
    if prefix.is_empty() { root } else { root.join(prefix.trim_end_matches('/')) }
}

/// Ruta relativa dentro de `root`, sin salirse tampoco a través de enlaces.
fn safe(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = Path::new(relative);
    let normal = !relative.is_empty() && path.components().all(|c| matches!(c, Component::Normal(n) if !n.eq_ignore_ascii_case(".git")));
    let full = root.join(path);
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    // Lo que exista más cercano al archivo tiene que seguir dentro.
    let inside = full.ancestors().find(|p| p.symlink_metadata().is_ok()).and_then(|p| p.canonicalize().ok()).is_some_and(|p| p.starts_with(&root));
    if normal && inside { Ok(full) } else { Err("Ruta no permitida".into()) }
}

/// Archivos distintos respecto a la base: (ruta, estado, preparado para el commit).
fn changes(source: &Source) -> Result<Vec<(String, &'static str, bool)>, String> {
    let mut found = Vec::new();
    if source.base == "HEAD" {
        let prefix = git::prefix(&source.dir)?;
        let out = git::run(&source.dir, &["status", "--porcelain", "-z", "--no-renames", "--untracked-files=all", "--", "."])?;
        for entry in out.split('\0') {
            let (Some(code), Some(path)) = (entry.get(..2), entry.get(3..)) else { continue };
            let state = if code == "??" { "nuevo" } else if code.contains('U') { "en conflicto" } else if code.contains('D') { "borrado" } else if code.contains('A') { "añadido" } else { "modificado" };
            // Preparado: el índice tiene el cambio y no queda nada más sin añadir.
            let staged = code != "??" && !code.starts_with(' ') && code.ends_with(' ');
            found.push((path.strip_prefix(&prefix).unwrap_or(path).to_string(), state, staged));
        }
    } else {
        let out = git::run(&source.dir, &["diff", "--name-status", "-z", "--no-renames", "--relative", &source.base, "--"])?;
        let mut parts = out.split('\0');
        while let (Some(code), Some(path)) = (parts.next(), parts.next()) {
            let state = if code.starts_with('D') { "borrado" } else if code.starts_with('A') { "añadido" } else { "modificado" };
            found.push((path.to_string(), state, false));
        }
        let new = git::run(&source.dir, &["ls-files", "--others", "--exclude-standard", "-z", "--", "."])?;
        found.extend(new.split('\0').filter(|p| !p.is_empty()).map(|p| (p.to_string(), "nuevo", false)));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found)
}

fn in_base(source: &Source, path: &str) -> Option<Vec<u8>> {
    git::bytes(&source.dir, &["show", &format!("{}:./{path}", source.base)]).ok()
}

/// `git diff --no-index` termina con código 1 cuando hay diferencias: no es un fallo.
fn diff_files(dir: &Path, a: &Path, b: &Path) -> Result<String, String> {
    let out = git::command(dir).args(["diff", "--no-index", "--no-ext-diff", "--no-textconv", "--"]).arg(a).arg(b).output().map_err(|e| e.to_string())?;
    if out.status.code().is_some_and(|c| c <= 1) { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) } else { Err(String::from_utf8_lossy(&out.stderr).into_owned()) }
}

fn or_null(path: PathBuf) -> PathBuf {
    if path.is_file() { path } else { PathBuf::from("/dev/null") }
}

#[derive(Deserialize)]
pub struct Selector {
    #[serde(default)]
    source: String,
    #[serde(default)]
    path: String,
    /// Otra copia con la que comparar el mismo archivo.
    #[serde(default)]
    against: String,
}

fn answer(result: Result<serde_json::Value, String>) -> Response {
    match result {
        Ok(v) => Json(v).into_response(),
        Err(e) => api_error(StatusCode::CONFLICT, e),
    }
}

async fn blocking(work: impl FnOnce() -> Result<serde_json::Value, String> + Send + 'static) -> Response {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => answer(result),
        Err(_) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo completar"),
    }
}

/// Para saber si hay que volver a pedir la lista.
pub async fn version(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>) -> Response {
    let ctx = match Ctx::new(state, &client, id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    Json(serde_json::json!({ "version": ctx.state.watchers.version(&ctx.id, &ctx.project) })).into_response()
}

/// Archivos cambiados de una fuente, con quién más los tocó.
pub async fn list(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>, Query(q): Query<Selector>) -> Response {
    let ctx = match Ctx::new(state, &client, id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    blocking(move || {
        let source = ctx.source(&q.source)?;
        let files = changes(&source)?;
        let mut authors: HashMap<String, Vec<String>> = HashMap::new();
        let mut sources = Vec::new();
        let copies = ctx.copies();
        let prefix = git::prefix(&ctx.project)?;
        // Cada copia en su hilo: en Windows cada llamada a Git cuesta lo suyo.
        let touched: Vec<_> = std::thread::scope(|scope| {
            let jobs: Vec<_> = copies.iter().map(|c| {
                let source = Source { dir: inner(c.2.clone(), &prefix), base: c.3.clone() };
                scope.spawn(move || changes(&source).unwrap_or_default())
            }).collect();
            jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
        });
        for ((task, name, _, _, branch), touched) in copies.into_iter().zip(touched) {
            sources.push(serde_json::json!({ "id": task, "name": name, "branch": branch, "total": touched.len() }));
            for (path, _, _) in touched {
                authors.entry(path).or_default().push(name.clone());
            }
        }
        let branch = git::run(&ctx.project, &["branch", "--show-current"])?.trim().to_string();
        // Todo lo que entraría en un commit, también lo de fuera de esta carpeta.
        let staged = git::run(&ctx.project, &["diff", "--cached", "--name-only", "--no-renames"])?.lines().count();
        let total = files.len();
        let files: Vec<_> = files
            .into_iter()
            .take(MAX_FILES)
            .map(|(path, state, staged)| {
                let by = authors.get(&path).cloned().unwrap_or_default();
                serde_json::json!({ "path": path, "state": state, "staged": staged, "by": by })
            })
            .collect();
        Ok(serde_json::json!({ "branch": branch, "files": files, "total": total, "staged": staged, "sources": sources }))
    })
    .await
}

pub async fn diff(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>, Query(q): Query<Selector>) -> Response {
    let ctx = match Ctx::new(state, &client, id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    blocking(move || {
        let source = ctx.source(&q.source)?;
        let full = safe(&source.dir, &q.path)?;
        let text = if !q.against.is_empty() {
            let other = ctx.source(&q.against)?;
            diff_files(&ctx.project, &or_null(safe(&other.dir, &q.path)?), &or_null(full))?
        } else if in_base(&source, &q.path).is_some() {
            git::run(&source.dir, &["diff", "--no-ext-diff", "--no-textconv", "--relative", &source.base, "--", &q.path])?
        } else {
            diff_files(&source.dir, Path::new("/dev/null"), &or_null(full))?
        };
        let binary = text.lines().any(|l| l.starts_with("Binary files"));
        Ok(serde_json::json!({ "diff": text.chars().take(MAX_DIFF).collect::<String>(), "binary": binary }))
    })
    .await
}

// ---------- Acciones ----------

#[derive(Deserialize)]
pub struct Action {
    #[serde(default)]
    source: String,
    path: String,
    /// "accept", "unaccept" o "discard".
    action: String,
}

/// Guarda una copia de lo que se va a descartar o sustituir.
fn backup(project: &Path, file: &Path, relative: &str) -> Result<(), String> {
    if !file.is_file() {
        return Ok(());
    }
    let target = project.join(".rodrios").join("descartados").join(now_ts().to_string()).join(relative);
    std::fs::create_dir_all(target.parent().ok_or("Ruta no válida")?).map_err(|e| e.to_string())?;
    let ignore = project.join(".rodrios").join(".gitignore");
    if !ignore.exists() {
        std::fs::write(ignore, "*\n").map_err(|e| e.to_string())?;
    }
    std::fs::copy(file, target).map(|_| ()).map_err(|e| format!("No se pudo guardar la copia de seguridad: {e}"))
}

fn write(path: &Path, content: Option<&[u8]>) -> Result<(), String> {
    match content {
        Some(bytes) => {
            std::fs::create_dir_all(path.parent().ok_or("Ruta no válida")?).map_err(|e| e.to_string())?;
            std::fs::write(path, bytes).map_err(|e| e.to_string())
        }
        None if path.is_file() => std::fs::remove_file(path).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// Une tres versiones de un texto. `None` si hay partes que chocan.
fn merge(ours: &[u8], base: &[u8], theirs: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let dir = std::env::temp_dir().join(format!("rodrios-merge-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = (|| {
        for (name, bytes) in [("ours", ours), ("base", base), ("theirs", theirs)] {
            std::fs::write(dir.join(name), bytes).map_err(|e| e.to_string())?;
        }
        let out = git::command(&dir).args(["merge-file", "-p", "ours", "base", "theirs"]).output().map_err(|e| e.to_string())?;
        Ok(out.status.success().then_some(out.stdout))
    })();
    let _ = std::fs::remove_dir_all(dir);
    result
}

/// Trae al directorio principal un archivo de la copia de un agente sin pisar lo que haya.
fn bring(project: &Path, source: &Source, path: &str) -> Result<(), String> {
    let target = safe(project, path)?;
    let theirs = std::fs::read(safe(&source.dir, path)?).ok();
    let ours = std::fs::read(&target).ok();
    let base = in_base(source, path);
    // Los finales de línea de Windows no cuentan como cambio.
    let same = |a: &Option<Vec<u8>>, b: &Option<Vec<u8>>| a.as_ref().map(|x| x.iter().filter(|c| **c != b'\r').collect::<Vec<_>>()) == b.as_ref().map(|x| x.iter().filter(|c| **c != b'\r').collect::<Vec<_>>());
    if same(&ours, &theirs) || same(&theirs, &base) {
        return Ok(());
    }
    let content = if same(&ours, &base) {
        theirs
    } else {
        let merged = match (&ours, &base, &theirs) {
            (Some(o), Some(b), Some(t)) => merge(o, b, t)?,
            _ => None,
        };
        Some(merged.ok_or("El directorio principal y este agente cambiaron las mismas partes. Compáralos y resuélvelo a mano o con el Líder")?)
    };
    backup(project, &target, path)?;
    write(&target, content.as_deref())
}

fn apply(project: &Path, source: &Source, input: &Action) -> Result<(), String> {
    let main = source.base == "HEAD";
    let full = safe(&source.dir, &input.path)?;
    let path = input.path.as_str();
    match (input.action.as_str(), main) {
        ("accept", true) => git::run(project, &["add", "-A", "--", path]).map(|_| ()),
        ("unaccept", true) => git::run(project, &["reset", "-q", "HEAD", "--", path]).map(|_| ()),
        ("accept", false) => bring(project, source, path),
        ("discard", _) => {
            backup(project, &full, path)?;
            if main {
                if in_base(source, path).is_some() {
                    git::run(project, &["checkout", "-q", "HEAD", "--", path]).map(|_| ())
                } else {
                    git::run(project, &["rm", "--cached", "-q", "--ignore-unmatch", "--", path])?;
                    write(&full, None)
                }
            } else if in_base(source, path).is_some() {
                git::run(&source.dir, &["checkout", "-q", &source.base, "--", path]).map(|_| ())
            } else {
                git::run(&source.dir, &["rm", "--cached", "-q", "--ignore-unmatch", "--", path])?;
                write(&full, None)
            }
        }
        _ => Err("Acción no reconocida".into()),
    }
}

pub async fn act(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>, Json(input): Json<Action>) -> Response {
    let ctx = match Ctx::new(state, &client, id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    blocking(move || {
        let source = ctx.source(&input.source)?;
        apply(&ctx.project, &source, &input)?;
        Ok(serde_json::json!({}))
    })
    .await
}

#[derive(Deserialize)]
pub struct CommitInput {
    message: String,
}

pub async fn commit(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>, Json(input): Json<CommitInput>) -> Response {
    let ctx = match Ctx::new(state, &client, id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    blocking(move || {
        let message = input.message.trim();
        if message.is_empty() || message.chars().count() > 2000 {
            return Err("Escribe el mensaje del commit".into());
        }
        if git::run(&ctx.project, &["diff", "--cached", "--name-only"])?.trim().is_empty() {
            return Err("Acepta al menos un archivo antes del commit".into());
        }
        // Se ejecutan los ganchos (hooks) del repositorio, igual que en la terminal.
        git::run(&ctx.project, &["commit", "-q", "-m", message])?;
        let hash = git::run(&ctx.project, &["rev-parse", "--short", "HEAD"])?;
        Ok(serde_json::json!({ "hash": hash.trim() }))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::sample;

    fn action(path: &str, action: &str) -> Action {
        Action { source: String::new(), path: path.into(), action: action.into() }
    }

    #[test]
    fn accept_discard_and_bring_from_an_agent() {
        let dir = sample("review");
        let info = git::repo(&dir).unwrap();
        let (_, cwd, _) = git::add_worktree(&dir, &info, "agente-1-x").unwrap();
        let copy = Source { dir: cwd.clone(), base: info.head.clone() };
        let main = Source { dir: dir.clone(), base: "HEAD".into() };
        // El agente cambia el final y el usuario el principio: se pueden unir.
        std::fs::write(cwd.join("a.txt"), "uno\ndos\ntres\ncuatro\nCINCO\n").unwrap();
        std::fs::write(cwd.join("b.txt"), "nuevo\n").unwrap();
        std::fs::write(dir.join("a.txt"), "UNO\ndos\ntres\ncuatro\ncinco\n").unwrap();
        assert_eq!(changes(&copy).unwrap().iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["a.txt", "b.txt"]);
        bring(&dir, &copy, "a.txt").unwrap();
        bring(&dir, &copy, "b.txt").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "UNO\ndos\ntres\ncuatro\nCINCO\n");

        apply(&dir, &main, &action("a.txt", "accept")).unwrap();
        assert!(changes(&main).unwrap().iter().any(|c| c.0 == "a.txt" && c.2));
        apply(&dir, &main, &action("b.txt", "discard")).unwrap();
        assert!(!dir.join("b.txt").exists());
        assert!(dir.join(".rodrios").join("descartados").exists());
        apply(&dir, &main, &action("a.txt", "discard")).unwrap();
        assert!(changes(&main).unwrap().is_empty());

        // Las dos partes tocan la misma línea: no se pisa nada.
        std::fs::write(dir.join("a.txt"), "uno\ndos\ntres\ncuatro\nOTRA\n").unwrap();
        assert!(bring(&dir, &copy, "a.txt").is_err());
        assert!(std::fs::read_to_string(dir.join("a.txt")).unwrap().contains("OTRA"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn paths_stay_inside() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(safe(root, "src/review.rs").is_ok() && safe(root, "no/existe.txt").is_ok());
        for bad in ["", "../x", "src/../../x", "C:\\x", ".git/config", "a/.GIT/hooks"] {
            assert!(safe(root, bad).is_err(), "{bad}");
        }
        assert!(!relevant(Path::new("p/target/x")) && !relevant(Path::new("p/.git/objects/a")) && relevant(Path::new("p/.git/index")));
    }
}
