//! What the widget shows. Pure drawing from a snapshot: no window, no I/O.

use std::cell::RefCell;
use std::collections::BTreeMap;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::gfx::{Align, Canvas, Font, Pixels, Rgba, rgba};
use crate::model::*;
use crate::settings::Size;
use crate::time::{countdown, local};

pub const PAD: f32 = 18.0;

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    /// Whether the wallpaper shows through `tint`.
    pub glass: bool,
    tint: Rgba,
    pub text: Rgba,
    pub second: Rgba,
    pub third: Rgba,
    pub track: Rgba,
    pub line: Rgba,
    good: Rgba,
    warn: Rgba,
    bad: Rgba,
    pub accent: Rgba,
    /// Text that needs attention. Darker than `warn`, which is made for areas.
    pub caution: Rgba,
    /// A control that is switched on.
    pub raised: Rgba,
    shadow: f32,
    light: f32,
}

impl Theme {
    pub fn new(dark: bool, glass: bool, high_contrast: bool) -> Self {
        let k = if high_contrast { 1.0 } else { 0.0 };
        let up = |a: f32| if high_contrast { a.max(0.95) } else { a };
        if dark {
            let tint = if glass {
                rgba(0x1C1C1E, 0.64)
            } else {
                rgba(if high_contrast { 0 } else { 0x242426 }, 1.0)
            };
            Self {
                glass,
                tint,
                text: rgba(0xFFFFFF, up(0.94)),
                second: rgba(0xEBEBF5, up(0.66)),
                third: rgba(0xEBEBF5, up(0.46)),
                track: rgba(0xFFFFFF, 0.15 + 0.25 * k),
                line: rgba(0xFFFFFF, 0.10 + 0.6 * k),
                good: rgba(0x30D158, 1.0),
                warn: rgba(0xFF9F0A, 1.0),
                bad: rgba(0xFF453A, 1.0),
                accent: rgba(0x0A84FF, 1.0),
                caution: rgba(0xFFB340, 1.0),
                raised: rgba(0x0A84FF, 0.45),
                shadow: 0.13,
                light: 0.26 + 0.6 * k,
            }
        } else {
            let tint = if glass {
                rgba(0xF9F9FB, 0.86)
            } else {
                rgba(if high_contrast { 0xFFFFFF } else { 0xF5F5F7 }, 1.0)
            };
            Self {
                glass,
                tint,
                text: rgba(0x000000, up(0.88)),
                second: rgba(0x3C3C43, up(0.78)),
                third: rgba(0x3C3C43, up(0.60)),
                track: rgba(0x000000, 0.10 + 0.3 * k),
                line: rgba(0x000000, 0.09 + 0.6 * k),
                good: rgba(0x34C759, 1.0),
                warn: rgba(0xFF9500, 1.0),
                bad: rgba(0xFF3B30, 1.0),
                accent: rgba(0x007AFF, 1.0),
                caution: rgba(0xA34700, 1.0),
                raised: rgba(0x007AFF, 0.22),
                shadow: 0.07,
                light: 0.75,
            }
        }
    }

    fn level(&self, p: &Provider, l: &Limit, now: i64) -> Rgba {
        match (p.freshness(l, now), 100.0 - l.used) {
            (Freshness::Stale, _) => self.third,
            (_, left) if left <= 10.0 => self.bad,
            (_, left) if left <= 25.0 => self.warn,
            _ => self.good,
        }
    }
}

#[derive(Default)]
pub struct Icons {
    pub claude: Option<Pixels>,
    pub openai: Option<Pixels>,
    pub nvidia: Option<Pixels>,
}

/// What the card shows.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Page {
    #[default]
    Main,
    Details,
    /// From the menu only: the models NVIDIA hosts.
    Models(Browse),
}

/// The model list's search and filters.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Browse {
    pub query: String,
    pub developer: Option<String>,
    pub family: Option<String>,
    /// One bit of `nvidia::kind`, or 0 for all.
    pub kind: u16,
    pub favourites: bool,
    /// Index of the first model shown.
    pub scroll: usize,
    pub open: Option<String>,
    /// The search field has the keyboard.
    pub typing: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Back,
    Search,
    Clear,
    Developer,
    Family,
    Kind,
    Favourites,
    Star(String),
    Open(String),
}

