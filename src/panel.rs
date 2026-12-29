//! The NVIDIA pages: usage by model, and the searchable list of everything NVIDIA hosts.

use std::borrow::Cow;

use crate::gfx::{Align, Canvas, Font, Rgba};
use crate::model::*;
use crate::nvidia::{Catalogue, Model, NEW_FOR, kind, short};
use crate::ui::{
    Action, BODY, Browse, Line, NAME, NOTE, PAD, ROW, STRONG, View, clock, day, in_out,
    nvidia_status, requests, tokens,
};

pub const MODELS_HEIGHT: f32 = 448.0;
const LIST_TOP: f32 = 146.0;
const ITEM: f32 = 36.0;
const HEAD: f32 = 78.0;
/// Models that fit into the list at once.
pub const FULL: usize = ((MODELS_HEIGHT - LIST_TOP - 14.0) / ITEM) as usize;
/// Models named on the usage page. The rest is one click away.
const NAMED: usize = 6;

const TITLE: Font = Font {
    size: 12.0,
    weight: 580,
};

/// Used models that belong on a short list, newest first.
fn used(n: &Nvidia, host: Host, span: usize) -> impl Iterator<Item = &ModelUse> {
    n.models
        .iter()
        .filter(move |m| m.host == host && m.spans[span].requests > 0)
}

