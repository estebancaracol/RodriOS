//! Órdenes de Git que usan el modo Equipo y el centro de revisión.
//!
//! SEGURIDAD: los argumentos van separados (sin intérprete de comandos), las rutas se tratan
//! literalmente y se desactiva `fsmonitor`, que en un repositorio ajeno podría ejecutar algo.

use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub(crate) fn command(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=false", "--literal-pathspecs", "--no-optional-locks", "-C"]).arg(dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Sin ventana de consola parpadeando en la app de escritorio.
        c.creation_flags(0x0800_0000);
    }
    c
}

fn failure(out: &Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let text = if text.trim().is_empty() { String::from_utf8_lossy(&out.stdout) } else { text };
    text.trim().chars().take(600).collect()
}

/// Ejecuta Git y devuelve su salida sin modificar, o el motivo del fallo.
pub(crate) fn bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = command(dir).args(args).output().map_err(|e| format!("No se pudo ejecutar Git: {e}"))?;
    if out.status.success() { Ok(out.stdout) } else { Err(failure(&out)) }
}

pub(crate) fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    bytes(dir, args).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Carpeta dentro de un repositorio: rama actual, commit base y si hay cambios sin guardar.
pub(crate) struct Repo {
    /// Ruta de la carpeta dentro del repositorio ("" si es la raíz).
    pub prefix: String,
    pub head: String,
    pub dirty: bool,
}

/// Ruta de la carpeta dentro de su repositorio ("" si es la raíz).
pub(crate) fn prefix(dir: &Path) -> Result<String, String> {
    run(dir, &["rev-parse", "--show-prefix"]).map(|p| p.trim().to_string()).map_err(|_| "La carpeta del proyecto no usa Git".to_string())
}

pub(crate) fn repo(dir: &Path) -> Result<Repo, String> {
    let prefix = prefix(dir)?;
    let head = run(dir, &["rev-parse", "--verify", "HEAD"]).map_err(|_| "El repositorio todavía no tiene ningún commit".to_string())?;
    let dirty = !run(dir, &["status", "--porcelain"])?.trim().is_empty();
    Ok(Repo { prefix, head: head.trim().to_string(), dirty })
}

/// Crea una copia de trabajo en `.rodrios/worktrees/<nombre>` con su propia rama.
/// Devuelve la raíz de la copia, la carpeta equivalente a la del proyecto y la rama.
pub(crate) fn add_worktree(project: &Path, info: &Repo, name: &str) -> Result<(PathBuf, PathBuf, String), String> {
    let root = project.join(".rodrios").join("worktrees").join(name);
    let branch = format!("rodrios/{name}");
    let target = root.to_string_lossy().into_owned();
    run(project, &["worktree", "add", "-q", "-b", &branch, &target, &info.head])?;
    let cwd = if info.prefix.is_empty() { root.clone() } else { root.join(info.prefix.trim_end_matches('/')) };
    std::fs::create_dir_all(&cwd).map_err(|e| e.to_string())?;
    Ok((root, cwd, branch))
}

/// Deja todo lo que haya en la copia guardado en su rama. Usa órdenes internas de Git para no
/// depender de la configuración de autor: es una foto temporal, no un commit del usuario.
pub(crate) fn snapshot(worktree: &Path, message: &str) -> Result<(), String> {
    run(worktree, &["add", "-A"])?;
    let tree = run(worktree, &["write-tree"])?;
    let head = run(worktree, &["rev-parse", "HEAD"])?;
    if run(worktree, &["rev-parse", "HEAD^{tree}"])?.trim() == tree.trim() {
        return Ok(());
    }
    let out = command(worktree)
        .args(["commit-tree", tree.trim(), "-p", head.trim(), "-m", message])
        .envs([("GIT_AUTHOR_NAME", "RodriOS"), ("GIT_AUTHOR_EMAIL", "rodrios@localhost"), ("GIT_COMMITTER_NAME", "RodriOS"), ("GIT_COMMITTER_EMAIL", "rodrios@localhost")])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(failure(&out));
    }
    run(worktree, &["update-ref", "HEAD", String::from_utf8_lossy(&out.stdout).trim()]).map(|_| ())
}

/// Quita la copia de trabajo. La rama se conserva, así que lo guardado no se pierde.
pub(crate) fn remove_worktree(project: &Path, worktree: &Path) -> Result<(), String> {
    if !worktree.exists() {
        return run(project, &["worktree", "prune"]).map(|_| ());
    }
    snapshot(worktree, "RodriOS: estado final antes de quitar la copia")?;
    run(project, &["worktree", "remove", "--force", &worktree.to_string_lossy()]).map(|_| ())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Repositorio de prueba con un archivo ya guardado en un commit.
    pub(crate) fn sample(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rodrios-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        for args in [&["init", "-q"][..], &["config", "user.name", "Prueba"], &["config", "user.email", "prueba@localhost"], &["config", "core.autocrlf", "false"]] {
            run(&dir, args).unwrap();
        }
        std::fs::write(dir.join("a.txt"), "uno\ndos\ntres\ncuatro\ncinco\n").unwrap();
        std::fs::create_dir_all(dir.join(".rodrios")).unwrap();
        std::fs::write(dir.join(".rodrios").join(".gitignore"), "*\n").unwrap();
        run(&dir, &["add", "-A"]).unwrap();
        run(&dir, &["commit", "-q", "-m", "inicio"]).unwrap();
        dir
    }

    #[test]
    fn worktree_keeps_work_in_its_branch() {
        let dir = sample("wt");
        let info = repo(&dir).unwrap();
        assert!(!info.dirty);
        let (root, cwd, branch) = add_worktree(&dir, &info, "agente-1-prueba").unwrap();
        std::fs::write(cwd.join("nuevo.txt"), "hola").unwrap();
        assert!(!repo(&dir).unwrap().dirty, "el directorio principal no debe verse afectado");
        snapshot(&root, "foto").unwrap();
        assert_eq!(run(&dir, &["show", &format!("{branch}:nuevo.txt")]).unwrap(), "hola");
        remove_worktree(&dir, &root).unwrap();
        assert!(!root.exists());
        assert!(run(&dir, &["rev-parse", "--verify", &branch]).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }
}
