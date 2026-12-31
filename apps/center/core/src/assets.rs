//! La interfaz que se sirve en `/app`: la que va dentro del ejecutable.

use axum::{
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
};

include!(concat!(env!("OUT_DIR"), "/design.rs"));

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn find(path: &str) -> Option<(&'static str, &'static [u8])> {
    let path = path.trim_start_matches('/');
    let name = if path.is_empty() { "index.html" } else { path };
    DESIGN.iter().find(|(n, _)| *n == name).map(|(n, data)| (content_type(n), *data))
}

/// Al desarrollar (sin `--release`) se lee del disco para ver los cambios sin recompilar.
fn fresh(path: &str, data: &'static [u8]) -> Vec<u8> {
    #[cfg(debug_assertions)]
    {
        let name = path.trim_start_matches('/');
        let name = if name.is_empty() { "index.html" } else { name };
        let disk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("design").join(name);
        if let Ok(current) = std::fs::read(disk) {
            return current;
        }
    }
    let _ = path;
    data.to_vec()
}

pub async fn serve(uri: Uri) -> Response {
    match find(uri.path()) {
        Some((kind, data)) => ([(header::CONTENT_TYPE, kind)], fresh(uri.path(), data)).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_embedded_design_only() {
        assert_eq!(find("/").unwrap().0, "text/html; charset=utf-8");
        assert!(find("/css/main.css").is_some());
        assert!(find("/../Cargo.toml").is_none());
        assert!(find("/no-existe").is_none());
    }
}
