use super::*;

fn watch() -> (StopWatch, StopFlags, Arc<AtomicBool>) {
    let flags = StopFlags::new();
    let turn_in_flight = Arc::new(AtomicBool::new(false));
    let watch = StopWatch::new(flags.clone(), Arc::clone(&turn_in_flight));
    (watch, flags, turn_in_flight)
}

#[test]
fn restarts_at_once_when_asked_with_no_explore_turn_in_flight() {
    let (mut watch, flags, _turn) = watch();
    assert_eq!(watch.step(), StopStep::Nothing);

    flags.restart_requested.store(true, Ordering::Relaxed);

    assert_eq!(watch.step(), StopStep::Stop);
    assert_eq!(flags.ending(), Ending::Restart);
}

#[test]
fn waits_once_for_the_explore_turn_in_flight_then_restarts_when_it_ends() {
    let (mut watch, flags, turn) = watch();
    turn.store(true, Ordering::Release);
    flags.restart_requested.store(true, Ordering::Relaxed);

    assert_eq!(watch.step(), StopStep::WaitToRestart);
    assert_eq!(watch.step(), StopStep::Nothing);
    assert_eq!(flags.ending(), Ending::Stopped);

    turn.store(false, Ordering::Release);

    assert_eq!(watch.step(), StopStep::Stop);
    assert_eq!(flags.ending(), Ending::Restart);
}

#[test]
fn a_pane_closed_while_a_restart_waits_stops_without_restarting() {
    let (mut watch, flags, turn) = watch();
    turn.store(true, Ordering::Release);
    flags.restart_requested.store(true, Ordering::Relaxed);
    assert_eq!(watch.step(), StopStep::WaitToRestart);

    flags.stopped.store(true, Ordering::Relaxed);

    assert_eq!(watch.step(), StopStep::Stop);
    assert_eq!(flags.ending(), Ending::Stopped);
}

#[test]
fn a_pane_closed_as_the_restart_begins_stops_without_restarting() {
    let (mut watch, flags, _turn) = watch();
    flags.restart_requested.store(true, Ordering::Relaxed);
    assert_eq!(watch.step(), StopStep::Stop);

    flags.stopped.store(true, Ordering::Relaxed);

    assert_eq!(flags.ending(), Ending::Stopped);
}
