//! Which model and reasoning effort a tool starts new sessions with. Pure state: the adapters in
//! `claude` and `codex` read and write the tools' own settings.

use std::collections::BTreeMap;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Effort {
    pub id: String,
    pub about: String,
    /// Can be a default. Some levels exist only inside a running session.
    pub savable: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Model {
    /// What the tool's settings hold for it. `None`: the tool's own default, by having no entry.
    pub value: Option<String>,
    /// The model this resolves to, under which its effort is kept.
    pub key: String,
    pub name: String,
    pub about: String,
    pub efforts: Vec<Effort>,
    /// `None` when the tool does not say.
    pub default_effort: Option<String>,
    /// Used when nothing is chosen.
    pub default: bool,
}

/// The tool's settings, as far as this widget changes them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Saved {
    pub model: Option<String>,
    /// Chosen effort by `Model::key`. Models without an entry use their default.
    pub efforts: BTreeMap<String, String>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum State {
    #[default]
    Ready,
    /// Asked for, not yet confirmed.
    Pending,
    /// Read back from the tool's settings.
    Saved,
    /// Saved, but something else decides. Names it.
    Overridden(String),
    Failed(String),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Pick {
    Model(Option<String>),
    /// The model it was offered for, by key, and the effort.
    Effort(String, String),
    Defaults,
    Undo,
}

/// What the tool says it would use now, whatever its settings hold.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Effective {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Where a value comes from that is not the user's own settings.
    pub by: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Choice {
    pub models: Vec<Model>,
    /// `None` until the settings were read.
    pub saved: Option<Saved>,
    pub effective: Option<Effective>,
    pub state: State,
    /// The settings before the last change.
    pub undo: Option<Saved>,
}

impl Choice {
    fn find(&self, model: &Option<String>) -> Option<&Model> {
        let Some(id) = model else {
            return self.models.iter().find(|m| m.default);
        };
        // A suffix like "[1m]" selects a variant of the same model.
        let plain = id.split('[').next().unwrap_or(id);
        (self.models.iter())
            .find(|m| m.value.as_ref() == Some(id))
            .or_else(|| {
                self.models
                    .iter()
                    .find(|m| m.value.is_some() && m.key == plain)
            })
    }

    pub fn current(&self) -> Option<&Model> {
        self.find(&self.saved.as_ref()?.model)
    }

    /// The effort new sessions get: chosen, or else the model's default if known.
    pub fn effort(&self) -> Option<&str> {
        let m = self.current()?;
        let chosen = self.saved.as_ref()?.efforts.get(&m.key);
        let reported = || {
            let e = self.effective.as_ref()?;
            (e.model.as_ref() == Some(&m.key)).then_some(e.effort.as_ref()?)
        };
        chosen
            .or(m.default_effort.as_ref())
            .or_else(reported)
            .map(String::as_str)
    }

    pub fn failed(&self) -> bool {
        matches!(self.state, State::Failed(_))
    }

    /// Whether anything is chosen that "Restore defaults" would undo.
    pub fn customised(&self) -> bool {
        self.after(&Pick::Defaults).is_some()
    }

    /// The settings after `pick`, or `None` if it is not possible or changes nothing.
    pub fn after(&self, pick: &Pick) -> Option<Saved> {
        let now = self.saved.as_ref()?;
        let mut new = now.clone();
        match pick {
            // The model's own effort comes back with it, as `efforts` still holds it.
            Pick::Model(v) => {
                let m = self.models.iter().find(|m| m.value == *v)?;
                new.model = v.clone();
                // One that the model no longer offers is dropped.
                if (new.efforts.get(&m.key))
                    .is_some_and(|e| !m.efforts.iter().any(|x| x.savable && x.id == *e))
                {
                    new.efforts.remove(&m.key);
                }
            }
            Pick::Effort(key, e) => {
                // Another program may have changed the model since.
                let m = self.current().filter(|m| m.key == *key)?;
                m.efforts.iter().find(|x| x.savable && x.id == *e)?;
                new.efforts.insert(m.key.clone(), e.clone());
            }
            Pick::Defaults => {
                new.model = None;
                let m = self.find(&None)?;
                new.efforts.remove(&m.key);
            }
            Pick::Undo => new = self.undo.clone()?,
        }
        (new != *now).then_some(new)
    }

    /// Settings read from the tool. Returns whether they differ from what was known, which means
    /// that they were changed elsewhere: then there is nothing of ours left to undo.
    pub fn read(&mut self, saved: Saved) -> bool {
        let changed = self.saved.as_ref() != Some(&saved);
        if changed {
            self.saved = Some(saved);
            self.undo = None;
            self.state = State::Ready;
            self.effective = None;
        } else if matches!(self.state, State::Failed(_)) {
            self.state = State::Ready;
        }
        changed
    }

    /// Compare what the tool would use with what its settings hold.
    pub fn judge(&mut self, e: Effective) {
        let (Some(saved), Some(m)) = (&self.saved, self.current()) else {
            self.effective = Some(e);
            return;
        };
        let model = e.model.as_deref().map(|v| v.split('[').next().unwrap_or(v));
        let chosen = saved.efforts.get(&m.key);
        let differs = model.is_some_and(|v| v != m.key)
            || chosen.is_some() && e.effort.is_some() && chosen != e.effort.as_ref();
        if differs {
            let by = e.by.clone().unwrap_or_else(|| "another setting".into());
            self.state = State::Overridden(by);
        } else if matches!(self.state, State::Overridden(_)) {
            self.state = State::Ready;
        }
        self.effective = Some(e);
    }
}

pub fn effort_name(id: &str) -> String {
    match id {
        "xhigh" => "Extra High".into(),
        _ => crate::claude::title_case(id),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn model(value: Option<&str>, key: &str, efforts: &[&str]) -> Model {
        Model {
            value: value.map(Into::into),
            key: key.into(),
            name: key.into(),
            efforts: (efforts.iter())
                .map(|e| Effort {
                    id: e.to_string(),
                    savable: *e != "max",
                    ..Default::default()
                })
                .collect(),
            default: value.is_none(),
            ..Default::default()
        }
    }

    pub fn choice() -> Choice {
        Choice {
            models: vec![
                model(None, "big", &["low", "high", "max"]),
                model(Some("big"), "big", &["low", "high", "max"]),
                model(Some("small"), "small", &["low"]),
                model(Some("plain"), "plain", &[]),
            ],
            saved: Some(Saved::default()),
            ..Default::default()
        }
    }

    fn pick(c: &mut Choice, p: Pick) {
        let new = c.after(&p).unwrap();
        c.undo = c.saved.replace(new);
    }

    /// An effort for the current model.
    fn effort(c: &Choice, e: &str) -> Pick {
        Pick::Effort(c.current().unwrap().key.clone(), e.into())
    }

    #[test]
    fn every_model_keeps_its_own_effort() {
        let mut c = choice();
        pick(&mut c, Pick::Model(Some("big".into())));
        let p = effort(&c, "high");
        pick(&mut c, p);
        pick(&mut c, Pick::Model(Some("small".into())));
        assert_eq!(c.effort(), None, "not the other model's");
        let p = effort(&c, "low");
        pick(&mut c, p);
        pick(&mut c, Pick::Model(Some("big".into())));
        assert_eq!(c.effort(), Some("high"));
    }

    #[test]
    fn only_what_the_model_offers_can_be_chosen() {
        let mut c = choice();
        assert_eq!(c.after(&Pick::Model(Some("gone".into()))), None);
        assert_eq!(c.after(&effort(&c, "max")), None, "session only");
        assert_eq!(c.after(&effort(&c, "ultra")), None);
        pick(&mut c, Pick::Model(Some("plain".into())));
        assert_eq!(c.after(&effort(&c, "low")), None);
        assert_eq!(c.after(&Pick::Model(Some("plain".into()))), None, "same");
        let other = Pick::Effort("big".into(), "low".into());
        assert_eq!(c.after(&other), None, "offered before the model changed");
        // An effort saved for a model that has since lost it is not sent again.
        let s = c.saved.as_mut().unwrap();
        s.efforts.insert("small".into(), "high".into());
        assert!(
            c.after(&Pick::Model(Some("small".into())))
                .unwrap()
                .efforts
                .is_empty()
        );
    }

    #[test]
    fn undo_returns_to_exactly_what_was_there() {
        let mut c = choice();
        let p = effort(&c, "high");
        pick(&mut c, p);
        pick(&mut c, Pick::Model(Some("small".into())));
        let before = c.saved.clone();
        pick(&mut c, Pick::Defaults);
        assert_eq!(c.saved, Some(Saved::default()));
        assert!(!c.customised());
        assert_eq!(c.after(&Pick::Undo), before);
    }

    #[test]
    fn a_change_from_outside_ends_undo() {
        let mut c = choice();
        let p = effort(&c, "high");
        pick(&mut c, p);
        c.state = State::Saved;
        assert!(!c.read(c.saved.clone().unwrap()), "our own write");
        assert!(c.undo.is_some() && c.state == State::Saved);
        c.state = State::Failed("x".into());
        c.read(c.saved.clone().unwrap());
        assert_eq!(c.state, State::Ready, "readable again");
        assert!(c.read(Saved::default()));
        assert_eq!((c.after(&Pick::Undo), &c.state), (None, &State::Ready));
    }

    #[test]
    fn an_override_is_named_and_goes_away_again() {
        let mut c = choice();
        let p = effort(&c, "high");
        pick(&mut c, p);
        let says = |model: &str, effort: &str, by: Option<&str>| Effective {
            model: Some(model.into()),
            effort: Some(effort.into()),
            by: by.map(Into::into),
        };
        c.judge(says("small", "low", Some("your organisation")));
        assert_eq!(c.state, State::Overridden("your organisation".into()));
        c.judge(says("big[1m]", "high", None));
        assert_eq!(c.state, State::Ready);
        c.judge(says("big", "low", None));
        assert_eq!(c.state, State::Overridden("another setting".into()));
    }

    #[test]
    fn the_reported_default_effort_belongs_to_its_model() {
        let mut c = choice();
        c.judge(Effective {
            model: Some("big".into()),
            effort: Some("low".into()),
            by: None,
        });
        assert_eq!(c.effort(), Some("low"));
        c.saved.as_mut().unwrap().model = Some("small".into());
        assert_eq!(c.effort(), None);
    }
}
