mod herdr_bowtie;
mod new_conversation;
mod step;
mod waits;

use std::sync::Arc;
use std::thread;
use std::time::Instant;

use agent_hooks::AgentHooks;
use herdr_client::client::EventCanceller;
use herdr_client::protocol::{Agent, AgentPort, AgentSession, AgentStatus, AgentTarget, PaneId};
use review_thread_service::{PromptHold, PromptSender};

pub use herdr_bowtie::HerdrBowtie;
use herdr_bowtie::{Replacement, Swap};
pub use step::Step;
pub use waits::Waits;

pub const STOPPED: &str = "Stopped.";

const AGENT_GONE: &str = "The agent beside the pane is gone";

#[derive(Clone)]
pub struct FreshAgents {
    pub agents: Arc<dyn AgentPort>,
    pub hooks: Option<Arc<AgentHooks>>,
    pub prompts: PromptSender,
    pub herdr_bowtie: HerdrBowtie,
    pub waits: Waits,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Fresh {
    Replaced,
    NewConversation,
    Kept { reason: String },
    NoAgent,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Finished {
    Replaced(PaneId),
    Kept,
}

struct Start<'a> {
    fresh: &'a FreshAgents,
    stop: &'a EventCanceller,
    tell: &'a mut dyn FnMut(Step),
    told: Option<Step>,
}

impl FreshAgents {
    pub fn start(
        &self,
        target: &mut AgentTarget,
        stop: &EventCanceller,
        tell: &mut dyn FnMut(Step),
    ) -> Result<Fresh, String> {
        let Ok(Some(agent)) = target.resolve(&*self.agents) else {
            return Ok(Fresh::NoAgent);
        };
        let mut start = Start {
            fresh: self,
            stop,
            tell,
            told: None,
        };
        let pane = agent.pane_id;
        let _held = start.wait_until_idle(&pane)?;
        if self.herdr_bowtie.is_installed() && start.swap(Swap::Start, &pane, target)?.is_some() {
            return Ok(Fresh::Replaced);
        }
        start.new_conversation(&pane)
    }

    pub fn finish(
        &self,
        pane: &PaneId,
        target: &mut AgentTarget,
        stop: &EventCanceller,
        tell: &mut dyn FnMut(Step),
    ) -> Result<Finished, String> {
        if !self.herdr_bowtie.is_installed() {
            return Ok(Finished::Kept);
        }
        let mut start = Start {
            fresh: self,
            stop,
            tell,
            told: None,
        };
        let _held = start.wait_until_idle(pane)?;
        Ok(match start.swap(Swap::Finish, pane, target)? {
            Some(terminal) => Finished::Replaced(terminal),
            None => Finished::Kept,
        })
    }
}

impl Start<'_> {
    fn swap(
        &mut self,
        swap: Swap,
        pane: &PaneId,
        target: &mut AgentTarget,
    ) -> Result<Option<PaneId>, String> {
        let earlier = self.agent(pane)?.and_then(|agent| agent.agent_session);
        self.tell(Step::Replacing);
        let replacement =
            self.fresh
                .herdr_bowtie
                .replace(swap, pane, self.fresh.waits.replacement, self.stop)?;
        match replacement {
            Replacement::Replaced(terminal) => {
                target.observe_focus(&terminal);
                self.wait_for_first_turn(&terminal, earlier.as_ref())?;
                Ok(Some(terminal))
            }
            Replacement::NotAWorker => Ok(None),
        }
    }

    fn tell(&mut self, step: Step) {
        if self.told.as_ref() != Some(&step) {
            (self.tell)(step.clone());
            self.told = Some(step);
        }
    }

    fn agent(&self, pane: &PaneId) -> Result<Option<Agent>, String> {
        if self.stop.is_cancelled() {
            return Err(STOPPED.into());
        }
        self.fresh
            .agents
            .get_agent(pane)
            .map_err(|error| error.to_string())
    }

    fn pause(&self) {
        thread::sleep(self.fresh.waits.poll);
    }

    fn wait_until_idle(&mut self, pane: &PaneId) -> Result<PromptHold, String> {
        let mut idle_since = None;
        loop {
            let agent = self.agent(pane)?.ok_or(AGENT_GONE)?;
            let busy = match agent.agent_status {
                AgentStatus::Working => Some(Step::AgentWorks),
                AgentStatus::Blocked => Some(Step::AgentAsks),
                AgentStatus::Idle | AgentStatus::Done | AgentStatus::Unknown => self
                    .fresh
                    .prompts
                    .has_prompt_for(pane)
                    .then_some(Step::PromptOnItsWay),
            };
            if let Some(step) = busy {
                idle_since = None;
                self.tell(step);
            } else if idle_since.get_or_insert_with(Instant::now).elapsed()
                >= self.fresh.waits.settle
                && let Some(hold) = self.fresh.prompts.hold_for_fresh_agent(pane)
            {
                return Ok(hold);
            }
            self.pause();
        }
    }

    fn wait_for_first_turn(
        &mut self,
        terminal: &PaneId,
        earlier: Option<&AgentSession>,
    ) -> Result<(), String> {
        self.tell(Step::NewAgentStarts);
        let began = Instant::now();
        let mut worked = false;
        let mut idle_since = None;
        loop {
            let agent = self
                .agent(terminal)?
                .filter(|agent| worked || is_new(agent, earlier));
            match agent.as_ref().map(|agent| agent.agent_status) {
                Some(AgentStatus::Working) => {
                    worked = true;
                    idle_since = None;
                    self.tell(Step::NewAgentWorks);
                }
                Some(AgentStatus::Blocked) => {
                    idle_since = None;
                    self.tell(Step::NewAgentAsks);
                }
                Some(AgentStatus::Idle | AgentStatus::Done | AgentStatus::Unknown) => {
                    worked |= agent.is_some_and(|agent| ended_a_turn(&agent, earlier));
                    let idle = idle_since.get_or_insert_with(Instant::now).elapsed();
                    let enough = if worked {
                        self.fresh.waits.settle
                    } else {
                        self.fresh.waits.first_turn
                    };
                    if idle >= enough {
                        return Ok(());
                    }
                }
                None if began.elapsed() >= self.fresh.waits.first_turn => {
                    return Err(format!(
                        "herdr-bowtie replaced the agent, but no agent shows in {}",
                        terminal.0
                    ));
                }
                None => idle_since = None,
            }
            self.pause();
        }
    }
}

fn is_new(agent: &Agent, earlier: Option<&AgentSession>) -> bool {
    matches!(
        agent.agent_status,
        AgentStatus::Working | AgentStatus::Blocked
    ) || earlier.is_none()
        || agent.agent_session.as_ref() != earlier
}

fn ended_a_turn(agent: &Agent, earlier: Option<&AgentSession>) -> bool {
    agent.agent_status == AgentStatus::Done && earlier.is_some() && agent.agent_session.is_some()
}

#[cfg(test)]
#[path = "lib.tests.rs"]
mod tests;
