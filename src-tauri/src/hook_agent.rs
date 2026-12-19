//! The agents whose hooks Ridge installs and reads, by every name they go by. Compiled into both the app and
//! `ridge-notify`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentId {
    Claude,
    Codex,
    Antigravity,
    Cursor,
}

impl AgentId {
    pub const ALL: [AgentId; 4] = [AgentId::Claude, AgentId::Codex, AgentId::Antigravity, AgentId::Cursor];

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        Self::ALL
            .into_iter()
            .find(|agent| s.eq_ignore_ascii_case(agent.id()) || s.eq_ignore_ascii_case(agent.cli_agent()))
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Cursor => "cursor",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::Cursor => "Cursor",
        }
    }

    /// The name `ridge-notify hook` is given, and the one its pipe request carries.
    pub fn cli_agent(self) -> &'static str {
        match self {
            Self::Claude => "claude-code",
            other => other.id(),
        }
    }
}
