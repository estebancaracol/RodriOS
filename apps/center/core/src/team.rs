//! Trabajo en equipo: un objetivo y una tarea distinta para cada agente del mismo proyecto.
//!
//! Las instrucciones se escriben en `<proyecto>/.rodrios/tareas/<id>.md` y el agente arranca
//! en modo interactivo (conserva sus confirmaciones). Una tarea termina cuando el agente
//! escribe su informe `<id>-informe.md`, que además sirve para que los demás lo lean.
//! Con worktrees cada agente edita su propia copia y un Agente Líder integra al final.

use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tracing::warn;
use uuid::Uuid;

use crate::{
    api_error,
    auth::Client,
    git, now_ts,
    term::{deny, lock, path_key, read_json, write_json, Agent, Project, Terminals},
    AppState,
};

const MAX_TASKS: usize = 500;
const MAX_TEAM: usize = 8;
const MAX_CHARS: usize = 4000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub project_id: String,
    pub project_path: String,
    pub agent_id: String,
    pub agent_name: String,
    #[serde(default)]
    pub model: String,
    pub goal: String,
    pub task: String,
    pub created_at: u64,
    pub finished_at: Option<u64>,
    /// "running", "done", "stopped" o "error".
    pub status: String,
    #[serde(default)]
    pub report: String,
    /// Guardada en el historial de su proyecto: ya no se muestra entre las actuales.
    #[serde(default)]
    pub archived: bool,
    /// Lanzamiento al que pertenece: agrupa al equipo.
    #[serde(default)]
    pub run: String,
    /// "" para un trabajador y "leader" para el Agente Líder.
    #[serde(default)]
    pub role: String,
    /// Copia de trabajo propia (raíz), su rama y el commit del que partió.
    #[serde(default)]
    pub worktree: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub base: String,
    /// El usuario ya atendió lo que el Líder dejó para revisar.
    #[serde(default)]
    pub reviewed: bool,
}

fn revision_name(id: &str) -> String {
    format!("{id}-revision.md")
}

fn board_file(project: &str) -> PathBuf {
    Path::new(project).join(".rodrios").join("equipo").join("notas.md")
}

fn progress_name(id: &str) -> String {
    format!("{id}-avance.md")
}

#[derive(Serialize)]
struct TaskView {
    #[serde(flatten)]
    task: Task,
    /// Estado en vivo de su terminal mientras la tarea sigue en marcha.
    live: Option<&'static str>,
    /// Notas que el agente va dejando mientras trabaja.
    progress: String,
    /// Misma clave que los atajos, para agrupar por carpeta.
    key: String,
    /// Lo que el Líder no quiso decidir solo.
    review: String,
    /// La copia de trabajo sigue en el disco.
    isolated: bool,
}

#[derive(Deserialize)]
pub struct TeamInput {
    project_id: String,
    goal: String,
    tasks: Vec<Assignment>,
    /// Cada agente en su propio worktree.
    #[serde(default)]
    isolate: bool,
    /// Agente que integra el trabajo cuando los demás terminan.
    #[serde(default)]
    leader: Option<LeaderInput>,
}

#[derive(Deserialize, Serialize, Clone)]
pub struct LeaderInput {
    agent_id: String,
    #[serde(default)]
    model: String,
}

#[derive(Deserialize)]
pub struct Assignment {
    agent_id: String,
    task: String,
    /// Rol o apodo dentro del equipo (opcional).
    #[serde(default)]
    name: String,
    #[serde(default)]
    model: String,
}

fn tasks_dir(project: &str) -> PathBuf {
    Path::new(project).join(".rodrios").join("tareas")
}

fn report_name(id: &str) -> String {
    format!("{id}-informe.md")
}

/// Un integrante que se va a lanzar.
struct Member {
    agent: Agent,
    task: String,
    id: String,
}