pub struct View<'a> {
    pub snap: &'a Snapshot,
    pub now: i64,
    pub theme: Theme,
    pub icons: &'a Icons,
    /// Blurred wallpaper and where all of it lies relative to the card.
    pub wallpaper: Option<(&'a Pixels, D2D_RECT_F)>,
    /// Bar and ring fill currently on screen, by limit. Differs from the snapshot mid-transition.
    pub fills: &'a BTreeMap<String, f32>,
    pub favourites: &'a [String],
    /// Filled while drawing: what can be clicked, in DIPs relative to the card.
    pub hits: RefCell<Vec<(D2D_RECT_F, Action)>>,
}

const VALUE: Font = Font {
    size: 17.0,
    weight: 640,
};
pub const NAME: Font = Font {
    size: 13.0,
    weight: 620,
};
pub const BODY: Font = Font {
    size: 11.0,
    weight: 480,
};
pub const STRONG: Font = Font {
    size: 11.0,
    weight: 620,
};
pub const NOTE: Font = Font {
    size: 10.5,
    weight: 460,
};

/// Key of a limit in `View::fills`.
pub fn fill_key(provider: &str, l: &Limit) -> String {
    format!("{provider}/{}", l.kind.label())
}

/// Every gauge the snapshot calls for, with its target fill.
pub fn targets(s: &Snapshot, now: i64) -> BTreeMap<String, f32> {
    [
        ("Claude", &s.anthropic),
        ("ChatGPT", &s.openai),
        ("NVIDIA", &s.nvidia),
    ]
    .into_iter()
    .flat_map(|(n, p)| {
        p.limits
            .iter()
            .map(move |l| (fill_key(n, l), l.remaining(now).unwrap_or(0.0) / 100.0))
    })
    .collect()
}

fn percent(l: Option<&Limit>, now: i64) -> String {
    match l.and_then(|l| l.remaining(now)) {
        // Rounded down: never claim more than is left. 99.99 absorbs f32 noise in "100 - used".
        Some(p) if p > 0.0 && p < 1.0 => "<1%".into(),
        Some(p) => format!("{}%", (p + 0.001).floor() as u32),
        None => "—".into(),
    }
}

/// Time until the reset, or why there is none. An unverified value says when it was reported.
fn until(p: &Provider, l: &Limit, now: i64) -> String {
    match (p.freshness(l, now), l.resets_at) {
        (Freshness::Stale, _) => format!("As of {}", clock(l.at, now)),
        (Freshness::Expired, _) if p.status == Status::Ok => "Updating".into(),
        (Freshness::Expired, _) => "Unavailable".into(),
        (Freshness::Live, Some(r)) => countdown(r - now / 1000),
        // The window starts with the next message.
        (Freshness::Live, None) if l.used == 0.0 => "Not started".into(),
        (Freshness::Live, None) => "No reset time".into(),
    }
}

/// Like `until`, with the time of day of the reset.
fn until_clock(p: &Provider, l: &Limit, now: i64) -> String {
    match l.resets_at {
        Some(r) if p.freshness(l, now) == Freshness::Live => {
            format!("{} · {}", until(p, l, now), clock(r * 1000, now))
        }
        _ => until(p, l, now),
    }
}

/// "00:40" today or within the coming 24 hours, "Sat 23:30" otherwise.
pub fn clock(ms: i64, now: i64) -> String {
    let (t, n) = (local(ms), local(now));
    let hm = format!("{:02}:{:02}", t.wHour, t.wMinute);
    if (t.wDay, t.wMonth) == (n.wDay, n.wMonth) || (now..now + 86_400_000).contains(&ms) {
        return hm;
    }
    let day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][t.wDayOfWeek.min(6) as usize];
    if (ms - now).abs() < 6 * 86_400_000 {
        format!("{day} {hm}")
    } else {
        format!("{}/{:02} {hm}", t.wDay, t.wMonth)
    }
}

pub fn tokens(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..10_000 => format!("{:.1}K", (n / 100) as f64 / 10.0),
        10_000..1_000_000 => format!("{}K", n / 1_000),
        1_000_000..100_000_000 => format!("{:.1}M", (n / 100_000) as f64 / 10.0),
        _ => format!("{}M", n / 1_000_000),
    }
}

fn status_text(s: &Status) -> &'static str {
    match s {
        Status::Starting => "Checking",
        Status::Ok | Status::Failed(_) => "Unavailable",
        Status::Off => "Off",
        Status::NotInstalled => "Not installed",
        Status::SignedOut => "Signed out",
        Status::NoLimits => "No plan limits",
        Status::NoKey => "No API key",
        Status::KeyRefused => "Key refused",
        Status::Wait(_) => "Asked to wait",
    }
}

