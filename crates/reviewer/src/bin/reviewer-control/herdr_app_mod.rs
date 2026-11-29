use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::Path;

use super::help;

const DELIMITER: &str = "__HERDR_PROGRESSIVE_REVIEWER_EOF__";

struct EmbeddedFile {
    path: &'static str,
    content: &'static str,
    executable: bool,
}

const FILES: &[EmbeddedFile] = &[
    EmbeddedFile {
        path: "herdr-app-mod/common.js",
        content: include_str!("../../../../../herdr-app-mod/common.js"),
        executable: false,
    },
    EmbeddedFile {
        path: "herdr-app-mod/launcher/main.js",
        content: include_str!("../../../../../herdr-app-mod/launcher/main.js"),
        executable: false,
    },
    EmbeddedFile {
        path: "herdr-app-mod/launcher/mod.json",
        content: include_str!("../../../../../herdr-app-mod/launcher/mod.json"),
        executable: false,
    },
    EmbeddedFile {
        path: "herdr-app-mod/explore-page/main.js",
        content: include_str!("../../../../../herdr-app-mod/explore-page/main.js"),
        executable: false,
    },
    EmbeddedFile {
        path: "herdr-app-mod/explore-page/mod.json",
        content: include_str!("../../../../../herdr-app-mod/explore-page/mod.json"),
        executable: false,
    },
    EmbeddedFile {
        path: "herdr-app-mod/explore-page/open-page.sh",
        content: include_str!("../../../../../herdr-app-mod/explore-page/open-page.sh"),
        executable: true,
    },
    EmbeddedFile {
        path: "scripts/herdr-app-mod",
        content: include_str!("../../../../../scripts/herdr-app-mod"),
        executable: true,
    },
];

pub(super) fn run(args: &[String]) -> eyre::Result<()> {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print!("{}", help::HERDR_APP_MOD);
        return Ok(());
    }
    match args {
        [subcommand] if subcommand == "script" => write_script(&mut io::stdout().lock()),
        _ => Err(eyre::eyre!("usage: reviewer-control herdr-app-mod script")),
    }
}

fn write_script(out: &mut impl Write) -> eyre::Result<()> {
    writeln!(out, "#!/usr/bin/env bash")?;
    writeln!(out, "set -euo pipefail")?;
    writeln!(out, "tmp=\"$(mktemp -d)\"")?;
    writeln!(out, "trap 'rm -rf \"$tmp\"' EXIT")?;
    let dirs: BTreeSet<&str> = FILES
        .iter()
        .filter_map(|file| Path::new(file.path).parent()?.to_str())
        .filter(|dir| !dir.is_empty())
        .collect();
    if !dirs.is_empty() {
        write!(out, "mkdir -p")?;
        for dir in dirs {
            write!(out, " \"$tmp/{dir}\"")?;
        }
        writeln!(out)?;
    }
    for file in FILES {
        write_embedded_file(out, file)?;
    }
    writeln!(
        out,
        "bash \"$tmp/scripts/herdr-app-mod\" \"${{1:-install}}\""
    )?;
    Ok(())
}

fn write_embedded_file(out: &mut impl Write, file: &EmbeddedFile) -> eyre::Result<()> {
    if file.content.lines().any(|line| line == DELIMITER) {
        eyre::bail!("embedded file {} contains heredoc delimiter", file.path);
    }
    writeln!(out, "cat <<'{DELIMITER}' >\"$tmp/{}\"", file.path)?;
    out.write_all(file.content.as_bytes())?;
    if !file.content.ends_with('\n') {
        writeln!(out)?;
    }
    writeln!(out, "{DELIMITER}")?;
    if file.executable {
        writeln!(out, "chmod +x \"$tmp/{}\"", file.path)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "herdr_app_mod.tests.rs"]
mod tests;