fn instructions(goal: &str, me: &Member, team: &[Member], project: &str, branch: &str, has_leader: bool) -> String {
    let dir = tasks_dir(project);
    // Con copia propia las notas están fuera de su carpeta: hacen falta rutas completas.
    let at = |name: String| if branch.is_empty() { format!(".rodrios/tareas/{name}") } else { dir.join(name).to_string_lossy().into_owned() };
    let board = if branch.is_empty() { ".rodrios/equipo/notas.md".to_string() } else { board_file(project).to_string_lossy().into_owned() };
    let place = if branch.is_empty() { "trabajan a la vez en esta misma carpeta" } else { "cada uno trabaja en su propia copia del proyecto" };
    let mut text = format!("# Tarea de equipo para {}\n\n## Objetivo común\n{goal}\n\n## Tu tarea\n{}\n\n## Tus compañeros ({place})\n", me.agent.name, me.task);
    for other in team.iter().filter(|m| m.id != me.id) {
        text.push_str(&format!("- {}: {}\n  Su informe aparecerá en {}\n", other.agent.name, other.task, at(report_name(&other.id))));
    }
    if !branch.is_empty() {
        text.push_str(&format!("\n## Tu copia de trabajo\nEstás en un worktree de Git con la rama {branch}. Haz tus cambios aquí. No hagas merge ni push, y no edites el directorio principal (salvo las notas indicadas).\n"));
        if has_leader {
            text.push_str("Un Agente Líder integrará tu trabajo cuando todos terminen.\n");
        }
    }
    text.push_str(&format!(
        "\n## Pizarra compartida\n{board}\nLéela al empezar. Añade al final, firmando con tu nombre, los hallazgos, rutas y decisiones que sirvan a los demás. No borres lo que escribieron otros.\n\n## Reglas\n- Al empezar, escribe una línea con tu plan en {}. Añade otra línea cuando leas el informe de un compañero (di cuál y qué usaste) o termines un paso.\n- Haz solo tu tarea; no modifiques los archivos que correspondan a un compañero.\n- Si dependes de un compañero, lee su informe cuando exista.\n- Al terminar, y solo entonces, escribe un resumen breve (qué hiciste, qué archivos tocaste, qué falta) en {}\n",
        at(progress_name(&me.id)),
        at(report_name(&me.id))
    ));
    text
}

fn leader_instructions(leader: &Task, workers: &[Task], project: &str) -> String {
    let dir = tasks_dir(project);
    let mut text = format!(
        "# Eres el Agente Líder: integra el trabajo del equipo\n\n## Objetivo común\n{}\n\n## Trabajo entregado\n",
        leader.goal
    );
    for w in workers {
        text.push_str(&format!("\n### {}\n- Tarea: {}\n- Estado: {}\n", w.agent_name, w.task, if w.status == "done" { "terminada" } else { "SIN TERMINAR: revisa con más cuidado" }));
        if !w.branch.is_empty() {
            text.push_str(&format!("- Rama: {} (copia en {})\n- Ver sus cambios: git diff {} {}\n", w.branch, w.worktree, w.base, w.branch));
        }
        text.push_str(&format!("- Informe: {}\n", dir.join(report_name(&w.id)).to_string_lossy()));
    }
    text.push_str(&format!(
        "\nPizarra del equipo: {}\n\n## Qué hacer\n1. Lee los informes y la pizarra, y revisa los cambios de cada rama.\n2. Trae los cambios buenos a este directorio principal (por ejemplo: git diff BASE RAMA | git apply --3way).\n3. Si dos agentes resolvieron lo mismo de formas distintas, unifica o elige la opción más coherente con la arquitectura del proyecto.\n4. Deja el directorio limpio y ordenado y comprueba que el proyecto funciona.\n5. NO hagas commit ni push, y no borres ramas ni copias: el usuario revisa y guarda desde RodriOS.\n\n## Cuando no puedas decidir con seguridad\nSi hay una ambigüedad importante, un cambio de alto impacto o una decisión de diseño que no te corresponde, no la apliques. Escribe un resumen del conflicto, las opciones y tu recomendación en {}\n\n## Al terminar\nEscribe en {} qué integraste, qué descartaste y por qué.\n",
        board_file(project).to_string_lossy(),
        dir.join(revision_name(&leader.id)).to_string_lossy(),
        dir.join(report_name(&leader.id)).to_string_lossy()
    ));
    text
}

