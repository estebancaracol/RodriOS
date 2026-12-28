//! Trabajo en equipo: un objetivo y una tarea distinta para cada agente del mismo proyecto.
//!
//! Las instrucciones se escriben en `<proyecto>/.rodrios/tareas/<id>.md` y el agente arranca
//! en modo interactivo (conserva sus confirmaciones). Una tarea termina cuando el agente
//! escribe su informe `<id>-informe.md`, que además sirve para que los demás lo lean.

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
use uuid::Uuid;

use crate::{
    api_error,
    auth::Client,
    now_ts,
    term::{deny, lock, path_key, write_json, Agent, Project, Terminals},
    AppState,
};

const MAX_TASKS: usize = 500;
const MAX_TEAM: usize = 8;
const MAX_CHARS: usize = 4000;

#[derive(Debug, Clone, Serialize, Deserialize)]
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
}

#[derive(Deserialize)]
pub struct TeamInput {
    project_id: String,
    goal: String,
    tasks: Vec<Assignment>,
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

fn instructions(goal: &str, me: &(Agent, String, String), team: &[(Agent, String, String)]) -> String {
    let (agent, task, id) = me;
    let mut text = format!(
        "# Tarea de equipo para {}\n\n## Objetivo común\n{goal}\n\n## Tu tarea\n{task}\n\n## Tus compañeros (trabajan a la vez en esta misma carpeta)\n",
        agent.name
    );
    for (other, other_task, other_id) in team.iter().filter(|t| t.2 != *id) {
        text.push_str(&format!("- {}: {other_task}\n  Su informe aparecerá en .rodrios/tareas/{}\n", other.name, report_name(other_id)));
    }
    text.push_str(&format!(
        "\n## Reglas\n- Al empezar, escribe una línea con tu plan en .rodrios/tareas/{}. Añade otra línea cuando leas el informe de un compañero (di cuál y qué usaste) o termines un paso.\n- Haz solo tu tarea; no modifiques los archivos que correspondan a un compañero.\n- Si dependes de un compañero, lee su informe cuando exista.\n- Al terminar, y solo entonces, escribe un resumen breve (qué hiciste, qué archivos tocaste, qué falta) en .rodrios/tareas/{}\n",
        progress_name(id),
        report_name(id)
    ));
    text
}

/// Actualiza las tareas en marcha según sus informes y terminales.
fn refresh(t: &Terminals) -> Vec<TaskView> {
    let mut tasks = lock(&t.tasks);
    let mut changed = false;
    let views = tasks
        .iter_mut()
        .map(|task| {
            let mut live = None;
            if task.status == "running" {
                let report = tasks_dir(&task.project_path).join(report_name(&task.id));
                // Esperar unos segundos sin cambios: el agente puede estar escribiéndolo.
                let ready = std::fs::metadata(&report)
                    .ok()
                    .filter(|m| m.len() > 0)
                    .and_then(|m| m.modified().ok())
                    .is_some_and(|at| at.elapsed().is_ok_and(|e| e > Duration::from_secs(3)));
                let session = t.task_session(&task.id);
                let end = if ready {
                    task.report = std::fs::read_to_string(&report).unwrap_or_default().chars().take(MAX_CHARS).collect();
                    Some("done")
                } else {
                    match session {
                        None => Some("stopped"),
                        Some((_, Some(0))) => Some("stopped"),
                        Some((_, Some(_))) => Some("error"),
                        Some((status, None)) => {
                            live = Some(status);
                            None
                        }
                    }
                };
                if let Some(end) = end {
                    task.status = end.into();
                    task.finished_at = Some(now_ts());
                    changed = true;
                }
            }
            let notes = std::fs::read_to_string(tasks_dir(&task.project_path).join(progress_name(&task.id))).unwrap_or_default();
            // Lo último escrito es lo que interesa.
            let skip = notes.chars().count().saturating_sub(MAX_CHARS);
            TaskView { task: task.clone(), live, progress: notes.chars().skip(skip).collect(), key: path_key(&task.project_path) }
        })
        .collect();
    if changed {
        write_json(&t.tasks_file, &*tasks);
    }
    views
}

pub async fn list(State(state): State<AppState>, client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    Json(refresh(&state.terminals)).into_response()
}

pub async fn start(State(state): State<AppState>, client: Client, Json(input): Json<TeamInput>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    let Some(project) = t.project(&input.project_id) else {
        return api_error(StatusCode::NOT_FOUND, "Proyecto no encontrado");
    };
    let goal = input.goal.trim();
    if goal.is_empty() || goal.chars().count() > MAX_CHARS {
        return api_error(StatusCode::BAD_REQUEST, "Escribe el objetivo (máx. 4000 caracteres)");
    }
    // Una misma IA puede entrar varias veces: cada miembro es una copia con su propio id.
    let mut team: Vec<(Agent, String, String)> = Vec::new();
    let mut launch: Vec<(Agent, String)> = Vec::new();
    for a in input.tasks.iter().filter(|a| !a.task.trim().is_empty()) {
        let task = a.task.trim();
        let Some(base) = t.agent(&a.agent_id) else {
            return api_error(StatusCode::NOT_FOUND, "Agente no encontrado");
        };
        if task.chars().count() > MAX_CHARS || team.len() >= MAX_TEAM {
            return api_error(StatusCode::BAD_REQUEST, format!("Máximo {MAX_TEAM} agentes, con tareas de hasta 4000 caracteres"));
        }
        let with_model = match base.with_model(&a.model) {
            Ok(agent) => agent,
            Err(e) => return api_error(StatusCode::BAD_REQUEST, e.to_string()),
        };
        let id = Uuid::new_v4().simple().to_string();
        let role: String = a.name.trim().chars().take(30).collect();
        let name = match role.as_str() {
            "" => format!("{} {}", base.name, team.len() + 1),
            role => role.to_string(),
        };
        let member_id = format!("{}~{}", base.id, &id[..8]);
        launch.push((Agent { id: member_id.clone(), name: name.clone(), ..with_model }, a.model.trim().to_string()));
        team.push((Agent { id: member_id, name, ..base }, task.to_string(), id));
    }
    if team.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "Asigna al menos una tarea");
    }
    if let Err(e) = write_files(&project, goal, &team) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("No se pudieron guardar las tareas: {e}"));
    }
    let mut errors = Vec::new();
    for ((agent, task, id), (runner, model)) in team.iter().zip(&launch) {
        // Sin comillas ni saltos de línea: viaja dentro de un comando de PowerShell.
        let prompt = format!("Lee el archivo .rodrios/tareas/{id}.md y sigue sus instrucciones.");
        if let Err(e) = t.start_task(&project, runner, id, &prompt, model) {
            errors.push(format!("{}: {e}", agent.name));
            continue;
        }
        let mut tasks = lock(&t.tasks);
        tasks.push(Task {
            id: id.clone(),
            project_id: project.id.clone(),
            project_path: project.path.clone(),
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            model: model.clone(),
            goal: goal.to_string(),
            task: task.clone(),
            created_at: now_ts(),
            finished_at: None,
            status: "running".into(),
            report: String::new(),
            archived: false,
        });
        let extra = tasks.len().saturating_sub(MAX_TASKS);
        tasks.drain(..extra);
        write_json(&t.tasks_file, &*tasks);
    }
    if errors.is_empty() {
        StatusCode::CREATED.into_response()
    } else {
        api_error(StatusCode::INTERNAL_SERVER_ERROR, errors.join(" · "))
    }
}

