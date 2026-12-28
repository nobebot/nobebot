//! Teams and the bots in them, as the user has set them up.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::agent::engine::Engine;

const MAX_NAME: usize = 32;
/// Must match `MAX_JOB` in src/panel/bot.ts.
const MAX_JOB: usize = 2000;

/// Never used twice, not even in different teams.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BotId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TeamId(pub u32);

/// A conversation with a team. Never used twice either.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub id: TeamId,
    /// Empty for the first team. The panel then shows a name in the language of
    /// the user.
    #[serde(default)]
    pub name: String,
    /// Where it has worked last. Every tab has its own.
    #[serde(default)]
    pub folder: Option<PathBuf>,
    /// The boss is the first one, and there is only one.
    pub bots: Vec<Bot>,
    /// What the user does not want to be asked about again.
    #[serde(default)]
    pub allowed: Vec<Allowed>,
}

/// One command that the user has allowed for good. Exactly this one, and only
/// here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowed {
    pub command: String,
    /// The folder of the team at that time.
    pub folder: PathBuf,
    /// The folder where the command runs.
    pub place: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bot {
    pub id: BotId,
    pub role: Role,
    /// Empty for the name of the role in the language of the user.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub shape: Shape,
    pub color: Color,
    #[serde(default)]
    pub engine: Engine,
    /// `None` for the default of the engine.
    #[serde(default)]
    pub model: Option<String>,
    /// How much the model thinks, in the words of the engine. `None` for its
    /// default.
    #[serde(default)]
    pub effort: Option<String>,
    /// What it has to do, in the words of the user. The others have a job from
    /// their role, and this comes on top of it.
    #[serde(default)]
    pub job: String,
    /// The switches of `Role::Custom`. Everybody else has those of their role, so
    /// use `Bot::permissions`.
    #[serde(default)]
    pub may: Permissions,
    /// Nobody may change anything in the folder where it works, so it only reads there.
    /// Every tab has its own folder, so nobody saves this.
    #[serde(skip)]
    pub only_reads: bool,
}

/// Which program and model a bot works with. Matches `Player` in src/panel/view.ts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    pub engine: Engine,
    /// `None` for the default of the engine, and so is `effort`.
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// Must match `SHAPES` in assets/shapes.ts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// Also for bots from before there were shapes.
    #[default]
    Circle,
    Square,
    Capsule,
    Triangle,
    Hexagon,
    Cloud,
    Drop,
    Rhombus,
}

/// Must match `COLORS` in assets/shapes.ts. The other names are those of older
/// versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Teal,
    Red,
    #[serde(alias = "rust")]
    Orange,
    #[serde(alias = "honey")]
    Amber,
    Lime,
    #[serde(alias = "moss")]
    Green,
    Azure,
    #[serde(alias = "sky")]
    Blue,
    Indigo,
    Iris,
    #[serde(alias = "lilac")]
    Violet,
    Purple,
    #[serde(alias = "berry")]
    Pink,
    Salmon,
    Crimson,
    Brown,
    Tan,
    #[serde(alias = "sand")]
    Gray,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Talks to the user and hands out the work.
    Boss,
    Builder,
    Tester,
    Reviewer,
    Designer,
    /// The user has written down what it does, and what it may do.
    Custom,
}

/// What a bot can do. The engines and the app enforce this, not the
/// instructions. What is missing in the settings is switched off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Permissions {
    pub read: bool,
    /// Does not work without reading.
    pub edit: bool,
    /// Commands. They could do all of the above, so each one needs the user.
    pub run: bool,
}

impl Permissions {
    /// Without commands, because nobody can tell what they would change.
    pub fn only_reading(self) -> Self {
        Self {
            read: self.read,
            ..Self::default()
        }
    }
}

impl Team {
    /// The first team. Uses the IDs from `first_bot` on.
    pub fn standard(id: TeamId, first_bot: BotId) -> Self {
        let ids = (first_bot.0..).map(BotId);
        let bots = ids.zip(Role::STANDARD).map(|(id, role)| Bot::new(id, role));
        Self {
            id,
            name: String::new(),
            folder: None,
            bots: bots.collect(),
            allowed: Vec::new(),
        }
    }

    pub fn boss(&self) -> &Bot {
        &self.bots[0]
    }

    pub fn bot(&self, id: BotId) -> Option<&Bot> {
        self.bots.iter().find(|bot| bot.id == id)
    }

    /// Everybody who gets work from the boss.
    pub fn members(&self) -> &[Bot] {
        &self.bots[1..]
    }

    /// Adds a bot or replaces the one with the same ID. Nobody can become the
    /// boss, or stop being it.
    pub fn save(&mut self, mut bot: Bot) -> bool {
        let known = self.bots.iter().position(|known| known.id == bot.id);
        let is_boss = known == Some(0);
        if is_boss != (bot.role == Role::Boss) {
            return false;
        }
        bot.name = self.free_name(&bot);
        bot.model = bot.model.filter(|model| !model.is_empty());
        bot.effort = bot.effort.filter(|effort| !effort.is_empty());
        bot.job = clean_job(&bot.job);
        bot.only_reads = false;
        bot.may = match bot.role {
            Role::Custom => bot.permissions(),
            _ => Permissions::default(),
        };
        match known {
            Some(index) => self.bots[index] = bot,
            None => self.bots.push(bot),
        }
        true
    }

