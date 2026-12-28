//! Catálogo de skills: buscar, revisar e instalar solo desde repositorios oficiales.
//!
//! SEGURIDAD: una skill son instrucciones (y a veces scripts) que el agente obedece.
//! Las fuentes están fijadas aquí, nada se ejecuta al descargar ni al instalar, el cliente
//! nunca envía rutas y solo se pueden quitar las skills que instaló RodriOS.

use axum::{
    extract::{Multipart, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};
use tracing::warn;

use crate::{
    api_error,
    auth::Client,
    now_ts,
    term::{deny, read_json, write_json},
    AppState,
};

struct Source {
    id: &'static str,
    name: &'static str,
    url: &'static str,
}

const SOURCES: [Source; 2] = [
    Source { id: "anthropic", name: "Anthropic (oficial)", url: "https://github.com/anthropics/skills" },
    Source { id: "openai", name: "OpenAI (oficial)", url: "https://github.com/openai/plugins" },
];

const MARKER: &str = ".rodrios-skill.json";
const MAX_FILES: usize = 500;
const MAX_BYTES: u64 = 20 * 1024 * 1024;
const SCRIPT_EXT: [&str; 12] = ["py", "sh", "ps1", "js", "mjs", "cjs", "ts", "bat", "cmd", "exe", "rb", "dll"];

pub struct Skills {
    dir: PathBuf,
    /// Evita dos descargas a la vez sobre la misma carpeta.
    busy: tokio::sync::Mutex<()>,
    pub(crate) ai_busy: tokio::sync::Mutex<()>,
    pub(crate) translator: PathBuf,
    pub(crate) downloading: tokio::sync::Mutex<()>,
}

impl Skills {
    pub fn new(base_dir: &Path) -> Self {
        Self {
            dir: base_dir.join("skill-sources"),
            busy: Default::default(),
            ai_busy: Default::default(),
            translator: base_dir.join("translator"),
            downloading: Default::default(),
        }
    }
}

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

#[derive(Serialize, Deserialize)]
struct Fetched {
    commit: String,
    at: u64,
}

struct Entry {
    key: String,
    source: &'static str,
    folder: String,
    path: PathBuf,
}

fn subdirs(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut list: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        // file_type no sigue enlaces: un enlace no cuenta como carpeta.
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    list.sort();
    list
}

fn valid_folder(name: &str) -> bool {
    !name.is_empty() && name.len() <= 80 && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn catalog(sources: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    for s in &SOURCES {
        let root = sources.join(s.id);
        let parents: Vec<(String, PathBuf)> = if s.id == "openai" {
            subdirs(&root.join("plugins")).into_iter().map(|(plugin, p)| (format!("{plugin}/"), p.join("skills"))).collect()
        } else {
            vec![(String::new(), root.join("skills"))]
        };
        for (prefix, parent) in parents {
            for (folder, path) in subdirs(&parent) {
                if valid_folder(&folder) && path.join("SKILL.md").is_file() {
                    out.push(Entry { key: format!("{}/{prefix}{folder}", s.id), source: s.id, folder, path });
                }
            }
        }
    }
    out
}

/// Archivos de una skill (rutas relativas) y su tamaño total. Rechaza enlaces.
fn files(root: &Path) -> Result<Vec<String>, String> {
    let (mut out, mut bytes, mut pending) = (Vec::new(), 0u64, vec![root.to_path_buf()]);
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
            let meta = std::fs::symlink_metadata(entry.path()).map_err(|e| e.to_string())?;
            if meta.is_symlink() {
                return Err("La skill contiene enlaces simbólicos: no se instala".into());
            }
            if meta.is_dir() {
                pending.push(entry.path());
                continue;
            }
            bytes += meta.len();
            let rel = entry.path().strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
            out.push(rel);
            if out.len() > MAX_FILES || bytes > MAX_BYTES {
                return Err("La skill es demasiado grande".into());
            }
        }
    }
    out.sort();
    Ok(out)
}

