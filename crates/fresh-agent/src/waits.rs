use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub struct Waits {
    // An agent that just took a prompt, or ends a turn, can show idle for a moment.
    pub settle: Duration,
    pub poll: Duration,
    pub new_conversation: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self {
            settle: Duration::from_secs(1),
            poll: Duration::from_millis(100),
            new_conversation: Duration::from_secs(30),
        }
    }
}
