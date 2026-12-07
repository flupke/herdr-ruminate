use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use agent_fork::{Launcher, Wrapper, stop_recorded};
use agent_hooks::AgentHooks;
use herdr_client::protocol::{Agent, AgentHost, PaneId, PaneProcess};
use review_run_ahead::{
    ForkEnd, ForkHost, ForkPoint, ForkStart, ForkTrace, ForkWaits, HostFields, OwnedFork,
    PaneWatch, RunAheadLog, StatusReport, SwitchFailure, SwitchTo,
};

use crate::acp::{AcpSession, TurnWait};
use crate::fields;
use crate::pane::PaneAntigravity;
use crate::resume::Resume;
use crate::transcripts::Transcripts;

const ANTIGRAVITY: &str = "antigravity";

struct LiveFork {
    acp: Arc<AcpSession>,
    turn: Option<Arc<TurnWait>>,
}

pub struct AntigravityForks {
    host: Arc<dyn AgentHost>,
    launcher: Launcher,
    log: RunAheadLog,
    waits: ForkWaits,
    hooks: Option<Arc<AgentHooks>>,
    live: Mutex<HashMap<String, LiveFork>>,
    threads: Mutex<Vec<thread::JoinHandle<()>>>,
}

impl AntigravityForks {
    pub fn new(
        host: Arc<dyn AgentHost>,
        wrapper: Wrapper,
        log: RunAheadLog,
        waits: ForkWaits,
        hooks: Option<Arc<AgentHooks>>,
    ) -> Self {
        Self {
            host,
            launcher: Launcher::start(wrapper),
            log,
            waits,
            hooks,
            live: Mutex::default(),
            threads: Mutex::default(),
        }
    }

    fn live(&self) -> MutexGuard<'_, HashMap<String, LiveFork>> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn in_background(&self, work: impl FnOnce() + Send + 'static) {
        let mut threads = self.threads.lock().unwrap_or_else(PoisonError::into_inner);
        threads.retain(|thread| !thread.is_finished());
        threads.push(thread::spawn(work));
    }

    fn apply_model(
        &self,
        acp: &AcpSession,
        forked: &crate::acp::ForkedSession,
        wanted: Option<&str>,
    ) -> Result<(), String> {
        let Some(model) = wanted else {
            return Ok(());
        };
        if forked.current_model.as_deref() == Some(model) {
            return Ok(());
        }
        if !forked.available_models.is_empty()
            && !forked.available_models.iter().any(|item| item == model)
        {
            self.log(&format!(
                "the fork {} kept ACP's model because {model} is not advertised by `agy acp`",
                forked.session_id
            ));
            return Ok(());
        }
        acp.set_model(&forked.session_id, model)
    }

    fn forkable<'a>(&'a self, agent: &'a Agent) -> Result<(&'a AgentHooks, String), String> {
        if !cfg!(target_os = "linux") {
            return Err("run-ahead forks only on Linux".into());
        }
        if !runs_antigravity(agent) {
            return Err(format!(
                "run-ahead forks Antigravity CLI, and the agent's pane runs {}",
                agent
                    .agent
                    .as_deref()
                    .unwrap_or("an agent Herdr does not name")
            ));
        }
        let hooks = self
            .hooks
            .as_deref()
            .ok_or("the reviewer hears no agent's hooks: its log says why")?;
        let session = self
            .session(agent)
            .ok_or("Herdr reports no session for the Antigravity CLI agent")?;
        Ok((hooks, session))
    }
}

impl Drop for AntigravityForks {
    fn drop(&mut self) {
        let live: Vec<(String, LiveFork)> = self.live().drain().collect();
        for (session, fork) in live {
            fork.acp.cancel(&session);
            fork.acp.close_and_stop(Some(&session));
        }
        let threads =
            std::mem::take(&mut *self.threads.lock().unwrap_or_else(PoisonError::into_inner));
        for thread in threads {
            let _ = thread.join();
        }
    }
}

pub(crate) fn pane_antigravity(
    host: &dyn AgentHost,
    pane: &PaneId,
) -> Result<PaneAntigravity, String> {
    let pid = host
        .pane_process_info(pane)
        .map_err(|error| error.to_string())?
        .foreground_processes
        .iter()
        .find(|process| is_agy(process))
        .map(|process| process.pid)
        .ok_or("no Antigravity CLI process runs in the agent's pane")?;
    PaneAntigravity::read(pid)
}

fn runs_antigravity(agent: &Agent) -> bool {
    agent.agent.as_deref() == Some(ANTIGRAVITY)
}

fn is_agy(process: &PaneProcess) -> bool {
    process.name == "agy"
        || process
            .argv
            .as_ref()
            .and_then(|argv| argv.first())
            .is_some_and(|program| program.rsplit('/').next() == Some("agy"))
}