/// The allowance closest to running out: the one that will stop work first.
fn tightest(p: &Provider, now: i64) -> Option<&Limit> {
    p.limits
        .iter()
        .filter(|l| !matches!(l.kind, Kind::Scoped(_)) && l.remaining(now).is_some())
        .max_by(|a, b| a.used.total_cmp(&b.used))
        .or(p.limits.first())
}

struct Side<'a> {
    name: &'static str,
    tool: &'static str,
    p: &'a Provider,
    /// Its agent on this PC. NVIDIA has none.
    agent: Option<&'a Agent>,
    icon: Option<&'a Pixels>,
}

/// One column of a provider's row: a figure, what it is, and what goes with it.
struct Figure {
    value: String,
    label: String,
    note: String,
    ink: Rgba,
    note_ink: Rgba,
}

/// A line of text in the larger views: label, explanation, value.
pub type Line = (String, String, String);

impl<'a> View<'a> {
    fn sides(&self) -> [Side<'a>; 3] {
        let (s, i) = (self.snap, self.icons);
        [
            Side {
                name: "Claude",
                tool: "Claude Code",
                p: &s.anthropic,
                agent: Some(&s.claude_code),
                icon: i.claude.as_ref(),
            },
            Side {
                name: "ChatGPT",
                tool: "Codex",
                p: &s.openai,
                agent: Some(&s.codex),
                icon: i.openai.as_ref(),
            },
            Side {
                name: "NVIDIA",
                tool: "NVIDIA API",
                p: &s.nvidia,
                agent: None,
                icon: i.nvidia.as_ref(),
            },
        ]
    }

    fn fill(&self, side: &Side, l: &Limit) -> f32 {
        let target = l.remaining(self.now).unwrap_or(0.0) / 100.0;
        self.fills
            .get(&fill_key(side.name, l))
            .copied()
            .unwrap_or(target)
    }

    /// Unverified figures are dimmed.
    fn ink(&self, side: &Side, l: &Limit) -> Rgba {
        if side.p.freshness(l, self.now) == Freshness::Live {
            self.theme.text
        } else {
            self.theme.second
        }
    }

    pub fn draw(&self, c: &Canvas, size: Size, page: &Page) {
        let (w, h) = self.card_size(size, page);
        let t = &self.theme;
        c.card(w, h, t.tint, self.wallpaper.filter(|_| t.glass));
        c.card_edge(w, h, t.shadow, t.light, 1.0);
        match (page, size) {
            (Page::Details, _) => self.details(c, w),
            (Page::Models(b), _) => self.models_page(c, w, h, b),
            (Page::Main, Size::Small) => self.small(c),
            (Page::Main, Size::Medium) => self.medium(c),
            (Page::Main, Size::Large) => self.large(c, w, h),
        }
    }

    /// Card size in DIPs.
    pub fn card_size(&self, size: Size, page: &Page) -> (f32, f32) {
        let lines = |n: usize| n as f32 * ROW;
        match (page, size) {
            (Page::Details, _) => {
                let n: usize = self
                    .sides()
                    .iter()
                    .map(|x| rows(x, self.snap, self.now).len())
                    .sum();
                (WIDE, 12.0 + 3.0 * 26.0 + 2.0 * 14.0 + lines(n) + 12.0)
            }
            (Page::Models(_), _) => (WIDE, crate::panel::MODELS_HEIGHT),
            (Page::Main, Size::Small) => (180.0, 180.0),
            (Page::Main, Size::Medium) => (WIDE, 172.0),
            (Page::Main, Size::Large) => {
                let n: usize = self.sides().iter().map(|s| self.lines(s).len()).sum();
                (WIDE, 8.0 + 3.0 * SECTION + lines(n) + 24.0)
            }
        }
    }

    pub fn icon(&self, c: &Canvas, name: &str, px: Option<&Pixels>, x: f32, y: f32, size: f32) {
        match px {
            Some(px) if px.is_glyph() => c.image(&px.recolored(self.theme.text), x, y, size),
            Some(px) => c.image(px, x, y, size),
            None => {
                // Neutral stand-in when no installed app supplies its own icon.
                c.pill(x, y, size, size, self.theme.track);
                let f = Font {
                    size: size * 0.55,
                    weight: 640,
                };
                c.text(
                    &name[..1],
                    x,
                    y + size * 0.7,
                    size,
                    f,
                    self.theme.text,
                    Align::Center,
                );
            }
        }
    }

