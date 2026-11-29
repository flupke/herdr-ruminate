use std::sync::{Arc, Mutex, PoisonError};

use herdr_client::protocol::{Agent, AgentPort};
use review_types::ReviewUnit;

use crate::agent_identity::{AgentIdentity, IdentityError, IdentityRules, Verdict};

const ANTIGRAVITY: &str = "antigravity";

#[derive(Clone)]
pub(super) struct Access {
    pub(super) token: String,
    pub(super) review_unit: ReviewUnit,
    pub(super) agent: Agent,
    identity: Arc<Mutex<AgentIdentity>>,
}

impl Access {
    pub(super) fn new(
        review_unit: ReviewUnit,
        agent: Agent,
        port: &dyn AgentPort,
    ) -> Result<Self, String> {
        let identity = AgentIdentity::new(&agent, IdentityRules::REVIEW_ACCESS)
            .bind_process_without_session(port)
            .map_err(Self::identity_error)?;
        Ok(Self {
            token: uuid::Uuid::new_v4().to_string(),
            review_unit,
            agent,
            identity: Arc::new(Mutex::new(identity)),
        })
    }

    pub(super) fn current_agent(&self, port: &dyn AgentPort) -> Result<Agent, String> {
        let current = port
            .get_agent(&self.agent.pane_id)
            .map_err(|error| error.to_string())?
            .ok_or("The selected agent has exited")?;
        if !self.matches_agent(port, &current)? {
            return Err(
                "The selected pane has changed agent processes or sessions; retry from the reviewer to receive fresh access"
                    .into(),
            );
        }
        Ok(current)
    }

    pub(super) fn matches_agent(
        &self,
        port: &dyn AgentPort,
        agent: &Agent,
    ) -> Result<bool, String> {
        let verdict = self
            .identity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .check(port, agent)
            .map_err(Self::identity_error)?;
        Ok(verdict == Verdict::Same)
    }

    fn identity_error(error: IdentityError) -> String {
        error.into_message("Herdr did not identify the selected agent process")
    }

    pub(super) fn prompt(&self) -> String {
        let sandbox = if self.agent.agent.as_deref() == Some(ANTIGRAVITY) {
            "Run reviewer-control from the repository's folder with BypassSandbox: true: the \
             terminal sandbox hides the command and the reviewer's localhost port. "
        } else {
            ""
        };
        format!(
            "Review comments for you in review {}: run `reviewer-control get-new-messages \
             --review {}` and follow the instructions it returns. {sandbox}If the reviewer is \
             closed or the command is unavailable, say so and stop.\n",
            self.review_unit.as_str(),
            self.token,
        )
    }
}

#[cfg(test)]
#[path = "access.tests.rs"]
mod tests;
