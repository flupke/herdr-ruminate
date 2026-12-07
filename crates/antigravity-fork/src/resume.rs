use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_fork::ProcessStamp;
use agent_hooks::{AgentHooks, Expectation, Heard, HookedSession};
use herdr_client::protocol::{Agent, AgentHost, PaneId, SessionReport};
use review_run_ahead::{RunAheadLog, SwitchFailure, resume_block};

const HERDR_ANTIGRAVITY: &str = "herdr:antigravity";

pub(crate) struct Resume<'a> {
    pub(crate) host: &'a dyn AgentHost,
    pub(crate) pane: &'a PaneId,
    pub(crate) hooks: Option<&'a AgentHooks>,
    pub(crate) session: &'a str,
    pub(crate) limit: Duration,
    pub(crate) poll: Duration,
    pub(crate) log: &'a RunAheadLog,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LogOutcome {
    Pending,
    Switched,
    NotFound,
}

impl Resume<'_> {
    pub(crate) fn run(self) -> Result<Agent, SwitchFailure> {
        let hooks = self.hooks.ok_or_else(|| {
            SwitchFailure::untyped("the reviewer does not listen to the agent's hooks")
        })?;
        let agent = self
            .host
            .get_agent(self.pane)
            .map_err(|error| SwitchFailure::untyped(error.to_string()))?
            .ok_or_else(|| SwitchFailure::untyped("the agent's pane is gone"))?;
        if !agent.agent_status.waits_for_prompt() {
            return Err(SwitchFailure::untyped("the agent in the pane is working"));
        }
        let Some(hooked) = hooks.hooked(self.host, &agent) else {
            return Err(SwitchFailure::untyped(
                "the agent in the pane runs without the reviewer's Antigravity CLI plugin",
            ));
        };
        let pane_info =
            crate::host::pane_antigravity(self.host, self.pane).map_err(SwitchFailure::untyped)?;
        let log_file = pane_info.log_file.ok_or_else(|| {
            SwitchFailure::untyped("the Antigravity CLI process has no readable log file")
        })?;
        let offset = fs::metadata(&log_file).map_or(0, |meta| meta.len());
        let command = format!("/resume {}", self.session);
        let expectation = hooks.expect_resume(&hooked, self.session, &resume_block(&command));
        self.host
            .submit_prompt(self.pane, &command)
            .map_err(|error| SwitchFailure::untyped(error.to_string()))?;
        self.wait_for_resume(&log_file, offset, &expectation, &command)?;
        drop(expectation);
        hooks.name_session(self.pane, self.session);
        let _ = hooks.record_pane_session(
            self.pane,
            &HookedSession {
                session: self.session.to_owned(),
                process: ProcessStamp::read(pane_info.pid),
            },
        );
        if agent.agent_session.is_some() {
            self.report_to_host();
        }
        Ok(self
            .host
            .get_agent(self.pane)
            .ok()
            .flatten()
            .unwrap_or(agent))
    }

    fn wait_for_resume(
        &self,
        log_file: &Path,
        mut offset: u64,
        expectation: &Expectation,
        command: &str,
    ) -> Result<(), SwitchFailure> {
        let deadline = Instant::now() + self.limit;
        let mut remainder = String::new();
        loop {
            if let Some(Heard::Blocked { prompt }) = expectation.wait(Duration::ZERO) {
                return Err(SwitchFailure::blocked(&prompt, command));
            }
            match scan_log_delta(log_file, &mut offset, &mut remainder, self.session) {
                LogOutcome::Switched => return Ok(()),
                LogOutcome::NotFound => {
                    return Err(SwitchFailure {
                        error: format!("Antigravity CLI did not find the session {}", self.session),
                        typed: true,
                    });
                }
                LogOutcome::Pending => {}
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(SwitchFailure {
                    error: format!(
                        "Antigravity CLI did not report the agent on the session {} within {} s",
                        self.session,
                        self.limit.as_secs_f64()
                    ),
                    typed: true,
                });
            }
            if let Some(Heard::Blocked { prompt }) = expectation.wait(left.min(self.poll)) {
                return Err(SwitchFailure::blocked(&prompt, command));
            }
        }
    }

    fn report_to_host(&self) {
        let seq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |now| u64::try_from(now.as_nanos()).unwrap_or(u64::MAX));
        let reported = self.host.report_agent_session(
            self.pane,
            &SessionReport {
                source: HERDR_ANTIGRAVITY,
                agent: "antigravity",
                seq,
                session: self.session,
                start: "resume",
            },
        );
        if let Err(error) = reported {
            self.log.write(&format!(
                "the host was not told that the agent of {} runs the session {}: {error}",
                self.pane.0, self.session
            ));
        }
    }
}

fn scan_log_delta(
    log_file: &Path,
    offset: &mut u64,
    remainder: &mut String,
    session: &str,
) -> LogOutcome {
    let Ok(mut file) = File::open(log_file) else {
        return LogOutcome::Pending;
    };
    if file.seek(SeekFrom::Start(*offset)).is_err() {
        return LogOutcome::Pending;
    }
    let mut chunk = String::new();
    let Ok(read) = file.read_to_string(&mut chunk) else {
        return LogOutcome::Pending;
    };
    if read == 0 {
        return LogOutcome::Pending;
    }
    *offset += u64::try_from(read).unwrap_or(0);
    remainder.push_str(&chunk);
    let complete_end = remainder.rfind('\n').map_or(0, |index| index + 1);
    let complete = remainder[..complete_end].to_owned();
    remainder.drain(..complete_end);
    classify_lines(&complete, session)
}

fn classify_lines(text: &str, session: &str) -> LogOutcome {
    let started = format!("Starting conversation update stream for {session}");
    let missing = format!("conversation {session} not found");
    let mut outcome = LogOutcome::Pending;
    for line in text.lines() {
        if line.contains(&started) {
            outcome = LogOutcome::Switched;
        } else if line.contains(&missing) {
            outcome = LogOutcome::NotFound;
        }
    }
    outcome
}

#[cfg(test)]
#[path = "resume.tests.rs"]
mod tests;
