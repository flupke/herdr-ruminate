use std::sync::Arc;
use std::thread;
use std::time::Duration;

use herdr_client::client::EventCanceller;
use herdr_client::protocol::{AgentHost, PaneId};
use review_explore::{DispatchState, TurnRequest};
use review_thread_service::PinnedAgent;

use crate::{ExploreSession, Inbox, Input};

const RESUBSCRIBE: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TurnAttempt {
    pub(crate) instance: String,
    pub(crate) request: String,
    pub(crate) attempt: String,
}

#[derive(Debug)]
pub(crate) struct StartWatch(EventCanceller);

impl Drop for StartWatch {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl StartWatch {
    fn spawn(agents: Arc<dyn AgentHost>, pane: PaneId, inbox: Inbox, turn: TurnAttempt) -> Self {
        let canceller = EventCanceller::default();
        let stop = canceller.clone();
        thread::spawn(move || {
            while !stop.is_cancelled() {
                let mut started = false;
                let watched = agents.forward_agent_status(&pane, &stop, &mut |status| {
                    if status.started_on_prompt() {
                        started = true;
                        inbox.deliver(Input::TurnStarted(turn.clone()));
                        return false;
                    }
                    true
                });
                if started || matches!(watched, Ok(()) | Err(herdr_client::Error::Cancelled)) {
                    return;
                }
                thread::sleep(RESUBSCRIBE);
            }
        });
        Self(canceller)
    }
}

impl ExploreSession {
    pub(crate) fn watch_not_started(&mut self, turn: TurnAttempt) {
        let Some(pane) = self
            .state
            .agent
            .as_ref()
            .and_then(PinnedAgent::known_agent)
            .map(|agent| agent.pane_id)
        else {
            return;
        };
        self.state.set_start_watch(
            turn.clone(),
            StartWatch::spawn(Arc::clone(&self.agents), pane, self.inbox.clone(), turn),
        );
    }

    pub(crate) fn live_not_started_attempt(
        &self,
        request: &TurnRequest,
        pane: &PaneId,
    ) -> Option<TurnAttempt> {
        self.turn_files.as_ref()?;
        if !self.state.is_pending(&request.instance, &request.request) {
            return None;
        }
        let same_pane = self
            .state
            .agent
            .as_ref()
            .and_then(PinnedAgent::known_agent)
            .is_some_and(|pinned| pinned.pane_id == *pane);
        if !same_pane {
            return None;
        }
        let attempt = self
            .state
            .round
            .as_ref()
            .filter(|round| round.exploration.instance == request.instance)
            .and_then(|round| round.turns.get(&request.request))
            .filter(|turn| turn.state == DispatchState::NotStarted)
            .map(|turn| turn.attempt.clone())?;
        Some(TurnAttempt {
            instance: request.instance.clone(),
            request: request.request.clone(),
            attempt,
        })
    }

    pub(crate) fn resume_not_started(&mut self, turn: &TurnAttempt) -> Result<bool, String> {
        if self.turn_files.is_none()
            || !self.state.is_pending(&turn.instance, &turn.request)
            || self.state.storage_error.is_some()
            || self.state.historical
        {
            self.state.stop_start_watch_for(turn);
            return Ok(false);
        }
        let Some(unit) = self
            .state
            .round
            .as_ref()
            .filter(|round| round.exploration.instance == turn.instance)
            .map(|round| round.exploration.comparison.checkpoint.review_unit.clone())
        else {
            self.state.stop_start_watch_for(turn);
            return Ok(false);
        };
        let (resumed, round) = self
            .rounds
            .update(&unit, &turn.instance, |round| {
                Ok(round.mark_started(&turn.request, &turn.attempt))
            })
            .map_err(|error| {
                let message = error.to_string();
                let _ = self
                    .events
                    .send(ui_events::ExploreStorageFailed(message.clone()));
                message
            })?;
        self.state.stop_start_watch_for(turn);
        if !resumed {
            return Ok(false);
        }
        let posted = round
            .turns
            .get(&turn.request)
            .map(|turn| turn.request.clone())
            .expect("started turn");
        self.state.pend(&posted);
        self.state.round = Some(round.clone());
        let _ = self.events.send(ui_events::ExplorePosted {
            request: posted,
            result: Ok(Arc::new(round)),
        });
        Ok(true)
    }
}