fn is_script(file: &str) -> bool {
    file.starts_with("scripts/") || Path::new(file).extension().and_then(|e| e.to_str()).is_some_and(|e| SCRIPT_EXT.contains(&e.to_lowercase().as_str()))
}

/// Lee `name` y `description` de la cabecera `---` de SKILL.md.
fn frontmatter(text: &str) -> (String, String) {
    let (mut name, mut description) = (String::new(), String::new());
    let mut lines = text.trim_start_matches('\u{feff}').lines().peekable();
    if lines.next().map(str::trim) != Some("---") {
        return (name, description);
    }
    while let Some(line) = lines.next() {
        if line.trim() == "---" {
            break;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let target = match key {
            "name" => &mut name,
            "description" => &mut description,
            _ => continue,
        };
        let mut value = value.trim().to_string();
        if matches!(value.as_str(), "" | ">" | "|" | ">-" | "|-") {
            value.clear();
            while let Some(next) = lines.next_if(|l| l.starts_with(' ') || l.starts_with('\t')) {
                value.push_str(next.trim());
                value.push(' ');
            }
        }
        *target = value.trim().trim_matches(|c| c == '"' || c == '\'').chars().take(600).collect();
    }
    (name, description)
}

fn read_meta(dir: &Path) -> (String, String) {
    frontmatter(&std::fs::read_to_string(dir.join("SKILL.md")).unwrap_or_default())
}

/// "propia" (creada aquí), "importada" (traída de un archivo), "catalogo" o "externa".
fn origin(dir: &Path) -> &'static str {
    match read_json::<serde_json::Value>(&dir.join(MARKER)) {
        Some(m) if m["key"] == "propia" => "propia",
        Some(m) if m["key"] == "importada" => "importada",
        Some(_) => "catalogo",
        None => "externa",
    }
}

/// Carpeta de skills de cada herramienta. OpenCode lee las dos.
fn target_dir(state: &AppState, target: &str, project_id: &str) -> Option<PathBuf> {
    let folder = match target {
        "claude" => ".claude",
        "codex" => ".agents",
        _ => return None,
    };
    let base = if project_id.is_empty() { home()? } else { PathBuf::from(state.terminals.project(project_id)?.path) };
    Some(base.join(folder).join("skills"))
}

/// Revisión automática básica del texto de una skill. Orienta: no garantiza que sea segura.
pub(crate) fn warnings(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    let has = |list: &[&str]| list.iter().any(|p| lower.contains(p));
    let mut out = Vec::new();
    // Claude Code ejecuta estas marcas al cargar la skill, antes de que el agente decida nada.
    if runs_on_load(text) {
        out.push("Ejecuta comandos automáticamente al cargarse");
    }
    if text.chars().skip(1).any(|c| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')) {
        out.push("Contiene caracteres invisibles que pueden ocultar texto");
    }
    let header = lower.strip_prefix("---").and_then(|r| r.split_once("\n---")).map(|(h, _)| h).unwrap_or("");
    if header.lines().any(|l| l.starts_with("allowed-tools") || l.starts_with("hooks")) {
        out.push("Pide permisos de herramientas o define acciones automáticas (hooks)");
    }
    if has(&["curl ", "wget ", "invoke-webrequest", "invoke-restmethod"]) {
        out.push("Menciona descargas o envíos por internet");
    }
    if has(&["ignore previous", "ignore all previous", "dangerously", "do not tell the user", "without asking"]) {
        out.push("Contiene frases que piden saltarse avisos o instrucciones previas");
    }
    out
}

fn runs_on_load(text: &str) -> bool {
    text.contains("!`") || text.contains("```!")
}

