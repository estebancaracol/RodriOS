mod auth;
mod events;
mod files;
mod git;
mod library;
mod review;
mod skill_ai;
mod skills;
mod team;
mod term;
mod translator;
mod usage;

use auth::{Client, MaybeClient};
use axum::{
    extract::{DefaultBodyLimit, Multipart, Path, Request, State},
    http::{header, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use local_ip_address::local_ip;
use qrcode::QrCode;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use events::HubEvent;
use tokio::{
    io::AsyncWriteExt,
    net::TcpListener,
    sync::{broadcast, RwLock},
};
use tower::ServiceExt;
use tower_http::services::ServeFile;
use tracing::{info, warn};
use uuid::Uuid;

/// Puerto por defecto. Se puede cambiar con la variable de entorno `RODRIOS_PORT`.
/// (8787 lo usa otra app del equipo: media_manager_app).
const DEFAULT_PORT: u16 = 8790;
static PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();

/// Puerto en uso (RODRIOS_PORT o DEFAULT_PORT).
fn port() -> u16 {
    *PORT.get_or_init(|| {
        std::env::var("RODRIOS_PORT").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(DEFAULT_PORT)
    })
}
/// Tamaño máximo de un archivo subido (se escribe a disco por partes).
const MAX_UPLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GB
const MAX_TEXT_BYTES: usize = 256 * 1024;

/// Página web móvil (servida en `/`).
const SHARE_PAGE: &str = include_str!("../static/share.html");

#[derive(Clone)]
pub struct AppState {
    pub terminals: Arc<term::Terminals>,
    skills: Arc<skills::Skills>,
    pub(crate) watchers: Arc<review::Watchers>,
    pub(crate) usage: Arc<usage::Cache>,
    pub inner: Arc<RwLock<AppInner>>,
    storage_dir: PathBuf,
    data_file: PathBuf,
    pub pin: String,
    started_at: u64,
    pub events: broadcast::Sender<HubEvent>,
    pub shutdown: Arc<std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>>,
}

pub struct AppInner {
    transfers: Vec<TransferRecord>,
    pub peers: Vec<Peer>,
    pub sessions: HashMap<String, auth::Session>,
    pub failed: HashMap<IpAddr, auth::FailInfo>,
    /// Conexiones SSE abiertas por peer_id (para el estado "en línea").
    pub connections: HashMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub kind: String, // "pc-web" | "mobile-web" | "unknown"
    pub last_seen: u64,
    /// Calculado al listar: tiene una conexión en tiempo real abierta.
    #[serde(default)]
    pub online: bool,
    /// Identificador que el navegador del dispositivo guarda en localStorage.
    /// Sirve para reconocer al mismo dispositivo si vuelve a emparejarse; no se expone en la API.
    #[serde(default, skip_serializing)]
    pub device_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TransferKind {
    File,
    Text,
    Link,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TransferStatus {
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TransferRecord {
    id: String,
    kind: TransferKind,
    name: String,
    size_bytes: u64,
    from: String,
    to: String,
    status: TransferStatus,
    created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    download_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    view_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    /// Nombre del archivo en disco (solo persistencia; no se expone por la API).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stored_name: Option<String>,
}

impl TransferRecord {
    fn public(&self) -> Self {
        Self { stored_name: None, ..self.clone() }
    }
}

#[derive(Serialize)]
struct HealthResponse {
    ok: bool,
    service: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
struct InfoResponse {
    name: &'static str,
    version: &'static str,
    ip: String,
    port: u16,
    /// Solo se envía al propio PC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pin: Option<String>,
    share_url: String,
    started_at: u64,
}

#[derive(Deserialize)]
struct TextTransferInput {
    text: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

#[derive(Serialize)]
pub struct ApiError {
    pub error: String,
}

fn api_error(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(ApiError { error: msg.into() })).into_response()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "rodrios_center_core=info,tower_http=info".into()),
        )
        .init();

    let base_dir = std::env::current_dir()?.join(".rodrios-data");
    let storage_dir = base_dir.join("transfers");
    let data_file = base_dir.join("transfers.json");
    tokio::fs::create_dir_all(&storage_dir).await?;

    let loaded = load_transfers(&data_file).await;
    let pin = auth::generate_pin();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let state = AppState {
        terminals: Arc::new(term::Terminals::load(&base_dir)),
        skills: Arc::new(skills::Skills::new(&base_dir)),
        watchers: Default::default(),
        usage: Default::default(),
        inner: Arc::new(RwLock::new(AppInner {
            transfers: loaded,
            peers: Vec::new(),
            sessions: HashMap::new(),
            failed: HashMap::new(),
            connections: HashMap::new(),
        })),
        storage_dir,
        data_file,
        pin: pin.clone(),
        started_at: now_ts(),
        events: broadcast::channel(256).0,
        shutdown: Arc::new(std::sync::Mutex::new(Some(shutdown_tx))),
    };

    // UI de escritorio: ../design desde la carpeta actual; si no existe, junto al código fuente.
    let design_dir = {
        let from_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join("..").join("design");
        if from_cwd.join("index.html").exists() {
            from_cwd
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("design")
        }
    };

    let shutdown_state = state.clone();
    tokio::spawn(team::watch(state.clone()));
    let app = Router::new()
        .route("/", get(index_page))
        .route("/share", get(index_page))
        .route("/api/health", get(health))
        .route("/api/info", get(info))
        .route("/api/qr", get(qr_svg))
        .route("/api/session", get(auth::get_session))
        .route("/api/pair", post(auth::pair))
        .route("/api/logout", post(auth::logout))
        .route("/api/transfers", get(list_transfers))
        .route("/api/transfers/text", post(create_text_transfer))
        .route("/api/transfers/file", post(upload_file))
        .route("/api/events", get(events::sse_handler))
        .route("/api/transfers/:id", delete(delete_transfer))
        .route("/api/transfers/:id/download", get(download_file))
        .route("/api/transfers/:id/view", get(view_file))
        .route("/api/peers", get(list_peers))
        .route("/api/peers/:id", delete(revoke_peer))
        .route("/api/shutdown", post(shutdown_server))
        .route("/api/term", get(term::overview))
        .route("/api/term/models", get(term::models))
        .route("/api/term/handoff", post(term::handoff))
        .route("/api/term/projects/:id/reference", post(add_reference))
        .route("/api/files/:id", get(files::read))
        .route("/api/files/:id/image", get(files::image))
        .route("/api/files/:id/status", get(files::status))
        .route("/api/library", get(library::list))
        .route("/api/skills", get(skills::list))
        .route("/api/skills/update", post(skills::update))
        .route("/api/skills/preview", get(skills::preview))
        .route("/api/skills/install", post(skills::install))
        .route("/api/skills/remove", post(skills::remove))
        .route("/api/skills/create", post(skills::create))
        .route("/api/skills/import", post(skills::import))
        .route("/api/skills/ai/free-models", get(skill_ai::free_models))
        .route("/api/translator", get(translator::status).post(translator::install))
        .route("/api/translator/files/:name", get(translator::file))
        .route("/api/skills/ai/questions", post(skill_ai::questions))
        .route("/api/skills/ai/draft", post(skill_ai::draft))
        .route("/api/term/projects", post(term::add_project))
        .route("/api/term/projects/:id", delete(term::remove_project))
        .route("/api/term/agents", post(term::add_agent))
        .route("/api/term/agents/:id", delete(term::remove_agent))
        .route("/api/term/sessions", post(term::open))
        .route("/api/term/team", get(team::list).post(team::start).delete(team::archive))
        .route("/api/term/team/:id", delete(team::remove))
        .route("/api/term/saved", delete(term::forget_saved))
        .route("/api/term/team/:id/integrate", post(team::integrate))
        .route("/api/term/team/:id/reviewed", post(team::reviewed))
        .route("/api/term/runs/:id/worktrees", delete(team::clean))
        .route("/api/term/templates", get(team::templates).post(team::save_template))
        .route("/api/term/templates/:name", delete(team::remove_template))
        .route("/api/term/usage", get(usage::list))
        .route("/api/review/:id", get(review::list).post(review::act))
        .route("/api/review/:id/diff", get(review::diff))
        .route("/api/review/:id/version", get(review::version))
        .route("/api/review/:id/commit", post(review::commit))
        .route("/api/term/sessions/:id", delete(term::close))
        .route("/api/term/sessions/:id/ws", get(term::socket))
        .nest_service("/app", tower_http::services::ServeDir::new(design_dir))
        // Que la ventana pregunte siempre si algo cambió, en vez de usar una copia vieja.
        .layer(axum::middleware::map_response(no_cache))
        .layer(axum::middleware::from_fn(auth::require_csrf_header))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES as usize + 1024 * 1024))
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port()));
    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            anyhow::bail!(
                "No se pudo abrir el puerto {}: {}. ¿Hay otra app usándolo? Prueba con otro: $env:RODRIOS_PORT=8791; cargo run",
                port(),
                e
            );
        }
    };
    let share_url = share_url();

    info!("RodriOS Center core starting");
    info!("UI escritorio (este PC): http://localhost:{}/app/", port());
    info!("Share URL (móvil, misma Wi-Fi): {}", share_url);
    info!("PIN de emparejamiento: {}", pin);
    info!("Datos: {}", base_dir.display());

    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown_signal(shutdown_rx, shutdown_state))
        .await?;

    info!("RodriOS Center core shutting down");
    Ok(())
}

