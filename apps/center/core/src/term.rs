//! Centro de comando multiagente: cada celda (proyecto, agente) es una terminal real (PTY).
//!
//! SEGURIDAD: una terminal equivale a control total del equipo. Todos los endpoints
//! exigen que la petición venga del propio PC, y el WebSocket además valida `Origin`
//! (los navegadores no aplican CORS a WebSockets). Los móviles emparejados reciben 403.

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::broadcast;
use tracing::{info, warn};
use uuid::Uuid;

use crate::{api_error, auth::Client, AppState};

/// Salida que se conserva de cada terminal para repintarla al volver a abrirla.
const SHELL_ID: &str = "shell";
const SCROLLBACK_BYTES: usize = 256 * 1024;
const CURSOR_QUERY: &[u8] = b"\x1b[6n";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    pub id: String,
    pub name: String,
    /// Comando que se ejecuta al abrir la terminal. Vacío = solo PowerShell.
    pub cmd: String,
    /// Cómo arrancarlo con una tarea; `{prompt}` se sustituye. Si falta, se deduce de `cmd`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_cmd: Option<String>,
}

impl Agent {
    /// Programa que lanza el agente (primera palabra del comando).
    fn program(&self) -> &str {
        self.cmd.split_whitespace().next().unwrap_or("")
    }

    fn accepts_model(&self) -> bool {
        matches!(self.program(), "claude" | "codex")
    }

    /// Copia del agente que arranca con el modelo pedido (vacío = el que tenga por defecto).
    pub(crate) fn with_model(&self, model: &str) -> anyhow::Result<Agent> {
        let model = model.trim();
        if model.is_empty() {
            return Ok(self.clone());
        }
        if !self.accepts_model() {
            anyhow::bail!("{} no permite elegir modelo desde aquí", self.name);
        }
        // Acaba dentro de un comando de PowerShell: solo caracteres de nombres de modelo.
        let valid = model.len() <= 80 && !model.starts_with('-') && model.chars().all(|c| c.is_ascii_alphanumeric() || "._-:/[]".contains(c));
        if !valid {
            anyhow::bail!("Nombre de modelo no válido");
        }
        Ok(Agent { cmd: format!("{} --model '{model}'", self.cmd), ..self.clone() })
    }