/// Carpeta de una skill a partir de su identificador: del catálogo, o
/// `installed:<destino>:<proyecto>:<carpeta>`. El cliente nunca envía rutas.
pub(crate) fn resolve(state: &AppState, key: &str) -> Option<PathBuf> {
    if let Some(rest) = key.strip_prefix("installed:") {
        let mut parts = rest.splitn(3, ':');
        let (target, project, folder) = (parts.next()?, parts.next()?, parts.next()?);
        let dir = target_dir(state, target, project)?.join(folder);
        return (valid_folder(folder) && dir.join("SKILL.md").is_file()).then_some(dir);
    }
    catalog(&state.skills.dir).into_iter().find(|e| e.key == key).map(|e| e.path)
}

#[derive(Deserialize)]
pub struct CreateInput {
    name: String,
    description: String,
    instructions: String,
    target: String,
    #[serde(default)]
    project_id: String,
}

/// Arma el SKILL.md. La cabecera la escribe RodriOS: solo nombre y descripción.
fn build_skill(name: &str, description: &str, instructions: &str) -> Result<String, &'static str> {
    let valid_name = !name.is_empty() && name.len() <= 64 && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid_name {
        return Err("El nombre solo admite minúsculas sin tildes, números y guiones (máx. 64)");
    }
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if description.is_empty() || description.chars().count() > 1024 {
        return Err("Escribe una descripción de una línea (máx. 1024 caracteres)");
    }
    let body = instructions.trim();
    if body.is_empty() || body.chars().count() > 40_000 {
        return Err("Faltan las instrucciones (máx. 40000 caracteres)");
    }
    if runs_on_load(body) || runs_on_load(&description) {
        return Err("Quita las marcas !` o ```! : hacen que se ejecuten comandos al cargar la skill");
    }
    // Entre comillas para que ":" o "#" no rompan la cabecera.
    let quoted = serde_json::to_string(&description).map_err(|_| "Descripción no válida")?;
    Ok(format!("---\nname: {name}\ndescription: {quoted}\n---\n\n{body}\n"))
}

/// Guarda una skill propia. Nunca sobrescribe una existente.
pub async fn create(State(state): State<AppState>, client: Client, Json(input): Json<CreateInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let text = match build_skill(&input.name, &input.description, &input.instructions) {
        Ok(t) => t,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, e),
    };
    let _guard = state.skills.busy.lock().await;
    let Some(dir) = target_dir(&state, &input.target, &input.project_id).map(|b| b.join(&input.name)) else {
        return api_error(StatusCode::BAD_REQUEST, "Destino no válido");
    };
    if dir.exists() {
        return api_error(StatusCode::CONFLICT, "Ya existe una skill con ese nombre");
    }
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("SKILL.md"), text)) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("No se pudo guardar: {e}"));
    }
    write_json(&dir.join(MARKER), &serde_json::json!({ "key": "propia", "installed_at": now_ts() }));
    StatusCode::CREATED.into_response()
}

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    project_id: String,
}

pub async fn list(State(state): State<AppState>, client: Client, Query(q): Query<ListQuery>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let dir = &state.skills.dir;
    let sources: Vec<_> = SOURCES
        .iter()
        .map(|s| {
            let f: Option<Fetched> = read_json(&dir.join(format!("{}.json", s.id)));
            serde_json::json!({ "id": s.id, "name": s.name, "url": s.url,
                "commit": f.as_ref().map(|f| &f.commit), "updated": f.as_ref().map(|f| f.at) })
        })
        .collect();
    let catalog: Vec<_> = catalog(dir)
        .iter()
        .map(|e| {
            let (name, description) = read_meta(&e.path);
            let scripts = files(&e.path).map(|f| f.iter().any(|x| is_script(x))).unwrap_or(true);
            serde_json::json!({ "key": e.key, "source": e.source, "folder": e.folder,
                "name": if name.is_empty() { &e.folder } else { &name }, "description": description, "scripts": scripts })
        })
        .collect();
    let mut installed = Vec::new();
    for target in ["claude", "codex"] {
        let mut scopes = vec![String::new()];
        if !q.project_id.is_empty() {
            scopes.push(q.project_id.clone());
        }
        for project in scopes {
            let Some(base) = target_dir(&state, target, &project) else { continue };
            for (folder, path) in subdirs(&base) {
                if !valid_folder(&folder) || !path.join("SKILL.md").is_file() {
                    continue;
                }
                installed.push(serde_json::json!({ "folder": folder, "target": target, "project_id": project,
                    "description": read_meta(&path).1, "managed": path.join(MARKER).is_file(), "origin": origin(&path), "path": path.to_string_lossy() }));
            }
        }
    }
    Json(serde_json::json!({ "sources": sources, "catalog": catalog, "installed": installed })).into_response()
}