async fn shutdown_signal(rx: tokio::sync::oneshot::Receiver<()>, state: AppState) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    tokio::select! {
        _ = ctrl_c => { info!("Ctrl+C: apagando"); },
        _ = rx => { info!("apagado pedido desde la UI del PC"); },
    }
    // Avisar a todos los dispositivos y cerrar sus streams en vivo; si no, el apagado
    // esperaría a que cada navegador cierre su conexión.
    state.terminals.kill_all();
    state.emit(HubEvent::Shutdown);
    state.emit(HubEvent::Closing);
    // Red de seguridad: si alguna conexión no se cierra, salir igualmente.
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        info!("conexiones abiertas tras 3 s: saliendo igualmente");
        std::process::exit(0);
    });
}

async fn shutdown_server(State(state): State<AppState>, client: Client) -> Response {
    if !client.is_local() {
        return api_error(StatusCode::FORBIDDEN, "Solo el PC puede apagar el servidor");
    }
        let tx = state.shutdown.lock().ok().and_then(|mut g| g.take());
    if let Some(tx) = tx {
        let _ = tx.send(());
    }
    (StatusCode::OK, Json(serde_json::json!({"ok": true, "message": "Apagando servidor..."}))).into_response()
}

fn share_url() -> String {
    let ip = local_ip().map(|v| v.to_string()).unwrap_or_else(|_| "127.0.0.1".to_string());
    format!("http://{}:{}", ip, port())
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { ok: true, service: "rodrios-center-core", version: env!("CARGO_PKG_VERSION") })
}