    pub fn remove(&mut self, id: BotId) -> Option<Bot> {
        let index = self.bots.iter().position(|bot| bot.id == id)?;
        (index > 0).then(|| self.bots.remove(index))
    }

    /// The boss calls everybody by name, so all of them have to be different.
    fn free_name(&self, bot: &Bot) -> String {
        let name = clean(&bot.name);
        let is_taken = |name: &str| {
            let mut others = self.bots.iter().filter(|known| known.id != bot.id);
            others.any(|known| known.name().to_lowercase() == name.to_lowercase())
        };
        let wanted = if name.is_empty() {
            bot.role.name()
        } else {
            &name
        };
        if !is_taken(wanted) {
            return name;
        }
        let names = (2..).map(|number| format!("{wanted} {number}"));
        names.into_iter().find(|name| !is_taken(name)).unwrap()
    }

    /// Whether the rest of the app can work with it.
    pub fn is_valid(&self) -> bool {
        let is_boss = |bot: &Bot| bot.role == Role::Boss;
        self.bots.first().is_some_and(is_boss) && !self.members().iter().any(is_boss)
    }
}

impl Bot {
    pub fn new(id: BotId, role: Role) -> Self {
        let (shape, color) = match role {
            Role::Boss => (Shape::Circle, Color::Violet),
            Role::Builder => (Shape::Square, Color::Amber),
            Role::Tester => (Shape::Triangle, Color::Teal),
            Role::Reviewer => (Shape::Hexagon, Color::Green),
            Role::Designer => (Shape::Cloud, Color::Pink),
            Role::Custom => (Shape::Drop, Color::Blue),
        };
        Self {
            id,
            role,
            name: String::new(),
            shape,
            color,
            engine: Engine::default(),
            model: None,
            effort: None,
            job: String::new(),
            may: Permissions::default(),
            only_reads: false,
        }
    }

    /// For the language model.
    pub fn name(&self) -> &str {
        if self.name.is_empty() {
            self.role.name()
        } else {
            &self.name
        }
    }

    pub fn player(&self) -> Player {
        Player {
            engine: self.engine,
            model: self.model.clone(),
            effort: self.effort.clone(),
        }
    }

    /// Lets it work with something else.
    pub fn play_with(&mut self, player: &Player) {
        self.engine = player.engine;
        self.model.clone_from(&player.model);
        self.effort.clone_from(&player.effort);
    }

    /// The name of its rules in OpenCode, see `opencode::config`.
    pub fn agent(&self) -> String {
        format!("nobebot-{}-{}", self.role.name(), self.id.0)
    }

    /// What its role allows, the folder does not forbid, and the engine can keep to.
    pub fn permissions(&self) -> Permissions {
        let may = match self.role {
            Role::Custom => Permissions {
                // Nobody can change a file without seeing it.
                read: self.may.read || self.may.edit,
                ..self.may
            },
            role => role.permissions(),
        };
        let may = self.engine.narrow(may);
        if self.only_reads {
            may.only_reading()
        } else {
            may
        }
    }
}

impl Role {
    /// The bots of a new team.
    pub const STANDARD: [Self; 4] = [Self::Boss, Self::Builder, Self::Tester, Self::Reviewer];

    /// For the language model.
    pub fn name(self) -> &'static str {
        match self {
            Self::Boss => "boss",
            Self::Builder => "builder",
            Self::Tester => "tester",
            Self::Reviewer => "reviewer",
            Self::Designer => "designer",
            Self::Custom => "agent",
        }
    }

    fn permissions(self) -> Permissions {
        let (read, edit, run) = match self {
            Self::Boss | Self::Reviewer => (true, false, false),
            Self::Tester => (true, false, true),
            Self::Builder | Self::Designer => (true, true, true),
            // Its bot knows.
            Self::Custom => (false, false, false),
        };
        Permissions { read, edit, run }
    }
}

