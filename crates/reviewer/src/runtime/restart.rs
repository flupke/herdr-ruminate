use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Ending;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StopStep {
    Nothing,
    WaitToRestart,
    Stop,
}

#[derive(Clone, Debug)]
pub(super) struct StopFlags {
    pub(super) stopped: Arc<AtomicBool>,
    pub(super) restart_requested: Arc<AtomicBool>,
    restarting: Arc<AtomicBool>,
}

#[derive(Debug)]
pub(super) struct StopWatch {
    flags: StopFlags,
    turn_in_flight: Arc<AtomicBool>,
    waiting: bool,
}

impl StopFlags {
    pub(super) fn new() -> Self {
        Self {
            stopped: Arc::new(AtomicBool::new(false)),
            restart_requested: Arc::new(AtomicBool::new(false)),
            restarting: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn ending(&self) -> Ending {
        if self.restarting.load(Ordering::Relaxed) && !self.stopped.load(Ordering::Relaxed) {
            Ending::Restart
        } else {
            Ending::Stopped
        }
    }
}

impl StopWatch {
    pub(super) fn new(flags: StopFlags, turn_in_flight: Arc<AtomicBool>) -> Self {
        Self {
            flags,
            turn_in_flight,
            waiting: false,
        }
    }

    pub(super) fn step(&mut self) -> StopStep {
        if self.flags.stopped.load(Ordering::Relaxed) {
            return StopStep::Stop;
        }
        if !self.flags.restart_requested.load(Ordering::Relaxed) {
            return StopStep::Nothing;
        }
        if self.turn_in_flight.load(Ordering::Acquire) {
            if self.waiting {
                return StopStep::Nothing;
            }
            self.waiting = true;
            return StopStep::WaitToRestart;
        }
        self.flags.restarting.store(true, Ordering::Relaxed);
        StopStep::Stop
    }
}

#[cfg(test)]
#[path = "restart.tests.rs"]
mod tests;