async fn info(State(state): State<AppState>, MaybeClient(client): MaybeClient) -> Json<InfoResponse> {
    let ip = local_ip().map(|v| v.to_string()).unwrap_or_else(|_| "127.0.0.1".to_string());
    let is_local = client.as_ref().map(Client::is_local).unwrap_or(false);
    Json(InfoResponse {
        name: "RodriOS Center",
        version: env!("CARGO_PKG_VERSION"),
        ip,
        port: port(),
        pin: is_local.then(|| state.pin.clone()),
        share_url: share_url(),
        started_at: state.started_at,
    })
}

async fn qr_svg() -> Response {
    match QrCode::new(share_url().as_bytes()) {
        Ok(code) => {
            let svg = code
                .render::<qrcode::render::svg::Color>()
                .min_dimensions(220, 220)
                .dark_color(qrcode::render::svg::Color("#e8eef6"))
                .light_color(qrcode::render::svg::Color("#121923"))
                .build();
            (StatusCode::OK, [(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")], svg).into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "No se pudo generar QR").into_response(),
    }
}

async fn list_transfers(State(state): State<AppState>, _client: Client) -> Json<Vec<TransferRecord>> {
    let inner = state.inner.read().await;
    let mut items: Vec<TransferRecord> = inner.transfers.iter().map(TransferRecord::public).collect();
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Json(items)
}

async fn list_peers(State(state): State<AppState>, _client: Client) -> Json<Vec<Peer>> {
    let inner = state.inner.read().await;
    let mut peers: Vec<Peer> = inner
        .peers
        .iter()
        .map(|p| Peer { online: inner.connections.get(&p.id).copied().unwrap_or(0) > 0, ..p.clone() })
        .collect();
    peers.sort_by(|a, b| b.online.cmp(&a.online).then(b.last_seen.cmp(&a.last_seen)));
    Json(peers)
}

/// Solo el PC puede desvincular un dispositivo: borra sus sesiones.
async fn revoke_peer(State(state): State<AppState>, client: Client, Path(id): Path<String>) -> Response {
    if !client.is_local() {
        return api_error(StatusCode::FORBIDDEN, "Solo el PC puede desvincular dispositivos");
    }
    {
        let mut inner = state.inner.write().await;
        let before = inner.peers.len();
        inner.peers.retain(|p| p.id != id);
        if inner.peers.len() == before {
            return api_error(StatusCode::NOT_FOUND, "Dispositivo no encontrado");
        }
        inner.sessions.retain(|_, s| s.peer_id != id);
    }
    info!("peer_revoked id={}", id);
    state.emit(HubEvent::PeersChanged);
    StatusCode::NO_CONTENT.into_response()
}

async fn delete_transfer(State(state): State<AppState>, _client: Client, Path(id): Path<String>) -> Response {
    let record = {
        let mut inner = state.inner.write().await;
        let Some(pos) = inner.transfers.iter().position(|t| t.id == id) else {
            return api_error(StatusCode::NOT_FOUND, "Transferencia no encontrada");
        };
        let record = inner.transfers.remove(pos);
        save_transfers(&state.data_file, &inner.transfers).await;
        record
    };
    if matches!(record.kind, TransferKind::File) {
        if let Some(path) = find_stored_path(&state, &record).await {
            if let Err(e) = tokio::fs::remove_file(&path).await {
                warn!("delete file error: {}", e);
            }
        }
    }
    info!("transfer_deleted id={}", id);
    state.emit(HubEvent::TransferDeleted { id });
    StatusCode::NO_CONTENT.into_response()
}

fn emit_created(state: &AppState, r: &TransferRecord) {
    let kind = match r.kind {
        TransferKind::File => "file",
        TransferKind::Text => "text",
        TransferKind::Link => "link",
    };
    state.emit(HubEvent::TransferCreated { id: r.id.clone(), name: r.name.clone(), from: r.from.clone(), kind: kind.into() });
}

/// Nombre del remitente: el del dispositivo emparejado; el PC puede indicar uno.
fn sender_label(client: &Client, provided: Option<&str>) -> String {
    match (client, provided) {
        (Client::Local, Some(p)) if !p.trim().is_empty() => clean_label(p),
        _ => client.label(),
    }
}

async fn create_text_transfer(
    State(state): State<AppState>,
    client: Client,
    Json(input): Json<TextTransferInput>,
) -> Response {
    let text = input.text.trim().to_string();
    if text.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "El texto está vacío");
    }
    if text.len() > MAX_TEXT_BYTES {
        return api_error(StatusCode::PAYLOAD_TOO_LARGE, "El texto es demasiado largo (máx. 256 KB)");
    }

    let is_link = (text.starts_with("http://") || text.starts_with("https://")) && !text.contains(char::is_whitespace);
    let record = TransferRecord {
        id: Uuid::new_v4().to_string(),
        kind: if is_link { TransferKind::Link } else { TransferKind::Text },
        name: preview_name(&text),
        size_bytes: text.len() as u64,
        from: sender_label(&client, input.from.as_deref()),
        to: clean_label(input.to.as_deref().unwrap_or("hub")),
        status: TransferStatus::Completed,
        created_at: now_ts(),
        download_url: None,
        view_url: None,
        content_type: Some("text/plain; charset=utf-8".into()),
        text: Some(text),
        stored_name: None,
    };

    {
        let mut inner = state.inner.write().await;
        inner.transfers.push(record.clone());
        save_transfers(&state.data_file, &inner.transfers).await;
    }
    info!("transfer_text id={} from={}", record.id, record.from);
    emit_created(&state, &record);
    (StatusCode::CREATED, Json(record.public())).into_response()
}

async fn upload_file(State(state): State<AppState>, client: Client, mut multipart: Multipart) -> Response {
    let mut from_field: Option<String> = None;
    let mut to: String = "hub".into();

    loop {
        let mut field = match multipart.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => {
                warn!("multipart error: {}", e);
                return api_error(StatusCode::BAD_REQUEST, "Formulario inválido o demasiado grande");
            }
        };
        match field.name().unwrap_or("") {
            "from" => from_field = field.text().await.ok(),
            "to" => {
                if let Ok(v) = field.text().await {
                    if !v.trim().is_empty() {
                        to = clean_label(&v);
                    }
                }
            }
            "file" => {
                let safe_name = sanitize_filename(field.file_name().unwrap_or("archivo"));
                let content_type = guess_content_type(&safe_name);
                let id = Uuid::new_v4().to_string();
                let stored_name = format!("{}_{}", id, safe_name);
                let path = state.storage_dir.join(&stored_name);

                // Escribir a disco por partes (sin cargar todo en memoria).
                let mut file = match tokio::fs::File::create(&path).await {
                    Ok(f) => f,
                    Err(e) => {
                        warn!("upload create error: {}", e);
                        return api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo guardar el archivo");
                    }
                };
                let mut size: u64 = 0;
                let result: Result<(), Response> = async {
                    loop {
                        match field.chunk().await {
                            Ok(Some(chunk)) => {
                                size += chunk.len() as u64;
                                if size > MAX_UPLOAD_BYTES {
                                    return Err(api_error(StatusCode::PAYLOAD_TOO_LARGE, "Archivo demasiado grande (máx. 2 GB)"));
                                }
                                if let Err(e) = file.write_all(&chunk).await {
                                    warn!("upload write error: {}", e);
                                    return Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo guardar el archivo"));
                                }
                            }
                            Ok(None) => break,
                            Err(e) => {
                                warn!("upload read error: {}", e);
                                return Err(api_error(StatusCode::BAD_REQUEST, "No se pudo leer el archivo"));
                            }
                        }
                    }
                    file.flush().await.map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo guardar el archivo"))
                }
                .await;
                drop(file);
                if let Err(res) = result {
                    let _ = tokio::fs::remove_file(&path).await;
                    return res;
                }

                let record = TransferRecord {
                    id: id.clone(),
                    kind: TransferKind::File,
                    name: safe_name,
                    size_bytes: size,
                    from: sender_label(&client, from_field.as_deref()),
                    to: to.clone(),
                    status: TransferStatus::Completed,
                    created_at: now_ts(),
                    download_url: Some(format!("/api/transfers/{}/download", id)),
                    view_url: Some(format!("/api/transfers/{}/view", id)),
                    content_type: Some(content_type),
                    text: None,
                    stored_name: Some(stored_name),
                };
                {
                    let mut inner = state.inner.write().await;
                    inner.transfers.push(record.clone());
                    save_transfers(&state.data_file, &inner.transfers).await;
                }
                info!("transfer_file id={} bytes={} from={}", record.id, record.size_bytes, record.from);
                emit_created(&state, &record);
                return (StatusCode::CREATED, Json(record.public())).into_response();
            }
            _ => {}
        }
    }

    api_error(StatusCode::BAD_REQUEST, "No se recibió ningún archivo (campo 'file')")
}

async fn download_file(State(state): State<AppState>, _client: Client, Path(id): Path<String>, req: Request) -> Response {
    serve_file(state, id, true, req).await
}

async fn view_file(State(state): State<AppState>, _client: Client, Path(id): Path<String>, req: Request) -> Response {
    serve_file(state, id, false, req).await
}

async fn find_stored_path(state: &AppState, record: &TransferRecord) -> Option<PathBuf> {
    if let Some(name) = &record.stored_name {
        let p = state.storage_dir.join(name);
        return tokio::fs::metadata(&p).await.ok().map(|_| p);
    }
    // Registros antiguos (sin stored_name): buscar por prefijo del id.
    let prefix = format!("{}_", record.id);
    let mut rd = tokio::fs::read_dir(&state.storage_dir).await.ok()?;
    while let Ok(Some(entry)) = rd.next_entry().await {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            return Some(entry.path());
        }
    }
    None
}