fn read_clipped(path: PathBuf) -> String {
    std::fs::read_to_string(path).unwrap_or_default().chars().take(MAX_CHARS).collect()
}

/// Los líderes cuyos trabajadores ya entregaron todos.
fn ready_leaders(tasks: &[Task]) -> Vec<String> {
    tasks
        .iter()
        .filter(|l| l.role == "leader" && l.status == "pending")
        .filter(|l| {
            let mut workers = tasks.iter().filter(|w| w.run == l.run && w.role != "leader").peekable();
            workers.peek().is_some() && workers.all(|w| w.status == "done")
        })
        .map(|l| l.id.clone())
        .collect()
}

/// Arranca al Líder en el directorio principal con lo que entregaron los demás.
fn launch_leader(t: &Terminals, id: &str) -> Result<(), String> {
    let (leader, workers) = {
        let mut tasks = lock(&t.tasks);
        let Some(i) = tasks.iter().position(|x| x.id == id && x.status == "pending") else {
            return Err("El Líder ya no está pendiente".into());
        };
        // Reservado: así dos comprobaciones a la vez no lo lanzan dos veces.
        tasks[i].status = "starting".into();
        let leader = tasks[i].clone();
        let workers: Vec<Task> = tasks.iter().filter(|w| w.run == leader.run && w.role != "leader").cloned().collect();
        (leader, workers)
    };
    let result = (|| {
        let project = t.project(&leader.project_id).ok_or("Abre el proyecto para que el Líder pueda integrar")?;
        let base_id = leader.agent_id.split('~').next().unwrap_or("");
        let base = t.agent(base_id).ok_or("El agente elegido como Líder ya no existe")?;
        for w in workers.iter().filter(|w| !w.worktree.is_empty()) {
            let root = Path::new(&w.worktree);
            if root.exists() {
                git::snapshot(root, &format!("RodriOS: entrega de {}", w.agent_name))?;
            }
        }
        std::fs::write(tasks_dir(&project.path).join(format!("{id}.md")), leader_instructions(&leader, &workers, &project.path)).map_err(|e| e.to_string())?;
        let agent = base.with_model(&leader.model).map_err(|e| e.to_string())?;
        let runner = Agent { id: leader.agent_id.clone(), name: leader.agent_name.clone(), ..agent };
        let prompt = format!("Lee el archivo .rodrios/tareas/{id}.md y sigue sus instrucciones.");
        t.start_task(&project, &runner, id, &prompt, &leader.model, &[]).map_err(|e| e.to_string())
    })();
    let mut tasks = lock(&t.tasks);
    if let Some(task) = tasks.iter_mut().find(|x| x.id == id) {
        match &result {
            Ok(()) => {
                task.status = "running".into();
                task.created_at = now_ts();
            }
            Err(e) => {
                task.status = "error".into();
                task.finished_at = Some(now_ts());
                task.report = format!("No se pudo arrancar el Líder: {e}");
            }
        }
    }
    write_json(&t.tasks_file, &*tasks);
    result
}

