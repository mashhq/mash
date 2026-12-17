//! Shared reflection facts and score wire contracts.
pub use mash_protocol::insights::reflection::{
    AgentShare, CandidatePrompt, Candidates, ChatRef, Context, ContextChat, ContextKind, Coverage,
    DecisionService, FrictionFacts, FrictionPrompt, FrictionUnmeasured, InterruptedChat,
    Interruptions, LateSessions, MachineShare, MessageRef, Numbers, Period, Project, PromptScore,
    PromptsKind, Pushback, Read, Reflection, RepeatedCommand, RepeatedInstruction, RepositoryShare,
    Role, SampleMessage, Save, SignalCount, SimilarInstruction, Skipped, StaleReason, Started,
    Weekday, WriteupState,
};