#[derive(Deserialize)]
struct ReferenceInput {
    transfer_id: String,
}

/// Nombre seguro para escribirlo en una terminal; `None` si no es una imagen.
fn reference_name(id: &str, name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    if !["png", "jpg", "jpeg", "gif", "webp", "bmp"].contains(&ext.as_str()) {
        return None;
    }
    let stem: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(40).collect();
    let id: String = id.chars().filter(char::is_ascii_alphanumeric).take(6).collect();
    Some(format!("{stem}-{id}.{ext}"))
}

/// Copia una imagen recibida a `<proyecto>/.rodrios/referencias/` para que los agentes la lean.
async fn add_reference(State(state): State<AppState>, client: Client, Path(id): Path<String>, Json(input): Json<ReferenceInput>) -> Response {
    if let Some(r) = term::deny(&client) {
        return r;
    }
    let record = state.inner.read().await.transfers.iter().find(|t| t.id == input.transfer_id).cloned();
    let (Some(project), Some(record)) = (state.terminals.project(&id), record) else {
        return api_error(StatusCode::NOT_FOUND, "Proyecto o imagen no encontrados");
    };
    let Some(name) = reference_name(&record.id, &record.name) else {
        return api_error(StatusCode::BAD_REQUEST, "Solo se pueden añadir imágenes");
    };
    let Some(source) = find_stored_path(&state, &record).await else {
        return api_error(StatusCode::NOT_FOUND, "El archivo ya no está");
    };
    let dir = PathBuf::from(&project.path).join(".rodrios").join("referencias");
    let target = dir.join(&name);
    let copied = async {
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::copy(&source, &target).await
    };
    match copied.await {
        Ok(_) => Json(serde_json::json!({ "path": target.to_string_lossy(), "name": name })).into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("No se pudo copiar: {e}")),
    }
}

