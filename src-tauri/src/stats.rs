//! What a profile has done with NobeBot: only numbers, and only on this computer.
//! Nothing here is ever sent anywhere, and nothing says what was written.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

use chrono::{Days, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    agent::engine::Engine,
    files,
    profiles::Place,
    team::{Bot, BotId, Color, Role, Shape},
};

/// Something worth counting.
#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    /// The user has written to somebody.
    Message,
    /// A bot has finished its part.
    Turn {
        bot: Box<Bot>,
        /// `None` if the engine does not say what it uses.
        model: Option<Model>,
    },
    /// What the engine has reported for one turn.
    Tokens { engine: Engine, tokens: Tokens },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub engine: Engine,
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tokens {
    /// Without what the engine has read from its cache, or written to it. Older versions of
    /// the app have counted what was written here.
    pub input: u64,
    pub cached: u64,
    pub written: u64,
    /// Also what the model has thought.
    pub output: u64,
}

impl Tokens {
    /// Reads `usage` of the Agent Client Protocol, where nothing is counted twice.
    /// `None` if the engine does not report anything, or if it does not add up.
    pub fn read(usage: &Value) -> Option<Self> {
        let count = |name: &str| usage[name].as_u64().unwrap_or_default();
        let mut tokens = Self {
            input: count("inputTokens"),
            cached: count("cachedReadTokens"),
            written: count("cachedWriteTokens"),
            output: count("outputTokens"),
        };
        let thoughts = count("thoughtTokens");
        match usage["totalTokens"].as_u64() {
            // Antigravity has them in the output already.
            Some(total) if total == tokens.sum() => {}
            // Old versions of Antigravity have also had the cache in the input.
            Some(total) if total != tokens.sum().saturating_add(thoughts) => return None,
            // OpenCode has them beside it.
            _ => tokens.output = tokens.output.saturating_add(thoughts),
        }
        (tokens != Self::default()).then_some(tokens)
    }

    /// The opposite of `read`.
    pub fn report(&self) -> Value {
        json!({
            "inputTokens": self.input,
            "cachedReadTokens": self.cached,
            "cachedWriteTokens": self.written,
            "outputTokens": self.output,
        })
    }

