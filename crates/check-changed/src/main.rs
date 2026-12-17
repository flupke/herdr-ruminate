mod lock;
mod plan;
mod workspace;

use std::collections::BTreeSet;
use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::Parser;
use eyre::{Context, Result};

use plan::Changes;
use workspace::Workspace;

const DEFAULT_BASE: &str = "@-";
const DEFAULT_TO: &str = "@";

#[derive(Parser)]
#[command(about, args_override_self = true)]
struct Options {
    #[arg(long, default_value = DEFAULT_BASE, value_name = "REVISION", help = "Compare against this jj revision")]
    base: String,
    #[arg(long, default_value = DEFAULT_TO, value_name = "REVISION", help = "Plan checks up to this jj revision (requires --dry-run for revisions other than @)")]
    to: String,
    #[arg(long, help = "List checks without running them")]
    dry_run: bool,
    #[arg(long, help = "Check that every tracked file maps to a check")]
    check_map: bool,
}

fn main() -> Result<ExitCode> {
    let options = Options::parse();
    if options.to != DEFAULT_TO && !options.dry_run {
        eyre::bail!("--to plans for another revision than the working copy: add --dry-run");
    }
    let root = repository_root()?;
    let workspace = Workspace::read(&root)?;
    if options.check_map {
        check_map(&root, &workspace)
    } else {
        run(&root, &workspace, &options)
    }
}

fn check_map(root: &Path, workspace: &Workspace) -> Result<ExitCode> {
    let tracked = lines(&jj(root, &["file", "list"])?);
    let unmapped = workspace.unmapped(&tracked);
    if unmapped.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    eprintln!(
        "These files are in no check's map: add them to a table in \
         crates/check-changed/src/plan.rs, or put them in a crate.",
    );
    for path in unmapped {
        eprintln!("  {path}");
    }
    Ok(ExitCode::FAILURE)
}

fn run(root: &Path, workspace: &Workspace, options: &Options) -> Result<ExitCode> {
    let changes = changes(root, &options.base, &options.to)?;
    if changes.paths.is_empty() {
        eprintln!(
            "check-changed: no file changed from {} to {}: run it with the change to check as \
             the working copy (`jj edit`), or set CHECK_BASE",
            options.base, options.to
        );
        return Ok(ExitCode::FAILURE);
    }
    let plan = workspace.plan(&changes);
    for reason in &plan.reasons {
        println!("check-changed: {reason}");
    }
    let make = env::var("MAKE").unwrap_or_else(|_| "make".into());
    for check in &plan.checks {
        let arguments = check.make_arguments();
        println!("check-changed: make {}", arguments.join(" "));
        if options.dry_run {
            continue;
        }
        let status = Command::new(&make)
            .args(&arguments)
            .current_dir(root)
            .status()
            .context("run make")?;
        if !status.success() {
            return Ok(ExitCode::FAILURE);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn changes(root: &Path, base: &str, to: &str) -> Result<Changes> {
    let summary = jj(root, &["diff", "--summary", "--from", base, "--to", to])?;
    let paths: Vec<String> = summary.lines().flat_map(summary_paths).collect();
    let locked = if paths.iter().any(|path| path == "Cargo.lock") {
        let lock = |revision| jj(root, &["file", "show", "-r", revision, "Cargo.lock"]).ok();
        lock(base)
            .zip(lock(to))
            .and_then(|(before, after)| lock::changed_packages(&before, &after))
    } else {
        Some(BTreeSet::new())
    };
    Ok(Changes { paths, locked })
}

fn summary_paths(line: &str) -> Vec<String> {
    let Some((_, path)) = line.split_once(' ') else {
        return Vec::new();
    };
    if let (Some(open), Some(close)) = (path.find('{'), path.find('}')) {
        let (prefix, suffix) = (&path[..open], &path[close + 1..]);
        if let Some((old, new)) = path[open + 1..close].split_once(" => ") {
            return [old, new]
                .iter()
                .map(|middle| format!("{prefix}{middle}{suffix}").replace("//", "/"))
                .collect();
        }
    }
    match path.split_once(" => ") {
        Some((old, new)) => vec![old.to_owned(), new.to_owned()],
        None => vec![path.to_owned()],
    }
}

fn repository_root() -> Result<PathBuf> {
    Ok(PathBuf::from(
        jj(&env::current_dir()?, &["workspace", "root"])?.trim(),
    ))
}

fn jj(directory: &Path, arguments: &[&str]) -> Result<String> {
    let output = Command::new("jj")
        .args(arguments)
        .current_dir(directory)
        .output()
        .context("run jj")?;
    eyre::ensure!(
        output.status.success(),
        "jj {} failed: {}",
        arguments.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

#[cfg(test)]
#[path = "main.tests.rs"]
mod tests;
