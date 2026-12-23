use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) type StateObserver = Arc<dyn Fn(Result<(), String>) + Send + Sync>;

pub(super) enum StateRequest {
    Rounds(PathBuf, StateObserver),
    File(PathBuf, StateObserver),
}

#[derive(Default)]
pub(super) struct StateWatch {
    rounds: Option<RecommendedWatcher>,
    files: Vec<RecommendedWatcher>,
}

impl StateWatch {
    pub(super) fn watch(&mut self, request: StateRequest) {
        match request {
            StateRequest::Rounds(path, changed) => self.watch_rounds(&path, &changed),
            StateRequest::File(file, changed) => self.watch_file(&file, &changed),
        }
    }

    fn watch_rounds(&mut self, path: &Path, changed: &StateObserver) {
        self.rounds = Self::start(path, RecursiveMode::Recursive, changes_a_round, changed);
    }

    fn watch_file(&mut self, file: &Path, changed: &StateObserver) {
        let Some(directory) = file.parent() else {
            changed(Err(format!("{} has no directory", file.display())));
            return;
        };
        let file = file.to_owned();
        let watcher = Self::start(
            directory,
            RecursiveMode::NonRecursive,
            move |event| changes_the_file(event, &file),
            changed,
        );
        self.files.extend(watcher);
    }

    fn start(
        path: &Path,
        mode: RecursiveMode,
        relevant: impl Fn(&notify::Event) -> bool + Send + 'static,
        changed: &StateObserver,
    ) -> Option<RecommendedWatcher> {
        Self::try_start(path, mode, relevant, changed.clone())
            .inspect_err(|error| changed(Err(error.to_string())))
            .ok()
    }

    fn try_start(
        path: &Path,
        mode: RecursiveMode,
        relevant: impl Fn(&notify::Event) -> bool + Send + 'static,
        changed: StateObserver,
    ) -> notify::Result<RecommendedWatcher> {
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<notify::Event>| match event {
                Ok(event) if relevant(&event) => changed(Ok(())),
                Ok(_) => {}
                Err(error) => changed(Err(error.to_string())),
            },
            notify::Config::default(),
        )?;
        watcher.watch(path, mode)?;
        Ok(watcher)
    }
}

fn changes_the_file(event: &notify::Event, file: &Path) -> bool {
    !matches!(event.kind, notify::EventKind::Access(_))
        && event.paths.iter().any(|path| path == file)
}

fn changes_a_round(event: &notify::Event) -> bool {
    !matches!(event.kind, notify::EventKind::Access(_))
        && event.paths.iter().any(|path| {
            (path.extension().is_some_and(|ext| ext == "json")
                || matches!(
                    event.kind,
                    notify::EventKind::Create(notify::event::CreateKind::Folder)
                ))
                && ![b".view.json".as_slice(), b".forks.json"]
                    .iter()
                    .any(|suffix| path.as_os_str().as_encoded_bytes().ends_with(suffix))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc};

    #[test]
    fn an_atomic_domain_update_notifies() {
        let root = tempfile::tempdir().unwrap();
        let (sent, received) = mpsc::channel();
        let observer: StateObserver = Arc::new(move |event| {
            let _ = sent.send(event);
        });
        let _watcher = StateWatch::try_start(
            root.path(),
            RecursiveMode::Recursive,
            changes_a_round,
            observer,
        )
        .unwrap();
        fs::write(root.path().join("round.json.new"), b"{}").unwrap();
        fs::rename(
            root.path().join("round.json.new"),
            root.path().join("round.json"),
        )
        .unwrap();
        received
            .recv_timeout(review_test_support::GUARD)
            .unwrap()
            .unwrap();
    }

    fn renamed(root: &Path, from: &str, to: &str) -> [notify::Event; 2] {
        use notify::event::{ModifyKind, RenameMode};
        let event = |mode, name: &str| {
            notify::Event::new(notify::EventKind::Modify(ModifyKind::Name(mode)))
                .add_path(root.join(name))
        };
        [event(RenameMode::From, from), event(RenameMode::To, to)]
    }

    #[test]
    fn domain_records_change_a_round_but_editor_autosaves_and_forks_do_not() {
        let root = Path::new("/state");
        assert!(
            renamed(root, "round.json.new", "round.json")
                .iter()
                .any(changes_a_round)
        );
        assert!(
            renamed(root, "round.references.json.new", "round.references.json")
                .iter()
                .any(changes_a_round),
            "the list of past rounds reads the change references"
        );
        for record in ["round.view.json", "round.forks.json"] {
            assert!(
                !renamed(root, &format!("{record}.new"), record)
                    .iter()
                    .any(changes_a_round),
                "{record}"
            );
        }
        let read = notify::Event::new(notify::EventKind::Access(notify::event::AccessKind::Any))
            .add_path(root.join("round.json"));
        assert!(!changes_a_round(&read));
        let folder =
            notify::Event::new(notify::EventKind::Create(notify::event::CreateKind::Folder))
                .add_path(root.join("review"));
        assert!(changes_a_round(&folder));
    }
    #[test]
    fn a_watched_file_notifies_when_it_is_replaced() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("settings.json");
        let (sent, received) = mpsc::channel();
        let observer: StateObserver = Arc::new(move |event| {
            let _ = sent.send(event);
        });
        let mut watch = StateWatch::default();
        watch.watch_file(&file, &observer);
        fs::write(root.path().join("settings.json.new"), b"{}").unwrap();
        fs::rename(root.path().join("settings.json.new"), &file).unwrap();
        received
            .recv_timeout(review_test_support::GUARD)
            .unwrap()
            .unwrap();
    }

    #[test]
    fn only_a_change_of_the_watched_file_changes_it() {
        let root = Path::new("/state");
        let file = root.join("settings.json");
        assert!(
            renamed(root, "settings.json.new", "settings.json")
                .iter()
                .any(|event| changes_the_file(event, &file))
        );
        assert!(
            !renamed(root, "round.json.new", "round.json")
                .iter()
                .any(|event| changes_the_file(event, &file))
        );
        let read = notify::Event::new(notify::EventKind::Access(notify::event::AccessKind::Any))
            .add_path(file.clone());
        assert!(!changes_the_file(&read, &file));
    }
}
