//! Autenticación del hub: PIN de emparejamiento -> sesión con cookie.
//!
//! Reglas:
//! - El PC (peticiones desde loopback o desde la propia IP del equipo, con un
//!   `Host` local) está autorizado sin PIN.
//! - Cualquier otro dispositivo debe emparejarse con `POST /api/pair` usando el
//!   PIN que solo se muestra en el PC. Recibe una cookie `HttpOnly` de sesión.
//! - Los intentos fallidos se limitan por IP (bloqueo temporal).
//! - Toda petición que modifica estado debe llevar la cabecera `X-RodriOS`
//!   (protección CSRF: un formulario de otra web no puede añadirla).

use axum::{
    async_trait,
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::{header, request::Parts, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use local_ip_address::local_ip;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use tracing::{info, warn};
use uuid::Uuid;

use crate::{now_ts, ApiError, AppState, Peer};

pub const SESSION_COOKIE: &str = "rodrios_session";
pub const CSRF_HEADER: &str = "x-rodrios";
const SESSION_MAX_AGE_SECS: u64 = 30 * 24 * 3600;
const MAX_FAILED_ATTEMPTS: u32 = 5;
const LOCKOUT_SECS: u64 = 60;

#[derive(Debug, Clone)]
pub struct Session {
    pub peer_id: String,
    pub name: String,
    pub created_at: u64,
}

#[derive(Debug, Default, Clone)]
pub struct FailInfo {
    count: u32,
    locked_until: u64,
}

/// Quién hace la petición.
#[derive(Debug, Clone)]
pub enum Client {
    /// El propio PC donde corre el hub.
    Local,
    /// Un dispositivo emparejado con PIN.
    Paired { token: String, session: Session },
}

impl Client {
    pub fn label(&self) -> String {
        match self {
            Client::Local => "PC (hub)".into(),
            Client::Paired { session, .. } => session.name.clone(),
        }
    }
    pub fn is_local(&self) -> bool {
        matches!(self, Client::Local)
    }
}

/// Genera un PIN de 6 dígitos con aleatoriedad del sistema operativo.
pub fn generate_pin() -> String {
    let n = Uuid::new_v4().as_u128();
    format!("{:06}", n % 1_000_000)
}

fn new_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn peer_ip(parts: &Parts) -> Option<IpAddr> {
    parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_canonical())
}

fn host_is_local(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    // Quitar el puerto ("localhost:8790", "[::1]:8790").
    let hostname = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host)
    };
    if matches!(hostname, "localhost" | "127.0.0.1" | "::1") {
        return true;
    }
    local_ip().map(|ip| ip.to_string() == hostname).unwrap_or(false)
}

/// Petición hecha desde este mismo equipo. Se exige además un `Host` local para
/// evitar ataques de DNS rebinding desde webs abiertas en el navegador del PC.
fn is_local_request(parts: &Parts) -> bool {
    let Some(ip) = peer_ip(parts) else { return false };
    let same_machine = ip.is_loopback() || local_ip().map(|l| l == ip).unwrap_or(false);
    same_machine && host_is_local(&parts.headers)
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == SESSION_COOKIE)
        .map(|(_, v)| v.to_string())
}

/// Resuelve el cliente sin rechazar (para endpoints públicos).
pub async fn resolve_client(parts: &Parts, state: &AppState) -> Option<Client> {
    if is_local_request(parts) {
        return Some(Client::Local);
    }
    let token = cookie_token(&parts.headers)?;
    let mut inner = state.inner.write().await;
    let session = inner.sessions.get(&token)?.clone();
    if now_ts().saturating_sub(session.created_at) > SESSION_MAX_AGE_SECS {
        inner.sessions.remove(&token);
        return None;
    }
    let now = now_ts();
    if let Some(p) = inner.peers.iter_mut().find(|p| p.id == session.peer_id) {
        p.last_seen = now;
    }
    Some(Client::Paired { token, session })
}

#[async_trait]
impl FromRequestParts<AppState> for Client {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        resolve_client(parts, state).await.ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                Json(ApiError { error: "No autorizado: empareja este dispositivo con el PIN".into() }),
            )
                .into_response()
        })
    }
}

/// Cliente opcional (no rechaza).
pub struct MaybeClient(pub Option<Client>);

#[async_trait]
impl FromRequestParts<AppState> for MaybeClient {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        Ok(MaybeClient(resolve_client(parts, state).await))
    }
}

/// Middleware CSRF: métodos que modifican estado requieren la cabecera `X-RodriOS`.
pub async fn require_csrf_header(req: Request, next: Next) -> Response {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe && !req.headers().contains_key(CSRF_HEADER) {
        return (
            StatusCode::FORBIDDEN,
            Json(ApiError { error: "Falta la cabecera X-RodriOS".into() }),
        )
            .into_response();
    }
    next.run(req).await
}