impl View<'_> {
    pub fn model_name(&self, m: &ModelUse) -> String {
        let c = &self.snap.nvidia.catalogue;
        let known = match m.host {
            Host::Nvidia => c.find(&m.id),
            Host::OpenCode => c.hosted.iter().find(|x| x.id == m.id),
        };
        known.map_or_else(|| crate::nvidia::pretty_id(&m.id), |x| x.name.clone())
    }

    fn model_line(&self, m: &ModelUse, span: usize) -> Line {
        let u = &m.spans[span];
        let mut note = requests(u.requests);
        if m.host == Host::OpenCode {
            note += " · OpenCode's own";
        } else if let Some((_, f)) = m.fault {
            note = format!("{note} · {}", f.label().to_lowercase());
        }
        (short(&self.model_name(m)), note, tokens(u.tokens.total()))
    }

    /// NVIDIA's lines in large and in the details, the model list last.
    pub fn nvidia_lines(&self, details: bool) -> Vec<Line> {
        let n = &self.snap.nvidia;
        let mut v = vec![];
        if n.status == Status::Ok && details {
            for (i, name) in ["Today", "7 days", "30 days"].iter().enumerate() {
                let u = &n.spans[i];
                let note = format!("{} · {}", requests(u.requests), in_out(&u.tokens));
                v.push((name.to_string(), note, tokens(u.tokens.total())));
            }
            v.push(self.limit_line());
        } else if n.status == Status::Ok {
            let recent = used(n, Host::Nvidia, 1).chain(used(n, Host::OpenCode, 1));
            v.extend(recent.take(3).map(|m| self.model_line(m, 1)));
        }
        let listed = n.catalogue.models.iter().filter(|m| m.listed).count();
        let note = if listed > 0 {
            format!("{listed} hosted by NVIDIA")
        } else {
            "List not loaded yet".into()
        };
        v.push(("All models".into(), note, "Browse ›".into()));
        v
    }

    /// The one limit that can be known: how long NVIDIA asked to wait.
    fn limit_line(&self) -> Line {
        let n = &self.snap.nvidia;
        let wait = n
            .models
            .iter()
            .filter(|m| m.host == Host::Nvidia)
            .filter_map(|m| Some((m, m.wait_until.filter(|t| *t > self.now)?)))
            .max_by_key(|(_, t)| *t);
        match wait {
            Some((m, t)) => (
                "Rate limit".into(),
                format!("{} · NVIDIA asked to wait", short(&self.model_name(m))),
                crate::time::countdown((t - self.now + 999) / 1000),
            ),
            None => (
                "Limits, credits".into(),
                "Not reported by NVIDIA".into(),
                "—".into(),
            ),
        }
    }

    fn usage_lines(&self) -> Vec<Line> {
        let n = &self.snap.nvidia;
        let mut v = vec![];
        if n.status != Status::Ok {
            let why = match &n.status {
                Status::Failed(why) => why.clone(),
                Status::NotInstalled => "OpenCode has no records on this PC".into(),
                Status::Off => "Turned off in Integration settings".into(),
                s => nvidia_status(s).into(),
            };
            v.push(("Usage".into(), why, "—".into()));
            return v;
        }
        for (i, name) in ["Today", "7 days", "30 days"].iter().enumerate() {
            let u = &n.spans[i];
            let note = format!("{} · {}", requests(u.requests), in_out(&u.tokens));
            v.push((name.to_string(), note, tokens(u.tokens.total())));
        }
        let t = &n.spans[2].tokens;
        let rest = format!(
            "{} reasoning · {} cached",
            tokens(t.reasoning),
            tokens(t.cache_read)
        );
        v.push(("Within 30 days".into(), rest, String::new()));
        if n.session.total() > 0 {
            let total = tokens(n.session.total());
            v.push(("Last session".into(), in_out(&n.session), total));
        }
        let current = n.models.iter().find(|m| m.host == Host::Nvidia);
        if let Some(m) = current.filter(|m| m.context > 0) {
            let window = n.catalogue.find(&m.id).and_then(|x| x.context);
            let (note, value) = match window {
                Some(w) => (
                    format!("{} of {} tokens", tokens(m.context), tokens(w)),
                    format!("{:.0}%", m.context as f64 * 100.0 / w as f64),
                ),
                None => ("Window size not known".into(), tokens(m.context)),
            };
            v.push(("Context".into(), note, value));
        }
        let running = match n.running {
            0 => String::new(),
            r => format!("{r} running · "),
        };
        v.push((
            "Last minute".into(),
            format!(
                "{running}{} tokens · today's peak {}",
                tokens(n.minute.1),
                n.busiest
            ),
            requests(n.minute.0),
        ));
        let month = &n.spans[2];
        v.push((
            "Outcome".into(),
            format!(
                "{} failed, {} rate limited, 30 days",
                month.failed, month.limited
            ),
            format!("{} succeeded", month.ok),
        ));
        v.push(self.limit_line());
        v.push((
            "Cost".into(),
            "As recorded by OpenCode, 30 days".into(),
            format!("${:.2}", month.cost),
        ));
        let own = || n.models.iter().filter(|m| m.host == Host::Nvidia);
        let ok = own()
            .filter_map(|m| Some((m.last_ok?, m)))
            .max_by_key(|x| x.0);
        let bad = own()
            .filter_map(|m| Some((m.fault?, m)))
            .max_by_key(|x| x.0.0);
        if let Some((t, m)) = ok {
            let name = short(&self.model_name(m));
            v.push(("Last success".into(), name, clock(t, self.now)));
        }
        if let Some(((t, f), m)) = bad {
            let note = format!("{} · {}", f.label(), short(&self.model_name(m)));
            v.push(("Last failure".into(), note, clock(t, self.now)));
        }
        v
    }

    /// Titled groups of models, by who runs them.
    fn groups(&self) -> Vec<(&'static str, Vec<Line>)> {
        let n = &self.snap.nvidia;
        [
            (Host::Nvidia, "Models, 30 days"),
            (Host::OpenCode, "Run by OpenCode, counted separately"),
        ]
        .into_iter()
        .filter_map(|(host, title)| {
            let all: Vec<&ModelUse> = used(n, host, 2).collect();
            let mut v: Vec<Line> = all
                .iter()
                .take(NAMED)
                .map(|m| {
                    let u = &m.spans[2];
                    let mut note = requests(u.requests);
                    note += &match m.fault {
                        Some((_, f)) => format!(" · {}", f.label().to_lowercase()),
                        None => format!(" · {}", clock(m.last, self.now)),
                    };
                    (short(&self.model_name(m)), note, tokens(u.tokens.total()))
                })
                .collect();
            if all.len() > NAMED {
                let more = format!("and {} more", all.len() - NAMED);
                v.push((more, String::new(), String::new()));
            }
            (!v.is_empty()).then_some((title, v))
        })
        .collect()
    }

    pub fn nvidia_height(&self) -> f32 {
        let groups = self.groups();
        let lines = self.usage_lines().len() + groups.iter().map(|g| g.1.len()).sum::<usize>();
        HEAD + lines as f32 * ROW + groups.len() as f32 * 32.0 + 14.0
    }

    fn head(&self, c: &Canvas, w: f32, models: bool) {
        let t = &self.theme;
        self.hit(0.0, 0.0, w, 42.0, Action::Back);
        c.text(
            "‹",
            PAD - 2.0,
            29.0,
            14.0,
            TITLE_BACK,
            t.second,
            Align::Left,
        );
        let px = self.icons.nvidia.as_ref();
        self.icon(c, "NVIDIA", px, PAD + 14.0, 14.0, 18.0);
        c.text("NVIDIA", PAD + 40.0, 28.0, 90.0, NAME, t.text, Align::Left);
        let (state, attention) = self.nvidia_state();
        let ink = if attention { t.caution } else { t.second };
        c.text(&state, PAD, 28.0, w - 2.0 * PAD, BODY, ink, Align::Right);

        // Two halves of one control.
        let (y, h, half) = (44.0, 24.0, (w - 2.0 * PAD) / 2.0);
        c.pill(PAD, y, 2.0 * half, h, t.track);
        for (i, (name, on, go)) in [
            ("Usage", !models, Action::Nvidia),
            ("Models", models, Action::Models),
        ]
        .into_iter()
        .enumerate()
        {
            let x = PAD + i as f32 * half;
            if on {
                c.pill(x + 2.0, y + 2.0, half - 4.0, h - 4.0, t.raised);
            }
            let ink = if on { t.text } else { t.second };
            c.text(name, x, y + 16.0, half, STRONG, ink, Align::Center);
            self.hit(x, y, half, h, go);
        }
    }

    pub fn nvidia_page(&self, c: &Canvas, w: f32) {
        let t = &self.theme;
        self.head(c, w, false);
        let mut y = HEAD;
        for l in &self.usage_lines() {
            self.line(c, y, w, l);
            y += ROW;
        }
        for (title, lines) in &self.groups() {
            y += 7.0;
            c.rect(PAD, y, w - 2.0 * PAD, 1.0, t.line);
            c.text(
                title,
                PAD,
                y + 19.0,
                w - 2.0 * PAD,
                STRONG,
                t.text,
                Align::Left,
            );
            y += 25.0;
            for l in lines {
                self.line(c, y, w, l);
                y += ROW;
            }
        }
    }

    pub fn models_page(&self, c: &Canvas, w: f32, h: f32, b: &Browse) {
        let t = &self.theme;
        self.head(c, w, true);
        let list = entries(&self.snap.nvidia, self.favourites, b);

        // Search field, with everything clickable that the keyboard can also do.
        let (y, field) = (76.0, w - 2.0 * PAD);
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
        let y = 109.0;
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
        let count = format!("{} of {}", list.len(), total(&self.snap.nvidia));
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
            let text = if total(&self.snap.nvidia) == 0 {
                "NVIDIA's list has not been loaded yet"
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
        c.pill(x, y, w, 21.0, if on { t.nvidia_soft } else { t.track });
        let ink = if on { t.text } else { t.second };
        c.text(text, x + 6.0, y + 14.5, w - 12.0, NOTE, ink, Align::Center);
        self.hit(x, y, w, 21.0, go);
    }

    fn item(&self, c: &Canvas, w: f32, y: f32, m: &Model, lines: &[Line], tall: f32) {
        let t = &self.theme;
        let right = w - PAD;
        self.hit(0.0, y, w, tall, Action::Open(m.id.clone()));
        let fav = self.favourites.contains(&m.id);
        let ink = if fav { t.nvidia } else { t.third };
        let star = if fav { "★" } else { "☆" };
        c.text(star, PAD - 2.0, y + 19.0, 18.0, NAME, ink, Align::Left);
        self.hit(0.0, y, PAD + 18.0, ITEM, Action::Star(m.id.clone()));

        let x = PAD + 20.0;
        let (state, ink) = self.access(m);
        let sw = c.width(&state, NOTE);
        c.text(&state, x, y + 15.0, right - x, NOTE, ink, Align::Right);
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

    /// Listed says nothing about this account; only a request that was made does.
    fn access(&self, m: &Model) -> (String, Rgba) {
        let t = &self.theme;
        let n = &self.snap.nvidia;
        let tried = n
            .models
            .iter()
            .filter(|u| u.host == Host::Nvidia && m.is(&u.id))
            .max_by_key(|u| u.last);
        match tried {
            Some(ModelUse {
                fault: Some((_, f)),
                ..
            }) => (f.label().into(), t.caution),
            _ if m.withdrawn.is_some() => ("Withdrawn".into(), t.caution),
            _ if m.deprecated => ("Deprecated".into(), t.caution),
            Some(u) if u.last_ok.is_some() => ("Answered".into(), t.second),
            _ if m.added.is_some_and(|a| self.now - a < NEW_FOR) => ("New".into(), t.second),
            _ if m.listed && n.status == Status::Ok => ("No recent use".into(), t.third),
            _ if m.listed => ("Listed".into(), t.third),
            _ if n.catalogue.checked.is_none() => ("List not read".into(), t.third),
            _ => ("Not in NVIDIA's list".into(), t.third),
        }
    }

    fn about(&self, m: &Model) -> Vec<Line> {
        let mut v = vec![];
        let mut add = |k: &str, value: String| v.push((k.to_string(), String::new(), value));
        let n = &self.snap.nvidia;
        let size = |s: Option<u64>| s.map_or("Not published".into(), |s| tokens(s) + " tokens");
        add("Context", size(m.context));
        add("Longest answer", size(m.output));
        let kinds = names(m.kinds, 12);
        add(
            "Type",
            if kinds.is_empty() {
                "Not described".into()
            } else {
                kinds
            },
        );
        let mut access = match (m.listed, m.withdrawn) {
            (true, _) => "In NVIDIA's list".to_string(),
            (_, Some(t)) => format!("Missing from NVIDIA's list since {}", day(t)),
            _ if n.catalogue.checked.is_none() => "NVIDIA's list was not read yet".into(),
            _ => "Known to OpenCode only".into(),
        };
        let mut limit = "Not reported by NVIDIA".to_string();
        let mut used = match n.status {
            Status::Ok => "Not in the last 30 days".to_string(),
            _ => "No usage data".into(),
        };
        for u in n
            .models
            .iter()
            .filter(|u| u.host == Host::Nvidia && m.is(&u.id))
        {
            access = match (u.fault, u.last_ok) {
                (Some((t, f)), _) => format!("{} {}", f.label(), clock(t, self.now)),
                (_, Some(t)) => format!("Last answered {}", clock(t, self.now)),
                _ => access,
            };
            if let Some(t) = u.wait_until.filter(|t| *t > self.now) {
                let left = crate::time::countdown((t - self.now + 999) / 1000);
                limit = format!("NVIDIA asked to wait {left}");
            }
            let s = &u.spans[2];
            let total = tokens(s.tokens.total());
            used = format!("{}, {total} tokens in 30 days", requests(s.requests));
        }
        add("Access", access);
        add("Rate limit", limit);
        add("Used", used);
        if let Some(a) = &m.alias {
            add("Also called", a.clone());
        }
        v
    }
}

const TITLE_BACK: Font = Font {
    size: 20.0,
    weight: 480,
};

fn names(kinds: u16, max: usize) -> String {
    let all = kind::ALL.iter().filter(|(bit, _)| kinds & bit != 0);
    all.take(max).map(|k| k.1).collect::<Vec<_>>().join(", ")
}

/// Ids seen in requests that no list knows.
fn unlisted(n: &Nvidia) -> impl Iterator<Item = &str> {
    let known = |id: &str| n.catalogue.find(id).is_some();
    n.models
        .iter()
        .filter(move |u| u.host == Host::Nvidia && !known(&u.id))
        .map(|u| u.id.as_str())
}

fn total(n: &Nvidia) -> usize {
    n.catalogue.models.len() + unlisted(n).count()
}

/// The models that match, favourites first, then those used lately.
pub fn entries<'a>(n: &'a Nvidia, favourites: &[String], b: &Browse) -> Vec<Cow<'a, Model>> {
    let c: &'a Catalogue = &n.catalogue;
    let extra = unlisted(n).map(|id| Cow::Owned(Model::from_id(id)));
    let words: Vec<String> = b
        .query
        .to_lowercase()
        .split(' ')
        .map(str::to_string)
        .collect();
    let mut v: Vec<Cow<Model>> = c
        .models
        .iter()
        .map(Cow::Borrowed)
        .chain(extra)
        .filter(|m| {
            let text = format!(
                "{} {} {} {}",
                m.id,
                m.name,
                m.alias.as_deref().unwrap_or(""),
                names(m.kinds, 12)
            )
            .to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
                && b.developer.as_deref().is_none_or(|d| m.developer() == d)
                && b.family.as_deref().is_none_or(|f| m.family() == f)
                && (b.kind == 0 || m.kinds & b.kind != 0)
                && (!b.favourites || favourites.contains(&m.id))
        })
        .collect();
    let last = |m: &Model| {
        let own = n.models.iter().filter(|u| u.host == Host::Nvidia);
        own.filter(|u| m.is(&u.id)).map(|u| u.last).max()
    };
    v.sort_by_cached_key(|m| (!favourites.contains(&m.id), std::cmp::Reverse(last(m))));
    v
}

/// What the filters offer, in alphabetical order.
pub fn choices(n: &Nvidia, of: fn(&Model) -> &str) -> Vec<String> {
    let mut v: Vec<String> = entries(n, &[], &Browse::default())
        .iter()
        .map(|m| of(m).to_string())
        .filter(|s| !s.is_empty())
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}