async fn serve_file(state: AppState, id: String, force_download: bool, req: Request) -> Response {
    let record = {
        let inner = state.inner.read().await;
        inner.transfers.iter().find(|t| t.id == id).cloned()
    };
    let Some(record) = record else {
        return api_error(StatusCode::NOT_FOUND, "Transferencia no encontrada");
    };

    if !matches!(record.kind, TransferKind::File) {
        if let Some(text) = record.text {
            return (StatusCode::OK, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response();
        }
        return api_error(StatusCode::BAD_REQUEST, "La transferencia no es un archivo");
    }

    let Some(path) = find_stored_path(&state, &record).await else {
        return api_error(StatusCode::NOT_FOUND, "Archivo no encontrado en disco");
    };

    // ServeFile hace streaming y soporta Range (permite avanzar en videos).
    let mut res = match ServeFile::new(&path).oneshot(req).await {
        Ok(r) => r.into_response(),
        Err(_) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo leer el archivo"),
    };

    let ct = record.content_type.clone().unwrap_or_else(|| "application/octet-stream".into());
    let safe_name: String = record.name.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '_' }).collect();
    let disposition = format!(
        "{}; filename=\"{}\"",
        if force_download { "attachment" } else { "inline" },
        safe_name.replace('"', "_")
    );
    let headers = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&ct) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if !safe_inline(&ct) {
        // HTML, SVG, XML... pueden contener scripts que, abiertos en el PC, controlarían el hub
        // (terminales incluidas): aislarlos de su origen.
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox"));
    }
    res
}