/// Borra una carpeta aunque tenga archivos de solo lectura (los de `.git` en Windows).
fn remove_tree(dir: &Path) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let mut pending = vec![dir.to_path_buf()];
    while let Some(d) = pending.pop() {
        for entry in std::fs::read_dir(&d)?.flatten() {
            let meta = std::fs::symlink_metadata(entry.path())?;
            if meta.is_dir() {
                pending.push(entry.path());
            } else if meta.permissions().readonly() {
                let mut perms = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                std::fs::set_permissions(entry.path(), perms)?;
            }
        }
    }
    std::fs::remove_dir_all(dir)
}

fn git(args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(["-c", "core.symlinks=false", "-c", "core.longpaths=true", "-c", "core.hooksPath=/dev/null"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("No se pudo ejecutar git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("git falló").to_string())
    }
}

/// Descarga la última versión de una fuente y sustituye la anterior solo si todo fue bien.
fn fetch(dir: &Path, id: &str, url: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (fresh, current) = (dir.join(format!("{id}.new")), dir.join(id));
    remove_tree(&fresh).map_err(|e| e.to_string())?;
    let path = fresh.to_string_lossy().into_owned();
    git(&["clone", "--depth", "1", "--quiet", url, &path])?;
    let commit = git(&["-C", &path, "rev-parse", "--short", "HEAD"])?;
    remove_tree(&fresh.join(".git")).map_err(|e| e.to_string())?;
    remove_tree(&current).map_err(|e| e.to_string())?;
    std::fs::rename(&fresh, &current).map_err(|e| e.to_string())?;
    write_json(&dir.join(format!("{id}.json")), &Fetched { commit, at: now_ts() });
    Ok(())
}

#[derive(Deserialize)]
pub struct UpdateInput {
    source: String,
}

pub async fn update(State(state): State<AppState>, client: Client, Json(input): Json<UpdateInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let Some(source) = SOURCES.iter().find(|s| s.id == input.source) else {
        return api_error(StatusCode::NOT_FOUND, "Fuente desconocida");
    };
    let skills = Arc::clone(&state.skills);
    let _guard = skills.busy.lock().await;
    let dir = skills.dir.clone();
    match tokio::task::spawn_blocking(move || fetch(&dir, source.id, source.url)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => api_error(StatusCode::BAD_GATEWAY, format!("No se pudo descargar: {e}")),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
pub struct KeyQuery {
    key: String,
}

pub async fn preview(State(state): State<AppState>, client: Client, Query(q): Query<KeyQuery>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let Some(path) = resolve(&state, &q.key) else {
        return api_error(StatusCode::NOT_FOUND, "Skill no encontrada");
    };
    let list = match files(&path) {
        Ok(f) => f,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, e),
    };
    let full = std::fs::read_to_string(path.join("SKILL.md")).unwrap_or_default();
    let found = warnings(&full);
    let content: String = full.chars().take(40_000).collect();
    let listed: Vec<_> = list.iter().map(|f| serde_json::json!({ "path": f, "script": is_script(f) })).collect();
    Json(serde_json::json!({ "content": content, "files": listed, "warnings": found })).into_response()
}

#[derive(Deserialize)]
pub struct InstallInput {
    key: String,
    target: String,
    #[serde(default)]
    project_id: String,
}

fn copy_skill(from: &Path, dest: &Path, key: &str) -> Result<(), String> {
    let list = files(from)?;
    if dest.exists() && !dest.join(MARKER).is_file() {
        return Err("Ya tienes una skill con ese nombre que no instaló RodriOS: no se toca".into());
    }
    remove_tree(dest).map_err(|e| e.to_string())?;
    for file in &list {
        let to = dest.join(file);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::copy(from.join(file), to).map_err(|e| e.to_string())?;
    }
    write_json(&dest.join(MARKER), &serde_json::json!({ "key": key, "installed_at": now_ts() }));
    Ok(())
}

pub async fn install(State(state): State<AppState>, client: Client, Json(input): Json<InstallInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let _guard = state.skills.busy.lock().await;
    let Some(entry) = catalog(&state.skills.dir).into_iter().find(|e| e.key == input.key) else {
        return api_error(StatusCode::NOT_FOUND, "Skill no encontrada");
    };
    let Some(base) = target_dir(&state, &input.target, &input.project_id) else {
        return api_error(StatusCode::BAD_REQUEST, "Destino no válido");
    };
    match copy_skill(&entry.path, &base.join(&entry.folder), &entry.key) {
        Ok(()) => StatusCode::CREATED.into_response(),
        Err(e) => api_error(StatusCode::CONFLICT, e),
    }
}

#[derive(Deserialize)]
pub struct RemoveInput {
    folder: String,
    target: String,
    #[serde(default)]
    project_id: String,
}

pub async fn remove(State(state): State<AppState>, client: Client, Json(input): Json<RemoveInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let base = target_dir(&state, &input.target, &input.project_id);
    let Some(dir) = base.filter(|_| valid_folder(&input.folder)).map(|b| b.join(&input.folder)) else {
        return api_error(StatusCode::BAD_REQUEST, "Skill no válida");
    };
    if !dir.join(MARKER).is_file() {
        return api_error(StatusCode::FORBIDDEN, "Solo se quitan las skills que instaló RodriOS");
    }
    match remove_tree(&dir) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            warn!("no se pudo quitar {}: {e}", dir.display());
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo quitar la skill")
        }
    }
}

const IMPORT_FILES: usize = 200;
const IMPORT_BYTES: usize = 5 * 1024 * 1024;

/// Una ruta dentro de la skill que no pueda salirse de su carpeta.
fn safe_relative(path: &str) -> bool {
    path.len() <= 200
        && path.split('/').all(|p| {
            !p.is_empty() && p != "." && p != ".." && !p.ends_with(['.', ' ']) && !p.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c))
        })
}

