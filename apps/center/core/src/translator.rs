//! Traductor inglés → español que funciona en el propio PC (motor Bergamot y modelo de Mozilla).
//!
//! SEGURIDAD: las direcciones y huellas SHA-256 están fijadas aquí. Se descarga a un archivo
//! temporal y solo se acepta si la huella coincide. El navegador no elige nombres ni rutas.

use axum::{
    extract::{Path as UrlPath, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use std::{path::Path, process::Command};

use crate::{api_error, auth::Client, term::deny, AppState};

struct Asset {
    name: &'static str,
    size: u64,
    sha256: &'static str,
    url: &'static str,
}

const ASSETS: [Asset; 5] = [
    Asset {
        name: "bergamot-translator.js",
        size: 100_187,
        sha256: "faff1ef6285b0d26f01787776fd49299dfb756ecb9688aa990c250e66797b47d",
        url: "https://raw.githubusercontent.com/mozilla-firefox/firefox/48d55cf7ec80093903e2ef7f58b61a84a22ef716/toolkit/components/translations/bergamot-translator/bergamot-translator.js",
    },
    Asset {
        name: "bergamot-translator.wasm",
        size: 4_960_506,
        sha256: "a3a89d9ad0a4ed8f27bf3e403701b23f5709816f6376438503f2fa5b0182c2dc",
        url: "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-wasm/05082c31-aee8-4249-9e01-c1865afd7520.wasm",
    },
    Asset {
        name: "model.enes.intgemm.alphas.bin",
        size: 31_561_787,
        sha256: "3b1c399511c01c84c36fae5c0524df44096288efdc8236e182b5c97d7ad2244c",
        url: "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/a4ba0e94-16de-4058-9a44-5bbbbb3c8640.bin",
    },
    Asset {
        name: "lex.50.50.enes.s2t.bin",
        size: 4_198_436,
        sha256: "7d51237c0a07027dcd61643cfbbb0f8c48597d19907ef53d2cae9d6bec2cf25c",
        url: "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/1834a61e-0331-4c4a-bbc0-dda02afa8188.bin",
    },
    Asset {
        name: "vocab.enes.spm",
        size: 816_054,
        sha256: "5ae254fa9b15aa182e70fd2a6186b1333c63a29a48043a9224c6aa4fcac058ad",
        url: "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/170634fd-511a-4a28-b723-0a1025c67feb.spm",
    },
];

/// Está el archivo completo. La huella se comprobó al descargarlo.
fn present(dir: &Path, a: &Asset) -> bool {
    std::fs::metadata(dir.join(a.name)).map(|m| m.len() == a.size).unwrap_or(false)
}

fn sha256(path: &Path) -> Option<String> {
    let out = if cfg!(windows) {
        Command::new("certutil").arg("-hashfile").arg(path).arg("SHA256").output()
    } else {
        Command::new("sha256sum").arg(path).output()
    }
    .ok()?;
    parse_hash(&String::from_utf8_lossy(&out.stdout))
}

/// La huella es la primera línea (o primera palabra) de 64 cifras hexadecimales.
fn parse_hash(output: &str) -> Option<String> {
    output.lines().flat_map(|l| [l.replace(' ', ""), l.split_whitespace().next().unwrap_or("").to_string()]).find(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).map(|h| h.to_lowercase())
}

fn fetch(dir: &Path, a: &Asset) -> Result<(), String> {
    let part = dir.join(format!("{}.part", a.name));
    let status = Command::new("curl")
        .args(["-sSf", "--proto", "=https", "--max-time", "900", "--max-filesize", &a.size.to_string(), "-o"])
        .arg(&part)
        .arg(a.url)
        .status()
        .map_err(|e| format!("No se pudo ejecutar curl: {e}"))?;
    let result = if !status.success() {
        Err(format!("No se pudo descargar {}. Revisa tu conexión", a.name))
    } else if sha256(&part).as_deref() != Some(a.sha256) {
        Err(format!("{} no coincide con la huella esperada; no se instaló", a.name))
    } else {
        std::fs::rename(&part, dir.join(a.name)).map_err(|e| e.to_string())
    };
    let _ = std::fs::remove_file(&part);
    result
}

fn status_json(dir: &Path) -> serde_json::Value {
    serde_json::json!({
        "installed": ASSETS.iter().all(|a| present(dir, a)),
        "bytes": ASSETS.iter().map(|a| a.size).sum::<u64>(),
    })
}

pub async fn status(State(state): State<AppState>, client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    Json(status_json(&state.skills.translator)).into_response()
}

pub async fn install(State(state): State<AppState>, client: Client) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let Ok(_guard) = state.skills.downloading.try_lock() else {
        return api_error(StatusCode::CONFLICT, "Ya hay una descarga en curso");
    };
    let dir = state.skills.translator.clone();
    let result = tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        ASSETS.iter().filter(|a| !present(&dir, a)).try_for_each(|a| fetch(&dir, a))?;
        Ok::<_, String>(status_json(&dir))
    })
    .await;
    match result {
        Ok(Ok(json)) => Json(json).into_response(),
        Ok(Err(e)) => api_error(StatusCode::BAD_GATEWAY, e),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

pub async fn file(State(state): State<AppState>, client: Client, UrlPath(name): UrlPath<String>) -> Response {
    if let Some(r) = deny(&client) {
        return r;
    }
    let Some(asset) = ASSETS.iter().find(|a| a.name == name) else {
        return api_error(StatusCode::NOT_FOUND, "Archivo no encontrado");
    };
    let mime = match name.rsplit('.').next() {
        Some("js") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    };
    match tokio::fs::read(state.skills.translator.join(asset.name)).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, mime), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes).into_response(),
        Err(_) => api_error(StatusCode::NOT_FOUND, "El traductor no está instalado"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hash_from_tool_output() {
        let h = "a".repeat(64);
        assert_eq!(parse_hash(&format!("SHA256 hash de x:\r\n{h}\r\nCertUtil: ok\r\n")), Some(h.clone()));
        assert_eq!(parse_hash(&format!("{h} *archivo")), Some(h));
        assert_eq!(parse_hash("error"), None);
    }

    #[test]
    fn hashes_a_real_file() {
        let path = std::env::temp_dir().join(format!("rodrios-hash-{}", uuid::Uuid::new_v4().simple()));
        std::fs::write(&path, "abc").unwrap();
        assert_eq!(sha256(&path).as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn only_pinned_https_downloads() {
        assert!(ASSETS.iter().all(|a| a.url.starts_with("https://") && a.sha256.len() == 64));
    }
}