/// Tipos que el navegador puede mostrar sin ejecutar código.
fn safe_inline(content_type: &str) -> bool {
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(ct.as_str(), "application/pdf" | "text/plain")
        || ct.starts_with("video/")
        || ct.starts_with("audio/")
        || (ct.starts_with("image/") && !ct.contains("svg"))
}

async fn no_cache(mut res: Response) -> Response {
    res.headers_mut().entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-cache"));
    res
}

async fn index_page() -> Html<&'static str> {
    Html(SHARE_PAGE)
}

async fn load_transfers(path: &PathBuf) -> Vec<TransferRecord> {
    match tokio::fs::read(path).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            warn!("No se pudo leer {}: {}", path.display(), e);
            Vec::new()
        }),
        Err(_) => Vec::new(),
    }
}

/// Guarda de forma atómica (archivo temporal + rename) para no corromper el historial.
async fn save_transfers(path: &PathBuf, transfers: &[TransferRecord]) {
    let Ok(json) = serde_json::to_vec_pretty(transfers) else { return };
    let tmp = path.with_extension("json.tmp");
    if let Err(e) = tokio::fs::write(&tmp, json).await {
        warn!("save_transfers write error: {}", e);
        return;
    }
    if let Err(e) = tokio::fs::rename(&tmp, path).await {
        warn!("save_transfers rename error: {}", e);
    }
}

