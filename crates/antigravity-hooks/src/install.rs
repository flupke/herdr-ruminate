use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use eyre::WrapErr as _;
use serde_json::{Value, json};

const AGY: &str = "agy";

const PLUGIN: &str = "herdr-progressive-reviewer";

fn agy_on_path() -> bool {
    std::env::var_os("PATH").is_some_and(|path| finds(&path, AGY))
}

fn finds(path: &OsStr, program: &str) -> bool {
    std::env::split_paths(path).any(|directory| {
        fs::metadata(directory.join(program))
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    })
}

fn plugin_dir(home: &Path) -> PathBuf {
    home.join(".gemini/config/plugins").join(PLUGIN)
}

pub fn is_installed(home: &Path) -> bool {
    if !plugin_dir(home).join("hooks.json").is_file() {
        return false;
    }
    let config = home.join(".gemini/config/config.json");
    let disabled = fs::read_to_string(config)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| {
            value
                .pointer(&format!("/plugins/{PLUGIN}/enabled"))
                .and_then(Value::as_bool)
        })
        .is_some_and(|enabled| !enabled);
    !disabled
}

pub fn install(control: &Path) -> eyre::Result<()> {
    if !agy_on_path() {
        eprintln!("Antigravity CLI: no `{AGY}` on PATH, skipped the plugin {PLUGIN}");
        return Ok(());
    }
    let home = home_dir()?;
    install_in(&home, control)?;
    eprintln!(
        "Antigravity CLI: installed plugin {PLUGIN} in {}",
        plugin_dir(&home).display()
    );
    Ok(())
}

pub fn uninstall() -> eyre::Result<()> {
    let home = home_dir()?;
    uninstall_in(&home)
}

fn home_dir() -> eyre::Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| eyre::eyre!("HOME is not set"))
}

fn install_in(home: &Path, control: &Path) -> eyre::Result<()> {
    let directory = plugin_dir(home);
    fs::create_dir_all(&directory)
        .wrap_err_with(|| format!("cannot create {}", directory.display()))?;
    let manifest = serde_json::to_string_pretty(&json!({"name": PLUGIN}))?;
    write_atomic(&directory.join("plugin.json"), &manifest)?;
    let command = hook_command(control);
    let handler = json!({"type": "command", "command": command});
    let hooks = serde_json::to_string_pretty(&json!({
        PLUGIN: {
            "SessionStart": [handler.clone()],
            "PreInvocation": [handler.clone()],
            "PreToolUse": [{"matcher": "*", "hooks": [handler.clone()]}],
            "Stop": [handler],
        }
    }))?;
    write_atomic(&directory.join("hooks.json"), &hooks)?;
    Ok(())
}

fn uninstall_in(home: &Path) -> eyre::Result<()> {
    match fs::remove_dir_all(plugin_dir(home)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn write_atomic(path: &Path, content: &str) -> eyre::Result<()> {
    let temp = path.with_extension(format!("new.{}", std::process::id()));
    fs::write(&temp, format!("{content}\n"))
        .wrap_err_with(|| format!("cannot write {}", temp.display()))?;
    fs::rename(&temp, path)
        .wrap_err_with(|| format!("cannot move {} into {}", temp.display(), path.display()))?;
    Ok(())
}

// Antigravity CLI runs command hooks through `sh -c <command>`.
fn hook_command(control: &Path) -> String {
    let control = control.to_string_lossy().replace('\'', r"'\''");
    format!("'{control}' {}", crate::SUBCOMMAND)
}

#[cfg(test)]
#[path = "install.tests.rs"]
mod tests;
