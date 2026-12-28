//! Events that coding agent plugins send to the app. See docs/events.md.

use serde::Deserialize;

/// One session of one coding agent. Every session is tracked separately.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
pub struct AgentId {
    /// The tool the event comes from, for example `opencode`.
    pub source: Id,
    pub session: Id,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Event {
    #[serde(flatten)]
    pub agent: AgentId,
    #[serde(flatten)]
    pub kind: EventKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "event")]
pub enum EventKind {
    /// The agent starts working on a prompt.
    #[serde(rename = "turn.started")]
    TurnStarted,
    #[serde(rename = "tool.started")]
    ToolStarted { call: Id, activity: Activity },
    #[serde(rename = "tool.finished")]
    ToolFinished { call: Id, outcome: Outcome },
    /// The agent is done with the prompt.
    #[serde(rename = "turn.finished")]
    TurnFinished { outcome: Outcome },
    /// No more events will come from this session.
    #[serde(rename = "session.closed")]
    SessionClosed,
    /// The agent waits for the user, or not any more. Only the panel knows
    /// this. Plugins cannot send it.
    #[serde(skip)]
    Waiting(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Activity {
    Reading,
    Writing,
    Testing,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Success,
    Failure,
    /// Stopped by the user, or the result is not known. Neither good nor bad
    /// news.
    Cancelled,
}

/// A short opaque identifier.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Id(String);

impl Id {
    const MAX_LEN: usize = 128;

    pub fn from_static(id: &'static str) -> Self {
        Self::try_from(id.to_owned()).expect("a valid id")
    }
}

impl TryFrom<String> for Id {
    type Error = &'static str;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        if id.is_empty() || id.len() > Self::MAX_LEN {
            return Err("an id must have 1 to 128 characters");
        }
        if !id.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("an id must be printable ASCII without spaces");
        }
        Ok(Self(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Result<Event, serde_json::Error> {
        serde_json::from_str(json)
    }

    #[test]
    fn parses_events_and_ignores_unknown_fields() {
        let event = parse(
            r#"{"source":"opencode","session":"s1","event":"tool.started",
                "call":"c1","activity":"testing","added_later":true}"#,
        )
        .unwrap();
        assert_eq!(event.agent.session, Id("s1".into()));
        assert_eq!(
            event.kind,
            EventKind::ToolStarted {
                call: Id("c1".into()),
                activity: Activity::Testing
            }
        );
    }

    #[test]
    fn rejects_bad_events() {
        for bad in [
            r#"{"source":"opencode","session":"s1"}"#,
            r#"{"source":"opencode","session":"s1","event":"unknown"}"#,
            r#"{"source":"opencode","session":"","event":"turn.started"}"#,
            r#"{"source":"open code","session":"s1","event":"turn.started"}"#,
            r#"{"source":"opencode","session":"s1","event":"tool.started","call":"c1"}"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let long = "x".repeat(Id::MAX_LEN + 1);
        assert!(Id::try_from(long).is_err());
    }
}