fn sanitize_filename(name: &str) -> String {
    // Algunos navegadores envían rutas completas (con \ o /): quedarse con el último tramo.
    let base = name.rsplit(['/', '\\']).next().unwrap_or("archivo");
    let mut out: String = base
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') { c } else { '_' })
        .collect();
    out = out.trim().trim_matches('.').to_string();
    if out.is_empty() { "archivo".into() } else { out.chars().take(120).collect() }
}

fn preview_name(text: &str) -> String {
    let one_line = text.lines().next().unwrap_or(text).trim();
    let max = 60;
    if one_line.chars().count() <= max { one_line.to_string() } else { one_line.chars().take(max).collect::<String>() + "..." }
}

fn clean_label(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() { "web".into() } else { t.chars().take(40).collect() }
}

fn guess_content_type(name: &str) -> String {
    let ext = std::path::Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        "txt" => "text/plain; charset=utf-8",
        "json" => "application/json",
        "md" => "text/markdown; charset=utf-8",
        _ => "application/octet-stream",
    }
    .to_string()
}

pub fn now_ts() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_names_are_safe_images() {
        assert_eq!(reference_name("ab12-cd34", "mi foto (1).PNG").as_deref(), Some("mi_foto__1_-ab12cd.png"));
        assert_eq!(reference_name("x", "..\\..\\a.jpg").as_deref(), Some("______a-x.jpg"));
        assert!(reference_name("x", "virus.exe").is_none() && reference_name("x", "sinpunto").is_none());
    }

    #[test]
    fn sanitize_strips_paths_and_bad_chars() {
        assert_eq!(sanitize_filename("C:\\Users\\x\\foto.jpg"), "foto.jpg");
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("a<b>c.txt"), "a_b_c.txt");
        assert_eq!(sanitize_filename("canción.mp3"), "canción.mp3");
        assert_eq!(sanitize_filename("..."), "archivo");
    }

    #[test]
    fn active_content_is_never_inline_safe() {
        for ct in ["text/html", "TEXT/HTML; charset=utf-8", "image/svg+xml", "application/xhtml+xml", "text/xml"] {
            assert!(!safe_inline(ct), "{ct}");
        }
        assert!(safe_inline("image/png") && safe_inline("application/pdf"));
    }

    #[test]
    fn pin_is_six_digits() {
        for _ in 0..50 {
            let p = auth::generate_pin();
            assert_eq!(p.len(), 6);
            assert!(p.chars().all(|c| c.is_ascii_digit()));
        }
    }

    #[test]
    fn duplicate_device_names_get_a_number() {
        let taken = vec!["Mi celular".to_string(), "mi celular 2".to_string()];
        assert_eq!(auth::unique_name(&taken, "Mi celular"), "Mi celular 3");
        assert_eq!(auth::unique_name(&taken, "iPhone"), "iPhone");
        assert_eq!(auth::unique_name(&[], "Mi celular"), "Mi celular");
    }
}
