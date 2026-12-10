use crate::{ExploreSession, Input, dispatch::DurableDispatch, turn_log::SentTurn};
use fresh_agent::Finished;
use herdr_client::{client::EventCanceller, protocol::PaneId};
use review_explore::{
    ChangeAuthor, DispatchState, ExploreRound, ImplementationDelivery, ImplementationRequest,
    ImplementationState,
};
use review_thread_service::{DispatchObserver, PinnedAgent, PromptCancellation, PromptError};
use review_types::ReviewUnit;
use std::collections::BTreeSet;
use std::sync::Arc;
use ui_events::{ExploreImplementationFinished, ImplementationProgress};

pub(crate) fn progress(delivery: &ImplementationDelivery, sending: bool) -> ImplementationProgress {
    ImplementationProgress {
        request: delivery.request.clone(),
        attempt: delivery.attempt.clone(),
        state: ImplementationState::of(&delivery.state, sending),
    }
}

#[derive(Debug)]
pub(crate) struct SendingImplementation {
    delivery: String,
    activity: Activity,
}

#[derive(Debug)]
enum Activity {
    Worker(AwaitedWorker),
    Prompt { _cancellation: PromptCancellation },
}

#[derive(Debug)]
struct AwaitedWorker {
    id: String,
    agent: PinnedAgent,
    request: ImplementationRequest,
    attempt: String,
    unit: ReviewUnit,
    stop: EventCanceller,
    step: Option<String>,
}

impl Drop for AwaitedWorker {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[derive(Debug)]
pub struct ImplementationWorkerInput {
    id: String,
    news: WorkerNews,
}

#[derive(Debug)]
enum WorkerNews {
    Step(fresh_agent::Step),
    Done(Result<Finished, String>),
}

#[cfg(test)]
impl ImplementationWorkerInput {
    pub(crate) fn is_done(&self) -> bool {
        matches!(self.news, WorkerNews::Done(_))
    }
}

impl SendingImplementation {
    pub(crate) fn delivery(&self) -> &str {
        &self.delivery
    }

    pub(crate) fn step(&self) -> Option<&str> {
        match &self.activity {
            Activity::Worker(awaited) => awaited.step.as_deref(),
            Activity::Prompt { .. } => None,
        }
    }
}

pub(crate) fn round_progress(
    round: &ExploreRound,
    sending: Option<&str>,
) -> Vec<ImplementationProgress> {
    let conclusions: BTreeSet<_> = round
        .implementations
        .values()
        .map(|delivery| delivery.request.conclusion.as_str())
        .collect();
    conclusions
        .into_iter()
        .filter_map(|conclusion| round.latest_implementation(conclusion))
        .map(|delivery| {
            progress(
                delivery,
                sending == Some(delivery.request.delivery.as_str()),
            )
        })
        .collect()
}

impl ExploreSession {
    pub(crate) fn publish_committed(&self, round: ExploreRound) -> bool {
        let (response, _) = std::sync::mpsc::channel();
        self.events
            .send(ui_events::ExploreCommitted {
                implementations: self.implementation_progress(&round),
                round: Arc::new(round),
                applied: true,
                response,
            })
            .is_ok()
    }

    pub(crate) fn implementation_progress(
        &self,
        round: &ExploreRound,
    ) -> Vec<ImplementationProgress> {
        let sending = self
            .state
            .implementation
            .as_ref()
            .map(SendingImplementation::delivery);
        round_progress(round, sending)
    }

    pub(crate) fn implement(&mut self, request: ImplementationRequest) -> Result<(), String> {
        let result = self.prepare_implementation(&request);
        let (agent, round) = match result {
            Ok(result) => result,
            Err(error) => {
                let error = error.to_string();
                let _ = self.events.send(ExploreImplementationFinished {
                    request,
                    attempt: None,
                    state: ImplementationState::NotSent(error.clone()),
                });
                return Err(error);
            }
        };
        self.publish_implementation(&request, &round);
        let delivery = &round.implementations[&request.delivery];
        let _ = self
            .events
            .send(ui_events::ExploreImplementationSaved(progress(
                delivery, true,
            )));
        let attempt = delivery.attempt.clone();
        let unit = round.exploration.comparison.checkpoint.review_unit.clone();
        let author = round.exploration.author;
        match agent.known_agent() {
            Some(known)
                if author == ChangeAuthor::Reviewer
                    && self.fresh_agents.herdr_bowtie.is_installed() =>
            {
                self.await_worker(known.pane_id, agent, request, attempt, unit);
            }
            _ => self.send_implementation(request, attempt, &unit, author, agent),
        }
        Ok(())
    }

