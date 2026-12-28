//! Decides what every bot shows, from what the agents are doing.

use std::{
    collections::HashSet,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

use tauri::AppHandle;

use crate::{
    crew::Crew,
    event::{AgentId, Event},
    state::{self, Bot, BotState},
    team::{BotId, TabId},
};

/// How often to look for states that have run out.
const TICK: Duration = Duration::from_millis(250);
/// Every state stays at least this long, so that its motion can be recognized.
const MIN_SHOWN: Duration = Duration::from_millis(1200);

enum Input {
    Event(Event),
    TeamEvent(TabId, BotId, Event),
    ForgetTeam(Sender<()>),
}

/// Sends input to the director. Clones talk to the same director.
#[derive(Clone)]
pub struct Director(Sender<Input>);

impl Director {
    pub fn new(app: AppHandle) -> Self {
        let (sender, inputs) = mpsc::channel();
        thread::spawn(move || run(&inputs, |bot, state| state::set(&app, bot, state)));
        Self(sender)
    }

    pub fn event(&self, event: Event) {
        self.send(Input::Event(event));
    }

    /// An event from the team in the panel. Everyone there shows only what
    /// they are doing themselves.
    pub fn team_event(&self, tab: TabId, bot: BotId, event: Event) {
        self.send(Input::TeamEvent(tab, bot, event));
    }

    /// The tabs and bots of another profile have the same IDs. Returns when nothing
    /// shows the old ones any more.
    pub fn forget_team(&self) {
        let (sender, done) = mpsc::channel();
        self.send(Input::ForgetTeam(sender));
        let _ = done.recv();
    }

    fn send(&self, input: Input) {
        // Only fails when the app is shutting down.
        let _ = self.0.send(input);
    }
}

fn run(inputs: &Receiver<Input>, mut show: impl FnMut(Bot, BotState)) {
    let start = Instant::now();
    let mut crew = Crew::new(start);
    let mut guest = Display::new(BotState::Sleeping, start);
    // Also with the plugin, the bots of the panel are no guests.
    let mut ours = HashSet::new();
    let mut team: Vec<((TabId, BotId), AgentId, Display)> = Vec::new();
    loop {
        // While the bots sleep, only new input matters.
        let guest_rests = guest.shown == BotState::Sleeping;
        let team_rests = team.iter().all(|(.., bot)| bot.shown == BotState::Sleeping);
        let input = if guest_rests && team_rests {
            inputs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            inputs.recv_timeout(TICK)
        };
        let now = Instant::now();
        match input {
            Ok(Input::Event(event)) => crew.apply(event, now),
            Ok(Input::TeamEvent(tab, bot, event)) => {
                let bot = (tab, bot);
                let agent = event.agent.clone();
                ours.insert(agent.clone());
                match team.iter_mut().find(|(known, ..)| *known == bot) {
                    Some((_, known, _)) => *known = agent,
                    None => team.push((bot, agent, Display::new(BotState::default(), start))),
                }
                crew.apply(event, now);
            }
            Ok(Input::ForgetTeam(done)) => {
                team.clear();
                // Only fails when nobody waits any more.
                let _ = done.send(());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let wanted = crew.summary(&ours, now);
        if guest.change(wanted, now) {
            show(Bot::Guest, wanted);
        }
        for (id, agent, bot) in &mut team {
            let wanted = crew.state_of(agent, now);
            if bot.change(wanted, now) {
                show(Bot::Team(id.0, id.1), wanted);
            }
        }
    }
}

struct Display {
    shown: BotState,
    since: Instant,
}

impl Display {
    fn new(shown: BotState, since: Instant) -> Self {
        Self { shown, since }
    }

    /// Switches to `wanted`, unless the current state has to stay a bit longer.
    fn change(&mut self, wanted: BotState, now: Instant) -> bool {
        let may_leave = matches!(wanted, BotState::Error | BotState::Waiting)
            || matches!(
                self.shown,
                BotState::Idle | BotState::Sleeping | BotState::Waiting
            )
            || now - self.since >= MIN_SHOWN;
        if wanted == self.shown || !may_leave {
            return false;
        }
        *self = Self::new(wanted, now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_do_not_flicker() {
        let start = Instant::now();
        let mut display = Display::new(BotState::Idle, start);
        assert!(display.change(BotState::Reading, start));
        assert!(!display.change(BotState::Writing, start + MIN_SHOWN / 2));
        assert_eq!(display.shown, BotState::Reading);
        assert!(display.change(BotState::Writing, start + MIN_SHOWN));
    }

    #[test]
    fn errors_do_not_wait() {
        let now = Instant::now();
        let mut display = Display::new(BotState::Reading, now);
        assert!(display.change(BotState::Error, now));
        assert!(!display.change(BotState::Error, now), "no change");
    }

    #[test]
    fn everyone_in_the_team_shows_only_their_own_work() {
        const TAB: TabId = TabId(1);
        const OTHER: TabId = TabId(2);
        let event = |session, activity| {
            let json = format!(
                r#"{{"source":"t","session":"{session}","event":"tool.started","call":"c","activity":"{activity}"}}"#,
            );
            serde_json::from_str(&json).unwrap()
        };
        let (sender, inputs) = mpsc::channel();
        for input in [
            Input::TeamEvent(TAB, BotId(2), event("s1", "reading")),
            Input::TeamEvent(TAB, BotId(3), event("s2", "testing")),
            Input::TeamEvent(OTHER, BotId(2), event("s3", "writing")),
            Input::Event(event("other", "writing")),
            // The plugin tells about one of ours as well.
            Input::Event(event("s2", "testing")),
        ] {
            sender.send(input).unwrap();
        }
        drop(sender);
        let (mut team, mut guest) = (Vec::new(), Vec::new());
        run(&inputs, |bot, state| match bot {
            Bot::Team(tab, id) => team.push((tab, id, state)),
            Bot::Guest => guest.push(state),
        });
        let expected = [
            (TAB, BotId(2), BotState::Reading),
            (TAB, BotId(3), BotState::Testing),
            (OTHER, BotId(2), BotState::Writing),
        ];
        assert_eq!(team, expected);
        assert_eq!(guest, [BotState::Writing]);
    }
}
