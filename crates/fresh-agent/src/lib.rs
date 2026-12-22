mod herdr_bowtie;
mod new_conversation;
mod step;
mod waits;

use std::sync::Arc;
use std::thread;
use std::time::Instant;

use agent_hooks::AgentHooks;
use herdr_client::client::EventCanceller;
use herdr_client::protocol::{Agent, AgentPort, AgentStatus, AgentTarget, PaneId};
use review_thread_service::{PromptHold, PromptSender};

use herdr_bowtie::StartedBy;
pub use step::Step;
pub use waits::Waits;

pub const STOPPED: &str = "Stopped.";

const AGENT_GONE: &str = "The agent beside the pane is gone";

#[derive(Clone)]
pub struct FreshAgents {
    pub agents: Arc<dyn AgentPort>,
    pub hooks: Option<Arc<AgentHooks>>,
    pub prompts: PromptSender,
    pub waits: Waits,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Fresh {
    SameSession,
    NewConversation,
    Kept { reason: String },
    NoAgent,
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
        match start.started_by(&pane) {
            StartedBy::HerdrBowtie => Ok(Fresh::SameSession),
            started_by => start.new_conversation(&pane, started_by),
        }
    }
}

impl Start<'_> {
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

    fn started_by(&self, pane: &PaneId) -> StartedBy {
        self.fresh
            .agents
            .pane_process_info(pane)
            .map_or(StartedBy::Unknown, |processes| {
                StartedBy::of(&processes.foreground_processes)
            })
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
}

#[cfg(test)]
#[path = "lib.tests.rs"]
mod tests;
