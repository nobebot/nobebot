//! Turns events from any number of agents into bot states.
//!
//! Nothing here reads the clock: the caller passes the current time, which
//! keeps the rules easy to test.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use crate::{
    event::{Activity, AgentId, Event, EventKind, Id, Outcome},
    state::BotState,
};

/// How long an activity stays visible after its tool has finished. Most tools
/// finish faster than anyone could notice.
const LINGER: Duration = Duration::from_secs(3);
/// How long tests are shown at least, before their result. Quick ones would
/// otherwise go straight to the result.
const TESTS_SHOWN: Duration = Duration::from_secs(2);
/// How long a success or an error is shown.
const OUTCOME_SHOWN: Duration = Duration::from_secs(4);
/// How long it takes a bot with nothing to do to fall asleep.
const SLEEP_AFTER: Duration = Duration::from_secs(2 * 60);
/// A tool that runs longer has probably died without telling us.
const TOOL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Agents that vanish without `session.closed` are dropped after this long.
const FORGET_AFTER: Duration = Duration::from_secs(60 * 60);

// Limits that keep a misbehaving plugin from using up memory.
const MAX_AGENTS: usize = 64;
const MAX_TOOLS: usize = 64;

/// All known agents.
pub struct Crew {
    agents: HashMap<AgentId, Agent>,
    last_event: Instant,
}

impl Crew {
    pub fn new(now: Instant) -> Self {
        Self {
            agents: HashMap::new(),
            last_event: now,
        }
    }

    pub fn apply(&mut self, event: Event, now: Instant) {
        self.last_event = now;
        self.agents.retain(|_, agent| !agent.is_gone(now));
        if !self.agents.contains_key(&event.agent) {
            if event.kind == EventKind::SessionClosed {
                return;
            }
            self.make_room();
        }
        self.agents
            .entry(event.agent)
            .or_insert_with(|| Agent::new(now))
            .apply(event.kind, now);
    }

    /// The most noteworthy state of all agents but these, for a bot that represents
    /// every one of them. Sleeps if there are none.
    pub fn summary(&self, others: &HashSet<AgentId>, now: Instant) -> BotState {
        self.agents
            .iter()
            .filter(|(id, agent)| !others.contains(id) && !agent.is_gone(now))
            .map(|(_, agent)| agent.state(now))
            .fold(
                BotState::Sleeping,
                |a, b| if rank(b) > rank(a) { b } else { a },
            )
    }

    /// The state of one agent, for a bot that represents only that one.
    pub fn state_of(&self, agent: &AgentId, now: Instant) -> BotState {
        self.agents
            .get(agent)
            .map_or_else(|| self.resting(now), |agent| agent.state(now))
    }

    /// What a bot without an agent does.
    fn resting(&self, now: Instant) -> BotState {
        if now - self.last_event < SLEEP_AFTER {
            BotState::Idle
        } else {
            BotState::Sleeping
        }
    }

    fn make_room(&mut self) {
        while self.agents.len() >= MAX_AGENTS {
            let oldest = self.agents.iter().min_by_key(|(_, agent)| agent.last_event);
            let Some(id) = oldest.map(|(id, _)| id.clone()) else {
                return;
            };
            self.agents.remove(&id);
        }
    }
}

/// Short-lived news first, then the work that takes longest.
fn rank(state: BotState) -> u8 {
    match state {
        BotState::Sleeping => 0,
        BotState::Idle => 1,
        BotState::Reading => 2,
        BotState::Writing => 3,
        BotState::Testing => 4,
        BotState::Success => 5,
        BotState::Error => 6,
        // Nothing goes on without the user.
        BotState::Waiting => 7,
    }
}

struct Tool {
    call: Id,
    activity: Activity,
    started: Instant,
}

struct Agent {
    /// Running tools, oldest first. Agents may run several at once.
    tools: Vec<Tool>,
    /// The activity of the last finished tool, and when it finished.
    finished: Option<(Activity, Instant)>,
    /// A success or an error, and when to start showing it.
    outcome: Option<(BotState, Instant)>,
    waiting: bool,
    last_event: Instant,
    closed: bool,
}

impl Agent {
    fn new(now: Instant) -> Self {
        Self {
            tools: Vec::new(),
            finished: None,
            outcome: None,
            waiting: false,
            last_event: now,
            closed: false,
        }
    }

