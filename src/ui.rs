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
    /// NVIDIA's green, for its own marks only, and a faint version for surfaces.
    pub nvidia: Rgba,
    pub nvidia_soft: Rgba,
    /// Text that needs attention. Darker than `warn`, which is made for areas.
    pub caution: Rgba,
    /// The chosen half of a two-part control.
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
                nvidia: rgba(if high_contrast { 0xFFFFFF } else { 0x76B900 }, 1.0),
                nvidia_soft: rgba(0x76B900, 0.30),
                caution: rgba(0xFFB340, 1.0),
                raised: rgba(0xFFFFFF, 0.20),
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
                nvidia: rgba(if high_contrast { 0 } else { 0x76B900 }, 1.0),
                nvidia_soft: rgba(0x76B900, 0.28),
                caution: rgba(0xA34700, 1.0),
                raised: rgba(0xFFFFFF, 0.92),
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

/// What the card shows. Everything but `Main` opens with a click and closes again.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Page {
    #[default]
    Main,
    Details,
    Nvidia,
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
    Nvidia,
    Models,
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
    [("Claude", &s.anthropic), ("ChatGPT", &s.openai)]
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

/// "28 Dec".
pub fn day(ms: i64) -> String {
    let t = local(ms);
    short_date(&format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay))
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
    agent: &'a Agent,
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
    fn sides(&self) -> [Side<'a>; 2] {
        let (s, i) = (self.snap, self.icons);
        [
            Side {
                name: "Claude",
                tool: "Claude Code",
                p: &s.anthropic,
                agent: &s.claude_code,
                icon: i.claude.as_ref(),
            },
            Side {
                name: "ChatGPT",
                tool: "Codex",
                p: &s.openai,
                agent: &s.codex,
                icon: i.openai.as_ref(),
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
            (Page::Nvidia, _) => self.nvidia_page(c, w),
            (Page::Models(b), _) => self.models_page(c, w, h, b),
            (Page::Main, Size::Small) => self.small(c),
            (Page::Main, Size::Medium) => self.medium(c, w),
            (Page::Main, Size::Large) => self.large(c, w, h),
        }
    }

    /// Card size in DIPs.
    pub fn card_size(&self, size: Size, page: &Page) -> (f32, f32) {
        let lines = |n: usize| n as f32 * ROW;
        match (page, size) {
            (Page::Details, _) => {
                let n: usize = self.sides().iter().map(|x| rows(x, self.now).len()).sum();
                let n = n + self.nvidia_lines(true).len();
                (WIDE, 12.0 + 3.0 * 26.0 + 2.0 * 14.0 + lines(n) + 12.0)
            }
            (Page::Nvidia, _) => (WIDE, self.nvidia_height()),
            (Page::Models(_), _) => (WIDE, crate::panel::MODELS_HEIGHT),
            (Page::Main, Size::Small) => (180.0, 180.0),
            (Page::Main, Size::Medium) => (WIDE, 172.0),
            (Page::Main, Size::Large) => {
                let n: usize = self.sides().iter().map(|s| self.lines(s).len()).sum();
                let n = n + self.nvidia_lines(false).len();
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

    /// NVIDIA reports no allowance, so its ring is no gauge: 24 dots for the hours of today, from
    /// midnight at the top, lit where requests were made.
    fn hours(&self, c: &Canvas, cx: f32, cy: f32) {
        let hours = self.snap.nvidia.hours;
        for i in 0..24 {
            let (sin, cos) = (i as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
            let on = hours >> i & 1 == 1;
            let d = if on { 3.8 } else { 2.6 };
            let ink = if on {
                self.theme.nvidia
            } else {
                self.theme.track
            };
            let (x, y) = (cx + RING * sin, cy - RING * cos);
            c.pill(x - d / 2.0, y - d / 2.0, d, d, ink);
        }
        let i = RING * 1.02;
        let px = self.icons.nvidia.as_ref();
        self.icon(c, "NVIDIA", px, cx - i / 2.0, cy - i / 2.0, i);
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

    fn no_figure(&self, s: &Status) -> Figure {
        Figure {
            value: "—".into(),
            label: String::new(),
            note: status_text(s).into(),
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
            (first.is_some() && s.agent.known).then(|| Figure {
                value: tokens(s.agent.today.total()),
                label: "Today".into(),
                note: s.tool.into(),
                ink: self.theme.text,
                note_ink: self.theme.third,
            })
        };
        let second = second.or_else(local);
        [first.or_else(|| Some(self.no_figure(&s.p.status))), second]
    }

    /// Short state of the NVIDIA models, and whether it needs attention.
    pub fn nvidia_state(&self) -> (String, bool) {
        let n = &self.snap.nvidia;
        if n.status != Status::Ok {
            return (nvidia_status(&n.status).into(), false);
        }
        let Some(m) = n.current() else {
            return ("No requests yet".into(), false);
        };
        if let Some(t) = m.wait_until.filter(|t| *t > self.now) {
            let left = countdown((t - self.now + 999) / 1000);
            return (format!("Limited, {left}"), true);
        }
        match m.fault {
            Some((_, f)) => (f.label().into(), true),
            None if n.working > 1 => (format!("{} working", n.working), false),
            None if n.working == 1 => ("Working".into(), false),
            None => (format!("Used {}", clock(m.last, self.now)), false),
        }
    }

    fn nvidia_figures(&self) -> [Option<Figure>; 2] {
        let (n, t) = (&self.snap.nvidia, &self.theme);
        if n.status != Status::Ok {
            let note = nvidia_status(&n.status).into();
            let none = self.no_figure(&n.status);
            return [Some(Figure { note, ..none }), None];
        }
        let (state, attention) = self.nvidia_state();
        let figure = |i: usize, label: &str| Figure {
            value: tokens(n.spans[i].tokens.total()),
            label: label.into(),
            note: requests(n.spans[i].requests),
            ink: t.text,
            note_ink: t.third,
        };
        let mut today = figure(0, "Today");
        if attention {
            (today.note, today.note_ink) = (state, t.caution);
        }
        [Some(today), Some(figure(1, "7 days"))]
    }

    fn small(&self, c: &Canvas) {
        let t = &self.theme;
        let row = |i: usize| (35.0, 12.0 + 26.0 + i as f32 * 52.0);
        for (i, s) in self.sides().iter().enumerate() {
            let ((cx, cy), l) = (row(i), tightest(s.p, self.now));
            self.ring(c, s, l, cx, cy);
            let f = match l {
                Some(l) => self.limit_figure(s, l, false),
                None => self.no_figure(&s.p.status),
            };
            self.figure(c, &f, 66.0, cy + 1.0, 102.0);
        }
        let (cx, cy) = row(2);
        self.hours(c, cx, cy);
        let mut f = self.nvidia_figures()[0].take().unwrap();
        if self.snap.nvidia.status == Status::Ok {
            let (state, attention) = self.nvidia_state();
            f.note = state;
            f.note_ink = if attention { t.caution } else { t.third };
        }
        self.figure(c, &f, 66.0, cy + 1.0, 102.0);
        self.hit(0.0, cy - 26.0, 180.0, 56.0, Action::Nvidia);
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
        let sub = s.agent.model.as_deref().or(s.p.plan.as_deref());
        let figures = self.side_figures(s, clock);
        self.row(
            c,
            cy + 1.0,
            s.name,
            sub.unwrap_or(""),
            s.agent.working,
            &figures,
        );
    }

    fn nvidia_row(&self, c: &Canvas, cy: f32) {
        let n = &self.snap.nvidia;
        self.hours(c, 37.0, cy);
        let sub = match n.current() {
            Some(m) => crate::nvidia::short(&self.model_name(m)),
            None => "OpenCode".into(),
        };
        let figures = self.nvidia_figures();
        self.row(c, cy + 1.0, "NVIDIA", &sub, n.working, &figures);
    }

    fn medium(&self, c: &Canvas, w: f32) {
        for (i, s) in self.sides().iter().enumerate() {
            self.side_row(c, s, 37.0 + i as f32 * 49.0, false);
        }
        self.nvidia_row(c, 135.0);
        self.hit(0.0, 111.0, w, 61.0, Action::Nvidia);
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
        let a = s.agent;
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
        for s in &self.sides() {
            self.side_row(c, s, y + 27.0, true);
            y += SECTION - 9.0;
            for l in &self.lines(s) {
                self.line(c, y, w, l);
                y += ROW;
            }
            y += 8.0;
            c.rect(PAD, y, w - 2.0 * PAD, 1.0, t.line);
            y += 1.0;
        }
        self.hit(0.0, y, w, h - y - 24.0, Action::Nvidia);
        self.nvidia_row(c, y + 27.0);
        y += SECTION - 9.0;
        let lines = self.nvidia_lines(false);
        for (i, l) in lines.iter().enumerate() {
            self.line(c, y, w, l);
            if i + 1 == lines.len() {
                self.hit(0.0, y, w, ROW, Action::Models);
            }
            y += ROW;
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
        let (a, b) = (one(&self.snap.anthropic), one(&self.snap.openai));
        if a == b {
            format!("Synced {a}")
        } else {
            format!("Claude synced {a} · ChatGPT {b}")
        }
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
        for s in &self.sides() {
            head(y, s.name, s.icon, s.p.plan.as_deref().unwrap_or(""));
            y += 26.0;
            for l in &rows(s, self.now) {
                self.line(c, y, w, l);
                y += ROW;
            }
            y += 8.0;
            c.rect(PAD, y, w - 2.0 * PAD, 1.0, t.line);
            y += 6.0;
        }
        let top = y;
        head(
            y,
            "NVIDIA",
            self.icons.nvidia.as_ref(),
            &self.nvidia_state().0,
        );
        y += 26.0;
        let lines = self.nvidia_lines(true);
        for l in &lines {
            self.line(c, y, w, l);
            y += ROW;
        }
        self.hit(0.0, top, w, y - top, Action::Nvidia);
        self.hit(0.0, y - ROW, w, ROW + 10.0, Action::Models);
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

pub fn requests(n: u32) -> String {
    match n {
        1 => "1 request".into(),
        n => format!("{n} requests"),
    }
}

/// NVIDIA is read through OpenCode, so that is what can be missing.
pub fn nvidia_status(s: &Status) -> &'static str {
    match s {
        Status::NotInstalled => "No OpenCode data",
        Status::Failed(_) => "Unreadable",
        s => status_text(s),
    }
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
fn rows(s: &Side, now: i64) -> Vec<Line> {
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
            other => status_text(other).into(),
        };
        v.push(("Allowance".into(), why, "—".into()));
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
    let a = s.agent;
    let split = |t: &Tokens| format!("{} · Cached {}", in_out(t), tokens(t.cache_read));
    if s.agent.known {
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
    let source =
        s.p.limits
            .iter()
            .max_by_key(|l| l.at)
            .map(|l| l.source.label())
            .unwrap_or_default();
    let at =
        s.p.limits
            .iter()
            .map(|l| l.at)
            .max()
            .map(|t| clock(t, now))
            .unwrap_or_else(|| "Never".into());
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
        if limits.is_empty() {
            format!("{name}: {}", status_text(&p.status))
        } else {
            format!(
                "{name} left{}: {}",
                as_of.unwrap_or_default(),
                limits.join(", ")
            )
        }
    };
    let n = &s.nvidia;
    let nvidia = match &n.status {
        Status::Ok => format!("{} tokens today", tokens(n.spans[0].tokens.total())),
        s => nvidia_status(s).into(),
    };
    // Windows cuts a tray text at 127 characters.
    format!(
        "{}\n{}\nNVIDIA: {nvidia}",
        one("Claude", &s.anthropic),
        one("ChatGPT", &s.openai)
    )
}

/// Unix ms at which some displayed text next changes by itself.
pub fn next_change(s: &Snapshot, now: i64) -> Option<i64> {
    [&s.anthropic, &s.openai]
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
        .chain(
            // How long NVIDIA asked to wait, shown in minutes.
            s.nvidia
                .models
                .iter()
                .filter_map(|m| m.wait_until.filter(|t| *t > now))
                .map(|t| {
                    let minutes = (t - now + 999) / 60_000;
                    (t + 1000 - minutes * 60_000).clamp(now + 1, t)
                }),
        )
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
