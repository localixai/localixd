//! What a session update is, read once from its `sessionUpdate` tag (P3): the tag is the wire's
//! text, and nothing past this file compares it. The book (a person's message, what a history
//! holds) and the merge (a text update) ask their questions of these kinds.

use serde_json::Value;

/// The kind of one ACP v2 `SessionUpdate`, as far as the sessions tell kinds apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `user_message`: a person's whole message.
    UserMessage,
    /// `user_message_chunk`.
    UserMessageChunk,
    /// `agent_message`.
    AgentMessage,
    /// `agent_message_chunk`.
    AgentMessageChunk,
    /// `agent_thought`.
    AgentThought,
    /// `agent_thought_chunk`.
    AgentThoughtChunk,
    /// `tool_call_update`.
    ToolCall,
    /// `tool_call_content_chunk`.
    ToolCallChunk,
    /// `terminal_update`.
    Terminal,
    /// `terminal_output_chunk`.
    TerminalChunk,
    /// `plan_update`.
    Plan,
    /// `state_update`: the turn's state.
    State,
    /// `config_option_update`.
    Options,
    /// `available_commands_update`.
    Commands,
    /// `session_info_update`.
    Info,
    /// `replay_complete`: the end of a replay.
    ReplayComplete,
    /// `session_message`: what one of the harness's sessions sent another (a subagent's task or
    /// report), naming both by the harness's own ids.
    SessionMessage,
    /// Any other kind (usage, a notice, a plan removed, compaction, one to come): passed on.
    Other,
}

impl Kind {
    /// The kind of `update` (the `update` of a `session/update`).
    pub(crate) fn of(update: &Value) -> Self {
        Self::of_tag(update.get("sessionUpdate").and_then(Value::as_str))
    }

    /// The kind a `sessionUpdate` tag names.
    pub(crate) fn of_tag(tag: Option<&str>) -> Self {
        match tag {
            Some("user_message") => Self::UserMessage,
            Some("user_message_chunk") => Self::UserMessageChunk,
            Some("agent_message") => Self::AgentMessage,
            Some("agent_message_chunk") => Self::AgentMessageChunk,
            Some("agent_thought") => Self::AgentThought,
            Some("agent_thought_chunk") => Self::AgentThoughtChunk,
            Some("tool_call_update") => Self::ToolCall,
            Some("tool_call_content_chunk") => Self::ToolCallChunk,
            Some("terminal_update") => Self::Terminal,
            Some("terminal_output_chunk") => Self::TerminalChunk,
            Some("plan_update") => Self::Plan,
            Some("state_update") => Self::State,
            Some("config_option_update") => Self::Options,
            Some("available_commands_update") => Self::Commands,
            Some("session_info_update") => Self::Info,
            Some("replay_complete") => Self::ReplayComplete,
            Some("session_message") => Self::SessionMessage,
            Some(_) | None => Self::Other,
        }
    }

    /// A person's message, or a chunk of one: where a run of them begins, a turn opens.
    pub(crate) const fn by_person(self) -> bool {
        matches!(self, Self::UserMessage | Self::UserMessageChunk)
    }

    /// What a replay of the history has: what was said and done, not a turn's state.
    pub(crate) const fn of_history(self) -> bool {
        matches!(
            self,
            Self::UserMessage
                | Self::UserMessageChunk
                | Self::AgentMessage
                | Self::AgentMessageChunk
                | Self::AgentThought
                | Self::AgentThoughtChunk
                | Self::ToolCall
                | Self::ToolCallChunk
                | Self::Terminal
                | Self::TerminalChunk
                | Self::Plan
        )
    }

    /// A chunk of text of one message, which may go merged with the next (`merge.rs`).
    pub(crate) const fn text_chunk(self) -> bool {
        matches!(
            self,
            Self::AgentMessageChunk | Self::AgentThoughtChunk | Self::UserMessageChunk
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_tag_is_read_once_into_its_kind() {
        let kind = |tag: &str| Kind::of(&json!({ "sessionUpdate": tag }));
        assert_eq!(kind("user_message_chunk"), Kind::UserMessageChunk);
        assert_eq!(kind("usage_update"), Kind::Other);
        assert_eq!(Kind::of(&json!({})), Kind::Other);
        assert!(kind("user_message").by_person());
        assert!(!kind("agent_message").by_person());
        assert!(kind("tool_call_update").of_history());
        assert!(!kind("state_update").of_history());
        assert!(kind("agent_thought_chunk").text_chunk());
        assert!(!kind("agent_message").text_chunk());
    }
}
