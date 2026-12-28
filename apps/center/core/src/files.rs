//! Visor de la carpeta de un proyecto: listar, leer y ver qué ha cambiado. Solo lectura.
//!
//! SEGURIDAD: solo desde el propio PC, el cliente envía rutas relativas y se comprueba que
//! no salgan del proyecto (tampoco mediante enlaces).

use axum::{
    extract::{Path as UrlPath, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use std::{
    path::{Component, Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{api_error, auth::Client, term::deny, AppState};

const MAX_TEXT: u64 = 512 * 1024;
const MAX_IMAGE: u64 = 10 * 1024 * 1024;
const MAX_ENTRIES: usize = 1000;
const HEAVY: [&str; 6] = [".git", "node_modules", "target", "dist", ".venv", "__pycache__"];

#[derive(Deserialize)]
pub struct PathQuery {
    #[serde(default)]
    path: String,
}

/// Ruta real dentro de `root`, o `None` si intenta salir de él.
fn inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let relative = Path::new(relative);
    if !relative.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let full = root.join(relative).canonicalize().ok()?;
    full.starts_with(&root).then_some(full)
}

fn seconds(time: std::io::Result<SystemTime>) -> u64 {
    time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

fn image_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn root(state: &AppState, client: &Client, id: &str) -> Result<PathBuf, Response> {
    if let Some(r) = deny(client) {
        return Err(r);
    }
    state.terminals.project(id).map(|p| PathBuf::from(p.path)).ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Proyecto no encontrado"))
}

/// Carpeta: sus entradas. Archivo: su texto y, si usa Git, sus cambios.
pub async fn read(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>, Query(q): Query<PathQuery>) -> Response {
    let root = match root(&state, &client, &id) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let Some(full) = inside(&root, &q.path) else {
        return api_error(StatusCode::NOT_FOUND, "No existe dentro del proyecto");
    };
    if full.is_dir() {
        let Ok(dir) = std::fs::read_dir(&full) else {
            return api_error(StatusCode::FORBIDDEN, "No se puede leer la carpeta");
        };
        let mut entries: Vec<(bool, String, u64)> = dir
            .flatten()
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                Some((meta.is_dir(), e.file_name().to_string_lossy().into_owned(), meta.len()))
            })
            .filter(|e| e.1 != ".git")
            .collect();
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        let truncated = entries.len() > MAX_ENTRIES;
        let entries: Vec<_> = entries.into_iter().take(MAX_ENTRIES).map(|(dir, name, size)| serde_json::json!({ "dir": dir, "name": name, "size": size })).collect();
        return Json(serde_json::json!({ "kind": "dir", "entries": entries, "truncated": truncated })).into_response();
    }
    let size = full.metadata().map(|m| m.len()).unwrap_or(0);
    if image_type(&full).is_some() && size <= MAX_IMAGE {
        return Json(serde_json::json!({ "kind": "image", "size": size })).into_response();
    }
    if size > MAX_TEXT {
        return Json(serde_json::json!({ "kind": "large", "size": size })).into_response();
    }
    let Ok(bytes) = std::fs::read(&full) else {
        return api_error(StatusCode::FORBIDDEN, "No se puede leer el archivo");
    };
    if bytes.contains(&0) {
        return Json(serde_json::json!({ "kind": "binary", "size": size })).into_response();
    }
    let diff = git(&root, &["diff", "--no-ext-diff", "--no-textconv", "HEAD", "--", &q.path]).unwrap_or_default();
    let diff: String = diff.chars().take(MAX_TEXT as usize).collect();
    Json(serde_json::json!({ "kind": "text", "size": size, "text": String::from_utf8_lossy(&bytes), "diff": diff })).into_response()
}

pub async fn image(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>, Query(q): Query<PathQuery>) -> Response {
    let root = match root(&state, &client, &id) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let found = inside(&root, &q.path).and_then(|p| Some((image_type(&p)?, p)));
    let Some((kind, full)) = found.filter(|(_, p)| p.metadata().is_ok_and(|m| m.len() <= MAX_IMAGE)) else {
        return api_error(StatusCode::NOT_FOUND, "Imagen no disponible");
    };
    match tokio::fs::read(full).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
        Err(_) => api_error(StatusCode::NOT_FOUND, "Imagen no disponible"),
    }
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        // `fsmonitor` de un repositorio ajeno podría ejecutar un programa.
        .args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=false", "--no-optional-locks", "-C"])
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Lee `git status --porcelain -z`; `prefix` es la carpeta del proyecto dentro del repositorio.
fn parse_status(out: &str, prefix: &str) -> Vec<(String, &'static str)> {
    let mut parts = out.split('\0');
    let mut changes = Vec::new();
    while let Some(entry) = parts.next() {
        let (Some(code), Some(path)) = (entry.get(..2), entry.get(3..)) else { continue };
        if code.contains('R') || code.contains('C') {
            parts.next();
        }
        let label = match code {
            "??" => "nuevo",
            c if c.contains('D') => "borrado",
            c if c.contains('A') => "añadido",
            c if c.contains('R') => "renombrado",
            _ => "modificado",
        };
        changes.push((path.strip_prefix(prefix).unwrap_or(path).to_string(), label));
    }
    changes
}

/// Archivos tocados más recientemente (para carpetas sin Git).
fn recent(root: &Path) -> Vec<(String, u64)> {
    let mut pending = vec![root.to_path_buf()];
    let mut found = Vec::new();
    let mut seen = 0;
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > 5000 {
                pending.clear();
                break;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                if !HEAVY.iter().any(|h| entry.file_name() == *h) {
                    pending.push(entry.path());
                }
            } else if let Ok(rel) = entry.path().strip_prefix(root) {
                found.push((rel.to_string_lossy().replace('\\', "/"), seconds(meta.modified())));
            }
        }
    }
    found.sort_by(|a, b| b.1.cmp(&a.1));
    found.truncate(20);
    found
}