    fn task_template(&self) -> Option<String> {
        if let Some(t) = self.task_cmd.as_ref().filter(|t| t.contains("{prompt}")) {
            return Some(t.clone());
        }
        match self.cmd.split_whitespace().next()? {
            "claude" | "codex" => Some(format!("{} '{{prompt}}'", self.cmd)),
            "opencode" => Some(format!("{} --prompt '{{prompt}}'", self.cmd)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
}

/// Ruta que se recuerda aunque el proyecto ya no esté abierto: sirve de atajo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub path: String,
}

/// Para comparar rutas de Windows: sin distinguir mayúsculas, barras ni la barra final.
pub(crate) fn path_key(path: &str) -> String {
    path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn remember(saved: &mut Vec<Saved>, name: &str, path: &str) -> bool {
    if saved.iter().any(|s| path_key(&s.path) == path_key(path)) {
        return false;
    }
    saved.push(Saved { name: name.to_string(), path: path.to_string() });
    true
}

/// Comillas simples de PowerShell: también cuentan las tipográficas.
fn quoted(text: &str) -> String {
    text.chars().flat_map(|c| std::iter::repeat_n(c, if "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(c) { 2 } else { 1 })).collect()
}

pub(crate) struct Running {
    pub session: String,
    pub program: String,
    pub cwd: String,
    pub started: SystemTime,
    pub task_id: Option<String>,
}

struct Output {
    buffer: VecDeque<u8>,
    tx: Option<broadcast::Sender<Vec<u8>>>,
    last_output: Instant,
    exit_code: Option<u32>,
}

struct Session {
    task_id: Option<String>,
    project_id: String,
    agent_id: String,
    name: String,
    model: String,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    output: Arc<Mutex<Output>>,
    /// Carpeta y hora de arranque: sirven para encontrar su registro de consumo.
    cwd: String,
    started: SystemTime,
    /// Clave secreta de una terminal PowerShell, para pedir que un agente se abra en su pestaña.
    hook: Option<String>,
}

/// Última vez que un comando escrito en PowerShell abrió la pestaña de un agente.
#[derive(Clone, Serialize)]
struct Handoff {
    seq: u64,
    project_id: String,
    agent_id: String,
}

pub struct Terminals {
    handoff: Mutex<Option<Handoff>>,
    agents_file: PathBuf,
    projects_file: PathBuf,
    agents: Mutex<Vec<Agent>>,
    projects: Mutex<Vec<Project>>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    pub(crate) tasks: Mutex<Vec<crate::team::Task>>,
    pub(crate) tasks_file: PathBuf,
    saved: Mutex<Vec<Saved>>,
    saved_file: PathBuf,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn default_agents() -> Vec<Agent> {
    [("shell", "PowerShell", ""), ("claude", "Claude Code", "claude"), ("codex", "Codex", "codex"), ("opencode", "OpenCode", "opencode")]
        .into_iter()
        .map(|(id, name, cmd)| Agent { id: id.into(), name: name.into(), cmd: cmd.into(), task_cmd: None })
        .collect()
}

/// PowerShell es fijo: siempre está y siempre va primero, aunque se haya quitado o editado.
fn with_shell_first(mut agents: Vec<Agent>) -> Vec<Agent> {
    agents.retain(|a| a.id != SHELL_ID);
    agents.insert(0, default_agents().swap_remove(0));
    agents
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(path: &PathBuf) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    // El Bloc de notas puede guardar con BOM: ignorarlo.
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    serde_json::from_slice(bytes).map_err(|e| warn!("{} no es válido: {}", path.display(), e)).ok()
}

pub(crate) fn write_json<T: Serialize>(path: &PathBuf, value: &T) {
    let Ok(json) = serde_json::to_vec_pretty(value) else { return };
    let tmp = path.with_extension("json.tmp");
    if let Err(e) = std::fs::write(&tmp, json).and_then(|_| std::fs::rename(&tmp, path)) {
        warn!("no se pudo guardar {}: {}", path.display(), e);
    }
}

impl Terminals {
    pub fn load(base_dir: &std::path::Path) -> Self {
        let agents_file = base_dir.join("agents.json");
        let projects_file = base_dir.join("projects.json");
        let agents = read_json(&agents_file).unwrap_or_else(|| {
            let d = default_agents();
            // Solo crear el archivo si no existe: nunca pisar uno editado a mano con errores.
            if !agents_file.exists() {
                write_json(&agents_file, &d);
            }
            d
        });
        let projects: Vec<Project> = read_json(&projects_file).unwrap_or_default();
        let tasks: Vec<crate::team::Task> = read_json(&base_dir.join("tasks.json")).unwrap_or_default();
        let saved_file = base_dir.join("saved.json");
        let mut saved: Vec<Saved> = read_json(&saved_file).unwrap_or_default();
        // Recoger las rutas que ya se conocían antes de que existieran los atajos.
        for p in &projects {
            remember(&mut saved, &p.name, &p.path);
        }
        for t in &tasks {
            let name = std::path::Path::new(&t.project_path).file_name().map(|n| n.to_string_lossy().into_owned());
            remember(&mut saved, name.as_deref().unwrap_or(&t.project_path), &t.project_path);
        }
        Self {
            saved: Mutex::new(saved),
            saved_file,
            handoff: Mutex::new(None),
            agents_file,
            projects_file,
            agents: Mutex::new(with_shell_first(agents)),
            projects: Mutex::new(projects),
            sessions: Mutex::new(HashMap::new()),
            tasks: Mutex::new(tasks),
            tasks_file: base_dir.join("tasks.json"),
        }
    }

    pub(crate) fn project(&self, id: &str) -> Option<Project> {
        lock(&self.projects).iter().find(|p| p.id == id).cloned()
    }

    pub(crate) fn agent(&self, id: &str) -> Option<Agent> {
        lock(&self.agents).iter().find(|a| a.id == id).cloned()
    }

    /// Abre una terminal que arranca el agente con una tarea. `dirs` son carpetas fuera de la
    /// suya en las que también puede trabajar (las notas compartidas del equipo).
    pub(crate) fn start_task(&self, project: &Project, agent: &Agent, task_id: &str, prompt: &str, model: &str, dirs: &[String]) -> anyhow::Result<()> {
        let template = agent.task_template().ok_or_else(|| anyhow::anyhow!("{} no admite tareas", agent.name))?;
        let mut cmd = template.replace("{prompt}", &quoted(prompt));
        if matches!(agent.program(), "claude" | "codex") {
            for dir in dirs {
                cmd.push_str(&format!(" --add-dir '{}'", quoted(dir)));
            }
        }
        let with_task = Agent { cmd, ..agent.clone() };
        let mut session = spawn_session(project, &with_task)?;
        session.task_id = Some(task_id.to_string());
        session.model = model.to_string();
        lock(&self.sessions).insert(Uuid::new_v4().to_string(), Arc::new(session));
        Ok(())
    }

    /// Terminales abiertas, para leer su consumo en los registros de cada IA.
    pub(crate) fn running(&self) -> Vec<Running> {
        let sessions = lock(&self.sessions);
        sessions
            .iter()
            .map(|(id, s)| {
                let program = self.agent(s.agent_id.split('~').next().unwrap_or("")).map(|a| a.program().to_string()).unwrap_or_default();
                Running { session: id.clone(), program, cwd: s.cwd.clone(), started: s.started, task_id: s.task_id.clone() }
            })
            .collect()
    }

    /// Cierra las terminales de unas tareas (para poder quitar sus carpetas).
    pub(crate) fn stop_tasks(&self, ids: &[String]) {
        self.kill_where(|s| s.task_id.as_ref().is_some_and(|t| ids.contains(t)));
    }

    /// Estado de la terminal que ejecuta una tarea, con su código de salida.
    pub(crate) fn task_session(&self, task_id: &str) -> Option<(&'static str, Option<u32>)> {
        let sessions = lock(&self.sessions);
        let s = sessions.values().find(|s| s.task_id.as_deref() == Some(task_id))?;
        let o = lock(&s.output);
        Some((status_of(&o), o.exit_code))
    }

    pub fn kill_all(&self) {
        let sessions: Vec<_> = lock(&self.sessions).drain().map(|(_, s)| s).collect();
        for s in sessions {
            s.stop();
        }
    }

    fn kill_where(&self, pred: impl Fn(&Session) -> bool) {
        let removed: Vec<_> = {
            let mut map = lock(&self.sessions);
            let ids: Vec<String> = map.iter().filter(|(_, s)| pred(s)).map(|(id, _)| id.clone()).collect();
            ids.iter().filter_map(|id| map.remove(id)).collect()
        };
        for s in removed {
            s.stop();
        }
    }
}

impl Session {
    fn stop(&self) {
        let _ = lock(&self.killer).kill();
        lock(&self.output).tx = None; // cierra los WebSockets conectados
    }
}

fn spawn_session(project: &Project, agent: &Agent) -> anyhow::Result<Session> {
    let pair = native_pty_system().openpty(PtySize { rows: 30, cols: 100, pixel_width: 0, pixel_height: 0 })?;

    let hook = (cfg!(windows) && agent.id == SHELL_ID).then(|| Uuid::new_v4().simple().to_string());
    let mut cmd = if cfg!(windows) {
        let mut c = CommandBuilder::new("powershell.exe");
        c.arg("-NoLogo");
        if !agent.cmd.is_empty() {
            // -NoExit: si el agente termina, queda la consola abierta en el proyecto.
            c.args(["-NoExit", "-Command", &agent.cmd]);
        } else if hook.is_some() {
            c.args(["-NoExit", "-Command", SHELL_HOOK]);
        }
        c
    } else {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let mut c = CommandBuilder::new(&shell);
        if !agent.cmd.is_empty() {
            c.args(["-c", &format!("{}; exec {}", agent.cmd, shell)]);
        }
        c
    };
    cmd.cwd(&project.path);
    cmd.env("TERM", "xterm-256color");
    if let Some(key) = &hook {
        cmd.env("RODRIOS_SESSION", key);
        cmd.env("RODRIOS_PORT", crate::port().to_string());
    }

    let mut child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader()?;
    let writer = Arc::new(Mutex::new(pair.master.take_writer()?));
    let killer = child.clone_killer();

    let output = Arc::new(Mutex::new(Output {
        buffer: VecDeque::new(),
        tx: Some(broadcast::channel(512).0),
        last_output: Instant::now(),
        exit_code: None,
    }));

    let out = output.clone();
    let reply = writer.clone();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = reader.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let mut o = lock(&out);
            o.buffer.extend(&chunk[..n]);
            let extra = o.buffer.len().saturating_sub(SCROLLBACK_BYTES);
            o.buffer.drain(..extra);
            o.last_output = Instant::now();
            // La consola de Windows pregunta la posición del cursor y espera respuesta. Si no
            // hay ninguna pantalla conectada (tareas de equipo) contesta el servidor.
            let mut unattended = false;
            if let Some(tx) = &o.tx {
                unattended = tx.receiver_count() == 0 && chunk[..n].windows(4).any(|w| w == CURSOR_QUERY);
                let _ = tx.send(chunk[..n].to_vec());
            }
            drop(o);
            if unattended {
                let mut w = lock(&reply);
                let _ = w.write_all(b"\x1b[1;1R").and_then(|_| w.flush());
            }
        }
    });

    let out = output.clone();
    std::thread::spawn(move || {
        let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
        lock(&out).exit_code = Some(code);
    });

    Ok(Session {
        task_id: None,
        cwd: project.path.clone(),
        started: SystemTime::now(),
        project_id: project.id.clone(),
        agent_id: agent.id.clone(),
        name: agent.name.clone(),
        model: String::new(),
        master: Mutex::new(pair.master),
        writer,
        killer: Mutex::new(killer),
        output,
        hook,
    })
}

/// Funciones que se cargan en PowerShell. Solo usan comillas simples para pasar intactas.
/// Si RodriOS no responde o no es un arranque de chat, el programa se ejecuta como siempre.
const SHELL_HOOK: &str = r#"
function global:Start-RodriAgent($name, $rest, $piped) {
  $exe = Get-Command $name -CommandType Application,ExternalScript -ErrorAction SilentlyContinue | Select-Object -First 1
  if (-not $exe) { Write-Error ($name + ' no está instalado'); return }
  if ($piped) { $piped | & $exe @rest; return }
  try {
    $body = @{ key = $env:RODRIOS_SESSION; program = $name; args = @($rest | ForEach-Object { [string]$_ }); cwd = $PWD.ProviderPath } | ConvertTo-Json -Compress
    $reply = Invoke-RestMethod -Method Post -Uri ('http://127.0.0.1:' + $env:RODRIOS_PORT + '/api/term/handoff') -Headers @{ 'X-RodriOS' = '1' } -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($body)) -TimeoutSec 4
    if ($reply.message) { Write-Host $reply.message -ForegroundColor Cyan }
    if ($reply.handled) { return }
  } catch {}
  & $exe @rest
}
function global:claude { Start-RodriAgent 'claude' $args @($input) }
function global:codex { Start-RodriAgent 'codex' $args @($input) }
function global:opencode { Start-RodriAgent 'opencode' $args @($input) }
"#;

/// Solo los argumentos que abren un chat (nuevo, continuar o retomar). El resto de órdenes
/// (`opencode models`, `claude -p`...) se quedan en PowerShell.
fn opens_chat(program: &str, args: &[String]) -> bool {
    // Acaban dentro de un comando de PowerShell: nada de comillas, espacios ni símbolos.
    let safe = |s: &str| !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-:/[]".contains(c));
    if !args.iter().all(|a| safe(a)) {
        return false;
    }
    let mut rest: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Some(i) = rest.iter().position(|a| *a == "--model" || *a == "-m") {
        if rest.get(i + 1).is_none_or(|m| m.starts_with('-')) {
            return false;
        }
        rest.drain(i..=i + 1);
    }
    let id = |s: &str| !s.starts_with('-');
    match (program, rest.as_slice()) {
        (_, []) => true,
        ("claude", ["-c" | "--continue" | "-r" | "--resume"]) => true,
        ("claude", ["-r" | "--resume", s]) => id(s),
        ("opencode", ["-c" | "--continue"]) => true,
        ("opencode", ["-s" | "--session", s]) => id(s),
        ("codex", ["resume"] | ["resume", "--last"]) => true,
        ("codex", ["resume", s]) => id(s),
        _ => false,
    }
}

#[derive(Deserialize)]
pub struct HandoffInput {
    key: String,
    program: String,
    #[serde(default)]
    args: Vec<String>,
    cwd: String,
}

pub async fn handoff(State(state): State<AppState>, client: Client, Json(input): Json<HandoffInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    // Con `charset`: Windows PowerShell 5.1 no asume UTF-8 y estropearía las tildes.
    let reply = |handled: bool, message: String| {
        ([(header::CONTENT_TYPE, "application/json; charset=utf-8")], serde_json::json!({ "handled": handled, "message": message }).to_string()).into_response()
    };
    let skip = |message: &str| reply(false, message.to_string());
    if !opens_chat(&input.program, &input.args) || !std::path::Path::new(&input.cwd).is_dir() {
        return skip("");
    }
    let t = &state.terminals;
    let agent = {
        let agents = lock(&t.agents);
        agents.iter().find(|a| a.id == input.program && a.program() == input.program).or_else(|| agents.iter().find(|a| a.cmd == input.program)).cloned()
    };
    let mut sessions = lock(&t.sessions);
    let project_id = sessions.values().find(|s| s.hook.as_deref() == Some(input.key.as_str())).map(|s| s.project_id.clone());
    let (Some(agent), Some(project)) = (agent, project_id.and_then(|id| t.project(&id))) else {
        return skip("");
    };
    if sessions.values().any(|s| s.project_id == project.id && s.agent_id == agent.id) {
        return skip("RodriOS: ese agente ya tiene su pestaña abierta, se ejecuta aquí.");
    }
    let command = Agent { cmd: std::iter::once(input.program.as_str()).chain(input.args.iter().map(String::as_str)).map(|a| if a.contains(['[', ']']) { format!("'{a}'") } else { a.to_string() }).collect::<Vec<_>>().join(" "), ..agent.clone() };
    // Se abre en la carpeta donde estaba PowerShell: "continuar" depende de ella.
    let here = Project { path: input.cwd.clone(), ..project.clone() };
    let Ok(session) = spawn_session(&here, &command) else {
        return skip("");
    };
    sessions.insert(Uuid::new_v4().to_string(), Arc::new(session));
    let mut handoff = lock(&t.handoff);
    let seq = handoff.as_ref().map_or(1, |h| h.seq + 1);
    *handoff = Some(Handoff { seq, project_id: project.id, agent_id: agent.id });
    reply(true, format!("RodriOS: abierto en la pestaña {}.", agent.name))
}

fn without_queries(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i..].starts_with(CURSOR_QUERY) {
            i += CURSOR_QUERY.len();
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

/// Quita secuencias ANSI (colores, movimientos de cursor) para poder leer el texto.
pub(crate) fn strip_ansi(input: &str) -> String {
    let mut out = String::new();
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                // Los movimientos de cursor separan palabras: dejar un espacio.
                for d in chars.by_ref() {
                    if ('@'..='~').contains(&d) {
                        break;
                    }
                }
                out.push(' ');
            }
            Some(']') => {
                while let Some(d) = chars.next() {
                    if d == '\x07' || (d == '\x1b' && chars.next().is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// ¿El final de la salida parece una pregunta de confirmación?
fn looks_like_prompt(tail: &str) -> bool {
    let text = strip_ansi(tail).to_lowercase();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let end: String = {
        let chars: Vec<char> = text.chars().collect();
        chars[chars.len().saturating_sub(400)..].iter().collect()
    };
    ["[y/n]", "(y/n)", "[s/n]", "(s/n)", "do you want to", "press enter to continue", "allow this", "[s] sí"]
        .iter()
        .any(|p| end.contains(p))
}

fn status_of(o: &Output) -> &'static str {
    match o.exit_code {
        Some(0) => "done",
        Some(_) => "error",
        None if o.last_output.elapsed() < Duration::from_millis(2000) => "working",
        None => {
            let start = o.buffer.len().saturating_sub(3000);
            let tail: Vec<u8> = o.buffer.range(start..).copied().collect();
            if looks_like_prompt(&String::from_utf8_lossy(&tail)) {
                "waiting"
            } else {
                "idle"
            }
        }
    }
}

/// Última línea con texto, para mostrar en el panel en qué anda cada terminal.
fn last_line(o: &Output) -> String {
    let start = o.buffer.len().saturating_sub(3000);
    let tail: Vec<u8> = o.buffer.range(start..).copied().collect();
    strip_ansi(&String::from_utf8_lossy(&tail))
        .lines()
        .rev()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .find(|l| l.chars().filter(|c| c.is_alphanumeric()).count() > 3)
        .map(|l| l.chars().take(120).collect())
        .unwrap_or_default()
}

// ---------- Endpoints (solo el PC) ----------

pub(crate) fn deny(client: &Client) -> Option<Response> {
    (!client.is_local()).then(|| api_error(StatusCode::FORBIDDEN, "Las terminales solo se usan desde el PC"))
}

#[derive(Serialize)]
struct SessionView {
    id: String,
    project_id: String,
    agent_id: String,
    name: String,
    model: String,
    status: &'static str,
    last_line: String,
}

pub async fn overview(State(state): State<AppState>, client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    let sessions: Vec<SessionView> = lock(&t.sessions)
        .iter()
        .map(|(id, s)| {
            // Un solo bloqueo: tomarlo dos veces en la misma expresión congela el servidor.
            let output = lock(&s.output);
            SessionView {
                id: id.clone(),
                project_id: s.project_id.clone(),
                agent_id: s.agent_id.clone(),
                name: s.name.clone(),
                model: s.model.clone(),
                status: status_of(&output),
                last_line: last_line(&output),
            }
        })
        .collect();
    let agents: Vec<_> = lock(&t.agents)
        .iter()
        .map(|a| serde_json::json!({ "id": a.id, "name": a.name, "cmd": a.cmd, "team": a.task_template().is_some(), "models": a.accepts_model() }))
        .collect();
    let projects = lock(&t.projects).clone();
    let handoff = lock(&t.handoff).clone();
    let saved: Vec<_> = lock(&t.saved)
        .iter()
        .map(|s| {
            let open = projects.iter().find(|p| path_key(&p.path) == path_key(&s.path)).map(|p| &p.id);
            serde_json::json!({ "name": s.name, "path": s.path, "key": path_key(&s.path), "open": open,
                "exists": std::path::Path::new(&s.path).is_dir() })
        })
        .collect();
    Json(serde_json::json!({ "agents": agents, "projects": projects, "sessions": sessions, "handoff": handoff, "saved": saved })).into_response()
}

#[derive(Deserialize)]
pub struct ProjectInput {
    path: String,
    #[serde(default)]
    name: String,
}

pub async fn add_project(State(state): State<AppState>, client: Client, Json(input): Json<ProjectInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    // "Copiar como ruta" de Windows añade comillas.
    let path = input.path.trim().trim_matches('"').to_string();
    let dir = std::path::Path::new(&path);
    if !dir.is_absolute() || !dir.is_dir() {
        return api_error(StatusCode::BAD_REQUEST, "Escribe la ruta completa de una carpeta que exista");
    }
    let name = match input.name.trim() {
        "" => dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone()),
        n => n.chars().take(40).collect(),
    };
    let t = &state.terminals;
    {
        let mut saved = lock(&t.saved);
        if remember(&mut saved, &name, &path) {
            write_json(&t.saved_file, &*saved);
        }
    }
    let mut projects = lock(&t.projects);
    // La misma carpeta no se abre dos veces.
    if let Some(p) = projects.iter().find(|p| path_key(&p.path) == path_key(&path)) {
        return Json(p.clone()).into_response();
    }
    let project = Project { id: Uuid::new_v4().to_string(), name, path };
    projects.push(project.clone());
    write_json(&t.projects_file, &*projects);
    (StatusCode::CREATED, Json(project)).into_response()
}

pub async fn remove_project(State(state): State<AppState>, client: Client, Path(id): Path<String>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    {
        let mut projects = lock(&t.projects);
        projects.retain(|p| p.id != id);
        write_json(&t.projects_file, &*projects);
    }
    t.kill_where(|s| s.project_id == id);
    state.watchers.forget(&id);
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
pub struct ForgetInput {
    path: String,
}

/// Olvida un atajo y el historial de tareas de esa carpeta. No toca los archivos.
pub async fn forget_saved(State(state): State<AppState>, client: Client, Json(input): Json<ForgetInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    let key = path_key(&input.path);
    if lock(&t.projects).iter().any(|p| path_key(&p.path) == key) {
        return api_error(StatusCode::CONFLICT, "El proyecto está abierto: quítalo primero");
    }
    {
        let mut tasks = lock(&t.tasks);
        tasks.retain(|x| path_key(&x.project_path) != key);
        write_json(&t.tasks_file, &*tasks);
    }
    let mut saved = lock(&t.saved);
    saved.retain(|s| path_key(&s.path) != key);
    write_json(&t.saved_file, &*saved);
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
pub struct AgentInput {
    name: String,
    cmd: String,
}

pub async fn add_agent(State(state): State<AppState>, client: Client, Json(input): Json<AgentInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let name: String = input.name.trim().chars().take(30).collect();
    if name.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "Falta el nombre del agente");
    }
    let agent = Agent { id: Uuid::new_v4().to_string(), name, cmd: input.cmd.trim().to_string(), task_cmd: None };
    let t = &state.terminals;
    let mut agents = lock(&t.agents);
    agents.push(agent.clone());
    write_json(&t.agents_file, &*agents);
    (StatusCode::CREATED, Json(agent)).into_response()
}

pub async fn remove_agent(State(state): State<AppState>, client: Client, Path(id): Path<String>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    if id == SHELL_ID {
        return api_error(StatusCode::BAD_REQUEST, "PowerShell no se puede quitar");
    }
    let t = &state.terminals;
    {
        let mut agents = lock(&t.agents);
        agents.retain(|a| a.id != id);
        write_json(&t.agents_file, &*agents);
    }
    // Incluye las copias que trabajan en equipo (`<id>~xxxxxx`).
    let members = format!("{id}~");
    t.kill_where(|s| s.agent_id == id || s.agent_id.starts_with(&members));
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
pub struct OpenInput {
    project_id: String,
    agent_id: String,
    #[serde(default)]
    model: String,
}

/// Modelos de Claude que se sugieren. Actualizar cuando salgan versiones nuevas.
const CLAUDE_MODELS: [(&str, &str); 4] = [
    ("claude-fable-5-2", "Claude Fable 5.2"),
    ("claude-opus-5-6", "Claude Opus 5.6"),
    ("claude-sonnet-5-6", "Claude Sonnet 5.6"),
    ("claude-haiku-5-5", "Claude Haiku 5.5"),
];

/// Modelos que se pueden sugerir para cada programa.
pub async fn models(client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let codex: Vec<serde_json::Value> = crate::skills::home()
        .and_then(|h| read_json::<serde_json::Value>(&h.join(".codex").join("models_cache.json")))
        .and_then(|v| v.get("models")?.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| Some(serde_json::json!({ "id": m["slug"].as_str()?, "name": m["display_name"].as_str()? })))
        .collect();
    // Se envía el identificador completo para que la versión mostrada sea la que se usa.
    let claude: Vec<_> = CLAUDE_MODELS.iter().map(|(id, name)| serde_json::json!({ "id": id, "name": name })).collect();
    Json(serde_json::json!({ "claude": claude, "codex": codex })).into_response()
}

/// Devuelve la terminal de esa celda, creándola si no existe.
pub async fn open(State(state): State<AppState>, client: Client, Json(input): Json<OpenInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    let project = lock(&t.projects).iter().find(|p| p.id == input.project_id).cloned();
    let agent = lock(&t.agents).iter().find(|a| a.id == input.agent_id).cloned();
    let (Some(project), Some(agent)) = (project, agent) else {
        return api_error(StatusCode::NOT_FOUND, "Proyecto o agente no encontrado");
    };
    let mut sessions = lock(&t.sessions);
    if let Some((id, _)) = sessions.iter().find(|(_, s)| s.project_id == project.id && s.agent_id == agent.id) {
        return Json(serde_json::json!({ "id": id })).into_response();
    }
    let with_model = match agent.with_model(&input.model) {
        Ok(a) => a,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, e.to_string()),
    };
    match spawn_session(&project, &with_model) {
        Ok(mut session) => {
            session.model = input.model.trim().to_string();
            let id = Uuid::new_v4().to_string();
            sessions.insert(id.clone(), Arc::new(session));
            info!("terminal abierta: {} en {}", agent.name, project.path);
            Json(serde_json::json!({ "id": id })).into_response()
        }
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("No se pudo abrir la terminal: {e}")),
    }
}

pub async fn close(State(state): State<AppState>, client: Client, Path(id): Path<String>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    if let Some(s) = lock(&state.terminals.sessions).remove(&id) {
        s.stop();
    }
    StatusCode::NO_CONTENT.into_response()
}

/// El `Origin` debe ser exactamente esta misma web (`http://<Host>`).
fn same_origin(headers: &HeaderMap) -> bool {
    let get = |h| headers.get(h).and_then(|v| v.to_str().ok());
    matches!((get(header::ORIGIN), get(header::HOST)), (Some(o), Some(h)) if o == format!("http://{h}"))
}

pub async fn socket(
    State(state): State<AppState>,
    client: Client,
    Path(id): Path<String>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    if !same_origin(&headers) {
        return api_error(StatusCode::FORBIDDEN, "Origen no permitido");
    }
    let Some(session) = lock(&state.terminals.sessions).get(&id).cloned() else {
        return api_error(StatusCode::NOT_FOUND, "Terminal no encontrada");
    };
    ws.on_upgrade(move |socket| pump(socket, session))
}

#[derive(Deserialize)]
#[serde(tag = "t")]
enum ClientMsg {
    #[serde(rename = "i")]
    Input { d: String },
    #[serde(rename = "r")]
    Resize { c: u16, r: u16 },
}

async fn pump(mut socket: WebSocket, session: Arc<Session>) {
    // Copia del historial y suscripción bajo el mismo candado: no se pierde ni duplica salida.
    let (history, rx) = {
        let o = lock(&session.output);
        let history: Vec<u8> = o.buffer.iter().copied().collect();
        (history, o.tx.as_ref().map(|tx| tx.subscribe()))
    };
    let Some(mut rx) = rx else { return };
    // Sin las preguntas antiguas de cursor: la pantalla las volvería a contestar.
    if socket.send(Message::Binary(without_queries(&history))).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Ok(bytes) => if socket.send(Message::Binary(bytes)).await.is_err() { break },
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            },
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(text))) => match serde_json::from_str::<ClientMsg>(&text) {
                    Ok(ClientMsg::Input { d }) => {
                        let session = session.clone();
                        // Escribir puede bloquear (pegados grandes): fuera del runtime.
                        let _ = tokio::task::spawn_blocking(move || {
                            let mut w = lock(&session.writer);
                            w.write_all(d.as_bytes()).and_then(|_| w.flush())
                        }).await;
                    }
                    Ok(ClientMsg::Resize { c, r }) if c > 0 && r > 0 => {
                        let _ = lock(&session.master).resize(PtySize { rows: r, cols: c, pixel_width: 0, pixel_height: 0 });
                    }
                    _ => {}
                },
                Some(Ok(_)) => {}
                _ => break,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_is_added_safely() {
        let claude = Agent { id: "c".into(), name: "Claude".into(), cmd: "claude".into(), task_cmd: None };
        assert_eq!(claude.with_model("opus").unwrap().cmd, "claude --model 'opus'");
        assert_eq!(claude.with_model("opus").unwrap().task_template().unwrap(), "claude --model 'opus' '{prompt}'");
        assert!(claude.with_model("x'; rm -r .").is_err());
        assert!(claude.with_model("--dangerously-skip-permissions").is_err());
    }