    fn ring(&self, c: &Canvas, side: &Side, l: Option<&Limit>, cx: f32, cy: f32) {
        c.arc(cx, cy, RING, THICK, 1.0, self.theme.track);
        if let Some(l) = l {
            let f = self.fill(side, l);
            if f > 0.0 {
                let ink = self.theme.level(side.p, l, self.now);
                c.arc(cx, cy, RING, THICK, f, ink);
            }
        }
        let i = RING * 1.02;
        self.icon(c, side.name, side.icon, cx - i / 2.0, cy - i / 2.0, i);
    }

    /// Value and label share a baseline, the note goes below.
    fn figure(&self, c: &Canvas, f: &Figure, x: f32, y: f32, w: f32) {
        let t = &self.theme;
        c.text(&f.value, x, y, w, VALUE, f.ink, Align::Left);
        let used = c.width(&f.value, VALUE) + 5.0;
        c.text(&f.label, x + used, y, w - used, NOTE, t.second, Align::Left);
        c.text(&f.note, x, y + 16.0, w, NOTE, f.note_ink, Align::Left);
    }

    fn limit_figure(&self, s: &Side, l: &Limit, clock: bool) -> Figure {
        let t = &self.theme;
        let live = s.p.freshness(l, self.now) == Freshness::Live;
        Figure {
            value: percent(Some(l), self.now),
            label: l.kind.label(),
            note: if clock {
                until_clock(s.p, l, self.now)
            } else {
                until(s.p, l, self.now)
            },
            ink: match 100.0 - l.used {
                left if live && left <= 10.0 => t.bad,
                left if live && left <= 25.0 => t.caution,
                _ => self.ink(s, l),
            },
            note_ink: t.third,
        }
    }

    /// Without a percentage: the size of allowance `i` if that is known, else the reason.
    fn other_figure(&self, s: &Side, i: usize) -> Figure {
        let cap = s.p.caps.get(i);
        Figure {
            value: "—".into(),
            label: cap.map(|c| c.label.clone()).unwrap_or_default(),
            note: match cap {
                Some(_) if s.p.status == Status::KeyRefused => status_text(&s.p.status).into(),
                Some(c) if s.p.stale(c.at, self.now) => format!("As of {}", clock(c.at, self.now)),
                Some(c) => format!("Max {}", grouped(c.max)),
                None => status_text(&s.p.status).into(),
            },
            ink: self.theme.second,
            note_ink: self.theme.third,
        }
    }

    fn side_figures(&self, s: &Side, clock: bool) -> [Option<Figure>; 2] {
        let mut plain =
            s.p.limits
                .iter()
                .filter(|l| !matches!(l.kind, Kind::Scoped(_)));
        let first = plain.next().map(|l| self.limit_figure(s, l, clock));
        let second = plain.next().map(|l| self.limit_figure(s, l, clock));
        // Plans with a single window leave room for what is known locally.
        let local = || {
            let agent = s.agent.filter(|a| first.is_some() && a.known)?;
            Some(Figure {
                value: tokens(agent.today.total()),
                label: "Today".into(),
                note: s.tool.into(),
                ink: self.theme.text,
                note_ink: self.theme.third,
            })
        };
        if first.is_none() {
            let more = (s.p.caps.len() > 1).then(|| self.other_figure(s, 1));
            return [Some(self.other_figure(s, 0)), more];
        }
        let second = second.or_else(local);
        [first, second]
    }

    fn small(&self, c: &Canvas) {
        for (i, s) in self.sides().iter().enumerate() {
            let (cx, cy) = (35.0, 38.0 + i as f32 * 52.0);
            let l = tightest(s.p, self.now);
            self.ring(c, s, l, cx, cy);
            let f = match l {
                Some(l) => self.limit_figure(s, l, false),
                None => self.other_figure(s, 0),
            };
            self.figure(c, &f, 66.0, cy + 1.0, 102.0);
        }
    }

