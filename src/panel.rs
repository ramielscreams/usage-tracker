//! The searchable list of the models NVIDIA hosts, opened from the menu.

use crate::gfx::{Align, Canvas, Font, Rgba};
use crate::nvidia::{Model, State, kind};
use crate::ui::{Action, BODY, Browse, Line, NAME, NOTE, PAD, View, tokens};

pub const MODELS_HEIGHT: f32 = 416.0;
const LIST_TOP: f32 = 114.0;
const ITEM: f32 = 36.0;
/// Models that fit into the list at once.
pub const FULL: usize = ((MODELS_HEIGHT - LIST_TOP - 14.0) / ITEM) as usize;

const TITLE: Font = Font {
    size: 12.0,
    weight: 580,
};

impl View<'_> {
    pub fn models_page(&self, c: &Canvas, w: f32, h: f32, b: &Browse) {
        let t = &self.theme;
        self.hit(0.0, 0.0, w, 42.0, Action::Back);
        c.text("‹", PAD - 2.0, 29.0, 14.0, BACK, t.second, Align::Left);
        let px = self.icons.nvidia.as_ref();
        self.icon(c, "NVIDIA", px, PAD + 14.0, 14.0, 18.0);
        let title = "NVIDIA models";
        c.text(title, PAD + 40.0, 28.0, 200.0, NAME, t.text, Align::Left);
        let list = entries(&self.snap.models, self.favourites, b);

        // Search field, with everything clickable that the keyboard can also do.
        let (y, field) = (44.0, w - 2.0 * PAD);
        c.pill(PAD, y, field, 26.0, t.track);
        self.hit(PAD, y, field, 26.0, Action::Search);
        let ink = if b.query.is_empty() { t.third } else { t.text };
        let hint = if b.typing { "" } else { "Search models" };
        let text = if b.query.is_empty() { hint } else { &b.query };
        c.text(
            text,
            PAD + 12.0,
            y + 17.0,
            field - 44.0,
            BODY,
            ink,
            Align::Left,
        );
        if b.typing {
            let x = PAD + 12.5 + c.width(&b.query, BODY).min(field - 46.0);
            c.rect(x, y + 6.0, 1.3, 14.0, t.accent);
        }
        if !b.query.is_empty() {
            let x = PAD + field - 24.0;
            c.text("×", x, y + 18.0, 14.0, NAME, t.second, Align::Center);
            self.hit(x - 6.0, y, 30.0, 26.0, Action::Clear);
        }

        let kind = kind::ALL.iter().find(|k| k.0 == b.kind).map(|k| k.1);
        let chips = [
            (b.developer.as_deref(), "Developer", Action::Developer),
            (b.family.as_deref(), "Family", Action::Family),
            (kind, "Type", Action::Kind),
        ];
        let mut x = PAD;
        let y = 77.0;
        for (value, name, go) in chips {
            let label = format!("{} ▾", value.unwrap_or(name));
            let cw = c.width(&label, NOTE).min(78.0) + 18.0;
            self.chip(c, &label, x, y, cw, value.is_some(), go);
            x += cw + 6.0;
        }
        let on = b.favourites;
        self.chip(
            c,
            if on { "★" } else { "☆" },
            x,
            y,
            28.0,
            on,
            Action::Favourites,
        );
        let count = format!("{} of {}", list.len(), self.snap.models.len());
        c.text(&count, PAD, y + 14.0, field, NOTE, t.third, Align::Right);

        let bottom = h - 14.0;
        let (mut y, mut shown) = (LIST_TOP, 0);
        let top = b.scroll.min(list.len().saturating_sub(1));
        for m in &list[top.min(list.len())..] {
            let open = b.open.as_deref() == Some(&m.id);
            let lines = if open { self.about(m) } else { vec![] };
            let tall = ITEM + lines.len() as f32 * 16.0 + if open { 6.0 } else { 0.0 };
            // An opened model at the top is always shown, whatever its length.
            if y + tall > bottom && shown > 0 {
                break;
            }
            self.item(c, w, y, m, &lines, tall);
            y += tall;
            shown += 1;
        }
        if list.is_empty() {
            let text = if self.snap.models.is_empty() {
                "NVIDIA's list has not been read yet"
            } else {
                "No model matches"
            };
            let (x, y) = (PAD, LIST_TOP + 60.0);
            c.text(text, x, y, field, BODY, t.third, Align::Center);
        }
        if shown < list.len() {
            let (room, n) = (bottom - LIST_TOP, list.len() as f32);
            let bar = (room * shown as f32 / n).max(24.0);
            let last = (n - shown as f32).max(1.0);
            let at = LIST_TOP + (room - bar) * (top as f32 / last).min(1.0);
            c.pill(w - 8.0, at, 3.0, bar, t.track);
        }
    }

    fn chip(&self, c: &Canvas, text: &str, x: f32, y: f32, w: f32, on: bool, go: Action) {
        let t = &self.theme;
        c.pill(x, y, w, 21.0, if on { t.raised } else { t.track });
        let ink = if on { t.text } else { t.second };
        c.text(text, x + 6.0, y + 14.5, w - 12.0, NOTE, ink, Align::Center);
        self.hit(x, y, w, 21.0, go);
    }

    fn item(&self, c: &Canvas, w: f32, y: f32, m: &Model, lines: &[Line], tall: f32) {
        let t = &self.theme;
        let right = w - PAD;
        self.hit(0.0, y, w, tall, Action::Open(m.id.clone()));
        let fav = self.favourites.contains(&m.id);
        let ink = if fav { t.accent } else { t.third };
        let star = if fav { "★" } else { "☆" };
        c.text(star, PAD - 2.0, y + 19.0, 18.0, NAME, ink, Align::Left);
        self.hit(0.0, y, PAD + 18.0, ITEM, Action::Star(m.id.clone()));

        let x = PAD + 20.0;
        let (state, ink) = self.state(m);
        let sw = c.width(state, NOTE);
        c.text(state, x, y + 15.0, right - x, NOTE, ink, Align::Right);
        let room = right - x - sw - 8.0;
        c.text(&m.name, x, y + 15.0, room, TITLE, t.text, Align::Left);
        // "Text" says little about a model that does more.
        let more = m.kinds & !kind::TEXT;
        let kinds = names(if more != 0 { more } else { m.kinds }, 2);
        let kw = c.width(&kinds, NOTE);
        c.text(&kinds, x, y + 29.0, right - x, NOTE, t.third, Align::Right);
        let room = right - x - kw - 8.0;
        c.text(&m.id, x, y + 29.0, room, NOTE, t.third, Align::Left);
        for (i, (label, _, value)) in lines.iter().enumerate() {
            let base = y + ITEM + 11.0 + i as f32 * 16.0;
            c.text(label, x, base, 90.0, NOTE, t.second, Align::Left);
            let x = x + 92.0;
            c.text(value, x, base, right - x, NOTE, t.text, Align::Left);
        }
    }

    /// What NVIDIA reports about the model's function. Not whether this account may call it.
    fn state(&self, m: &Model) -> (&'static str, Rgba) {
        let t = &self.theme;
        match m.state {
            Some(State::Active) => ("Active", t.second),
            Some(State::Degraded) => ("Degraded", t.caution),
            Some(State::Inactive) => ("Inactive", t.caution),
            None => ("Listed", t.third),
        }
    }

    fn about(&self, m: &Model) -> Vec<Line> {
        let line = |k: &str, value: String| (k.to_string(), String::new(), value);
        let state = match m.state {
            Some(State::Active) => "Running, as NVIDIA reports",
            Some(State::Degraded) => "Not fully working, as NVIDIA reports",
            Some(State::Inactive) => "Switched off, as NVIDIA reports",
            None => "In NVIDIA's list, state not reported",
        };
        let kinds = names(m.kinds, 12);
        vec![
            line("State", state.into()),
            line("Developer", m.developer().into()),
            line(
                "Context",
                m.context
                    .map_or("Not published".into(), |n| tokens(n) + " tokens"),
            ),
            line(
                "Type",
                if kinds.is_empty() {
                    "Not described".into()
                } else {
                    kinds
                },
            ),
        ]
    }
}