fn wait_for_turn_end(
    host: &dyn AgentHost,
    hooks: Option<&AgentHooks>,
    pane: &PaneId,
    wait: Duration,
) {
    let Some(agent) = host.get_agent(pane).ok().flatten().filter(runs_antigravity) else {
        return;
    };
    let session = agent
        .agent_session
        .map(|session| session.value)
        .or_else(|| hooks.and_then(|hooks| hooks.pane_session(host, pane)));
    let Some(session) = session else {
        return;
    };
    if let Ok(pane_info) = pane_antigravity(host, pane) {
        Transcripts::at(pane_info.brain).turn_end(&session, wait);
    }
}

fn clean_conversation(program: &Path, home: &Path, session: &str) -> Result<(), String> {
    let mut clean = Command::new(program);
    clean
        .args(["conversations", "clean", "--yes", session])
        .env_clear()
        .env("HOME", home);
    if let Some(path) = std::env::var_os("PATH") {
        clean.env("PATH", path);
    }
    let output = clean
        .output()
        .map_err(|error| format!("cannot run `agy conversations clean`: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "`agy conversations clean --yes {session}` failed ({}): {}",
            output.status,
            stderr.trim()
        ))
    }
}

fn stop_fork(live: Option<LiveFork>, session: &str, recorded: Option<agent_fork::ProcessStamp>) {
    match live {
        Some(fork) => {
            fork.acp.cancel(session);
            fork.acp.close_and_stop(Some(session));
        }
        None => {
            if let Some(process) = recorded {
                stop_recorded(process, "acp");
            }
        }
    }
}

fn wait_then_stop(
    live: Option<LiveFork>,
    session: &str,
    recorded: Option<agent_fork::ProcessStamp>,
    limit: Duration,
) {
    if let Some(fork) = live {
        if let Some(turn) = &fork.turn
            && !turn.wait(limit)
        {
            fork.acp.cancel(session);
            let _ = turn.wait(limit);
        }
        fork.acp.close_and_stop(Some(session));
    } else if let Some(process) = recorded {
        stop_recorded(process, "acp");
    }
}

fn check_pane_forkable(pane: &PaneAntigravity) -> Option<String> {
    if !antigravity_hooks::is_installed(&pane.home) {
        return Some(
            "the reviewer's Antigravity CLI plugin is not installed: run `make install`".into(),
        );
    }
    if pane.log_file.is_none() {
        return Some("the Antigravity CLI process has no readable log file".into());
    }
    None
}

impl ForkHost for AntigravityForks {
    fn watch(&self, pane: &PaneId, report: StatusReport) -> PaneWatch {
        let (host, hooks, watched, wait) = (
            Arc::clone(&self.host),
            self.hooks.clone(),
            pane.clone(),
            self.waits.transcript,
        );
        let report: StatusReport = Box::new(move |status| {
            if status.waits_for_prompt() {
                wait_for_turn_end(&*host, hooks.as_deref(), &watched, wait);
            }
            report(status);
        });
        PaneWatch::host(&self.host, pane, self.waits.resubscribe, report)
    }

    fn session(&self, agent: &Agent) -> Option<String> {
        agent
            .agent_session
            .as_ref()
            .map(|session| session.value.clone())
            .or_else(|| {
                self.hooks
                    .as_ref()
                    .and_then(|hooks| hooks.pane_session(&*self.host, &agent.pane_id))
            })
            .or_else(|| {
                self.hooks
                    .as_ref()
                    .and_then(|hooks| hooks.named_session(&agent.pane_id))
            })
    }

    fn unhooked(&self, agent: &Agent) -> Option<String> {
        self.forkable(agent)
            .is_ok_and(|(hooks, _)| hooks.hooked(&*self.host, agent).is_none())
            .then(|| {
                "the agent runs without the reviewer's Antigravity CLI plugin: restart it".into()
            })
    }

    fn can_move(&self, agent: &Agent) -> bool {
        self.forkable(agent)
            .is_ok_and(|(hooks, _)| hooks.hooked(&*self.host, agent).is_some())
    }

    fn unforkable(&self, agent: &Agent) -> Option<String> {
        if let Err(why) = self.forkable(agent) {
            return Some(why);
        }
        match pane_antigravity(&*self.host, &agent.pane_id) {
            Ok(pane) => check_pane_forkable(&pane),
            Err(why) => Some(why),
        }
    }

    fn point(&self, agent: &Agent) -> Result<ForkPoint, String> {
        let session = self.forkable(agent)?.1;
        let pane = pane_antigravity(&*self.host, &agent.pane_id)?;
        let transcripts = Transcripts::at(pane.brain);
        let last = transcripts
            .last_entry(&session)
            .ok_or_else(|| format!("the session {session} has no transcript"))?;
        if !last.ends_turn {
            self.log(&format!(
                "the transcript of {session} shows no end of the agent's turn: forking from its \
                 last entry"
            ));
        }
        Ok(ForkPoint {
            session,
            entry: last.entry,
            model: last.model.or(pane.model),
            host: fields::point(transcripts.root(), &pane.home, &pane.command),
        })
    }