fn write_files(project: &Project, goal: &str, team: &[(Agent, String, String)]) -> std::io::Result<()> {
    let dir = tasks_dir(&project.path);
    std::fs::create_dir_all(&dir)?;
    // Que estas notas no acaben en el repositorio del usuario.
    let ignore = Path::new(&project.path).join(".rodrios").join(".gitignore");
    if !ignore.exists() {
        std::fs::write(ignore, "*\n")?;
    }
    for member in team {
        std::fs::write(dir.join(format!("{}.md", member.2)), instructions(goal, member, team))?;
    }
    Ok(())
}

/// Guarda en el historial las tareas terminadas: no se borran.
pub async fn archive(State(state): State<AppState>, client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let t = &state.terminals;
    refresh(t);
    let mut tasks = lock(&t.tasks);
    for task in tasks.iter_mut().filter(|x| x.status != "running") {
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
    tasks.retain(|x| x.id != id || x.status == "running");
    write_json(&t.tasks_file, &*tasks);
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_name_teammates_and_report() {
        let agent = |n: &str| Agent { id: n.into(), name: n.into(), cmd: n.into(), task_cmd: None };
        let team = vec![(agent("claude"), "API".to_string(), "a1".to_string()), (agent("codex"), "UI".to_string(), "b2".to_string())];
        let text = instructions("Crear la app", &team[0], &team);
        assert!(text.contains("codex: UI") && !text.contains("claude: API"));
        assert!(text.contains("a1-informe.md") && text.contains("b2-informe.md") && text.contains("a1-avance.md"));
    }
}