    fn apply(&mut self, event: EventKind, now: Instant) {
        self.last_event = now;
        self.closed = false;
        match event {
            EventKind::TurnStarted => {
                self.outcome = None;
                self.waiting = false;
            }
            EventKind::ToolStarted { call, activity } => {
                self.tools.retain(|tool| tool.call != call);
                if self.tools.len() >= MAX_TOOLS {
                    self.tools.remove(0);
                }
                self.tools.push(Tool {
                    call,
                    activity,
                    started: now,
                });
            }
            EventKind::ToolFinished { call, outcome } => {
                let Some(index) = self.tools.iter().position(|tool| tool.call == call) else {
                    return;
                };
                let Tool {
                    activity, started, ..
                } = self.tools.remove(index);
                self.finished = Some((activity, now));
                let show_at = match activity {
                    Activity::Testing => now.max(started + TESTS_SHOWN),
                    _ => now,
                };
                match (outcome, activity) {
                    (Outcome::Failure, _) => self.outcome = Some((BotState::Error, show_at)),
                    (Outcome::Success, Activity::Testing) => {
                        self.outcome = Some((BotState::Success, show_at));
                    }
                    (Outcome::Cancelled, _) => self.finished = None,
                    (Outcome::Success, _) => {}
                }
            }
            EventKind::TurnFinished { outcome } => {
                self.tools.clear();
                self.finished = None;
                self.waiting = false;
                match outcome {
                    Outcome::Success => self.outcome = Some((BotState::Success, now)),
                    Outcome::Failure => self.outcome = Some((BotState::Error, now)),
                    // The result of tests may still be on its way.
                    Outcome::Cancelled => {}
                }
            }
            EventKind::Waiting(is_waiting) => self.waiting = is_waiting,
            EventKind::SessionClosed => {
                self.waiting = false;
                self.tools.clear();
                self.finished = None;
                // Keep the outcome: a one-shot run closes right after it
                // finishes, and its result should still be seen.
                self.closed = true;
            }
        }
    }

    fn state(&self, now: Instant) -> BotState {
        if self.waiting {
            return BotState::Waiting;
        }
        if let Some(outcome) = self.visible_outcome(now) {
            return outcome;
        }
        let running = || self.tools.iter().filter(|t| now - t.started < TOOL_TIMEOUT);
        let finished = self
            .finished
            .filter(|(_, at)| now - *at < LINGER)
            .map(|(activity, _)| activity);
        running()
            .rev()
            .map(|tool| tool.activity)
            .chain(finished)
            .find_map(activity_state)
            .unwrap_or_else(|| {
                if running().next().is_some() || now - self.last_event < SLEEP_AFTER {
                    BotState::Idle
                } else {
                    BotState::Sleeping
                }
            })
    }

    fn visible_outcome(&self, now: Instant) -> Option<BotState> {
        self.outcome
            .filter(|(_, at)| (*at..*at + OUTCOME_SHOWN).contains(&now))
            .map(|(state, _)| state)
    }

    fn is_gone(&self, now: Instant) -> bool {
        (now - self.last_event >= FORGET_AFTER && !self.waiting)
            || (self.closed && self.visible_outcome(now).is_none())
    }
}