    /// A provider's row, the same in medium and large: ring, name, two figures.
    fn row(
        &self,
        c: &Canvas,
        y: f32,
        name: &str,
        sub: &str,
        working: u32,
        figures: &[Option<Figure>; 2],
    ) {
        let t = &self.theme;
        const X: f32 = 68.0;
        c.text(name, X, y - 1.0, 118.0, NAME, t.text, Align::Left);
        if working > 0 {
            let x = X + c.width(name, NAME) + 7.0;
            c.pill(x, y - 9.0, 6.0, 6.0, t.accent);
            if working > 1 {
                let n = working.to_string();
                c.text(&n, x + 10.0, y - 1.0, 30.0, NOTE, t.second, Align::Left);
            }
        }
        c.text(sub, X, y + 15.0, 128.0, NOTE, t.second, Align::Left);
        for (f, x) in figures.iter().zip([204.0, 310.0]) {
            if let Some(f) = f {
                self.figure(c, f, x, y - 1.0, 98.0);
            }
        }
    }

    fn side_row(&self, c: &Canvas, s: &Side, cy: f32, clock: bool) {
        let main =
            s.p.limits
                .iter()
                .find(|l| !matches!(l.kind, Kind::Scoped(_)));
        self.ring(c, s, main, 37.0, cy);
        let model = s.agent.and_then(|a| a.model.as_deref());
        let sub = model.or(s.p.plan.as_deref());
        let figures = self.side_figures(s, clock);
        self.row(
            c,
            cy + 1.0,
            s.name,
            sub.unwrap_or(""),
            s.agent.map_or(0, |a| a.working),
            &figures,
        );
    }

    fn medium(&self, c: &Canvas) {
        for (i, s) in self.sides().iter().enumerate() {
            self.side_row(c, s, 37.0 + i as f32 * 49.0, false);
        }
    }

    /// One line. The label keeps its full width, then the note gets what the value leaves.
    pub fn line(&self, c: &Canvas, y: f32, w: f32, (label, note, value): &Line) {
        let t = &self.theme;
        let base = y + 13.0;
        let vw = c.width(value, STRONG);
        let end = w - PAD - if vw > 0.0 { vw + 8.0 } else { 0.0 };
        let x = PAD + (c.width(label, BODY) + 10.0).max(106.0);
        c.text(label, PAD, base, end - PAD, BODY, t.second, Align::Left);
        c.text(
            value,
            PAD,
            base,
            w - 2.0 * PAD,
            STRONG,
            t.text,
            Align::Right,
        );
        if end > x + 12.0 {
            c.text(note, x, base, end - x, NOTE, t.third, Align::Left);
        }
    }

    /// What large shows below a provider's row.
    fn lines(&self, s: &Side) -> Vec<Line> {
        let mut v: Vec<Line> = vec![];
        for l in
            s.p.limits
                .iter()
                .filter(|l| matches!(l.kind, Kind::Scoped(_)))
                .take(2)
        {
            let left = percent(Some(l), self.now);
            v.push((l.kind.label(), until_clock(s.p, l, self.now), left));
        }
        // The split describes the weekly window, so it is only as good as that figure.
        let weekly =
            s.p.limits
                .iter()
                .any(|l| l.kind == Kind::Weekly && s.p.freshness(l, self.now) == Freshness::Live);
        let share = |own: bool| -> Option<String> {
            let mut it = s.p.split.iter().filter(|(n, _)| (n == s.tool) == own);
            let first = it.next().filter(|_| weekly)?.1;
            let sum = first + it.map(|(_, v)| v).sum::<f32>();
            Some(format!("{sum:.0}% of weekly"))
        };
        let Some(a) = s.agent else {
            if s.p.limits.is_empty() {
                v.push(unreported());
            }
            v.extend(s.p.extra.iter().cloned());
            v.extend(models_line(self.snap));
            return v;
        };
        if a.known {
            let t = &a.today;
            let made = in_out(t);
            let today = format!("{} today", tokens(t.total()));
            v.push((s.tool.into(), share(true).unwrap_or(made), today));
            let context = a.context.map(|x| match x.window {
                Some(w) => format!("Context {:.0}%", x.tokens as f64 * 100.0 / w as f64),
                None => format!("Context {}", tokens(x.tokens)),
            });
            let session = match a.session.total() {
                0 => "None today".into(),
                n => tokens(n),
            };
            v.push(("This session".into(), context.unwrap_or_default(), session));
        } else {
            v.push((s.tool.into(), "No session records found".into(), "—".into()));
        }
        if s.p.split.is_empty() {
            let (note, value) = match &s.p.account_day {
                Some((d, n)) => (format!("All devices, {}", short_date(d)), tokens(*n)),
                None => (String::new(), "Unavailable".into()),
            };
            v.push(("Account tokens".into(), note, value));
        } else {
            let share = share(false).unwrap_or_else(|| "—".into());
            let note = "Chats, Cowork and other apps".into();
            v.push((format!("{} apps", s.name), note, share));
        }
        v
    }

