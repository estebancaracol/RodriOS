//! Ayuda de IA para las skills: preguntas y borrador para crear las propias.
//!
//! SEGURIDAD: la IA se llama en modo de una sola respuesta, en una carpeta vacía. Claude va sin
//! herramientas, sin MCP y sin personalizaciones; Codex, en modo de solo lectura; OpenCode, con
//! todos los permisos denegados y solo con modelos gratuitos. Nada de lo que responde se ejecuta:
//! es texto que el usuario revisa.

use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use crate::{
    api_error,
    auth::Client,
    skills,
    term::{deny, strip_ansi},
    AppState,
};

const TIMEOUT: Duration = Duration::from_secs(240);
const MAX_IDEA: usize = 2000;

#[derive(Clone, Copy, PartialEq)]
enum Ai {
    Claude,
    Codex,
    OpenCode,
}

const DENY_ALL: &str = r#"{"$schema":"https://opencode.ai/config.json","permissions":[{"action":"*","resource":"*","effect":"deny"}]}"#;

/// Modelos de OpenCode que no cuestan nada. Solo estos se aceptan, para no gastar sin querer.
fn is_free(model: &str) -> bool {
    model.starts_with("opencode/") && (model.ends_with("-free") || model == "opencode/big-pickle")
}

impl Ai {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "opencode" => Some(Self::OpenCode),
            _ => None,
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
        }
    }
}

fn valid_model(model: &str) -> bool {
    model.len() <= 80 && !model.starts_with('-') && model.chars().all(|c| c.is_ascii_alphanumeric() || "._-:/[]".contains(c))
}

/// Busca el programa en el PATH (en Windows, `.exe` antes que `.cmd`).
fn find_program(name: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) { vec![format!("{name}.exe"), format!("{name}.cmd")] } else { vec![name.into()] };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