    /// `None` if one of them has become less.
    pub fn since(self, before: Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_sub(before.input)?,
            cached: self.cached.checked_sub(before.cached)?,
            written: self.written.checked_sub(before.written)?,
            output: self.output.checked_sub(before.output)?,
        })
    }

    pub fn sum(&self) -> u64 {
        self.input
            .saturating_add(self.cached)
            .saturating_add(self.written)
            .saturating_add(self.output)
    }

    pub fn add(&mut self, more: Self) {
        self.input = self.input.saturating_add(more.input);
        self.cached = self.cached.saturating_add(more.cached);
        self.written = self.written.saturating_add(more.written);
        self.output = self.output.saturating_add(more.output);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Counts {
    /// When the app has begun to count.
    since: NaiveDate,
    /// How many messages the user has written, on the days when there were any.
    #[serde(default)]
    days: BTreeMap<NaiveDate, u64>,
    #[serde(default)]
    models: Vec<ModelCount>,
    #[serde(default)]
    bots: Vec<BotCount>,
    #[serde(default)]
    engines: Vec<EngineCount>,
    /// The first day of `work`. Older versions have only counted messages by day.
    #[serde(default)]
    work_since: Option<NaiveDate>,
    /// What the bots have done, on the days when there was anything.
    #[serde(default)]
    work: BTreeMap<NaiveDate, DayCount>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct DayCount {
    #[serde(default)]
    turns: u64,
    /// `None` if no engine has reported any.
    #[serde(default)]
    tokens: Option<Tokens>,
    #[serde(default)]
    bots: Vec<BotCount>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ModelCount {
    #[serde(flatten)]
    model: Model,
    turns: u64,
}

/// As it was in its last turn, because the user may remove it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct BotCount {
    id: BotId,
    name: String,
    role: Role,
    shape: Shape,
    color: Color,
    turns: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct EngineCount {
    engine: Engine,
    turns: u64,
    /// `None` as long as it has not reported any.
    #[serde(default)]
    tokens: Option<Tokens>,
}

impl Counts {
    fn new(today: NaiveDate) -> Self {
        Self {
            since: today,
            days: BTreeMap::new(),
            models: Vec::new(),
            bots: Vec::new(),
            engines: Vec::new(),
            work_since: Some(today),
            work: BTreeMap::new(),
        }
    }

    /// For those of an older version. Nobody knows what the bots have already done today.
    fn begin_with_days(&mut self, today: NaiveDate) {
        self.work_since = self
            .work_since
            .or_else(|| today.checked_add_days(Days::new(1)));
    }

    fn count(&mut self, fact: Fact, today: NaiveDate) {
        self.count_day(&fact, today);
        match fact {
            Fact::Message => *self.days.entry(today).or_default() += 1,
            Fact::Turn { bot, model } => {
                self.engine(bot.engine).turns += 1;
                if let Some(model) = model {
                    self.count_model(model);
                }
                count_bot(&mut self.bots, *bot);
            }
            Fact::Tokens { engine, tokens } => {
                let known = self.engine(engine);
                known.tokens.get_or_insert_default().add(tokens);
            }
        }
    }

    fn engine(&mut self, engine: Engine) -> &mut EngineCount {
        let index = self.engines.iter().position(|known| known.engine == engine);
        let index = index.unwrap_or_else(|| {
            self.engines.push(EngineCount {
                engine,
                turns: 0,
                tokens: None,
            });
            self.engines.len() - 1
        });
        &mut self.engines[index]
    }

    fn count_model(&mut self, model: Model) {
        let is_same = |known: &&mut ModelCount| {
            known.model.engine == model.engine && known.model.id == model.id
        };
        match self.models.iter_mut().find(is_same) {
            Some(known) => {
                known.turns += 1;
                known.model.name = model.name;
            }
            None => self.models.push(ModelCount { model, turns: 1 }),
        }
    }

    fn count_day(&mut self, fact: &Fact, today: NaiveDate) {
        if self.work_since.is_none_or(|since| today < since) {
            return;
        }
        match fact {
            Fact::Message => {}
            Fact::Turn { bot, .. } => {
                let day = self.work.entry(today).or_default();
                day.turns += 1;
                count_bot(&mut day.bots, (**bot).clone());
            }
            Fact::Tokens { tokens, .. } => {
                let day = self.work.entry(today).or_default();
                day.tokens.get_or_insert_default().add(*tokens);
            }
        }
    }

    fn view(&self, today: NaiveDate) -> StatsView {
        let (streak, longest) = streaks(self.days.keys().copied(), today);
        let mut models = self.models.clone();
        models.sort_by_key(|count| std::cmp::Reverse(count.turns));
        let work = self.work.iter().map(|(date, day)| {
            let view = DayView {
                turns: day.turns,
                tokens: day.tokens,
                bot: busiest(&day.bots),
            };
            (*date, view)
        });
        StatsView {
            today,
            since: self.since,
            messages: self.days.values().sum(),
            active_days: self.days.len(),
            streak,
            longest_streak: longest,
            days: self.days.clone(),
            model: models.into_iter().next(),
            bot: busiest(&self.bots),
            engines: self.engines.clone(),
            work_since: self.work_since,
            work: work.collect(),
        }
    }
}

/// Keeps how the bot looks now.
fn count_bot(bots: &mut Vec<BotCount>, bot: Bot) {
    let known = bots.iter().position(|known| known.id == bot.id);
    let turns = known.map_or(0, |index| bots.swap_remove(index).turns);
    bots.push(BotCount {
        id: bot.id,
        name: bot.name,
        role: bot.role,
        shape: bot.shape,
        color: bot.color,
        turns: turns + 1,
    });
}

/// The one with the most turns. The older one, if there are several.
fn busiest(bots: &[BotCount]) -> Option<BotCount> {
    let order = |count: &&BotCount| (std::cmp::Reverse(count.turns), count.id.0);
    bots.iter().min_by_key(order).cloned()
}

/// How many days in a row there were messages: until now, and at most. Today still
/// has time, so it does not end anything.
fn streaks(days: impl Iterator<Item = NaiveDate>, today: NaiveDate) -> (usize, usize) {
    let mut run = 0;
    let mut longest = 0;
    let mut last: Option<NaiveDate> = None;
    for day in days {
        let is_next = last.is_some_and(|last| last.checked_add_days(Days::new(1)) == Some(day));
        run = if is_next { run + 1 } else { 1 };
        longest = longest.max(run);
        last = Some(day);
    }
    // The clock may have been wrong, so the last day can also be in the future.
    let is_going = last.is_some_and(|last| last.checked_add_days(Days::new(1)) >= Some(today));
    (if is_going { run } else { 0 }, longest)
}

/// Matches `Stats` in src/panel/view.ts.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StatsView {
    today: NaiveDate,
    since: NaiveDate,
    messages: u64,
    active_days: usize,
    streak: usize,
    longest_streak: usize,
    days: BTreeMap<NaiveDate, u64>,
    /// The one with the most turns.
    model: Option<ModelCount>,
    bot: Option<BotCount>,
    engines: Vec<EngineCount>,
    work_since: Option<NaiveDate>,
    work: BTreeMap<NaiveDate, DayView>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct DayView {
    turns: u64,
    tokens: Option<Tokens>,
    bot: Option<BotCount>,
}

/// Counts for one profile. Clones count together.
#[derive(Clone)]
pub struct Stats {
    file: Option<(PathBuf, &'static str)>,
    counts: Arc<Mutex<Counts>>,
}

impl Stats {
    pub fn load(place: &Place) -> Self {
        let file = place.stats();
        let known = file.as_ref().and_then(|(dir, name)| {
            let file = dir.join(name);
            let json = fs::read(&file).ok()?;
            let counts = serde_json::from_slice(&json);
            counts
                .inspect_err(|error| {
                    eprintln!("could not read the statistics: {error}");
                    files::put_aside(&file);
                })
                .ok()
        });
        let mut counts = known.unwrap_or_else(|| Counts::new(today()));
        counts.begin_with_days(today());
        Self {
            file,
            counts: Arc::new(Mutex::new(counts)),
        }
    }

    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.counts.lock().unwrap()
    }

    pub fn count(&self, fact: Fact) {
        let mut counts = self.counts();
        counts.count(fact, today());
        if let Some((dir, name)) = &self.file {
            let json = serde_json::to_vec_pretty(&*counts).map_err(Into::into);
            if let Err(error) = json.and_then(|json| files::write(dir, name, &json)) {
                eprintln!("could not save the statistics: {error}");
            }
        }
    }

    pub fn view(&self) -> StatsView {
        self.counts().view(today())
    }
}

/// Where the user is, because their day ends there.
fn today() -> NaiveDate {
    Local::now().date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{panel::folder::tests::TempDir, profiles::Dirs};

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn used(tokens: Tokens) -> Fact {
        Fact::Tokens {
            engine: Engine::Claude,
            tokens,
        }
    }

    fn streaks_of(days: &[&str], today: &str) -> (usize, usize) {
        streaks(days.iter().map(|text| day(text)), day(today))
    }

    #[test]
    fn a_streak_lasts_until_a_day_is_over_without_a_message() {
        let days = [
            "2026-02-26",
            "2026-02-27",
            "2026-02-28",
            "2026-03-01",
            "2026-03-04",
            "2026-03-05",
        ];
        assert_eq!(streaks_of(&days, "2026-03-05"), (2, 4));
        assert_eq!(streaks_of(&days, "2026-03-06"), (2, 4), "still possible");
        assert_eq!(streaks_of(&days, "2026-03-07"), (0, 4));
        assert_eq!(streaks_of(&days[..1], "2026-02-26"), (1, 1));
        assert_eq!(streaks_of(&[], "2026-02-26"), (0, 0));
    }

    #[test]
    fn counts_who_worked_and_with_what() {
        let (monday, tuesday) = (day("2026-03-02"), day("2026-03-03"));
        let mut counts = Counts::new(monday);
        let mut boss = Bot::new(BotId(1), Role::Boss);
        boss.engine = Engine::Claude;
        let model = |id: &str| Model {
            engine: Engine::Claude,
            id: id.into(),
            name: id.to_uppercase(),
        };
        let turn = |bot: &Bot, model| Fact::Turn {
            bot: Box::new(bot.clone()),
            model,
        };
        counts.count(Fact::Message, monday);
        counts.count(turn(&boss, Some(model("a"))), monday);
        counts.count(turn(&boss, Some(model("b"))), monday);
        for _ in 0..2 {
            counts.count(Fact::Message, tuesday);
        }
        let mut tester = Bot::new(BotId(3), Role::Tester);
        tester.engine = Engine::Antigravity;
        counts.count(turn(&tester, None), tuesday);
        boss.name = "Ada".into();
        counts.count(turn(&boss, Some(model("b"))), tuesday);
        let tokens = Tokens {
            input: 10,
            cached: 5,
            written: 3,
            output: 2,
        };
        for _ in 0..2 {
            counts.count(used(tokens), tuesday);
        }

        // It goes through the disk.
        let json = serde_json::to_string(&counts).unwrap();
        assert_eq!(serde_json::from_str::<Counts>(&json).unwrap(), counts);
        let view = counts.view(tuesday);
        assert_eq!((view.messages, view.active_days, view.streak), (3, 2, 2));
        let model = view.model.unwrap();
        assert_eq!((model.model.name.as_str(), model.turns), ("B", 2));
        let bot = view.bot.unwrap();
        assert_eq!((bot.name.as_str(), bot.turns), ("Ada", 3));
        let engines: Vec<_> = view
            .engines
            .iter()
            .map(|count| (count.engine, count.turns, count.tokens))
            .collect();
        let sum = Tokens {
            input: 20,
            cached: 10,
            written: 6,
            output: 4,
        };
        let expected = [
            (Engine::Claude, 3, Some(sum)),
            (Engine::Antigravity, 1, None),
        ];
        assert_eq!(engines, expected);
    }

    #[test]
    fn knows_what_the_bots_did_on_a_day() {
        let (monday, tuesday) = (day("2026-03-02"), day("2026-03-03"));
        let turn = |id, role| Fact::Turn {
            bot: Box::new(Bot::new(BotId(id), role)),
            model: None,
        };
        let tokens = Tokens {
            input: 10,
            cached: 5,
            written: 3,
            output: 2,
        };
        let work = |counts: &mut Counts, today| {
            counts.count(turn(3, Role::Tester), today);
            counts.count(turn(1, Role::Boss), today);
            counts.count(turn(3, Role::Tester), today);
        };
        let mut counts = Counts::new(monday);
        work(&mut counts, monday);
        counts.count(turn(1, Role::Boss), tuesday);
        for _ in 0..2 {
            counts.count(used(tokens), tuesday);
        }
        let json = serde_json::to_string(&counts).unwrap();
        assert_eq!(serde_json::from_str::<Counts>(&json).unwrap(), counts);
        let view = counts.view(tuesday);
        assert_eq!(view.work_since, Some(monday));
        let of = |date| {
            let day: &DayView = &view.work[&date];
            let bot = day.bot.as_ref().unwrap();
            (day.turns, day.tokens, bot.id, bot.turns)
        };
        assert_eq!(of(monday), (3, None, BotId(3), 2));
        let sum = Tokens {
            input: 20,
            cached: 10,
            written: 6,
            output: 4,
        };
        assert_eq!(of(tuesday), (1, Some(sum), BotId(1), 1));

        // An older version may have already missed something on this day.
        let old = json!({ "since": "2026-03-01", "days": { "2026-03-02": 4 } });
        let mut counts: Counts = serde_json::from_value(old).unwrap();
        counts.begin_with_days(monday);
        work(&mut counts, monday);
        work(&mut counts, tuesday);
        counts.begin_with_days(tuesday);
        let view = counts.view(tuesday);
        assert_eq!(view.work_since, Some(tuesday));
        assert_eq!(view.work.keys().collect::<Vec<_>>(), [&tuesday]);
        assert_eq!(view.bot.unwrap().turns, 4);
    }

    #[test]
    fn reads_only_what_an_engine_really_reports() {
        // From OpenCode 2.6.7.
        let usage = json!({
            "inputTokens": 800, "outputTokens": 40, "totalTokens": 1050,
            "thoughtTokens": 10, "cachedReadTokens": 200,
        });
        let tokens = Tokens::read(&usage).unwrap();
        assert_eq!((tokens.input, tokens.cached, tokens.output), (800, 200, 50));
        // From Antigravity 1.5.12, which has the thoughts in the output.
        let usage = json!({
            "inputTokens": 2181, "outputTokens": 23, "cachedReadTokens": 12119,
            "cachedWriteTokens": 0, "thoughtTokens": 19, "totalTokens": 14323,
        });
        let tokens = Tokens::read(&usage).unwrap();
        assert_eq!((tokens.input, tokens.cached), (2181, 12119));
        assert_eq!((tokens.output, tokens.sum()), (23, 14323));
        // From an old version, where nobody knows what is a part of what.
        let usage = json!({
            "inputTokens": 42, "outputTokens": 3, "cachedReadTokens": 24,
            "thoughtTokens": 9, "totalTokens": 54,
        });
        assert_eq!(Tokens::read(&usage), None);
        for nothing in [json!(null), json!({}), json!({ "inputTokens": 0 })] {
            assert_eq!(Tokens::read(&nothing), None);
        }
    }

    /// One has counted no written tokens yet, and a later one has also counted the cost.
    #[test]
    fn reads_the_files_of_older_versions() {
        let old = json!({
            "since": "2026-12-25",
            "engines": [
                { "engine": "claude", "turns": 125,
                    "tokens": { "input": 2_835_836, "cached": 19_157_505, "output": 786_423 } },
                { "engine": "codex", "turns": 1,
                    "tokens": { "input": 5, "cached": 0, "written": 2, "output": 1 },
                    "worth": { "nanos": 6_725, "tokens": 8 } },
            ],
            "work_since": "2026-12-26",
            "work": { "2026-12-27": { "turns": 2,
                "tokens": { "input": 100, "cached": 0, "output": 1 },
                "worth": { "nanos": 1000, "tokens": 101 } } },
        });
        let today = day("2026-12-27");
        let mut counts: Counts = serde_json::from_value(old).unwrap();
        let tokens = Tokens {
            input: 10,
            ..Tokens::default()
        };
        counts.count(used(tokens), today);
        let view = counts.view(today);
        let sums = view.engines.iter().map(|count| count.tokens.unwrap().sum());
        assert_eq!(sums.collect::<Vec<_>>(), [22_779_774, 8]);
        assert_eq!(view.work[&today].tokens.unwrap().sum(), 111);
        assert_eq!(view.work[&today].turns, 2);
    }

    #[test]
    fn goes_on_after_a_restart_and_keeps_what_it_cannot_read() {
        let temp = TempDir::new();
        let place = Place::at(Dirs {
            config: temp.0.join("config"),
            data: temp.0.join("data"),
        });
        Stats::load(&place).count(Fact::Message);
        Stats::load(&place).count(Fact::Message);
        assert_eq!(Stats::load(&place).view().messages, 2);

        let file = temp.0.join("data/stats.json");
        fs::write(&file, "{").unwrap();
        assert_eq!(Stats::load(&place).view().messages, 0);
        assert!(temp.0.join("data/stats.broken.json").exists());
    }
}
