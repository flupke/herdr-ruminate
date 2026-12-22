use std::fmt;

use herdr_client::protocol::PromptWait;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Step {
    AgentWorks,
    AgentAsks,
    PromptOnItsWay,
    NewConversation,
    InputLine(PromptWait),
}

impl fmt::Display for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::AgentWorks => "Waiting for the agent beside the pane to finish its turn…",
            Self::AgentAsks => "Waiting for you to answer what the agent beside the pane asks…",
            Self::PromptOnItsWay => "Waiting for a prompt on its way to the agent beside the pane…",
            Self::NewConversation => "Starting a new conversation in the agent beside the pane…",
            Self::InputLine(wait) => {
                return write!(formatter, "Waiting to start a new conversation: {wait}.");
            }
        })
    }
}
