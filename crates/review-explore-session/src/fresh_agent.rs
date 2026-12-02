use std::sync::Arc;

use fresh_agent::Fresh;
use herdr_client::client::EventCanceller;
use review_explore::{Comparison, Exploration, RoundChoices, TurnRequest};
use review_repository::repository::{PollResult, Snapshot};

use crate::{ExploreSession, Input, Start};

#[derive(Debug)]
pub struct FreshAgentInput {
    id: String,
    news: News,
}

#[derive(Debug)]
enum News {
    Step(fresh_agent::Step),
    Done(Result<Fresh, String>),
}

#[derive(Debug)]
pub(crate) enum StartedFrom {
    Pane,
    Page(RoundChoices),
}

#[derive(Debug)]
pub(crate) struct AwaitedAgent {
    id: String,
    from: StartedFrom,
    stop: EventCanceller,
}

impl Drop for AwaitedAgent {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl ExploreSession {
    pub(crate) fn await_fresh_agent(&mut self, from: StartedFrom) -> eyre::Result<()> {
        self.snapshot_to_start()?;
        self.run_ahead_discard(review_run_ahead::DiscardReason::NewRound);
        let id = uuid::Uuid::new_v4().to_string();
        let stop = EventCanceller::default();
        self.state.awaited_agent = Some(AwaitedAgent {
            id: id.clone(),
            from,
            stop: stop.clone(),
        });
        self.state.kept_conversation = None;
        let (fresh, mut target) = (self.fresh_agents.clone(), self.target.clone());
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let tell = |news| {
                inbox.deliver(Input::FreshAgent(FreshAgentInput {
                    id: id.clone(),
                    news,
                }));
            };
            let result = fresh.start(&mut target, &stop, &mut |step| tell(News::Step(step)));
            tell(News::Done(result));
        });
        Ok(())
    }

    pub fn fresh_agent(&mut self, input: FreshAgentInput) -> Option<TurnRequest> {
        let awaited = self.state.awaited_agent.as_ref()?;
        if awaited.id != input.id {
            return None;
        }
        let kickoff = match input.news {
            News::Step(step) => {
                self.start_step(step.to_string());
                None
            }
            News::Done(result) => self.fresh_agent_done(result),
        };
        self.publish_page();
        kickoff
    }

    fn fresh_agent_done(&mut self, result: Result<Fresh, String>) -> Option<TurnRequest> {
        let awaited = self.state.awaited_agent.take()?;
        let captured = result
            .map_err(eyre::Report::msg)
            .and_then(|fresh| self.capture_for(fresh));
        match &awaited.from {
            StartedFrom::Pane => {
                self.captured(captured);
                None
            }
            StartedFrom::Page(choices) => {
                let kickoff = captured.and_then(|comparison| self.kickoff(comparison, choices));
                kickoff.map_err(|error| self.page_start_failed(&error)).ok()
            }
        }
    }

    fn capture_for(&mut self, fresh: Fresh) -> eyre::Result<Arc<Comparison>> {
        if let Fresh::Kept { reason } = fresh {
            let _ = self.events.send(ui_events::ToastRequested {
                text: reason.clone(),
                kind: toasts::ToastKind::Info,
            });
            self.start_step(reason.clone());
            self.state.kept_conversation = Some(reason);
        } else {
            self.start_step("Preparing the complete working-copy comparison…".into());
        }
        let snapshot = self.snapshot_to_start()?;
        let comparison = Arc::new(Comparison::prepare(&self.repository, &snapshot)?);
        self.begin_start(comparison.clone());
        Ok(comparison)
    }

    fn kickoff(
        &self,
        comparison: Arc<Comparison>,
        choices: &RoundChoices,
    ) -> eyre::Result<TurnRequest> {
        let mut exploration = Exploration::new(comparison);
        exploration.choose(choices.clone());
        exploration.writing = self.rounds.next_writing()?;
        exploration.request(None, None)
    }

    pub(crate) fn captured(&mut self, result: eyre::Result<Arc<Comparison>>) {
        if let Err(error) = &result {
            self.state.start_failed(error);
        }
        let _ = self.events.send(ui_events::ExploreCaptured {
            result: result.map_err(|error| error.to_string()),
        });
    }

    pub(crate) fn page_start_failed(&mut self, error: &eyre::Report) {
        let _ = self
            .events
            .send(ui_events::ExplorePageStart(Err(error.to_string())));
        self.state.start_failed(error);
    }

    pub(crate) fn stop_awaiting_agent(&mut self) {
        if let Some(awaited) = self.state.awaited_agent.take()
            && matches!(awaited.from, StartedFrom::Pane)
        {
            let _ = self.events.send(ui_events::ExploreCaptured {
                result: Err(fresh_agent::STOPPED.into()),
            });
        }
    }

    fn start_step(&mut self, step: String) {
        let _ = self.events.send(ui_events::ExploreStartStep(step.clone()));
        if let Start::Starting { step: shown, .. } = &mut self.state.start {
            *shown = Some(step);
        }
    }

    fn snapshot_to_start(&mut self) -> eyre::Result<Snapshot> {
        let PollResult::Complete(snapshot) = self.repository.poll()? else {
            eyre::bail!("Repository comparison is not ready; retry Start");
        };
        if let Some(block) = self.refresh_start_block(&snapshot) {
            eyre::bail!("{block}");
        }
        Ok(snapshot)
    }
}