    fn large(&self, c: &Canvas, w: f32, h: f32) {
        let t = &self.theme;
        let mut y = 8.0;
        for (i, s) in self.sides().iter().enumerate() {
            if i > 0 {
                y += 8.0;
                c.rect(PAD, y, w - 2.0 * PAD, 1.0, t.line);
                y += 1.0;
            }
            self.side_row(c, s, y + 27.0, true);
            y += SECTION - 9.0;
            for l in &self.lines(s) {
                self.line(c, y, w, l);
                y += ROW;
            }
        }
        c.text(
            &self.sync_text(),
            PAD,
            h - 11.0,
            w - 2.0 * PAD,
            NOTE,
            t.third,
            Align::Center,
        );
    }

    fn sync_text(&self) -> String {
        let one = |p: &Provider| {
            p.synced_at
                .map(|t| clock(t, self.now))
                .unwrap_or_else(|| "never".into())
        };
        let at = self.sides().map(|s| (s.name, one(s.p)));
        if at.iter().all(|x| x.1 == at[0].1) {
            return format!("Synced {}", at[0].1);
        }
        let each = at.map(|(name, at)| format!("{name} {at}"));
        format!("Synced: {}", each.join(" · "))
    }

    fn details(&self, c: &Canvas, w: f32) {
        let t = &self.theme;
        let mut y = 12.0;
        let head = |y: f32, name: &str, px: Option<&Pixels>, right: &str| {
            self.icon(c, name, px, PAD, y + 4.0, 18.0);
            c.text(name, PAD + 26.0, y + 18.0, 200.0, NAME, t.text, Align::Left);
            c.text(
                right,
                PAD,
                y + 18.0,
                w - 2.0 * PAD,
                BODY,
                t.second,
                Align::Right,
            );
        };
        for (i, s) in self.sides().iter().enumerate() {
            if i > 0 {
                y += 8.0;
                c.rect(PAD, y, w - 2.0 * PAD, 1.0, t.line);
                y += 6.0;
            }
            head(y, s.name, s.icon, s.p.plan.as_deref().unwrap_or(""));
            y += 26.0;
            for l in &rows(s, self.snap, self.now) {
                self.line(c, y, w, l);
                y += ROW;
            }
        }
    }

    /// Make an area clickable. Later areas lie on top of earlier ones.
    pub fn hit(&self, x: f32, y: f32, w: f32, h: f32, a: Action) {
        let area = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        self.hits.borrow_mut().push((area, a));
    }
}

const RING: f32 = 17.5;
const THICK: f32 = 4.5;
/// Width of every view but the small one.
const WIDE: f32 = 420.0;
/// A provider in large, without its lines.
const SECTION: f32 = 62.0;
pub const ROW: f32 = 18.0;

pub fn in_out(t: &Tokens) -> String {
    format!(
        "In {} · Out {}",
        tokens(t.input + t.cache_write),
        tokens(t.output)
    )
}

/// "10,000", as the console writes it.
fn grouped(n: u64) -> String {
    let d = n.to_string();
    let parts: Vec<&str> = d
        .as_bytes()
        .rchunks(3)
        .rev()
        .map(|p| std::str::from_utf8(p).unwrap_or_default())
        .collect();
    parts.join(",")
}

fn unreported() -> Line {
    let note = "Not reported by NVIDIA";
    ("Used, remaining".into(), note.into(), "—".into())
}

/// How many hosted models there are, and how many of them NVIDIA says are running.
fn models_line(s: &Snapshot) -> Option<Line> {
    use crate::nvidia::State;
    let of = |state| s.models.iter().filter(|m| m.state == Some(state)).count();
    let (active, degraded, inactive) =
        (of(State::Active), of(State::Degraded), of(State::Inactive));
    let note = match active + degraded + inactive {
        0 => "State not reported".into(),
        _ => format!("{active} active, {degraded} degraded, {inactive} inactive"),
    };
    let n = s.models.len();
    (n > 0).then(|| ("Models".into(), note, format!("{n} hosted")))
}

fn short_date(iso: &str) -> String {
    let month = iso
        .get(5..7)
        .and_then(|m| m.parse::<usize>().ok())
        .filter(|m| (1..=12).contains(m));
    let day = iso.get(8..10).and_then(|d| d.parse::<u32>().ok());
    match (month, day) {
        (Some(m), Some(d)) => {
            let m = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ][m - 1];
            format!("{d} {m}")
        }
        _ => iso.into(),
    }
}