/// Actualiza las tareas en marcha según sus informes y terminales, y arranca al Líder si toca.
fn refresh(t: &Terminals) -> Vec<TaskView> {
    let ready = {
        let mut tasks = lock(&t.tasks);
        let mut changed = false;
        for task in tasks.iter_mut().filter(|x| x.status == "running") {
            let report = tasks_dir(&task.project_path).join(report_name(&task.id));
            // Esperar unos segundos sin cambios: el agente puede estar escribiéndolo.
            let written = std::fs::metadata(&report)
                .ok()
                .filter(|m| m.len() > 0)
                .and_then(|m| m.modified().ok())
                .is_some_and(|at| at.elapsed().is_ok_and(|e| e > Duration::from_secs(3)));
            let end = if written {
                task.report = read_clipped(report);
                Some("done")
            } else {
                match t.task_session(&task.id) {
                    None | Some((_, Some(0))) => Some("stopped"),
                    Some((_, Some(_))) => Some("error"),
                    Some((_, None)) => None,
                }
            };
            if let Some(end) = end {
                task.status = end.into();
                task.finished_at = Some(now_ts());
                changed = true;
            }
        }
        if changed {
            write_json(&t.tasks_file, &*tasks);
        }
        ready_leaders(&tasks)
    };
    for id in ready {
        if let Err(e) = launch_leader(t, &id) {
            warn!("Agente Líder: {e}");
        }
    }
    lock(&t.tasks)
        .iter()
        .map(|task| {
            let notes = std::fs::read_to_string(tasks_dir(&task.project_path).join(progress_name(&task.id))).unwrap_or_default();
            // Lo último escrito es lo que interesa.
            let skip = notes.chars().count().saturating_sub(MAX_CHARS);
            let review = if task.role == "leader" && !task.reviewed { read_clipped(tasks_dir(&task.project_path).join(revision_name(&task.id))) } else { String::new() };
            TaskView {
                live: (task.status == "running").then(|| t.task_session(&task.id).map(|s| s.0)).flatten(),
                progress: notes.chars().skip(skip).collect(),
                key: path_key(&task.project_path),
                review,
                isolated: !task.worktree.is_empty() && Path::new(&task.worktree).exists(),
                task: task.clone(),
            }
        })
        .collect()
}

/// El equipo avanza aunque no haya ninguna ventana mirando.
pub async fn watch(state: AppState) {
    let mut every = tokio::time::interval(Duration::from_secs(3));
    loop {
        every.tick().await;
        let terminals = state.terminals.clone();
        let _ = tokio::task::spawn_blocking(move || refresh(&terminals)).await;
    }
}

pub async fn list(State(state): State<AppState>, client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    match tokio::task::spawn_blocking(move || refresh(&state.terminals)).await {
        Ok(views) => Json(views).into_response(),
        Err(_) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudieron leer las tareas"),
    }
}

pub async fn start(State(state): State<AppState>, client: Client, Json(input): Json<TeamInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    match tokio::task::spawn_blocking(move || launch_team(&state.terminals, input)).await {
        Ok(Ok(())) => StatusCode::CREATED.into_response(),
        Ok(Err((status, message))) => api_error(status, message),
        Err(_) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo lanzar el equipo"),
    }
}