/// Estado de la carpeta: rama y cambios con Git; si no, lo último modificado.
pub async fn status(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>) -> Response {
    let root = match root(&state, &client, &id) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let body = tokio::task::spawn_blocking(move || {
        let prefix = git(&root, &["rev-parse", "--show-prefix"]);
        let status = git(&root, &["status", "--porcelain", "-z", "--untracked-files=all", "--", "."]);
        match (prefix, status) {
            (Some(prefix), Some(status)) => {
                let branch = git(&root, &["branch", "--show-current"]).unwrap_or_default();
                let all = parse_status(&status, prefix.trim());
                let total = all.len();
                let changes: Vec<_> = all.into_iter().take(200).map(|(path, state)| serde_json::json!({ "path": path, "state": state })).collect();
                serde_json::json!({ "git": true, "branch": branch.trim(), "total": total, "changes": changes })
            }
            _ => {
                let changes: Vec<_> = recent(&root).into_iter().map(|(path, at)| serde_json::json!({ "path": path, "at": at })).collect();
                serde_json::json!({ "git": false, "changes": changes })
            }
        }
    })
    .await;
    match body {
        Ok(v) => Json(v).into_response(),
        Err(_) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo leer el estado"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_cannot_leave_the_project() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(inside(root, "src/files.rs").is_some() && inside(root, "").is_some());
        assert!(inside(root, "../Cargo.toml").is_none() && inside(root, "src/../../x").is_none());
        assert!(inside(root, "C:\\Windows").is_none() && inside(root, "/Windows").is_none());
    }

    #[test]
    fn reads_git_status() {
        let changes = parse_status(" M app/a.rs\0?? app/b b.md\0R  app/n.rs\0app/o.rs\0", "app/");
        assert_eq!(changes, vec![("a.rs".into(), "modificado"), ("b b.md".into(), "nuevo"), ("n.rs".into(), "renombrado")]);
    }
}
