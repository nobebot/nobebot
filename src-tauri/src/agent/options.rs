//! What a session can be set to, as the engines report it in `configOptions`.

use serde::Serialize;
use serde_json::{Value, json};

use super::{
    acp::{BAD_VALUE, RpcError, problem},
    engine::Catalog,
};

/// How the engines call the option for how much a model thinks.
const EFFORTS: [&str; 2] = ["effort", "thought_level"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
}

/// What stands for the model or the effort that an engine would use anyway.
pub const DEFAULT: &str = "default";

/// Not a part of the protocol: which model `DEFAULT` stands for, if the engine tells.
const BEHIND_DEFAULT: &str = "behindDefault";

/// What the user has chosen for an engine that has no sessions of its own, and gets it
/// with every turn.
#[derive(Default)]
pub struct Chosen {
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl Chosen {
    /// What the current model can be told to think.
    fn efforts<'a>(&self, catalog: &'a Catalog) -> &'a [Choice] {
        let model = self.model.as_ref().or(catalog.default.as_ref());
        let mut models = catalog.models.iter();
        let model = models.find(|known| Some(&known.id) == model);
        model.map_or(&[], |model| &model.efforts)
    }

    /// In the form of `configOptions`.
    pub fn options(&self, catalog: &Catalog) -> Value {
        let option = |id: &str, value: &Option<String>, choices: Vec<Value>| {
            let standard = json!({ "value": DEFAULT, "name": DEFAULT });
            let all = std::iter::once(standard).chain(choices);
            json!({
                "id": id,
                "currentValue": value.as_deref().unwrap_or(DEFAULT),
                "options": all.collect::<Vec<_>>(),
            })
        };
        let models = catalog.models.iter();
        let models = models.map(|model| json!({ "value": model.id, "name": model.name }));
        let efforts = self.efforts(catalog).iter();
        let efforts = efforts.map(|effort| json!({ "value": effort.id, "name": effort.name }));
        let mut model = option("model", &self.model, models.collect());
        model[BEHIND_DEFAULT] = json!(catalog.default);
        let mut options = vec![json!({ "id": "mode", "currentValue": DEFAULT }), model];
        if efforts.len() > 0 {
            options.push(option("effort", &self.effort, efforts.collect()));
        }
        options.into()
    }

    /// With the parameters of `session/set_config_option`.
    pub fn set(&mut self, catalog: &Catalog, params: &Value) -> Result<(), RpcError> {
        let value = params["value"].as_str().unwrap_or_default();
        let id = params["configId"].as_str().unwrap_or_default();
        let known = choices(&self.options(catalog), id);
        if !known.iter().any(|choice| choice.id == value) {
            return Err(problem(BAD_VALUE, "There is no such choice"));
        }
        let chosen = Some(value.to_owned()).filter(|value| value != DEFAULT);
        if id == "model" {
            self.model = chosen;
            // The other model may not have it.
            self.effort = None;
        } else {
            self.effort = chosen;
        }
        Ok(())
    }
}

fn find<'a>(options: &'a Value, id: &str) -> Option<&'a Value> {
    options.as_array()?.iter().find(|option| option["id"] == id)
}

/// The current value of an option.
pub fn current<'a>(options: &'a Value, id: &str) -> Option<&'a str> {
    find(options, id)?["currentValue"].as_str()
}

/// The model that really works, with its name. `DEFAULT` only if nobody knows what that is.
pub fn model_in_use(options: &Value) -> Option<Choice> {
    let mut id = current(options, "model")?;
    if id == DEFAULT {
        let behind = find(options, "model").and_then(|option| option[BEHIND_DEFAULT].as_str());
        id = behind.unwrap_or(id);
    }
    let known = choices(options, "model");
    let known = known.into_iter().find(|choice| choice.id == id);
    Some(known.unwrap_or_else(|| Choice {
        id: id.to_owned(),
        name: id.to_owned(),
    }))
}