fn activity_state(activity: Activity) -> Option<BotState> {
    match activity {
        Activity::Reading => Some(BotState::Reading),
        Activity::Writing => Some(BotState::Writing),
        Activity::Testing => Some(BotState::Testing),
        Activity::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A crew with its own clock and events in short notation.
    struct Sim {
        crew: Crew,
        now: Instant,
    }

    impl Sim {
        fn new() -> Self {
            let now = Instant::now();
            Self {
                crew: Crew::new(now),
                now,
            }
        }

        fn wait(&mut self, time: Duration) -> &mut Self {
            self.now += time;
            self
        }

        fn send(&mut self, session: &str, kind: EventKind) -> &mut Self {
            let agent = AgentId {
                source: id("test"),
                session: id(session),
            };
            self.crew.apply(Event { agent, kind }, self.now);
            self
        }

        fn start(&mut self, session: &str, call: &str, activity: Activity) -> &mut Self {
            let call = id(call);
            self.send(session, EventKind::ToolStarted { call, activity })
        }

        fn finish(&mut self, session: &str, call: &str, outcome: Outcome) -> &mut Self {
            let call = id(call);
            self.send(session, EventKind::ToolFinished { call, outcome })
        }

        fn end_turn(&mut self, session: &str, outcome: Outcome) -> &mut Self {
            self.send(session, EventKind::TurnFinished { outcome })
        }

        #[track_caller]
        fn expect(&mut self, state: BotState) -> &mut Self {
            assert_eq!(self.crew.summary(&HashSet::new(), self.now), state);
            self
        }
    }

    fn id(id: &str) -> Id {
        id.to_owned().try_into().unwrap()
    }

    #[test]
    fn falls_asleep_when_nothing_happens_and_wakes_up() {
        Sim::new()
            .expect(BotState::Sleeping)
            .send("a", EventKind::TurnStarted)
            .expect(BotState::Idle)
            .wait(SLEEP_AFTER)
            .expect(BotState::Sleeping);
    }

    #[test]
    fn shows_an_activity_a_little_longer_than_it_takes() {
        Sim::new()
            .start("a", "1", Activity::Reading)
            .finish("a", "1", Outcome::Success)
            .expect(BotState::Reading)
            .wait(LINGER)
            .expect(BotState::Idle);
    }

    #[test]
    fn falls_back_to_the_tool_that_is_still_running() {
        Sim::new()
            .start("a", "1", Activity::Writing)
            .start("a", "2", Activity::Reading)
            .expect(BotState::Reading)
            .finish("a", "2", Outcome::Success)
            .expect(BotState::Writing);
    }

    #[test]
    fn tests_end_in_success_or_error() {
        for (outcome, state) in [
            (Outcome::Success, BotState::Success),
            (Outcome::Failure, BotState::Error),
        ] {
            Sim::new()
                .start("a", "1", Activity::Testing)
                .wait(Duration::from_secs(10 * 60))
                .expect(BotState::Testing)
                .finish("a", "1", outcome)
                .expect(state)
                .wait(OUTCOME_SHOWN)
                .expect(BotState::Idle);
        }
    }

    #[test]
    fn quick_tests_are_seen_before_their_result() {
        Sim::new()
            .start("a", "1", Activity::Testing)
            .finish("a", "1", Outcome::Failure)
            .expect(BotState::Testing)
            .wait(TESTS_SHOWN)
            .expect(BotState::Error)
            .wait(OUTCOME_SHOWN)
            .expect(BotState::Idle);
    }

    #[test]
    fn only_a_failure_of_an_ordinary_tool_is_news() {
        Sim::new()
            .start("a", "1", Activity::Other)
            .finish("a", "1", Outcome::Success)
            .expect(BotState::Idle)
            .start("a", "2", Activity::Other)
            .finish("a", "2", Outcome::Failure)
            .expect(BotState::Error);
    }

    #[test]
    fn a_cancelled_turn_just_stops() {
        Sim::new()
            .start("a", "1", Activity::Testing)
            .end_turn("a", Outcome::Cancelled)
            .expect(BotState::Idle);
    }

    #[test]
    fn a_question_stays_until_it_is_answered() {
        Sim::new()
            .send("a", EventKind::Waiting(true))
            .start("b", "1", Activity::Testing)
            .wait(FORGET_AFTER)
            .send("b", EventKind::TurnStarted)
            .expect(BotState::Waiting)
            .send("a", EventKind::Waiting(false))
            .expect(BotState::Idle)
            .send("a", EventKind::Waiting(true))
            .end_turn("a", Outcome::Cancelled)
            .expect(BotState::Idle);
    }

    #[test]
    fn the_result_of_tests_outlives_the_turn() {
        Sim::new()
            .start("a", "1", Activity::Testing)
            .finish("a", "1", Outcome::Failure)
            .end_turn("a", Outcome::Cancelled)
            .wait(TESTS_SHOWN)
            .expect(BotState::Error);
    }

    #[test]
    fn a_finished_turn_is_seen_even_if_the_session_closes_at_once() {
        let mut sim = Sim::new();
        sim.end_turn("a", Outcome::Success)
            .send("a", EventKind::SessionClosed)
            .expect(BotState::Success)
            .wait(OUTCOME_SHOWN)
            .expect(BotState::Sleeping)
            .send("b", EventKind::TurnStarted);
        assert_eq!(sim.crew.agents.len(), 1, "the closed session is dropped");
    }

    #[test]
    fn agents_do_not_disturb_each_other() {
        Sim::new()
            .start("a", "1", Activity::Testing)
            // The same call id in another session is another tool.
            .start("b", "1", Activity::Reading)
            .expect(BotState::Testing)
            .finish("b", "1", Outcome::Failure)
            .expect(BotState::Error)
            .wait(OUTCOME_SHOWN)
            .expect(BotState::Testing)
            .send("b", EventKind::SessionClosed)
            .expect(BotState::Testing)
            .wait(TESTS_SHOWN)
            .finish("a", "1", Outcome::Success)
            .expect(BotState::Success);
    }

    #[test]
    fn those_of_the_panel_are_no_guests() {
        let mut sim = Sim::new();
        sim.start("panel", "1", Activity::Testing)
            .start("terminal", "1", Activity::Reading);
        let agent = |session| AgentId {
            source: id("test"),
            session: id(session),
        };
        let mut ours = HashSet::from([agent("panel")]);
        assert_eq!(sim.crew.summary(&ours, sim.now), BotState::Reading);
        ours.insert(agent("terminal"));
        assert_eq!(sim.crew.summary(&ours, sim.now), BotState::Sleeping);
    }

    #[test]
    fn a_long_tool_keeps_the_bot_awake_until_it_times_out() {
        Sim::new()
            .start("a", "1", Activity::Other)
            .wait(SLEEP_AFTER)
            .expect(BotState::Idle)
            .wait(TOOL_TIMEOUT)
            .expect(BotState::Sleeping);
    }

    #[test]
    fn ignores_the_end_of_an_unknown_tool() {
        Sim::new()
            .finish("a", "1", Outcome::Failure)
            .expect(BotState::Idle);
    }

    #[test]
    fn memory_use_is_limited() {
        let mut sim = Sim::new();
        for n in 0..MAX_AGENTS + 10 {
            sim.wait(Duration::from_millis(1))
                .send(&format!("s{n}"), EventKind::TurnStarted);
        }
        assert_eq!(sim.crew.agents.len(), MAX_AGENTS);
        for n in 0..MAX_TOOLS + 10 {
            sim.start("last", &format!("c{n}"), Activity::Other);
        }
        assert!(sim.crew.agents.values().all(|a| a.tools.len() <= MAX_TOOLS));
        sim.wait(FORGET_AFTER).send("new", EventKind::TurnStarted);
        assert_eq!(sim.crew.agents.len(), 1, "silent agents are dropped");
    }
}