/// Convierte un nombre cualquiera en uno válido de skill.
fn slug(name: &str) -> String {
    let clean: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    clean.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-").chars().take(64).collect()
}

/// Ordena los archivos elegidos (un `.md` suelto o una carpeta) como una skill.
fn prepare_import(mut list: Vec<(String, Vec<u8>)>) -> Result<(String, String, Vec<(String, Vec<u8>)>), String> {
    let mut folder = String::new();
    // Al elegir una carpeta, todas las rutas empiezan por su nombre.
    if let Some((top, _)) = list.first().and_then(|f| f.0.split_once('/')) {
        let prefix = format!("{top}/");
        if list.iter().all(|f| f.0.starts_with(&prefix)) {
            folder = top.to_string();
            for f in &mut list {
                f.0 = f.0[prefix.len()..].to_string();
            }
        }
    }
    list.retain(|f| f.0 != MARKER);
    if list.iter().any(|f| !safe_relative(&f.0)) {
        return Err("Hay un nombre de archivo no permitido".into());
    }
    if let [(path, _)] = list.as_mut_slice() {
        if let Some(stem) = path.strip_suffix(".md").filter(|s| !s.contains('/')) {
            if !stem.eq_ignore_ascii_case("skill") {
                folder = stem.to_string();
            }
            *path = "SKILL.md".into();
        }
    }
    let Some(main) = list.iter_mut().find(|f| f.0.eq_ignore_ascii_case("SKILL.md")) else {
        return Err("No hay un SKILL.md: elige un archivo .md o la carpeta que contiene SKILL.md".into());
    };
    main.0 = "SKILL.md".into();
    let text = String::from_utf8(main.1.clone()).map_err(|_| "SKILL.md no es texto UTF-8")?;
    let (name, mut description) = frontmatter(&text);
    let name = slug(if name.is_empty() { &folder } else { &name });
    if name.is_empty() {
        return Err("No se pudo saber el nombre: añade `name:` en la cabecera".into());
    }
    if !text.trim_start_matches('\u{feff}').starts_with("---") {
        // Un documento sin cabecera: se le pone para que los agentes lo reconozcan.
        description = text.lines().map(|l| l.trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or(&name).chars().take(300).collect();
        let quoted = serde_json::to_string(&description).map_err(|e| e.to_string())?;
        main.1 = format!("---\nname: {name}\ndescription: {quoted}\n---\n\n{text}").into_bytes();
    }
    Ok((name, description, list))
}

/// Importa una skill desde archivos del PC. Sin `confirm` solo la revisa y no escribe nada.
pub async fn import(State(state): State<AppState>, client: Client, mut form: Multipart) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let (mut target, mut project, mut confirm, mut path) = (String::new(), String::new(), false, String::new());
    let (mut list, mut bytes) = (Vec::new(), 0usize);
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(_) => return api_error(StatusCode::BAD_REQUEST, "No se pudieron leer los archivos"),
        };
        let name = field.name().unwrap_or("").to_string();
        let Ok(data) = field.bytes().await else {
            return api_error(StatusCode::BAD_REQUEST, "No se pudieron leer los archivos");
        };
        let text = || String::from_utf8_lossy(&data).into_owned();
        match name.as_str() {
            "target" => target = text(),
            "project_id" => project = text(),
            "confirm" => confirm = text() == "1",
            "path" => path = text(),
            "file" => {
                bytes += data.len();
                if bytes > IMPORT_BYTES || list.len() >= IMPORT_FILES {
                    return api_error(StatusCode::BAD_REQUEST, "Demasiado grande: máximo 200 archivos y 5 MB");
                }
                list.push((std::mem::take(&mut path), data.to_vec()));
            }
            _ => {}
        }
    }
    let (name, description, list) = match prepare_import(list) {
        Ok(x) => x,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, e),
    };
    let _guard = state.skills.busy.lock().await;
    let Some(dir) = target_dir(&state, &target, &project).map(|b| b.join(&name)) else {
        return api_error(StatusCode::BAD_REQUEST, "Destino no válido");
    };
    let main = list.iter().find(|f| f.0 == "SKILL.md").map(|f| String::from_utf8_lossy(&f.1).into_owned()).unwrap_or_default();
    if !confirm {
        let files: Vec<&String> = list.iter().map(|f| &f.0).collect();
        return Json(serde_json::json!({ "name": name, "description": description, "files": files, "content": main,
            "warnings": warnings(&main), "scripts": list.iter().any(|f| is_script(&f.0)), "exists": dir.exists() }))
        .into_response();
    }
    if dir.exists() {
        return api_error(StatusCode::CONFLICT, "Ya existe una skill con ese nombre: no se sobrescribe");
    }
    let written = list.iter().try_for_each(|(file, data)| {
        let to = dir.join(file);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(to, data)
    });
    if let Err(e) = written {
        let _ = remove_tree(&dir);
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("No se pudo guardar: {e}"));
    }
    write_json(&dir.join(MARKER), &serde_json::json!({ "key": "importada", "installed_at": now_ts() }));
    StatusCode::CREATED.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_cannot_escape_and_get_a_header() {
        let file = |p: &str, t: &str| (p.to_string(), t.as_bytes().to_vec());
        let (name, description, list) = prepare_import(vec![file("Mi Guía.md", "# Revisar textos\nPasos")]).unwrap();
        assert_eq!((name.as_str(), description.as_str(), list[0].0.as_str()), ("mi-gu-a", "Revisar textos", "SKILL.md"));
        let folder = vec![file("pdf/SKILL.md", "---\nname: pdf\ndescription: x\n---\ny"), file("pdf/scripts/a.py", "1")];
        assert_eq!(prepare_import(folder).unwrap().0, "pdf");
        assert!(prepare_import(vec![file("SKILL.md", "---\nname: a\n---"), file("../fuera.txt", "1")]).is_err());
        assert!(prepare_import(vec![file("a.txt", "1")]).is_err());
    }

    #[test]
    fn reads_frontmatter() {
        assert_eq!(frontmatter("---\nname: pdf\ndescription: \"Lee PDF\"\n---\nx"), ("pdf".into(), "Lee PDF".into()));
        assert_eq!(frontmatter("---\ndescription: >\n  una\n  dos\nname: a\n---"), ("a".into(), "una dos".into()));
    }

    #[test]
    fn warns_about_risky_text() {
        assert!(warnings("---\nname: a\n---\nTexto normal").is_empty());
        assert_eq!(warnings("Estado: !`git status`").len(), 1);
        assert_eq!(warnings("hola\u{202e}mundo").len(), 1);
        assert_eq!(warnings("---\nallowed-tools: Bash\n---\nx").len(), 1);
    }

    #[test]
    fn created_skills_are_plain_text() {
        let ok = build_skill("mi-skill", "Hace: algo\nhooks: x", "Pasos").unwrap();
        assert_eq!(frontmatter(&ok).0, "mi-skill");
        assert!(!ok.lines().any(|l| l.starts_with("hooks")));
        assert!(build_skill("../x", "d", "b").is_err());
        assert!(build_skill("a", "d", "!`rm -rf .`").is_err());
    }

    #[test]
    fn folder_names_cannot_escape() {
        assert!(valid_folder("pdf-tools"));
        for bad in ["..", ".system", "a/b", "a\\b", ""] {
            assert!(!valid_folder(bad), "{bad}");
        }
    }

    #[test]
    fn fetches_installs_and_protects_existing_skills() {
        let tmp = std::env::temp_dir().join(format!("rodrios-skills-{}", uuid::Uuid::new_v4().simple()));
        let repo = tmp.join("repo");
        let skill = repo.join("skills").join("demo");
        std::fs::create_dir_all(skill.join("scripts")).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: demo\n---\n").unwrap();
        std::fs::write(skill.join("scripts").join("run.py"), "print(1)").unwrap();
        let r = repo.to_string_lossy().into_owned();
        git(&["init", "--quiet", &r]).unwrap();
        git(&["-C", &r, "add", "."]).unwrap();
        git(&["-C", &r, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "x"]).unwrap();

        let sources = tmp.join("sources");
        fetch(&sources, "anthropic", &r).unwrap();
        fetch(&sources, "anthropic", &r).unwrap(); // actualizar sobre lo ya descargado
        let found = catalog(&sources);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].key, "anthropic/demo");
        assert!(files(&found[0].path).unwrap().iter().any(|f| is_script(f)));

        let dest = tmp.join("home").join("demo");
        copy_skill(&found[0].path, &dest, &found[0].key).unwrap();
        assert!(dest.join("scripts").join("run.py").is_file());
        std::fs::remove_file(dest.join(MARKER)).unwrap();
        assert!(copy_skill(&found[0].path, &dest, "x").is_err(), "no pisa una skill del usuario");
        remove_tree(&tmp).unwrap();
    }
}