    fn last_entry(&self, point: &ForkPoint) -> Option<String> {
        Transcripts::at(fields::brain(&point.host)?)
            .last_entry(&point.session)?
            .entry
    }

    fn create(&self, point: &ForkPoint) -> Result<OwnedFork, String> {
        let brain = fields::brain(&point.host).ok_or("the point names no Antigravity brain dir")?;
        let home = fields::home(&point.host).ok_or("the point names no Antigravity home dir")?;
        let command =
            fields::command(&point.host).ok_or("the point names no Antigravity CLI command")?;
        let hooks = self
            .hooks
            .as_ref()
            .ok_or("the reviewer hears no agent's hooks")?;
        let acp = Arc::new(AcpSession::spawn(
            &self.launcher,
            command.clone(),
            self.log.clone(),
        )?);
        let forked = acp
            .initialize()
            .and_then(|()| acp.fork(&point.session, &command.directory));
        let forked = match forked {
            Ok(forked) => forked,
            Err(error) => {
                acp.close_and_stop(None);
                return Err(error);
            }
        };
        let session = forked.session_id.clone();
        let prepared = hooks
            .root()
            .mark_antigravity_fork(&session)
            .map_err(|error| format!("the fork's guard could not be armed: {error}"))
            .and_then(|()| self.apply_model(&acp, &forked, point.model.as_deref()));
        if let Err(error) = prepared {
            acp.close_and_stop(Some(&session));
            let _ = hooks.root().unmark_antigravity_fork(&session);
            let _ = clean_conversation(&command.program, &home, &session);
            return Err(error);
        }
        let stamp = acp.stamp();
        self.live()
            .insert(session.clone(), LiveFork { acp, turn: None });
        Ok(OwnedFork {
            session,
            host: fields::fork(&brain, &home, &command.program, stamp),
        })
    }

    fn start(
        &self,
        start: ForkStart<'_>,
        prompt: String,
        ended: Box<dyn FnOnce(ForkEnd) + Send>,
    ) -> Result<HostFields, String> {
        let mut live = self.live();
        let fork = live
            .get_mut(start.fork.session)
            .ok_or("the fork's ACP server is gone")?;
        let turn = fork.acp.start_prompt(start.fork.session, prompt, ended);
        fork.turn = Some(turn);
        Ok(HostFields::default())
    }

    fn discard(&self, fork: ForkTrace<'_>, done: Box<dyn FnOnce() + Send>) {
        let live = self.live().remove(fork.session);
        let session = fork.session.to_owned();
        let recorded = fields::process(fork.host);
        let program = fields::program(fork.host);
        let home = fields::home(fork.host);
        let (hooks, log) = (self.hooks.clone(), self.log.clone());
        self.in_background(move || {
            stop_fork(live, &session, recorded);
            if let Some(hooks) = hooks {
                let _ = hooks.root().unmark_antigravity_fork(&session);
            }
            if let (Some(program), Some(home)) = (program, home)
                && let Err(error) = clean_conversation(&program, &home, &session)
            {
                log.write(&format!(
                    "the Antigravity fork {session} was not deleted: {error}"
                ));
            }
            done();
        });
    }

    fn switch(
        &self,
        switch: SwitchTo<'_>,
        done: Box<dyn FnOnce(Result<Agent, SwitchFailure>) + Send>,
    ) {
        let live = self.live().remove(switch.fork.session);
        let recorded = fields::process(switch.fork.host);
        let (host, pane, session) = (
            Arc::clone(&self.host),
            switch.pane.clone(),
            switch.fork.session.to_owned(),
        );
        let (waits, hooks, log) = (self.waits, self.hooks.clone(), self.log.clone());
        self.in_background(move || {
            wait_then_stop(live, &session, recorded, waits.answer);
            if let Some(hooks) = &hooks
                && let Err(error) = hooks.root().unmark_antigravity_fork(&session)
            {
                log.write(&format!(
                    "the fork {session}'s guard was not lifted: {error}"
                ));
            }
            let resume = Resume {
                host: &*host,
                pane: &pane,
                hooks: hooks.as_deref(),
                session: &session,
                limit: waits.resume,
                poll: waits.resume_poll,
                log: &log,
            };
            done(resume.run());
        });
    }

    fn resume(
        &self,
        pane: &PaneId,
        _from: ForkTrace<'_>,
        session: &str,
        done: Box<dyn FnOnce(Result<Agent, SwitchFailure>) + Send>,
    ) {
        let (host, pane, session) = (Arc::clone(&self.host), pane.clone(), session.to_owned());
        let (waits, hooks, log) = (self.waits, self.hooks.clone(), self.log.clone());
        self.in_background(move || {
            let resume = Resume {
                host: &*host,
                pane: &pane,
                hooks: hooks.as_deref(),
                session: &session,
                limit: waits.settle,
                poll: waits.resume_poll,
                log: &log,
            };
            done(resume.run());
        });
    }

    fn log(&self, line: &str) {
        self.log.write(line);
    }
}

#[cfg(test)]
#[path = "host.tests.rs"]
mod tests;