/// Details for one provider as (label, note, value).
fn rows(s: &Side, snap: &Snapshot, now: i64) -> Vec<Line> {
    let mut v: Vec<Line> = vec![];
    for l in &s.p.limits {
        let note = match l.resets_at {
            Some(r) if s.p.freshness(l, now) == Freshness::Live => {
                format!("Resets {} · {}", clock(r * 1000, now), until(s.p, l, now))
            }
            _ => until(s.p, l, now),
        };
        v.push((
            l.kind.label(),
            note,
            match l.remaining(now) {
                Some(_) => format!("{} left", percent(Some(l), now)),
                None => percent(None, now),
            },
        ));
    }
    if v.is_empty() {
        let why = match &s.p.status {
            Status::Failed(why) => why.clone(),
            Status::NotInstalled => format!("{} was not found", s.tool),
            Status::SignedOut => format!("Sign in to {}", s.tool),
            Status::NoKey => "Add it under Integration settings".into(),
            Status::KeyRefused => "NVIDIA did not accept the API key".into(),
            Status::Wait(s) => format!("Asked to wait {}", countdown(*s)),
            Status::Ok if !s.p.caps.is_empty() => String::new(),
            other => status_text(other).into(),
        };
        if !why.is_empty() {
            v.push(("Allowance".into(), why, "—".into()));
        }
    }
    for c in &s.p.caps {
        let note = match s.p.stale(c.at, now) {
            true => format!("As of {}", clock(c.at, now)),
            false => "Requests, published by NVIDIA".into(),
        };
        v.push((
            format!("{} limit", c.label),
            note,
            format!("Up to {}", grouped(c.max)),
        ));
    }
    if s.p.limits.is_empty() && !s.p.caps.is_empty() {
        v.push(unreported());
    }
    v.extend(s.p.extra.iter().cloned());
    if s.agent.is_none() {
        v.extend(models_line(snap));
    }
    let weekly =
        s.p.limits
            .iter()
            .any(|l| l.kind == Kind::Weekly && s.p.freshness(l, now) == Freshness::Live);
    for (name, pct) in s.p.split.iter().filter(|(_, p)| weekly && *p > 0.0) {
        v.push((
            name.clone(),
            "Share of weekly limit".into(),
            format!("{pct:.0}%"),
        ));
    }
    let none = Agent::default();
    let a = s.agent.unwrap_or(&none);
    let split = |t: &Tokens| format!("{} · Cached {}", in_out(t), tokens(t.cache_read));
    if a.known {
        v.push((
            format!("{} today", s.tool),
            split(&a.today),
            tokens(a.today.total()),
        ));
    }
    if a.session.total() > 0 {
        v.push((
            "This session".into(),
            split(&a.session),
            tokens(a.session.total()),
        ));
    }
    if let Some(x) = a.context {
        let (note, value) = match x.window {
            Some(w) => (
                format!("{} of {} tokens", tokens(x.tokens), tokens(w)),
                format!("{:.0}%", x.tokens as f64 * 100.0 / w as f64),
            ),
            None => ("Window size not reported".into(), tokens(x.tokens)),
        };
        v.push(("Context".into(), note, value));
    }
    if let Some(cost) = a.cost_usd {
        v.push((
            "Session cost".into(),
            "Estimate by Claude Code".into(),
            format!("${cost:.2}"),
        ));
    }
    if let Some((d, n)) = &s.p.account_day {
        v.push((
            "Account tokens".into(),
            format!("All devices, {}", short_date(d)),
            tokens(*n),
        ));
    }
    v.push((
        "Extra usage".into(),
        String::new(),
        s.p.credits.clone().unwrap_or_else(|| "Unavailable".into()),
    ));
    if let Status::Failed(why) = &s.p.status {
        v.push(("Last attempt".into(), why.clone(), "Failed".into()));
    }
    let limit = s.p.limits.iter().max_by_key(|l| l.at);
    let (source, at) = match (limit, s.p.caps.first()) {
        (Some(l), _) => (l.source.label(), clock(l.at, now)),
        (_, Some(c)) => ("NVIDIA account and console", clock(c.at, now)),
        _ => ("", "Never".into()),
    };
    v.push(("Updated".into(), source.into(), at));
    v
}