fn launch_team(t: &Terminals, input: TeamInput) -> Result<(), (StatusCode, String)> {
    let bad = |m: &str| (StatusCode::BAD_REQUEST, m.to_string());
    let internal = |m: String| (StatusCode::INTERNAL_SERVER_ERROR, m);
    let project = t.project(&input.project_id).ok_or((StatusCode::NOT_FOUND, "Proyecto no encontrado".to_string()))?;
    let goal = input.goal.trim();
    if goal.is_empty() || goal.chars().count() > MAX_CHARS {
        return Err(bad("Escribe el objetivo (máx. 4000 caracteres)"));
    }
    // Una misma IA puede entrar varias veces: cada miembro es una copia con su propio id.
    let mut team: Vec<Member> = Vec::new();
    let mut launch: Vec<(Agent, String)> = Vec::new();
    for a in input.tasks.iter().filter(|a| !a.task.trim().is_empty()) {
        let task = a.task.trim();
        let base = t.agent(&a.agent_id).ok_or((StatusCode::NOT_FOUND, "Agente no encontrado".to_string()))?;
        if task.chars().count() > MAX_CHARS || team.len() >= MAX_TEAM {
            return Err(bad("Máximo 8 agentes, con tareas de hasta 4000 caracteres"));
        }
        let with_model = base.with_model(&a.model).map_err(|e| bad(&e.to_string()))?;
        let id = Uuid::new_v4().simple().to_string();
        let role: String = a.name.trim().chars().take(30).collect();
        let name = if role.is_empty() { format!("{} {}", base.name, team.len() + 1) } else { role };
        let member_id = format!("{}~{}", base.id, &id[..8]);
        launch.push((Agent { id: member_id.clone(), name: name.clone(), ..with_model }, a.model.trim().to_string()));
        team.push(Member { agent: Agent { id: member_id, name, ..base }, task: task.to_string(), id });
    }
    if team.is_empty() {
        return Err(bad("Asigna al menos una tarea"));
    }
    let run = Uuid::new_v4().simple().to_string();
    let leader = match &input.leader {
        Some(l) => {
            if !input.isolate {
                return Err(bad("El Agente Líder necesita que cada agente trabaje en su propio worktree"));
            }
            let base = t.agent(&l.agent_id).ok_or((StatusCode::NOT_FOUND, "Agente Líder no encontrado".to_string()))?;
            base.with_model(&l.model).map_err(|e| bad(&e.to_string()))?;
            let id = Uuid::new_v4().simple().to_string();
            Some((format!("{}~{}", base.id, &id[..8]), l.model.trim().to_string(), id))
        }
        None => None,
    };
    let info = if input.isolate {
        let info = git::repo(Path::new(&project.path)).map_err(|e| bad(&format!("{e}. Desmarca \"Un worktree por agente\" o crea el repositorio")))?;
        write_ignore(&project).map_err(|e| internal(e.to_string()))?;
        if git::repo(Path::new(&project.path)).map_err(internal)?.dirty {
            return Err((StatusCode::CONFLICT, "Hay cambios sin guardar en un commit y las copias no los tendrían. Haz commit en la pestaña Revisión y vuelve a intentarlo".into()));
        }
        Some(info)
    } else {
        None
    };
    write_shared(&project).map_err(|e| internal(format!("No se pudieron guardar las tareas: {e}")))?;

    let mut copies: Vec<(PathBuf, PathBuf, String)> = Vec::new();
    if let Some(info) = &info {
        for (i, member) in team.iter().enumerate() {
            match git::add_worktree(Path::new(&project.path), info, &format!("agente-{}-{}", i + 1, &member.id[..8])) {
                Ok(copy) => copies.push(copy),
                Err(e) => {
                    for (root, _, _) in &copies {
                        let _ = git::remove_worktree(Path::new(&project.path), root);
                    }
                    return Err(internal(format!("No se pudo crear el worktree: {e}")));
                }
            }
        }
    }

    let shared = [tasks_dir(&project.path), Path::new(&project.path).join(".rodrios").join("equipo")].map(|p| p.to_string_lossy().into_owned());
    let mut errors = Vec::new();
    for (i, (member, (runner, model))) in team.iter().zip(&launch).enumerate() {
        let copy = copies.get(i);
        let branch = copy.map_or("", |c| c.2.as_str());
        let file = tasks_dir(&project.path).join(format!("{}.md", member.id));
        let text = instructions(goal, member, &team, &project.path, branch, leader.is_some());
        if let Err(e) = std::fs::write(&file, text) {
            errors.push(format!("{}: {e}", member.agent.name));
            continue;
        }
        // Sin comillas dobles ni saltos de línea: viaja dentro de un comando de PowerShell.
        let (folder, path) = match copy {
            Some(c) => (Project { path: c.1.to_string_lossy().into_owned(), ..project.clone() }, file.to_string_lossy().into_owned()),
            None => (project.clone(), format!(".rodrios/tareas/{}.md", member.id)),
        };
        let prompt = format!("Lee el archivo {path} y sigue sus instrucciones.");
        let dirs: &[String] = if copy.is_some() { &shared } else { &[] };
        if let Err(e) = t.start_task(&folder, runner, &member.id, &prompt, model, dirs) {
            errors.push(format!("{}: {e}", member.agent.name));
            continue;
        }
        push(t, Task {
            id: member.id.clone(),
            project_id: project.id.clone(),
            project_path: project.path.clone(),
            agent_id: member.agent.id.clone(),
            agent_name: member.agent.name.clone(),
            model: model.clone(),
            goal: goal.to_string(),
            task: member.task.clone(),
            created_at: now_ts(),
            status: "running".into(),
            run: run.clone(),
            worktree: copy.map(|c| c.0.to_string_lossy().into_owned()).unwrap_or_default(),
            branch: branch.to_string(),
            base: info.as_ref().map(|i| i.head.clone()).unwrap_or_default(),
            ..Task::default()
        });
    }
    if let Some((agent_id, model, id)) = leader {
        push(t, Task {
            id,
            project_id: project.id.clone(),
            project_path: project.path.clone(),
            agent_id,
            agent_name: "Agente Líder".into(),
            model,
            goal: goal.to_string(),
            task: "Integrar en el directorio principal el trabajo de los demás y dejar para tu revisión lo que no pueda decidir.".into(),
            created_at: now_ts(),
            status: "pending".into(),
            run,
            role: "leader".into(),
            ..Task::default()
        });
    }
    if errors.is_empty() { Ok(()) } else { Err(internal(errors.join(" · "))) }
}

