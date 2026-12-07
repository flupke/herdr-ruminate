use std::path::{Path, PathBuf};

use agent_fork::ProcessStamp;
use review_run_ahead::{ForkRecord, HostFields};
use serde_json::json;

use super::{brain, command, fork, home, owns, process, program};

#[test]
fn the_host_reads_a_saved_fork_record_from_an_earlier_version() {
    let saved = json!({
        "question": "cache-eviction",
        "version": 1,
        "choice": "keep",
        "session": "fork-session",
        "antigravity_brain": "/home/u/.gemini/antigravity-cli/brain",
        "antigravity_home": "/home/u",
        "antigravity_program": "/usr/bin/agy",
        "antigravity_process": {"pid": 42, "started": 99},
        "reviewer": {"pid": 1, "started": 2},
        "taken_at_ms": 5,
    });

    let record: ForkRecord = serde_json::from_value(saved).unwrap();

    assert!(owns(&record.host));
    assert!(!owns(&HostFields::default()));
    assert_eq!(
        brain(&record.host),
        Some(PathBuf::from("/home/u/.gemini/antigravity-cli/brain"))
    );
    assert_eq!(home(&record.host), Some(PathBuf::from("/home/u")));
    assert_eq!(program(&record.host), Some(PathBuf::from("/usr/bin/agy")));
    assert_eq!(
        process(&record.host),
        Some(ProcessStamp {
            pid: 42,
            started: 99,
        })
    );
    assert_eq!(command(&record.host), None);
}

#[test]
fn persisted_fork_fields_never_serialize_process_environment() {
    let fields = fork(
        Path::new("/home/u/.gemini/antigravity-cli/brain"),
        Path::new("/home/u"),
        Path::new("/usr/bin/agy"),
        ProcessStamp {
            pid: 42,
            started: 99,
        },
    );
    let serialized = serde_json::to_value(&fields).unwrap();

    assert_eq!(
        serialized,
        json!({
            "antigravity_brain": "/home/u/.gemini/antigravity-cli/brain",
            "antigravity_home": "/home/u",
            "antigravity_program": "/usr/bin/agy",
            "antigravity_process": {"pid": 42, "started": 99},
        })
    );
}