/// Makes a name that the boss can use in a line like `NEXT name: task`.
pub fn clean(name: &str) -> String {
    let is_fine = |c: &char| c.is_alphanumeric() || " -_.+&'()/".contains(*c);
    let name: String = name.chars().filter(is_fine).collect();
    let name = name.trim_start_matches(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = name.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(MAX_NAME).collect();
    name.trim_end().to_owned()
}

pub fn clean_job(job: &str) -> String {
    clean_text(job, MAX_JOB)
}

/// Whatever the user writes, without what nobody can see.
pub fn clean_text(text: &str, max: usize) -> String {
    let is_fine = |c: &char| !c.is_control() || matches!(c, '\n' | '\t');
    let text: String = text.trim().chars().filter(is_fine).take(max).collect();
    text.trim_end().to_owned()
}

/// The same in one line.
pub fn clean_line(text: &str, max: usize) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    clean_text(&words.join(" "), max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team() -> Team {
        Team::standard(TeamId(1), BotId(1))
    }

    fn bot(id: u32, role: Role, name: &str) -> Bot {
        Bot {
            name: name.into(),
            ..Bot::new(BotId(id), role)
        }
    }

    #[test]
    fn names_can_be_used_by_the_boss() {
        for (name, expected) in [
            ("  Ania   od UI ", "Ania od UI"),
            ("*Tester*: x\n", "Tester x"),
            ("(żółw)", "żółw)"),
            ("::", ""),
        ] {
            assert_eq!(clean(name), expected);
        }
        assert_eq!(clean(&"a".repeat(99)).len(), MAX_NAME);
    }

    #[test]
    fn everybody_has_a_different_name() {
        let mut team = team();
        assert!(team.save(bot(5, Role::Builder, "")));
        assert!(team.save(bot(6, Role::Designer, "TESTER")));
        assert_eq!(team.bots[4].name(), "builder 2");
        assert_eq!(team.bots[5].name(), "TESTER 2");
        // Saving the same again changes nothing.
        let same = team.bots[5].clone();
        assert!(team.save(same.clone()));
        assert_eq!(team.bots[5], same);
    }

    #[test]
    fn a_custom_role_has_a_job_and_switches() {
        let mut team = team();
        let mut custom = bot(5, Role::Custom, "");
        custom.job = format!("  Write docs.\r\n\0Be brief. {}", "a".repeat(MAX_JOB));
        custom.may.edit = true;
        assert!(team.save(custom.clone()));
        let saved = &team.bots[4];
        assert_eq!(saved.name(), "agent");
        assert!(saved.job.starts_with("Write docs.\nBe brief. a"));
        assert_eq!(saved.job.len(), MAX_JOB);
        let (read, edit, run) = (true, true, false);
        assert_eq!(saved.may, Permissions { read, edit, run });

        // Other roles cannot be widened.
        custom.role = Role::Reviewer;
        custom.may.run = true;
        assert_eq!(custom.permissions(), Role::Reviewer.permissions());
        assert!(team.save(custom));
        assert_eq!(team.bots[4].may, Permissions::default());
        assert!(team.bots[4].job.starts_with("Write docs."));
    }

    #[test]
    fn what_the_settings_do_not_say_is_switched_off() {
        let read = |json: &str| serde_json::from_str::<Bot>(json).unwrap().permissions();
        let bot = r#""id": 5, "color": "teal", "role": "custom""#;
        assert_eq!(read(&format!("{{ {bot} }}")), Permissions::default());
        let old: Bot = serde_json::from_str(&format!("{{ {bot} }}")).unwrap();
        assert_eq!((old.shape, old.color), (Shape::Circle, Color::Teal));
        let may = read(&format!(r#"{{ {bot}, "may": {{ "run": true }} }}"#));
        assert_eq!((may.read, may.edit, may.run), (false, false, true));
        let may = read(&format!(r#"{{ {bot}, "may": {{ "edit": true }} }}"#));
        assert!(may.read && !may.run);
    }

    #[test]
    fn knows_the_colors_of_older_versions() {
        for (old, expected) in [
            ("lilac", Color::Violet),
            ("honey", Color::Amber),
            ("teal", Color::Teal),
            ("moss", Color::Green),
        ] {
            let color: Color = serde_json::from_value(old.into()).unwrap();
            assert_eq!(color, expected);
        }
    }

    /// The panel would not know how to draw anything else.
    #[test]
    fn has_the_same_shapes_and_colors_as_the_artwork() {
        let code = include_str!("../../assets/shapes.ts");
        let names = |start: &str, end: &str| -> Vec<String> {
            let (_, list) = code.split_once(start).unwrap();
            let (list, _) = list.split_once(end).unwrap();
            // Only what is indented by one level.
            let lines = list.lines().filter_map(|line| line.strip_prefix("  "));
            let names = lines.filter(|line| line.starts_with(char::is_alphabetic));
            let names = names.map(|line| line.split_once(':').unwrap().0.to_owned());
            names.collect()
        };
        let shapes = names("export const SHAPES = {", "\n}");
        assert_eq!(shapes.len(), 8);
        for shape in shapes {
            serde_json::from_value::<Shape>(shape.into()).unwrap();
        }
        let colors = names("export const COLORS = {", "\n}");
        assert_eq!(colors.len(), 18);
        for color in colors {
            let known: Color = serde_json::from_value(color.clone().into()).unwrap();
            assert_eq!(serde_json::to_value(known).unwrap(), color);
        }
    }

    #[test]
    fn a_team_has_exactly_one_boss_and_any_number_of_others() {
        let mut team = team();
        assert!(!team.save(bot(5, Role::Boss, "")));
        assert!(!team.save(bot(1, Role::Builder, "")));
        assert!(!team.save(bot(2, Role::Boss, "")));
        assert!(team.remove(BotId(1)).is_none());
        for id in 5..=30 {
            assert!(team.save(bot(id, Role::Tester, "")));
        }
        assert_eq!(team.bots[29].name(), "tester 27");
        assert!(team.remove(BotId(5)).is_some() && team.save(bot(31, Role::Tester, "")));
        assert_eq!(team.bots[29].name(), "tester 2");
        assert!(team.is_valid());
    }
}
