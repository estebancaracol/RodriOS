//! Mete la interfaz (`../design`) dentro del ejecutable, para que el programa
//! empaquetado no necesite la carpeta del proyecto.

use std::{env, fs, path::Path};

fn collect(dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    for entry in fs::read_dir(dir).expect("no se pudo leer la carpeta design") {
        let path = entry.expect("entrada ilegible en design").path();
        let name = format!("{prefix}{}", path.file_name().unwrap().to_string_lossy());
        if path.is_dir() {
            collect(&path, &format!("{name}/"), out);
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
            out.push((name, path.display().to_string()));
        }
    }
}

fn main() {
    let design = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("..").join("design");
    let mut files = Vec::new();
    collect(&design, "", &mut files);
    files.sort();
    let list: String = files.iter().map(|(name, path)| format!("    ({name:?}, include_bytes!({path:?})),\n")).collect();
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("design.rs");
    fs::write(out, format!("static DESIGN: &[(&str, &[u8])] = &[\n{list}];\n")).unwrap();
}
