//! RodriOS de escritorio: una ventana con la UI del hub y, sobre la zona de Chats,
//! vistas nativas de WhatsApp Web y Telegram Web (no permiten mostrarse en un iframe).
//!
//! SEGURIDAD: solo la vista de RodriOS puede hablar con este programa (IPC) y no puede
//! navegar fuera del hub. Las webs externas no reciben ningún puente hacia él.

#![windows_subsystem = "windows"]

use serde::Deserialize;
use std::{collections::HashMap, path::PathBuf};
use tao::{
    dpi::LogicalSize as WindowSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Icon, WindowBuilder},
};
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder,
};

/// Logo de la app en RGBA de 64x64.
const ICON: &[u8] = include_bytes!("../icon.rgba");

fn service_url(id: &str) -> Option<&'static str> {
    match id {
        "whatsapp" => Some("https://web.whatsapp.com/"),
        "telegram" => Some("https://web.telegram.org/"),
        _ => None,
    }
}

/// IA que se pueden abrir en una ventana pequeña flotante.
fn popup_target(id: &str) -> Option<(&'static str, &'static str)> {
    match id {
        "claude" => Some(("Claude", "https://claude.ai/")),
        "chatgpt" => Some(("ChatGPT", "https://chatgpt.com/")),
        "gemini" => Some(("Gemini", "https://gemini.google.com/")),
        _ => None,
    }
}

#[derive(Deserialize)]
struct Popup {
    popup: String,
}

/// Lo que pide la página: qué servicios están abiertos, cuál se ve y dónde.
#[derive(Deserialize)]
struct Layout {
    open: Vec<String>,
    show: Option<String>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// Enlaces externos: al navegador normal del PC, y solo web.
fn open_outside(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        let _ = open::that_detached(url);
    }
}

/// Donde se guardan las sesiones (para no escanear el QR cada vez).
fn profile_dir() -> PathBuf {
    std::env::var_os("RODRIOS_WEBVIEW_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
            base.join("RodriOS").join("webview")
        })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("RODRIOS_PORT").ok().and_then(|p| p.trim().parse().ok()).unwrap_or(8790);
    let home = format!("http://localhost:{port}/");

    let event_loop = EventLoopBuilder::<String>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("RodriOS Center")
        .with_inner_size(WindowSize::new(1280.0, 820.0))
        .with_window_icon(Icon::from_rgba(ICON.to_vec(), 64, 64).ok())
        .build(&event_loop)?;

    let mut context = WebContext::new(Some(profile_dir()));
    let fill = |window: &tao::window::Window| {
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        Rect { position: LogicalPosition::new(0.0, 0.0).into(), size: LogicalSize::new(size.width, size.height).into() }
    };

    let proxy = event_loop.create_proxy();
    let (ipc_home, nav_home) = (home.clone(), home.clone());
    let hub = WebViewBuilder::new_with_web_context(&mut context)
        // El número evita que se muestre una página guardada de una versión anterior.
        .with_url(format!("{home}app/?v={}", std::time::UNIX_EPOCH.elapsed().map(|d| d.as_secs()).unwrap_or(0)))
        .with_bounds(fill(&window))
        .with_ipc_handler(move |req| {
            if req.uri().to_string().starts_with(&ipc_home) {
                let _ = proxy.send_event(req.body().clone());
            }
        })
        .with_navigation_handler(move |url| {
            let inside = url.starts_with(&nav_home);
            if !inside {
                open_outside(&url);
            }
            inside
        })
        .with_new_window_req_handler(|url, _| {
            open_outside(&url);
            NewWindowResponse::Deny
        })
        .build_as_child(&window)?;

    let mut services: HashMap<String, WebView> = HashMap::new();

    let main_id = window.id();
    let mut popups: HashMap<String, (tao::window::Window, WebView)> = HashMap::new();

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(body) => {
                if let Ok(Popup { popup }) = serde_json::from_str::<Popup>(&body) {
                    let Some((title, url)) = popup_target(&popup) else { return };
                    if let Some((open, _)) = popups.get(&popup) {
                        open.set_visible(true);
                        open.set_focus();
                        return;
                    }
                    let built = WindowBuilder::new()
                        .with_title(title)
                        .with_inner_size(WindowSize::new(440.0, 680.0))
                        .with_always_on_top(true)
                        .with_window_icon(Icon::from_rgba(ICON.to_vec(), 64, 64).ok())
                        .build(target);
                    let Ok(floating) = built else { return };
                    // Se permiten ventanas nuevas: algunos inicios de sesión las necesitan.
                    // Sin canal IPC: estas webs no pueden hablar con RodriOS.
                    let view = WebViewBuilder::new_with_web_context(&mut context)
                        .with_url(url)
                        .with_new_window_req_handler(|_, _| NewWindowResponse::Allow)
                        .build(&floating);
                    match view {
                        Ok(view) => {
                            popups.insert(popup, (floating, view));
                        }
                        Err(e) => eprintln!("no se pudo abrir {popup}: {e}"),
                    }
                    return;
                }
                let Ok(layout) = serde_json::from_str::<Layout>(&body) else { return };
                services.retain(|id, _| layout.open.contains(id));
                let bounds = Rect {
                    position: LogicalPosition::new(layout.x, layout.y).into(),
                    size: LogicalSize::new(layout.w.max(1.0), layout.h.max(1.0)).into(),
                };
                if let Some(id) = &layout.show {
                    if let (false, Some(url)) = (services.contains_key(id), service_url(id)) {
                        let view = WebViewBuilder::new_with_web_context(&mut context)
                            .with_url(url)
                            .with_bounds(bounds)
                            .with_new_window_req_handler(|url, _| {
                                open_outside(&url);
                                NewWindowResponse::Deny
                            })
                            .build_as_child(&window);
                        match view {
                            Ok(view) => {
                                services.insert(id.clone(), view);
                            }
                            Err(e) => eprintln!("no se pudo abrir {id}: {e}"),
                        }
                    }
                }
                for (id, view) in &services {
                    let visible = layout.show.as_deref() == Some(id.as_str());
                    if visible {
                        let _ = view.set_bounds(bounds);
                    }
                    let _ = view.set_visible(visible);
                }
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } if window_id != main_id => {
                popups.retain(|_, (w, _)| w.id() != window_id);
            }
            Event::WindowEvent { window_id, event: WindowEvent::Resized(_), .. } if window_id == main_id => {
                let _ = hub.set_bounds(fill(&window));
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            _ => {}
        }
    });
}
