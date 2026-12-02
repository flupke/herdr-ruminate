use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub struct Waits {
    // An agent that just took a prompt, or ends a turn, can show idle for a moment.
    pub settle: Duration,
    pub poll: Duration,
    // herdr-bowtie's own limit for the swap is 150 s.
    pub replacement: Duration,
    pub first_turn: Duration,
    pub new_conversation: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self {
            settle: Duration::from_secs(1),
            poll: Duration::from_millis(100),
            replacement: Duration::from_secs(180),
            first_turn: Duration::from_secs(30),
            new_conversation: Duration::from_secs(30),
        }
    }
}
