//! Biblioteca: servidores MCP configurados en cada herramienta. Solo lectura.
//!
//! SEGURIDAD: las configuraciones pueden llevar claves; solo se devuelven el nombre y el
//! programa o dominio, nunca argumentos, variables ni cabeceras.

use axum::{
    extract::{Query, State},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

use crate::{auth::Client, skills::home, term::deny, AppState};

#[derive(Debug, Serialize, PartialEq)]
struct Item {
    name: String,
    tool: &'static str,
    scope: &'static str,
    detail: String,
}

#[derive(Deserialize)]
pub struct LibraryQuery {
    #[serde(default)]
    project_id: String,
}

/// Nombre del programa o dominio, sin argumentos ni credenciales.
fn safe_detail(command: Option<&str>, url: Option<&str>) -> String {
    if let Some(url) = url {
        let rest = url.split_once("://").map_or(url, |(_, r)| r);
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        return format!("web: {}", host.rsplit('@').next().unwrap_or(""));
    }
    let program = command.unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("");
    // Si el comando trae argumentos dentro, se queda solo el primero.
    format!("programa: {}", program.split_whitespace().next().unwrap_or("?"))
}

/// Servidores de un objeto JSON `{ nombre: { command | url } }`.
fn from_json(servers: Option<&Value>, tool: &'static str, scope: &'static str, out: &mut Vec<Item>) {
    for (name, v) in servers.and_then(Value::as_object).into_iter().flatten() {
        // OpenCode escribe el comando como lista.
        let command = v["command"].as_str().or_else(|| v["command"][0].as_str());
        out.push(Item { name: name.clone(), tool, scope, detail: safe_detail(command, v["url"].as_str()) });
    }
}

fn json(path: &Path) -> Value {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()).unwrap_or(Value::Null)
}

/// Secciones `[prefijo.nombre]` del config.toml de Codex, con sus claves simples.
fn toml_sections(text: &str, prefix: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut active = false;
    for line in text.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix('[') {
            let name = header.strip_prefix(prefix).and_then(|r| r.strip_prefix('.')).and_then(|r| r.strip_suffix(']'));
            // Las subsecciones (p. ej. `.env`) no son servidores.
            let name = name.filter(|n| n.starts_with('"') || !n.contains('.'));
            active = name.is_some();
            if let Some(name) = name {
                out.push((name.trim_matches('"').to_string(), Vec::new()));
            }
        } else if let (true, Some((key, value))) = (active, line.split_once('=')) {
            if let Some(section) = out.last_mut() {
                section.1.push((key.trim().to_string(), value.trim().trim_matches(['"', '\'']).to_string()));
            }
        }
    }
    out
}

fn value<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs.iter().find(|p| p.0 == key).map(|p| p.1.as_str())
}

fn collect(home: &Path, project: Option<&Path>) -> Vec<Item> {
    let mut mcp = Vec::new();
    let claude = json(&home.join(".claude.json"));
    from_json(claude.get("mcpServers"), "Claude Code", "Todo el PC", &mut mcp);
    if let Some(project) = project {
        let key = project.to_string_lossy().replace('\\', "/");
        from_json(claude["projects"][key.as_str()].get("mcpServers"), "Claude Code", "Este proyecto", &mut mcp);
        from_json(json(&project.join(".mcp.json")).get("mcpServers"), "Claude Code", "Este proyecto", &mut mcp);
    }
    let mut places: Vec<(PathBuf, &'static str)> = vec![(home.to_path_buf(), "Todo el PC")];
    places.extend(project.map(|p| (p.to_path_buf(), "Este proyecto")));
    for (base, scope) in &places {
        let text = std::fs::read_to_string(base.join(".codex").join("config.toml")).unwrap_or_default();
        for (name, pairs) in toml_sections(&text, "mcp_servers") {
            mcp.push(Item { name, tool: "Codex", scope, detail: safe_detail(value(&pairs, "command"), value(&pairs, "url")) });
        }
        let dir = if *scope == "Todo el PC" { base.join(".config").join("opencode") } else { base.clone() };
        for file in ["opencode.json", "opencode.jsonc"] {
            from_json(json(&dir.join(file)).get("mcp"), "OpenCode", scope, &mut mcp);
        }
    }
    mcp
}

pub async fn list(State(state): State<AppState>, client: Client, Query(q): Query<LibraryQuery>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let project = state.terminals.project(&q.project_id).map(|p| PathBuf::from(p.path));
    let mcp = home().map(|h| collect(&h, project.as_deref())).unwrap_or_default();
    Json(serde_json::json!({ "mcp": mcp })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_exposes_secrets() {
        assert_eq!(safe_detail(None, Some("https://user:clave@api.ejemplo.com/v1?token=abc")), "web: api.ejemplo.com");
        assert_eq!(safe_detail(Some("C:\\bin\\node.exe --key=abc"), None), "programa: node.exe");
    }

    #[test]
    fn reads_codex_sections() {
        let text = "[mcp_servers.uno]\ncommand = 'a'\n[mcp_servers.uno.env]\nTOKEN = \"x\"\n[otra]\nclave = 1\n";
        let mcp = toml_sections(text, "mcp_servers");
        assert_eq!(mcp, vec![("uno".to_string(), vec![("command".to_string(), "a".to_string())])]);
    }
}
