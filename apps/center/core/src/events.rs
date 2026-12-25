//! Eventos del hub (ADR-0001). Se publican por un canal `broadcast` y se
//! envían a la UI en tiempo real mediante SSE (`GET /api/events`).

use axum::{
    extract::State,
    response::sse::{Event as SseEvent, KeepAlive, Sse},
};
use serde::Serialize;
use std::{convert::Infallible, time::Duration};
use tokio_stream::{wrappers::BroadcastStream, Stream, StreamExt};

use crate::{auth::Client, AppState};

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubEvent {
    /// Enviado al conectar: el cliente debe (re)cargar todo.
    Hello,
    /// El cliente se perdió eventos (iba lento): debe recargar todo.
    Resync,
    TransferCreated { id: String, name: String, from: String, kind: String },
    TransferDeleted { id: String },
    PeersChanged,
    /// El servidor se apaga: los clientes deben dejar de reconectar.
    Shutdown,
    /// Interno (nunca se envía): cierra los streams SSE tras `Shutdown` para que el
    /// apagado no espere a que los navegadores cierren sus conexiones.
    #[serde(skip)]
    Closing,
}

impl AppState {
    pub fn emit(&self, ev: HubEvent) {
        // Sin suscriptores `send` falla: es normal, se ignora.
        let _ = self.events.send(ev);
    }
}

/// Cuenta conexiones SSE abiertas de un dispositivo para saber si está "en línea".
struct ConnGuard {
    state: AppState,
    peer_id: String,
}

impl ConnGuard {
    async fn new(state: AppState, peer_id: String) -> Self {
        *state.inner.write().await.connections.entry(peer_id.clone()).or_insert(0) += 1;
        state.emit(HubEvent::PeersChanged);
        Self { state, peer_id }
    }
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        let state = self.state.clone();
        let peer_id = std::mem::take(&mut self.peer_id);
        tokio::spawn(async move {
            {
                let mut inner = state.inner.write().await;
                if let Some(n) = inner.connections.get_mut(&peer_id) {
                    *n = n.saturating_sub(1);
                    if *n == 0 {
                        inner.connections.remove(&peer_id);
                    }
                }
            }
            state.emit(HubEvent::PeersChanged);
        });
    }
}

fn to_sse(ev: &HubEvent) -> SseEvent {
    SseEvent::default().data(serde_json::to_string(ev).unwrap_or_else(|_| "{}".into()))
}

pub async fn sse_handler(
    State(state): State<AppState>,
    client: Client,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let guard = match &client {
        Client::Paired { session, .. } => Some(ConnGuard::new(state.clone(), session.peer_id.clone()).await),
        Client::Local => None,
    };

    let token = match &client {
        Client::Paired { token, .. } => Some(token.clone()),
        Client::Local => None,
    };
    let rx = state.events.subscribe();
    let hello = tokio_stream::once(Ok(to_sse(&HubEvent::Hello)));
    let st = state.clone();
    let live = BroadcastStream::new(rx).map_while(move |msg| {
        let _keep_alive = &guard; // el guard vive mientras viva el stream
        // Si el PC desvinculó este dispositivo, cerrar el stream: al reconectar
        // recibirá 401 y su página volverá a la pantalla de emparejar.
        if let (Some(tok), Ok(HubEvent::PeersChanged)) = (&token, &msg) {
            if let Ok(inner) = st.inner.try_read() {
                if !inner.sessions.contains_key(tok) {
                    return None;
                }
            }
        }
        if matches!(msg, Ok(HubEvent::Closing)) {
            return None;
        }
        Some(Ok(match msg {
            Ok(ev) => to_sse(&ev),
            Err(_lagged) => to_sse(&HubEvent::Resync),
        }))
    });

    Sse::new(hello.chain(live)).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}
