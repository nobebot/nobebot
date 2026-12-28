//! What a turn has used, from the last line of Claude Code.
//!
//! `usage` there is only about the bot itself. `modelUsage` also has its subagents, but
//! since 2.1.277, it is about the whole conversation. So the app has to know what it was
//! before the turn.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::stats::Tokens;

/// What Claude Code has counted up to now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spent {
    tokens: Tokens,
}

impl Spent {
    fn read(line: &Value) -> Option<Self> {
        let mut spent = Self::default();
        for model in line["modelUsage"].as_object()?.values() {
            let count = |name: &str| model[name].as_u64().unwrap_or_default();
            spent.tokens.add(Tokens {
                input: count("inputTokens"),
                cached: count("cacheReadInputTokens"),
                written: count("cacheCreationInputTokens"),
                output: count("outputTokens"),
            });
        }
        Some(spent)
    }
}

/// What one turn has used, for the answer to the panel. `spent` is what Claude Code had
/// counted before it, if anybody knows, and becomes what it has counted now.
pub fn of_turn(line: &Value, spent: &mut Option<Spent>, is_for_all: bool) -> Value {
    let usage = &line["usage"];
    let count = |name: &str| usage[name].as_u64().unwrap_or_default();
    let own = Tokens {
        input: count("input_tokens"),
        cached: count("cache_read_input_tokens"),
        written: count("cache_creation_input_tokens"),
        output: count("output_tokens"),
    };
    let now = Spent::read(line);
    let before = if is_for_all {
        now.and_then(|now| spent.replace(now))
    } else {
        Some(Spent::default())
    };
    // `None` if that cannot be, because something was not written down.
    let turn = now.and_then(|now| now.tokens.since(before?.tokens));
    let is_all = |turn: &Tokens| turn.since(own).is_some();
    json!({
        "usage": turn.filter(is_all).unwrap_or(own).report(),
        "_meta": { "nobebot": { "spent": spent } },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The last line of a turn: input and output of the bot itself, and of everything.
    fn line(own: (u64, u64), all: (u64, u64)) -> Value {
        json!({
            "usage": { "input_tokens": own.0, "output_tokens": own.1,
                "cache_read_input_tokens": 200, "cache_creation_input_tokens": 40 },
            "modelUsage": {
                "claude-a": { "inputTokens": all.0, "outputTokens": all.1,
                    "cacheReadInputTokens": 200, "cacheCreationInputTokens": 40 },
            },
        })
    }

    fn turn(line: &Value, spent: &mut Option<Spent>, is_for_all: bool) -> Tokens {
        Tokens::read(&of_turn(line, spent, is_for_all)["usage"]).unwrap()
    }

    #[test]
    fn takes_only_what_the_turn_has_added() {
        let mut spent = Some(Spent::default());
        // One more model has helped.
        let mut first = line((3, 50), (3, 50));
        first["modelUsage"]["claude-b"] = json!({ "inputTokens": 1000, "outputTokens": 9 });
        let tokens = turn(&first, &mut spent, true);
        assert_eq!((tokens.input, tokens.output), (1003, 59));
        assert_eq!((tokens.cached, tokens.written), (200, 40));

        let mut second = first;
        second["usage"] = json!({ "input_tokens": 5, "output_tokens": 7 });
        second["modelUsage"]["claude-a"]["inputTokens"] = 8.into();
        second["modelUsage"]["claude-a"]["outputTokens"] = 57.into();
        // The app was closed in between. Older versions have also written down the cost.
        let mut kept = serde_json::to_value(spent).unwrap();
        kept["cost"] = 250_000_000.into();
        kept["unknown"] = 0.into();
        let mut spent = serde_json::from_value(kept).unwrap();
        let tokens = turn(&second, &mut spent, true);
        assert_eq!((tokens.input, tokens.output, tokens.sum()), (5, 7, 12));
    }

    #[test]
    fn old_versions_only_count_their_own_run() {
        let mut spent = None;
        for _ in 0..2 {
            let tokens = turn(&line((3, 50), (30, 60)), &mut spent, false);
            assert_eq!((tokens.input, tokens.output), (30, 60));
        }
    }

    #[test]
    fn takes_its_own_tokens_if_nobody_knows_what_was_before() {
        let mut spent = None;
        let tokens = turn(&line((3, 50), (900, 800)), &mut spent, true);
        assert_eq!((tokens.input, tokens.output), (3, 50));
        // From now on, it knows, also what a subagent has used.
        let mut next = line((3, 50), (913, 850));
        next["modelUsage"]["claude-a"]["cacheReadInputTokens"] = 400.into();
        next["modelUsage"]["claude-a"]["cacheCreationInputTokens"] = 80.into();
        let tokens = turn(&next, &mut spent, true);
        assert_eq!((tokens.input, tokens.output), (13, 50));
        // Claude Code has not written down the last turns, so it begins with less.
        let tokens = turn(&line((3, 50), (13, 60)), &mut spent, true);
        assert_eq!((tokens.input, tokens.output), (3, 50));

        let bare = json!({ "usage": { "input_tokens": 3 } });
        assert_eq!(turn(&bare, &mut spent, true).input, 3);
    }
}