fn push(t: &Terminals, task: Task) {
    let mut tasks = lock(&t.tasks);
    tasks.push(task);
    let extra = tasks.len().saturating_sub(MAX_TASKS);
    tasks.drain(..extra);
    write_json(&t.tasks_file, &*tasks);
}

/// Que las notas y las copias no acaben en el repositorio del usuario.
fn write_ignore(project: &Project) -> std::io::Result<()> {
    let dir = Path::new(&project.path).join(".rodrios");
    std::fs::create_dir_all(&dir)?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(ignore, "*\n")?;
    }
    Ok(())
}

fn write_shared(project: &Project) -> std::io::Result<()> {
    write_ignore(project)?;
    std::fs::create_dir_all(tasks_dir(&project.path))?;
    let board = board_file(&project.path);
    if !board.exists() {
        std::fs::create_dir_all(board.parent().expect("tiene carpeta"))?;
        std::fs::write(board, "# Pizarra del equipo\n\nHallazgos, rutas y decisiones que sirvan a los demás. Añade al final y firma con tu nombre.\n")?;
    }
    Ok(())
}

/// Arranca al Líder sin esperar a quien no terminó.
pub async fn integrate(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    match tokio::task::spawn_blocking(move || launch_leader(&state.terminals, &id)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => api_error(StatusCode::CONFLICT, e),
        Err(_) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo arrancar el Líder"),
    }
}

/// El usuario ya decidió sobre lo que el Líder dejó en "Requiere revisión".
pub async fn reviewed(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    let mut tasks = lock(&t.tasks);
    if let Some(task) = tasks.iter_mut().find(|x| x.id == id) {
        task.reviewed = true;
    }
    write_json(&t.tasks_file, &*tasks);
    StatusCode::NO_CONTENT.into_response()
}

/// Cierra las terminales de un equipo y quita sus copias de trabajo. Las ramas se conservan.
pub async fn clean(State(state): State<AppState>, client: Client, UrlPath(run): UrlPath<String>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let done = tokio::task::spawn_blocking(move || {
        let t = &state.terminals;
        let tasks: Vec<Task> = lock(&t.tasks).iter().filter(|x| x.run == run && !run.is_empty()).cloned().collect();
        if tasks.iter().any(|x| x.status == "running" || x.status == "starting") {
            return Err("Todavía hay agentes de este equipo en marcha".to_string());
        }
        t.stop_tasks(&tasks.iter().map(|x| x.id.clone()).collect::<Vec<_>>());
        // Windows tarda un momento en soltar la carpeta de un proceso cerrado.
        std::thread::sleep(Duration::from_millis(800));
        for task in tasks.iter().filter(|x| !x.worktree.is_empty()) {
            git::remove_worktree(Path::new(&task.project_path), Path::new(&task.worktree)).map_err(|e| format!("{}: {e}", task.agent_name))?;
        }
        Ok(())
    })
    .await;
    match done {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => api_error(StatusCode::CONFLICT, e),
        Err(_) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudieron quitar las copias"),
    }
}

/// Guarda en el historial las tareas terminadas: no se borran.
pub async fn archive(State(state): State<AppState>, client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    refresh(t);
    let mut tasks = lock(&t.tasks);
    for task in tasks.iter_mut().filter(|x| !matches!(x.status.as_str(), "running" | "starting" | "pending")) {
        task.archived = true;
    }
    write_json(&t.tasks_file, &*tasks);
    StatusCode::NO_CONTENT.into_response()
}

