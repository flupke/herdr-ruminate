use std::time::{Duration, Instant};

use agent_hooks::{Expectation, Heard};
use herdr_client::protocol::{Agent, PaneId};

use crate::herdr_bowtie::StartedBy;
use crate::{AGENT_GONE, Fresh, STOPPED, Start, Step};

const CLEAR: &str = "/clear";

const BLOCKED: &str = "The progressive reviewer stopped this prompt while it typed /clear here, \
                       since text left in the input box joins the command. Empty the input box, \
                       keeping your own text elsewhere, before you Start again in the reviewer.";

fn kept(reason: &str) -> Fresh {
    Fresh::Kept {
        reason: format!("{reason}, so the round runs in the conversation that is there"),
    }
}

impl Start<'_> {
    pub(crate) fn new_conversation(
        &mut self,
        pane: &PaneId,
        started_by: StartedBy,
    ) -> Result<Fresh, String> {
        let agent = self.agent(pane)?.ok_or(AGENT_GONE)?;
        match agent.agent.as_deref() {
            Some("claude") if started_by == StartedBy::Unknown => Ok(kept(
                "Herdr does not name the agent's process, and herdr-bowtie may have started it",
            )),
            Some("claude") => self.clear(&agent),
            Some("codex") => Ok(kept(
                "Codex asks a question before it starts a new conversation in a Git repository",
            )),
            Some(other) => Ok(kept(&format!(
                "The reviewer does not know how to start a new conversation in {other}"
            ))),
            None => Ok(kept("The reviewer does not know the agent beside the pane")),
        }
    }

    fn clear(&mut self, agent: &Agent) -> Result<Fresh, String> {
        self.tell(Step::NewConversation);
        let port = &*self.fresh.agents;
        let expectation = self.fresh.hooks.as_deref().and_then(|hooks| {
            let hooked = hooks.hooked(port, agent)?;
            Some(hooks.expect_clear(&hooked, BLOCKED))
        });
        let stop = self.stop;
        port.submit_prompt_telling_waits(
            &agent.pane_id,
            CLEAR,
            &mut |wait| {
                self.tell(wait.map_or(Step::NewConversation, Step::InputLine));
            },
            stop,
        )
        .map_err(|error| match error {
            herdr_client::Error::Cancelled => STOPPED.to_owned(),
            error => format!("The reviewer could not type {CLEAR}: {error}"),
        })?;
        if self.cleared(agent, expectation.as_ref())? {
            Ok(Fresh::NewConversation)
        } else {
            Ok(Fresh::Kept {
                reason: format!(
                    "The reviewer typed {CLEAR} but could not see whether a new conversation \
                     started, so the round may run in the conversation that was there"
                ),
            })
        }
    }

    fn cleared(&self, before: &Agent, expectation: Option<&Expectation>) -> Result<bool, String> {
        let waits = self.fresh.waits;
        let reported = expectation.is_some() || before.agent_session.is_some();
        let limit = if reported {
            waits.new_conversation
        } else {
            waits.settle
        };
        let deadline = Instant::now() + limit;
        let mut heard = false;
        loop {
            heard = heard || hears_clear(expectation, waits.poll)?;
            let now = self.agent(&before.pane_id)?.ok_or(AGENT_GONE)?;
            if !now.agent_status.started_on_prompt() {
                if has_new_session(before, &now, heard) {
                    return Ok(true);
                }
            } else if expectation.is_none() {
                return Err(format!(
                    "The agent works on a prompt that {CLEAR} joined: text was left in its input \
                     box. Wait for its turn, then Start again."
                ));
            }
            if Instant::now() >= deadline {
                return Ok(heard);
            }
            self.pause();
        }
    }
}

fn hears_clear(expectation: Option<&Expectation>, poll: Duration) -> Result<bool, String> {
    match expectation.and_then(|expectation| expectation.wait(poll)) {
        Some(Heard::Cleared) => Ok(true),
        Some(Heard::Blocked { prompt }) => Err(joined(&prompt)),
        Some(_) | None => Ok(false),
    }
}

fn has_new_session(before: &Agent, now: &Agent, heard: bool) -> bool {
    match (&before.agent_session, &now.agent_session) {
        (Some(before), Some(now)) => before != now,
        (Some(_), None) => false,
        (None, now) => heard || now.is_some(),
    }
}

fn joined(prompt: &str) -> String {
    let left = prompt.replacen(CLEAR, "", 1);
    format!(
        "Text left in the agent's input box joined {CLEAR}, so the reviewer stopped both. Empty \
         the agent's input box, then Start again. The text left there: {}",
        left.trim()
    )
}