fn kill_tree(child: &mut std::process::Child) {
    if cfg!(windows) {
        let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Lee una salida en otro hilo para que el proceso nunca se bloquee al escribir.
fn drain(stream: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut s) = stream {
            let _ = s.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Envía `prompt` por la entrada estándar y devuelve la respuesta.
fn ask(ai: Ai, model: &str, prompt: String) -> Result<String, String> {
    let exe = find_program(ai.program()).ok_or_else(|| format!("No se encontró {} instalado", ai.program()))?;
    let dir = std::env::temp_dir().join(format!("rodrios-ai-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let answer_file = dir.join("respuesta.txt");

    let mut cmd = Command::new(exe);
    match ai {
        Ai::Claude => {
            cmd.args(["-p", "--tools", "", "--strict-mcp-config", "--disable-slash-commands", "--safe-mode", "--no-session-persistence"]);
        }
        Ai::Codex => {
            cmd.args(["exec", "--sandbox", "read-only", "--skip-git-repo-check", "--ephemeral", "--ignore-user-config", "-o"]).arg(&answer_file);
        }
        Ai::OpenCode => {
            std::fs::write(dir.join("opencode.json"), DENY_ALL).map_err(|e| e.to_string())?;
            cmd.args(["run", "--standalone", "--archived"]);
        }
    }
    if !model.is_empty() {
        cmd.args(["--model", model]);
    }
    if ai == Ai::Codex {
        cmd.arg("-");
    }

    let result = (|| {
        let mut child = cmd
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("No se pudo iniciar la IA: {e}"))?;
        let stdin = child.stdin.take();
        std::thread::spawn(move || stdin.map(|mut s| s.write_all(prompt.as_bytes())));
        let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            if start.elapsed() > TIMEOUT {
                kill_tree(&mut child);
                return Err("La IA tardó demasiado en responder".to_string());
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
        // OpenCode colorea su salida y termina con éxito aunque falle.
        let (out, err) = (strip_ansi(&out), strip_ansi(&err));
        if ai == Ai::OpenCode && [&out, &err].iter().any(|s| s.contains("Free usage limit reached")) {
            return Err("OpenCode: se agotó el límite gratuito por ahora. Prueba otro modelo gratis, más tarde, o usa la opción de copiar y pegar en la web".to_string());
        }
        let text = match ai {
            Ai::Claude | Ai::OpenCode => out.clone(),
            Ai::Codex => std::fs::read_to_string(&answer_file).unwrap_or_default(),
        };
        if status.success() && !text.trim().is_empty() {
            return Ok(text.trim().to_string());
        }
        let detail = [err, out].concat();
        let last = detail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("sin detalles");
        if detail.contains("Not logged in") {
            return Err(format!("{0} no tiene sesión iniciada. Abre una terminal, ejecuta {0} e inicia sesión", ai.program()));
        }
        Err(format!("La IA no respondió: {}", last.chars().take(200).collect::<String>()))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Extrae el JSON de una respuesta, aunque venga envuelto en texto o en ```.
fn json_in<T: serde::de::DeserializeOwned>(text: &str, open: char, close: char) -> Option<T> {
    let (start, end) = (text.find(open)?, text.rfind(close)?);
    serde_json::from_str(text.get(start..=end)?).ok()
}

/// Una llamada a la IA cada vez: evita gastar cuota por dobles clics.
async fn run(state: &AppState, ai: Ai, model: String, prompt: String) -> Result<String, Response> {
    let Ok(_guard) = state.skills.ai_busy.try_lock() else {
        return Err(api_error(StatusCode::CONFLICT, "Ya hay una consulta a la IA en curso"));
    };
    match tokio::task::spawn_blocking(move || ask(ai, &model, prompt)).await {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(e)) => Err(api_error(StatusCode::BAD_GATEWAY, e)),
        Err(e) => Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

/// Modelos gratuitos que OpenCode ofrece ahora mismo en este PC.
pub async fn free_models(client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let list = tokio::task::spawn_blocking(|| {
        let exe = find_program("opencode")?;
        let out = Command::new(exe).arg("models").stdin(Stdio::null()).output().ok()?;
        Some(strip_ansi(&String::from_utf8_lossy(&out.stdout)).lines().map(str::trim).filter(|m| valid_model(m) && is_free(m)).map(String::from).collect::<Vec<_>>())
    })
    .await
    .ok()
    .flatten();
    Json(serde_json::json!({ "models": list.unwrap_or_default() })).into_response()
}

#[derive(Deserialize)]
pub struct QuestionsInput {
    ai: String,
    #[serde(default)]
    model: String,
    idea: String,
}

#[derive(Serialize, Deserialize)]
struct Question {
    question: String,
    #[serde(default)]
    example: String,
}

fn check(client: &Client, ai: &str, model: &str, idea: &str) -> Result<Ai, Response> {
    if let Some(r) = deny(client) {
        return Err(r);
    }
    let Some(ai) = Ai::parse(ai).filter(|a| valid_model(model) && (*a != Ai::OpenCode || is_free(model))) else {
        return Err(api_error(StatusCode::BAD_REQUEST, "IA o modelo no válidos"));
    };
    if idea.trim().is_empty() || idea.chars().count() > MAX_IDEA {
        return Err(api_error(StatusCode::BAD_REQUEST, "Describe tu idea (máx. 2000 caracteres)"));
    }
    Ok(ai)
}

pub async fn questions(State(state): State<AppState>, client: Client, Json(input): Json<QuestionsInput>) -> Response {
    let ai = match check(&client, &input.ai, &input.model, &input.idea) {
        Ok(ai) => ai,
        Err(r) => return r,
    };
    let prompt = format!(
        "Vas a ayudar a una persona a crear una \"skill\" (instrucciones reutilizables para un agente de programación). \
         No escribas la skill todavía ni uses herramientas. Haz entre 3 y 6 preguntas en español, cortas y concretas, \
         sobre lo que falta saber para escribirla bien: cuándo usarla, pasos, formato del resultado, límites y errores a evitar.\n\
         Responde SOLO con un arreglo JSON: [{{\"question\":\"...\",\"example\":\"ejemplo de respuesta\"}}]\n\n\
         Idea de la persona:\n{}",
        input.idea.trim()
    );
    match run(&state, ai, input.model, prompt).await {
        Ok(text) => match json_in::<Vec<Question>>(&text, '[', ']').filter(|q| !q.is_empty()) {
            Some(mut q) => {
                q.truncate(8);
                Json(serde_json::json!({ "questions": q })).into_response()
            }
            None => api_error(StatusCode::BAD_GATEWAY, "La IA no devolvió preguntas. Inténtalo de nuevo"),
        },
        Err(r) => r,
    }
}

#[derive(Deserialize)]
pub struct DraftInput {
    ai: String,
    #[serde(default)]
    model: String,
    idea: String,
    answers: Vec<Answer>,
}

#[derive(Deserialize)]
pub struct Answer {
    question: String,
    answer: String,
}

#[derive(Serialize, Deserialize)]
struct Draft {
    name: String,
    description: String,
    instructions: String,
}

pub async fn draft(State(state): State<AppState>, client: Client, Json(input): Json<DraftInput>) -> Response {
    let ai = match check(&client, &input.ai, &input.model, &input.idea) {
        Ok(ai) => ai,
        Err(r) => return r,
    };
    let answers: String = input
        .answers
        .iter()
        .take(8)
        .map(|a| format!("- {}\n  {}\n", a.question.chars().take(300).collect::<String>(), a.answer.chars().take(MAX_IDEA).collect::<String>()))
        .collect();
    let prompt = format!(
        "Escribe en español una \"skill\" a partir de la idea y las respuestas. No uses herramientas. \
         Usa solo lo que la persona dijo: no inventes requisitos, rutas ni programas; si algo falta, deja una nota \"Por definir\". \
         No incluyas comandos que se ejecuten solos, ni scripts, ni instrucciones para saltarse confirmaciones o permisos.\n\
         Responde SOLO con un objeto JSON: {{\"name\":\"nombre-en-minusculas-con-guiones\",\"description\":\"una línea: qué hace y cuándo usarla\",\
         \"instructions\":\"cuerpo en Markdown, sin cabecera ---\"}}\n\nIdea:\n{}\n\nRespuestas:\n{answers}",
        input.idea.trim()
    );
    match run(&state, ai, input.model, prompt).await {
        Ok(text) => match json_in::<Draft>(&text, '{', '}') {
            Some(d) => {
                let warnings = skills::warnings(&d.instructions);
                Json(serde_json::json!({ "name": d.name, "description": d.description, "instructions": d.instructions, "warnings": warnings }))
                    .into_response()
            }
            None => api_error(StatusCode::BAD_GATEWAY, "La IA no devolvió un borrador válido. Inténtalo de nuevo"),
        },
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_wrapped_json() {
        let q: Vec<Question> = json_in("Claro:\n```json\n[{\"question\":\"¿Cuándo?\"}]\n```", '[', ']').unwrap();
        assert_eq!(q[0].question, "¿Cuándo?");
        assert!(json_in::<Vec<Question>>("no hay nada", '[', ']').is_none());
    }

    #[test]
    fn opencode_only_uses_free_models() {
        assert!(is_free("opencode/mimo-v2.6-flash-free") && is_free("opencode/big-pickle"));
        assert!(!is_free("") && !is_free("opencode/claude-opus") && !is_free("openai/x-free"));
    }

    #[test]
    fn model_cannot_be_a_flag() {
        assert!(valid_model("") && valid_model("opus"));
        assert!(!valid_model("--dangerously-skip-permissions") && !valid_model("a b"));
    }
}