/// Borra del historial una tarea concreta (los archivos del proyecto se conservan).
pub async fn remove(State(state): State<AppState>, client: Client, UrlPath(id): UrlPath<String>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    let mut tasks = lock(&t.tasks);
    tasks.retain(|x| x.id != id || x.status == "running" || x.status == "starting");
    write_json(&t.tasks_file, &*tasks);
    StatusCode::NO_CONTENT.into_response()
}

// ---------- Plantillas de equipo ----------

#[derive(Serialize, Deserialize, Clone)]
pub struct TemplateMember {
    #[serde(default)]
    agent_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    task: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Template {
    name: String,
    #[serde(default)]
    isolate: bool,
    #[serde(default)]
    leader: Option<LeaderInput>,
    members: Vec<TemplateMember>,
}

fn templates_file(t: &Terminals) -> PathBuf {
    t.tasks_file.with_file_name("team_templates.json")
}

pub async fn templates(State(state): State<AppState>, client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let list: Vec<Template> = read_json(&templates_file(&state.terminals)).unwrap_or_default();
    Json(list).into_response()
}

pub async fn save_template(State(state): State<AppState>, client: Client, Json(mut template): Json<Template>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    template.name = template.name.trim().chars().take(40).collect();
    let too_big = template.members.iter().any(|m| m.task.chars().count() > MAX_CHARS || m.name.len() > 120 || m.model.len() > 80);
    if template.name.is_empty() || template.members.is_empty() || template.members.len() > MAX_TEAM || too_big {
        return api_error(StatusCode::BAD_REQUEST, "La plantilla necesita un nombre y entre 1 y 8 agentes");
    }
    let t = &state.terminals;
    // El candado de las tareas evita que dos guardados se pisen.
    let _guard = lock(&t.tasks);
    let file = templates_file(t);
    let mut list: Vec<Template> = read_json(&file).unwrap_or_default();
    list.retain(|x| x.name != template.name);
    list.push(template);
    if list.len() > 30 {
        return api_error(StatusCode::BAD_REQUEST, "Ya hay 30 plantillas: borra alguna");
    }
    write_json(&file, &list);
    StatusCode::NO_CONTENT.into_response()
}

pub async fn remove_template(State(state): State<AppState>, client: Client, UrlPath(name): UrlPath<String>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    let _guard = lock(&t.tasks);
    let file = templates_file(t);
    let mut list: Vec<Template> = read_json(&file).unwrap_or_default();
    list.retain(|x| x.name != name);
    write_json(&file, &list);
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, task: &str, id: &str) -> Member {
        Member { agent: Agent { id: name.into(), name: name.into(), cmd: name.into(), task_cmd: None }, task: task.into(), id: id.into() }
    }

    #[test]
    fn instructions_name_teammates_report_and_board() {
        let team = vec![member("claude", "API", "a1"), member("codex", "UI", "b2")];
        let text = instructions("Crear la app", &team[0], &team, "C:\\demo", "", false);
        assert!(text.contains("codex: UI") && !text.contains("claude: API"));
        assert!(text.contains("a1-informe.md") && text.contains("b2-informe.md") && text.contains("a1-avance.md") && text.contains("notas.md"));
        let isolated = instructions("Crear la app", &team[0], &team, "C:\\demo", "rodrios/agente-1", true);
        assert!(isolated.contains("rodrios/agente-1") && isolated.contains("Agente Líder") && isolated.contains("demo"));
    }

    #[test]
    fn leader_waits_for_every_worker() {
        let task = |id: &str, role: &str, status: &str| Task { id: id.into(), run: "r".into(), role: role.into(), status: status.into(), ..Task::default() };
        let mut tasks = vec![task("a", "", "done"), task("b", "", "running"), task("l", "leader", "pending")];
        assert!(ready_leaders(&tasks).is_empty());
        tasks[1].status = "stopped".into();
        assert!(ready_leaders(&tasks).is_empty());
        tasks[1].status = "done".into();
        assert_eq!(ready_leaders(&tasks), ["l"]);
    }
}