/// One line per provider for the tray and for screen readers.
pub fn summary(s: &Snapshot, now: i64) -> String {
    let one = |name: &str, p: &Provider| {
        let limits: Vec<String> = p
            .limits
            .iter()
            .take(2)
            .map(|l| {
                format!(
                    "{} {}",
                    l.kind.label().to_lowercase(),
                    percent(Some(l), now)
                )
            })
            .collect();
        let as_of = p
            .limits
            .first()
            .filter(|l| p.freshness(l, now) == Freshness::Stale)
            .map(|l| format!(" as of {}", clock(l.at, now)));
        if limits.is_empty() && p.status == Status::Ok && !p.caps.is_empty() {
            format!("{name}: use not reported")
        } else if limits.is_empty() {
            format!("{name}: {}", status_text(&p.status))
        } else {
            format!(
                "{name} left{}: {}",
                as_of.unwrap_or_default(),
                limits.join(", ")
            )
        }
    };
    // Windows cuts a tray text at 127 characters.
    format!(
        "{}\n{}\n{}",
        one("Claude", &s.anthropic),
        one("ChatGPT", &s.openai),
        one("NVIDIA", &s.nvidia)
    )
}

/// Unix ms at which some displayed text next changes by itself.
pub fn next_change(s: &Snapshot, now: i64) -> Option<i64> {
    let caps = [&s.anthropic, &s.openai, &s.nvidia]
        .into_iter()
        .flat_map(|p| &p.caps)
        .map(|c| c.at + STALE_MS + 1)
        .filter(|t| *t > now);
    [&s.anthropic, &s.openai, &s.nvidia]
        .iter()
        .flat_map(|p| &p.limits)
        .flat_map(|l| {
            let stale = Some(l.at + STALE_MS + 1).filter(|t| *t > now);
            let tick = l.resets_at.filter(|r| r * 1000 > now).map(|r| {
                let left = r - now / 1000;
                // Shown in hours from one day up, in minutes below.
                let step = if left >= 86_400 { 3_600 } else { 60 };
                (r - left / step * step) * 1000 + 1000
            });
            [stale, tick.map(|t| t.min(l.resets_at.unwrap() * 1000))]
        })
        .flatten()
        .chain(caps)
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lim(used: f32, resets_at: Option<i64>, at: i64) -> Limit {
        Limit {
            kind: Kind::Session,
            used,
            resets_at,
            source: Source::ClaudeQuery,
            at,
        }
    }

    #[test]
    fn percentages_never_overstate() {
        let p = |used| percent(Some(&lim(used, None, 0)), 0);
        assert_eq!(p(0.0), "100%");
        assert_eq!(p(18.5), "81%");
        assert_eq!(p(99.6), "<1%");
        assert_eq!(p(100.0), "0%");
        assert_eq!(p(104.0), "0%");
        assert_eq!(p(31.3), "68%");
        assert_eq!(percent(None, 0), "—");
        assert_eq!(
            percent(Some(&lim(10.0, Some(5), 0)), 5_000),
            "—",
            "expired value is not shown"
        );
    }

    #[test]
    fn token_text() {
        assert_eq!(
            [0, 999, 1_000, 9_999, 10_000, 1_234_567, 939_328_959].map(tokens),
            ["0", "999", "1.0K", "9.9K", "10K", "1.2M", "939M"]
        );
    }

    #[test]
    fn redraw_happens_exactly_when_the_countdown_text_changes() {
        for left in [59, 60, 61, 3_600, 86_399, 86_400, 90_001, 300_000] {
            let mut s = Snapshot::default();
            s.anthropic.status = Status::Ok;
            s.anthropic.limits = vec![lim(1.0, Some(1_000_000 + left), 1_000_000_000)];
            let now = 1_000_000_000;
            let next = next_change(&s, now).unwrap().min((1_000_000 + left) * 1000);
            let text = |t: i64| until(&s.anthropic, &s.anthropic.limits[0], t);
            assert!(next > now);
            if next < now + STALE_MS {
                assert_ne!(text(now), text(next), "left {left}");
            }
            assert_eq!(text(now), text(next - 1000), "left {left}");
        }
    }

    #[test]
    fn small_shows_the_limit_that_runs_out_first() {
        let weekly = Limit {
            kind: Kind::Weekly,
            ..lim(80.0, None, 0)
        };
        let p = Provider {
            limits: vec![lim(10.0, None, 0), weekly],
            ..Default::default()
        };
        assert_eq!(tightest(&p, 0).unwrap().kind, Kind::Weekly);
    }
}