    #[test]
    fn only_chat_starts_are_moved_to_a_tab() {
        let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        for (p, a) in [("opencode", ""), ("opencode", "-c"), ("claude", "--resume abc-123"), ("codex", "resume --last"), ("claude", "--model opus -c")] {
            assert!(opens_chat(p, &args(a)), "{p} {a}");
        }
        for (p, a) in [("opencode", "models"), ("claude", "-p hola"), ("codex", "exec x"), ("claude", "--version"), ("claude", "-r a;b"), ("claude", "--model"), ("opencode", "-s -x")] {
            assert!(!opens_chat(p, &args(a)), "{p} {a}");
        }
    }

    #[test]
    fn shell_is_restored_and_goes_first() {
        let claude = default_agents().remove(1);
        for saved in [vec![claude.clone()], vec![claude.clone(), default_agents().remove(0)]] {
            let ids: Vec<String> = with_shell_first(saved).into_iter().map(|a| a.id).collect();
            assert_eq!(ids, ["shell", "claude"]);
        }
    }

    #[test]
    fn same_folder_is_saved_once() {
        let mut saved = Vec::new();
        assert!(remember(&mut saved, "a", "C:\\Demo\\App"));
        assert!(!remember(&mut saved, "b", "c:/demo/app/"));
        assert_eq!(saved.len(), 1);
    }

    #[test]
    fn history_drops_cursor_queries() {
        assert_eq!(without_queries(b"a\x1b[6nb"), b"ab");
    }

    #[test]
    fn detects_confirmation_prompts() {
        assert!(looks_like_prompt("\x1b[32m¿Continuar?\x1b[0m [Y/n] "));
        assert!(looks_like_prompt("Do\x1b[1Cyou\x1b[1Cwant\x1b[1Cto proceed?"));
        assert!(!looks_like_prompt("PS C:\\RodriOS> "));
    }

    #[test]
    fn websocket_requires_same_origin() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "localhost:8790".parse().unwrap());
        assert!(!same_origin(&h));
        h.insert(header::ORIGIN, "http://evil.example".parse().unwrap());
        assert!(!same_origin(&h));
        h.insert(header::ORIGIN, "http://localhost:8790".parse().unwrap());
        assert!(same_origin(&h));
    }
}
