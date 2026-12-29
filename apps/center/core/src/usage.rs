//! Consumo de cada terminal, leído de los registros que Claude Code y Codex guardan en este PC.
//!
//! PRIVACIDAD: solo lectura, y de ellos solo salen números y el nombre del modelo, nunca el
//! texto de las conversaciones. Son estimaciones: los formatos son internos de cada herramienta.

use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime},
};

use crate::{
    api_error,
    auth::Client,
    term::{deny, lock, path_key, Running},
    AppState,
};

#[derive(Default, Clone, Serialize)]
pub struct Usage {
    /// Tokens que ocupa la conversación ahora.
    context: u64,
    /// Tamaño máximo de contexto, si el registro lo dice.
    window: Option<u64>,
    /// Archivos distintos leídos, si el registro lo permite saber.
    files_read: Option<usize>,
    model: String,
    /// Porcentaje de cuota usado, solo si la herramienta lo anota.
    quota: Option<f64>,
}

/// Registro ya leído, para no repetirlo si no ha crecido.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<PathBuf, (u64, Usage)>>);

fn lines(path: &Path) -> impl Iterator<Item = Value> {
    std::fs::File::open(path)
        .into_iter()
        .flat_map(|f| BufReader::new(f).lines().map_while(Result::ok))
        .filter_map(|l| serde_json::from_str(&l).ok())
}

fn claude(path: &Path) -> Usage {
    let mut usage = Usage::default();
    let mut read = HashSet::new();
    for line in lines(path) {
        // Los subagentes tienen su propio contexto: no cuentan para esta conversación.
        if line["type"] != "assistant" || line["isSidechain"] == true {
            continue;
        }
        let message = &line["message"];
        let u = &message["usage"];
        let context = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"].iter().filter_map(|k| u[*k].as_u64()).sum::<u64>();
        if context > 0 {
            usage.context = context;
            usage.model = message["model"].as_str().unwrap_or("").to_string();
        }
        for part in message["content"].as_array().into_iter().flatten() {
            if part["type"] == "tool_use" && part["name"] == "Read" {
                if let Some(file) = part["input"]["file_path"].as_str() {
                    read.insert(file.to_string());
                }
            }
        }
    }
    usage.files_read = Some(read.len());
    usage
}

fn codex(path: &Path) -> Usage {
    let mut usage = Usage::default();
    for line in lines(path) {
        let payload = &line["payload"];
        if line["type"] == "turn_context" {
            usage.model = payload["model"].as_str().unwrap_or("").to_string();
        }
        if payload["type"] != "token_count" {
            continue;
        }
        let info = &payload["info"];
        if let Some(total) = info["last_token_usage"]["total_tokens"].as_u64() {
            usage.context = total;
        }
        usage.window = info["model_context_window"].as_u64().or(usage.window);
        usage.quota = payload["rate_limits"]["primary"]["used_percent"].as_f64().or(usage.quota);
    }
    usage
}

/// Claude Code guarda cada carpeta con los símbolos cambiados por guiones.
fn claude_folder(cwd: &str) -> String {
    cwd.trim_end_matches(['\\', '/']).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().ok()?.modified().ok()
}

/// Registros escritos desde `since`, del más reciente al más antiguo.
fn recent(dir: &Path, depth: u8, since: SystemTime, out: &mut Vec<(SystemTime, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                recent(&path, depth - 1, since, out);
            }
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            if let Some(at) = modified(&path).filter(|at| *at >= since) {
                out.push((at, path));
            }
        }
    }
}

/// ¿Las primeras líneas hablan de esta tarea? Distingue agentes que comparten carpeta.
fn mentions(path: &Path, task: &str) -> bool {
    std::fs::File::open(path).is_ok_and(|f| BufReader::new(f).lines().map_while(Result::ok).take(60).any(|l| l.contains(task)))
}