/// What an option can be set to. Nothing if it is not there.
pub fn choices(options: &Value, id: &str) -> Vec<Choice> {
    let Some(list) = find(options, id).and_then(|option| option["options"].as_array()) else {
        return Vec::new();
    };
    // They can be in groups.
    let single = list
        .iter()
        .flat_map(|entry| match entry["options"].as_array() {
            Some(group) => group.iter().collect(),
            None => vec![entry],
        });
    let choices = single.filter_map(|entry| {
        let id = entry["value"].as_str()?;
        Some(Choice {
            id: id.to_owned(),
            name: entry["name"].as_str().unwrap_or(id).to_owned(),
        })
    });
    choices.collect()
}

/// The option for the effort. Many models have none.
pub fn effort(options: &Value) -> Option<&'static str> {
    EFFORTS.into_iter().find(|id| find(options, id).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::engine::Model;

    #[test]
    fn remembers_what_the_user_has_chosen() {
        let model = |id: &str, efforts: &[&str]| Model {
            id: id.into(),
            name: id.to_uppercase(),
            vendor: String::new(),
            about: String::new(),
            efforts: efforts
                .iter()
                .map(|effort| Choice {
                    id: (*effort).into(),
                    name: (*effort).into(),
                })
                .collect(),
        };
        let catalog = Catalog {
            models: vec![model("a", &["low", "high"]), model("b", &[])],
            default: Some("a".into()),
        };
        let mut chosen = Chosen::default();
        let set = |chosen: &mut Chosen, id: &str, value: &str| {
            chosen.set(&catalog, &json!({ "configId": id, "value": value }))
        };
        let options = chosen.options(&catalog);
        assert_eq!(current(&options, "model"), Some(DEFAULT));
        assert_eq!(choices(&options, "effort").len(), 3, "of the default model");

        set(&mut chosen, "effort", "high").unwrap();
        assert_eq!(chosen.effort.as_deref(), Some("high"));
        assert_eq!(set(&mut chosen, "model", "c").unwrap_err().code, BAD_VALUE);
        set(&mut chosen, "model", "b").unwrap();
        assert_eq!(
            (chosen.model.as_deref(), &chosen.effort),
            (Some("b"), &None)
        );
        assert_eq!(effort(&chosen.options(&catalog)), None);
        set(&mut chosen, "model", DEFAULT).unwrap();
        assert_eq!(chosen.model, None);
    }

    #[test]
    fn knows_the_model_behind_the_default_one() {
        let model = |id: &str| Model {
            id: id.into(),
            name: id.to_uppercase(),
            vendor: String::new(),
            about: String::new(),
            efforts: Vec::new(),
        };
        let name = |chosen: Option<&str>, default: Option<&str>| {
            let catalog = Catalog {
                models: vec![model("a"), model("b")],
                default: default.map(str::to_owned),
            };
            let chosen = Chosen {
                model: chosen.map(str::to_owned),
                effort: None,
            };
            model_in_use(&chosen.options(&catalog)).unwrap().name
        };
        assert_eq!(name(None, Some("b")), "B");
        assert_eq!(name(Some("a"), Some("b")), "A");
        assert_eq!(name(None, Some("hidden")), "hidden");
        assert_eq!(name(None, None), DEFAULT);
        assert_eq!(model_in_use(&json!([])), None);
    }

    #[test]
    fn reads_what_a_session_offers() {
        let options = json!([
            { "id": "model", "currentValue": "b", "options": [
                { "value": "a", "name": "A" },
                { "group": "g", "name": "G", "options": [{ "value": "b" }] },
            ] },
            { "id": "thought_level", "currentValue": "low", "options": [] },
        ]);
        let choice = |id: &str, name: &str| Choice {
            id: id.into(),
            name: name.into(),
        };
        assert_eq!(
            choices(&options, "model"),
            [choice("a", "A"), choice("b", "b")]
        );
        assert_eq!(current(&options, "model"), Some("b"));
        assert_eq!(effort(&options), Some("thought_level"));
        assert_eq!(effort(&json!([])), None);
        assert_eq!(choices(&json!(null), "model"), []);
    }
}
