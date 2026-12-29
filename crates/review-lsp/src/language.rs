use std::path::{Path, PathBuf};

use crate::api::{FileChange, FileChangeKind};
use crate::blood_workspace;

const TYPESCRIPT_SERVER: &str = include_str!("typescript_server.sh");

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum LanguageServer {
    RustAnalyzer,
    Expert,
    TypeScript,
    Blood,
}

impl LanguageServer {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::TypeScript => "TypeScript language server",
            Self::Blood => "Blood language server",
            _ => self.command(),
        }
    }

    pub(super) fn command(self) -> &'static str {
        match self {
            Self::RustAnalyzer => "rust-analyzer",
            Self::Expert => "expert",
            Self::TypeScript => "/bin/sh",
            Self::Blood => "blood",
        }
    }

    pub(super) fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::RustAnalyzer => &[],
            Self::Expert => &["--stdio"],
            Self::TypeScript => &["-c", TYPESCRIPT_SERVER],
            Self::Blood => &["lsp"],
        }
    }

    pub(super) fn initialization_options(self) -> Option<serde_json::Value> {
        (self == Self::TypeScript).then(|| {
            // TypeScript's syntax server can return import aliases before the project loads.
            serde_json::json!({ "tsserver": { "useSyntaxServer": "never" } })
        })
    }

    // Expert reindexes a file only when an open document changes; it reads the others again
    // when it restarts.
    pub(super) fn misses_disk_change(self, path: &Path) -> bool {
        self == Self::Expert
            && path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| matches!(extension, "ex" | "exs"))
    }

    // Blood watches no files; it reads the closed ones again when an open document is saved.
    // A deleted path without an extension may be a folder of Blood files.
    pub(super) fn needs_save_to_see(self, change: &FileChange) -> bool {
        self == Self::Blood
            && (Language::for_path(&change.path).is_some_and(|language| language.server == self)
                || change.kind == FileChangeKind::Deleted && change.path.extension().is_none())
    }

    fn root_markers(self) -> &'static [&'static str] {
        match self {
            Self::RustAnalyzer => &["Cargo.toml"],
            Self::Expert => &["mix.exs"],
            Self::TypeScript => &["tsconfig.json", "jsconfig.json", "package.json"],
            Self::Blood => &[blood_workspace::MANIFEST],
        }
    }
}

pub(super) struct Language {
    pub(super) id: &'static str,
    pub(super) server: LanguageServer,
}

impl Language {
    pub(super) fn for_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        let (id, server) = match extension.as_str() {
            "rs" => ("rust", LanguageServer::RustAnalyzer),
            "ex" | "exs" => ("elixir", LanguageServer::Expert),
            "eex" => ("eelixir", LanguageServer::Expert),
            "heex" => ("heex", LanguageServer::Expert),
            "ts" | "mts" | "cts" => ("typescript", LanguageServer::TypeScript),
            "tsx" => ("typescriptreact", LanguageServer::TypeScript),
            "js" | "mjs" | "cjs" => ("javascript", LanguageServer::TypeScript),
            "jsx" => ("javascriptreact", LanguageServer::TypeScript),
            "blood" => ("blood", LanguageServer::Blood),
            _ => return None,
        };
        Some(Self { id, server })
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Project {
    pub(super) server: LanguageServer,
    pub(super) root: PathBuf,
}

impl Project {
    pub(super) fn for_document(repository: &Path, path: &Path) -> Option<Self> {
        let server = Language::for_path(path)?.server;
        let folders = path
            .parent()?
            .ancestors()
            .take_while(|ancestor| ancestor.starts_with(repository));
        if server == LanguageServer::Blood
            && let Some(root) = blood_workspace::package_root(folders.clone())
        {
            return Some(Self {
                server,
                root: root.to_owned(),
            });
        }
        let root = folders
            .filter(|ancestor| {
                server
                    .root_markers()
                    .iter()
                    .any(|marker| ancestor.join(marker).is_file())
            })
            .last()
            .unwrap_or(repository)
            .to_owned();
        Some(Self { server, root })
    }
}

#[cfg(test)]
#[path = "language.tests.rs"]
mod tests;