fn codex_cwd(path: &Path) -> Option<String> {
    lines(path).take(5).find_map(|l| (l["type"] == "session_meta").then(|| l["payload"]["cwd"].as_str().map(String::from)).flatten())
}

fn find(home: &Path, session: &Running, all: &[Running]) -> Option<PathBuf> {
    let since = session.started.checked_sub(Duration::from_secs(5))?;
    let mut found = Vec::new();
    match session.program.as_str() {
        "claude" => recent(&home.join(".claude").join("projects").join(claude_folder(&session.cwd)), 0, since, &mut found),
        "codex" => recent(&home.join(".codex").join("sessions"), 3, since, &mut found),
        _ => return None,
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    if session.program == "codex" {
        found.retain(|(_, p)| codex_cwd(p).is_some_and(|c| path_key(&c) == path_key(&session.cwd)));
    }
    if let Some(task) = &session.task_id {
        return found.into_iter().map(|f| f.1).find(|p| mentions(p, task));
    }
    // Sin tarea que lo identifique, dos agentes iguales en la misma carpeta no se distinguen:
    // mejor no mostrar nada que atribuir el consumo al que no es.
    let twins = all.iter().filter(|o| o.program == session.program && path_key(&o.cwd) == path_key(&session.cwd) && o.task_id.is_none()).count();
    let taken: Vec<&String> = all.iter().filter_map(|o| o.task_id.as_ref()).collect();
    (twins == 1).then(|| found.into_iter().map(|f| f.1).find(|p| !taken.iter().any(|t| mentions(p, t))))?
}

fn collect(home: &Path, sessions: &[Running], cache: &Cache) -> HashMap<String, Usage> {
    sessions
        .iter()
        .filter_map(|s| {
            let path = find(home, s, sessions)?;
            let size = path.metadata().ok()?.len();
            let known = lock(&cache.0).get(&path).filter(|c| c.0 == size).map(|c| c.1.clone());
            let usage = known.unwrap_or_else(|| {
                let usage = if s.program == "claude" { claude(&path) } else { codex(&path) };
                lock(&cache.0).insert(path, (size, usage.clone()));
                usage
            });
            (usage.context > 0).then(|| (s.session.clone(), usage))
        })
        .collect()
}

/// Consumo por terminal abierta.
pub async fn list(State(state): State<AppState>, client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let done = tokio::task::spawn_blocking(move || {
        let Some(home) = crate::skills::home() else { return HashMap::new() };
        collect(&home, &state.terminals.running(), &state.usage)
    })
    .await;
    match done {
        Ok(map) => Json(map).into_response(),
        Err(_) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo leer el consumo"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_numbers_from_logs() {
        let dir = std::env::temp_dir().join(format!("rodrios-usage-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("c.jsonl");
        let read = r#"{"type":"tool_use","name":"Read","input":{"file_path":"a.rs"}}"#;
        std::fs::write(&file, format!(
            "{{\"type\":\"assistant\",\"message\":{{\"model\":\"m\",\"usage\":{{\"input_tokens\":10,\"cache_read_input_tokens\":90}},\"content\":[{read},{read}]}}}}\n{{\"type\":\"assistant\",\"isSidechain\":true,\"message\":{{\"usage\":{{\"input_tokens\":5000}}}}}}\nbasura\n"
        )).unwrap();
        let u = claude(&file);
        assert_eq!((u.context, u.files_read, u.model.as_str()), (100, Some(1), "m"));

        std::fs::write(&file, r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":1200},"model_context_window":200000},"rate_limits":{"primary":{"used_percent":12.5}}}}"#).unwrap();
        let u = codex(&file);
        assert_eq!((u.context, u.window, u.quota), (1200, Some(200000), Some(12.5)));
        assert_eq!(claude_folder("C:\\RodriOS\\.rodrios"), "C--RodriOS--rodrios");
        let _ = std::fs::remove_dir_all(dir);
    }
}
