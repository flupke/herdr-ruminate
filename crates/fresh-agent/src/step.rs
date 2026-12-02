use std::fmt;

use herdr_client::protocol::PromptWait;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Step {
    AgentWorks,
    AgentAsks,
    PromptOnItsWay,
    Replacing,
    NewAgentStarts,
    NewAgentWorks,
    NewAgentAsks,
    NewConversation,
    InputLine(PromptWait),
}

impl fmt::Display for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::AgentWorks => "Waiting for the agent beside the pane to finish its turn…",
            Self::AgentAsks => "Waiting for you to answer what the agent beside the pane asks…",
            Self::PromptOnItsWay => "Waiting for a prompt on its way to the agent beside the pane…",
            Self::Replacing => "herdr-bowtie replaces the agent beside the pane…",
            Self::NewAgentStarts => "Waiting for the new agent to start…",
            Self::NewAgentWorks => {
                "Waiting for the new agent to finish the first turn herdr-bowtie gave it…"
            }
            Self::NewAgentAsks => "Waiting for you to answer what the new agent asks…",
            Self::NewConversation => "Starting a new conversation in the agent beside the pane…",
            Self::InputLine(wait) => {
                return write!(formatter, "Waiting to start a new conversation: {wait}.");
            }
        })
    }
}