const BACK: Font = Font {
    size: 20.0,
    weight: 480,
};

fn names(kinds: u16, max: usize) -> String {
    let all = kind::ALL.iter().filter(|(bit, _)| kinds & bit != 0);
    all.take(max).map(|k| k.1).collect::<Vec<_>>().join(", ")
}

/// The models that match, favourites first.
pub fn entries<'a>(all: &'a [Model], favourites: &[String], b: &Browse) -> Vec<&'a Model> {
    let query = b.query.to_lowercase();
    let mut v: Vec<&Model> = all
        .iter()
        .filter(|m| {
            let text = format!("{} {} {}", m.id, m.name, names(m.kinds, 12)).to_lowercase();
            query.split(' ').all(|w| text.contains(w))
                && b.developer.as_deref().is_none_or(|d| m.developer() == d)
                && b.family.as_deref().is_none_or(|f| m.family() == f)
                && (b.kind == 0 || m.kinds & b.kind != 0)
                && (!b.favourites || favourites.contains(&m.id))
        })
        .collect();
    v.sort_by_key(|m| !favourites.contains(&m.id));
    v
}

/// What the filters offer, in alphabetical order.
pub fn choices(all: &[Model], of: fn(&Model) -> &str) -> Vec<String> {
    let mut v: Vec<String> = all
        .iter()
        .map(|m| of(m).to_string())
        .filter(|s| !s.is_empty())
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_filters_and_favourites() {
        let all: Vec<Model> = [
            "nvidia/nemotron-3-ultra-550b",
            "google/gemma-3-4b-it",
            "nvidia/embed-qa-4",
        ]
        .map(Model::from_id)
        .into();
        let ids = |fav: &[String], b: Browse| -> Vec<String> {
            entries(&all, fav, &b)
                .iter()
                .map(|m| m.id.clone())
                .collect()
        };
        let find = |q: &str| Browse {
            query: q.into(),
            ..Default::default()
        };
        assert_eq!(
            ids(&[], find("Ultra nvidia")),
            ["nvidia/nemotron-3-ultra-550b"]
        );
        assert_eq!(ids(&[], find("embeddings")), ["nvidia/embed-qa-4"]);
        let fav = ["google/gemma-3-4b-it".to_string()];
        assert_eq!(ids(&fav, find(""))[0], fav[0]);
        assert_eq!(
            ids(
                &fav,
                Browse {
                    favourites: true,
                    ..find("")
                }
            ),
            fav
        );
        assert_eq!(choices(&all, Model::developer), ["google", "nvidia"]);
    }
}