// ---------- Endpoints ----------

#[derive(Serialize)]
pub struct SessionResponse {
    authorized: bool,
    local: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

pub async fn get_session(MaybeClient(client): MaybeClient) -> Json<SessionResponse> {
    Json(match client {
        Some(c) => SessionResponse { authorized: true, local: c.is_local(), name: Some(c.label()) },
        None => SessionResponse { authorized: false, local: false, name: None },
    })
}

#[derive(Deserialize)]
pub struct PairInput {
    pin: String,
    name: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    device_id: Option<String>,
}

/// Devuelve `wanted`, o `wanted 2`, `wanted 3`... si ese nombre ya lo usa otro dispositivo.
pub fn unique_name(taken: &[String], wanted: &str) -> String {
    let used = |n: &str| taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    if !used(wanted) {
        return wanted.to_string();
    }
    (2..)
        .map(|i| format!("{wanted} {i}"))
        .find(|n| !used(n))
        .unwrap_or_else(|| wanted.to_string())
}

pub async fn pair(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(input): Json<PairInput>,
) -> Response {
    let ip = addr.ip().to_canonical();
    let now = now_ts();

    let mut inner = state.inner.write().await;
    let fail = inner.failed.entry(ip).or_default();
    if fail.locked_until > now {
        let wait = fail.locked_until - now;
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(ApiError { error: format!("Demasiados intentos. Espera {wait} s.") }),
        )
            .into_response();
    }

    if input.pin.trim() != state.pin {
        fail.count += 1;
        warn!("pair_failed ip={} attempts={}", ip, fail.count);
        if fail.count >= MAX_FAILED_ATTEMPTS {
            fail.count = 0;
            fail.locked_until = now + LOCKOUT_SECS;
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(ApiError { error: format!("PIN incorrecto. Bloqueado {LOCKOUT_SECS} s.") }),
            )
                .into_response();
        }
        let left = MAX_FAILED_ATTEMPTS - fail.count;
        return (
            StatusCode::UNAUTHORIZED,
            Json(ApiError { error: format!("PIN incorrecto ({left} intentos restantes)") }),
        )
            .into_response();
    }
    inner.failed.remove(&ip);

    let name: String = input.name.trim().chars().take(40).collect();
    let name = if name.is_empty() { "Dispositivo".to_string() } else { name };
    let kind = match input.kind.as_deref() {
        Some("mobile-web") => "mobile-web",
        Some("pc-web") => "pc-web",
        _ => "unknown",
    }
    .to_string();

    // Identificador estable del dispositivo (lo genera su navegador). Si no llega uno válido,
    // se trata como un dispositivo nuevo: nunca se fusionan dispositivos solo por tener el mismo nombre.
    let device_id: String = input
        .device_id
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty() && d.len() <= 64 && d.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let existing = inner.peers.iter().position(|p| p.device_id == device_id);
    // Nombre único entre los demás dispositivos ("Mi celular", "Mi celular 2", ...).
    let taken: Vec<String> = inner
        .peers
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != existing)
        .map(|(_, p)| p.name.clone())
        .collect();
    let name = unique_name(&taken, &name);

    let peer_id = match existing {
        Some(i) => {
            // El mismo dispositivo vuelve a emparejarse: se actualizan sus datos y sus
            // sesiones anteriores dejan de valer.
            let p = &mut inner.peers[i];
            p.last_seen = now;
            p.kind = kind;
            p.name = name.clone();
            let id = p.id.clone();
            inner.sessions.retain(|_, s| s.peer_id != id);
            id
        }
        None => {
            let p = Peer { id: Uuid::new_v4().to_string(), name: name.clone(), kind, last_seen: now, online: false, device_id };
            let id = p.id.clone();
            inner.peers.push(p);
            id
        }
    };

    let token = new_token();
    inner.sessions.insert(token.clone(), Session { peer_id, name: name.clone(), created_at: now });
    drop(inner);
    info!("pair_ok ip={} name={}", ip, name);
    state.emit(crate::events::HubEvent::PeersChanged);

    let cookie = format!(
        "{SESSION_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={SESSION_MAX_AGE_SECS}"
    );
    let mut res = Json(SessionResponse { authorized: true, local: false, name: Some(name) }).into_response();
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

pub async fn logout(State(state): State<AppState>, client: Client) -> Response {
    if let Client::Paired { token, .. } = client {
        state.inner.write().await.sessions.remove(&token);
        state.emit(crate::events::HubEvent::PeersChanged);
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    res.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("rodrios_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"),
    );
    res
}