    fn await_worker(
        &mut self,
        pane: PaneId,
        agent: PinnedAgent,
        request: ImplementationRequest,
        attempt: String,
        unit: ReviewUnit,
    ) {
        let id = uuid::Uuid::new_v4().to_string();
        let stop = EventCanceller::default();
        self.state.implementation = Some(SendingImplementation {
            delivery: request.delivery.clone(),
            activity: Activity::Worker(AwaitedWorker {
                id: id.clone(),
                agent,
                request,
                attempt,
                unit,
                stop: stop.clone(),
                step: None,
            }),
        });
        let (fresh, mut target) = (self.fresh_agents.clone(), self.target.clone());
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let tell = |news| {
                inbox.deliver(Input::ImplementationWorker(ImplementationWorkerInput {
                    id: id.clone(),
                    news,
                }));
            };
            let result = fresh.finish(&pane, &mut target, &stop, &mut |step| {
                tell(WorkerNews::Step(step));
            });
            tell(WorkerNews::Done(result));
        });
    }

    pub(crate) fn implementation_worker(&mut self, input: ImplementationWorkerInput) {
        let Some(SendingImplementation {
            activity: Activity::Worker(awaited),
            ..
        }) = &mut self.state.implementation
        else {
            return;
        };
        if awaited.id != input.id {
            return;
        }
        match input.news {
            WorkerNews::Step(step) => {
                let step = step.to_string();
                awaited.step = Some(step.clone());
                let _ = self.events.send(ui_events::ExploreImplementationStep {
                    request: awaited.request.clone(),
                    step: Some(step),
                });
            }
            WorkerNews::Done(result) => {
                let Some(SendingImplementation {
                    activity: Activity::Worker(awaited),
                    ..
                }) = self.state.implementation.take()
                else {
                    return;
                };
                let _ = self.events.send(ui_events::ExploreImplementationStep {
                    request: awaited.request.clone(),
                    step: None,
                });
                let recipient = match result {
                    Ok(Finished::Kept) => Ok(awaited.agent.clone()),
                    Ok(Finished::Replaced(terminal)) => self
                        .select_agent_at(&terminal)
                        .map_err(|error| error.to_string()),
                    Err(error) => Err(error),
                };
                match recipient {
                    Ok(agent) => self.send_implementation(
                        awaited.request.clone(),
                        awaited.attempt.clone(),
                        &awaited.unit,
                        ChangeAuthor::Reviewer,
                        agent,
                    ),
                    Err(error) => self.not_sent(&awaited, PromptError::Delivery(error)),
                }
            }
        }
    }

    pub(crate) fn cancel_implementation(&mut self) {
        if let Some(SendingImplementation {
            activity: Activity::Worker(awaited),
            ..
        }) = self.state.implementation.take()
        {
            self.not_sent(&awaited, PromptError::Cancelled);
        }
    }

    fn not_sent(&self, awaited: &AwaitedWorker, error: PromptError) {
        let result = Err(error);
        let _ = self
            .implementation_dispatch(&awaited.request, &awaited.attempt, &awaited.unit, None)
            .finished(&result);
        let _ = self.events.send(ExploreImplementationFinished {
            request: awaited.request.clone(),
            attempt: Some(awaited.attempt.clone()),
            state: ImplementationState::of(&DurableDispatch::outcome(&result), true),
        });
    }

    fn implementation_dispatch(
        &self,
        request: &ImplementationRequest,
        attempt: &str,
        unit: &ReviewUnit,
        prompt: Option<&str>,
    ) -> DurableDispatch {
        DurableDispatch {
            began: std::sync::atomic::AtomicBool::default(),
            grants: None,
            rounds: self.rounds.clone(),
            unit: unit.clone(),
            instance: request.instance.clone(),
            id: review_explore::DispatchId::Implementation {
                request: request.delivery.clone(),
                attempt: attempt.to_owned(),
            },
            events: self.events.clone(),
            turn: prompt.and_then(|prompt| {
                self.turns
                    .clone()
                    .map(|turns| (turns, SentTurn::implement(prompt.to_owned())))
            }),
        }
    }

    fn send_implementation(
        &mut self,
        request: ImplementationRequest,
        attempt: String,
        unit: &ReviewUnit,
        author: ChangeAuthor,
        agent: PinnedAgent,
    ) {
        let prompt = review_explore_runner::implementation_prompt(&request, author);
        let observer = self.implementation_dispatch(&request, &attempt, unit, Some(&prompt));
        let (receipt, cancellation) =
            self.prompts
                .send_observed(agent, prompt, Some(Arc::new(observer)));
        self.state.implementation = Some(SendingImplementation {
            delivery: request.delivery.clone(),
            activity: Activity::Prompt {
                _cancellation: cancellation,
            },
        });
        let events = self.events.clone();
        std::thread::spawn(move || {
            let _ = events.send(ExploreImplementationFinished {
                request,
                attempt: Some(attempt),
                state: ImplementationState::of(&DurableDispatch::outcome(&receipt.wait()), true),
            });
        });
    }

    fn prepare_implementation(
        &mut self,
        request: &ImplementationRequest,
    ) -> eyre::Result<(
        review_thread_service::PinnedAgent,
        review_explore::ExploreRound,
    )> {
        eyre::ensure!(
            self.state.storage_error.is_none() && !self.state.historical,
            "Explore storage is unavailable or this round is history"
        );
        let agent = self.select_agent()?;
        let unit = self
            .state
            .loaded_unit
            .clone()
            .ok_or_else(|| eyre::eyre!("No Explore round"))?;
        let sending = self.state.implementation.is_some();
        let saved = self
            .rounds
            .round(&unit, &request.instance)?
            .ok_or_else(|| eyre::eyre!("Saved Explore round is missing"))?;
        admit(&mut saved.clone(), request, sending).map_err(|error| eyre::eyre!(error))?;
        if saved.exploration.concluded_at_drawing_board() {
            self.reopen_round_marks(&saved)?;
        }
        let ((), round) = self.rounds.update(&unit, &request.instance, |round| {
            admit(round, request, sending)
        })?;
        self.state.round = Some(round.clone());
        Ok((agent, round))
    }
}

fn admit(
    round: &mut review_explore::ExploreRound,
    request: &ImplementationRequest,
    sending: bool,
) -> Result<(), String> {
    let held = round
        .latest_implementation(&request.conclusion)
        .filter(|latest| latest.request.delivery != request.delivery)
        .is_some_and(|latest| match latest.state {
            DispatchState::Delivered => true,
            DispatchState::Queued | DispatchState::Attempting => sending,
            _ => false,
        });
    if held {
        return Err("An implementation request for this conclusion was sent already".into());
    }
    round
        .authorize(request)
        .map_err(|error| error.to_string())?;
    round
        .implementations
        .get_mut(&request.delivery)
        .expect("authorized")
        .state = DispatchState::Queued;
    Ok(())
}
