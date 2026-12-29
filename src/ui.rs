//! What the widget shows. Pure drawing from a snapshot: no window, no I/O.

use std::cell::RefCell;
use std::collections::BTreeMap;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::choice::{Choice, Effort, Model, Pick, State, effort_name};
use crate::engine::Which;
use crate::gfx::{Align, Canvas, Font, Pixels, RADIUS, Rgba, rgba};
use crate::model::*;
use crate::settings::{Show, Size};
use crate::time::{countdown, local};

const PAD: f32 = 18.0;
/// Width of a provider column, and the distance from one to the next.
const COLUMN: f32 = 160.0;
const STEP: f32 = 184.0;

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    high_contrast: bool,
    /// Whether the wallpaper shows through `tint`.
    pub glass: bool,
    tint: Rgba,
    text: Rgba,
    second: Rgba,
    third: Rgba,
    track: Rgba,
    line: Rgba,
    good: Rgba,
    warn: Rgba,
    bad: Rgba,
    accent: Rgba,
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
                high_contrast,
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
                high_contrast,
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
                shadow: 0.07,
                light: 0.75,
            }
        }
    }

    /// The chosen part of a control, and the text on it.
    fn thumb(&self) -> Rgba {
        match self {
            t if t.high_contrast => t.text,
            t if t.shadow > 0.1 => t.track, // Dark: the control's own lightening, twice.
            t => Rgba { a: 1.0, ..t.tint },
        }
    }
    fn on_thumb(&self) -> Rgba {
        if self.high_contrast {
            Rgba {
                a: 1.0,
                ..self.tint
            }
        } else {
            self.text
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
    pub codex: Option<Pixels>,
}

pub struct View<'a> {
    pub snap: &'a Snapshot,
    pub show: Show,
    pub now: i64,
    pub theme: Theme,
    pub icons: &'a Icons,
    /// Blurred wallpaper and where all of it lies relative to the card.
    pub wallpaper: Option<(&'a Pixels, D2D_RECT_F)>,
    /// Height there is for the card on this screen.
    pub room: f32,
    pub touch: &'a Touch,
    /// Bar and ring fill currently on screen, by limit. Differs from the snapshot mid-transition.
    pub fills: &'a BTreeMap<String, f32>,
}

/// Something in the details that can be clicked.
#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    /// The field that opens the list of models.
    Models(Which),
    /// The same for efforts, when they do not fit side by side.
    Efforts(Which),
    /// With the key of the model it is for.
    Effort(Which, String, String),
    Undo(Which),
    Defaults(Which),
    /// Open the app that keeps its own model selector.
    App(Which),
}

/// What the pointer is over, and where the last frame drew something to click.
#[derive(Default)]
pub struct Touch {
    pub over: Option<Hit>,
    /// The field whose list is open.
    pub open: Option<Hit>,
    pub hits: RefCell<Vec<(D2D_RECT_F, Hit)>>,
    /// Whether the Claude and ChatGPT apps can be opened.
    pub apps: [bool; 2],
}

impl Touch {
    pub fn at(&self, x: f32, y: f32) -> Option<(D2D_RECT_F, Hit)> {
        let inside = |r: &D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        self.hits.borrow().iter().find(|(r, _)| inside(r)).cloned()
    }
}

fn area(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

const BIG: Font = Font {
    size: 25.0,
    weight: 640,
};
const VALUE: Font = Font {
    size: 19.0,
    weight: 640,
};
const NAME: Font = Font {
    size: 13.0,
    weight: 620,
};
const BODY: Font = Font {
    size: 11.0,
    weight: 480,
};
const STRONG: Font = Font {
    size: 11.0,
    weight: 620,
};
const NOTE: Font = Font {
    size: 10.5,
    weight: 460,
};

/// Key of a limit in `View::fills`.
fn fill_key(source: &str, l: &Limit) -> String {
    format!("{source}/{}", l.kind.label())
}

/// Every gauge the snapshot calls for, with its target fill.
pub fn targets(s: &Snapshot, now: i64) -> BTreeMap<String, f32> {
    [("Anthropic", &s.anthropic), ("OpenAI", &s.openai)]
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
fn clock(ms: i64, now: i64) -> String {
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
    }
}

/// Why a section has no figure.
fn unreported(s: &Status) -> &'static str {
    match s {
        // An account that was read, and has nothing for this product.
        Status::Ok => "Not reported",
        s => status_text(s),
    }
}

/// The allowance closest to running out: the one that will stop work first.
fn tightest(limits: &[Limit], now: i64) -> Option<&Limit> {
    limits
        .iter()
        .filter(|l| !matches!(l.kind, Kind::Scoped(_)) && l.remaining(now).is_some())
        .max_by(|a, b| a.used.total_cmp(&b.used))
        .or(limits.first())
}

/// One section of the widget. ChatGPT and Codex have the same `p`, which is read once for both.
struct Side<'a> {
    name: &'static str,
    source: &'static str,
    /// The program that reports the figures.
    tool: &'static str,
    p: &'a Provider,
    /// Those of `p` that apply to this product.
    limits: &'a [Limit],
    /// Local activity, where there is a program on this PC that records it.
    agent: Option<&'a Agent>,
    /// The other product drawing on the same limits.
    shared_with: Option<&'static str>,
    icon: Option<&'a Pixels>,
    /// Model and effort of new sessions, for tools that let other programs set them.
    choice: Option<(Which, &'a Choice)>,
    /// The app whose model can only be chosen in the app itself.
    app: Option<Which>,
}

impl Side<'_> {
    /// Nothing to control when the tool is missing or turned off.
    fn picker(&self) -> Option<(Which, &Choice)> {
        self.choice
            .filter(|_| !matches!(self.p.status, Status::NotInstalled | Status::Off))
    }

    fn picker_height(&self) -> f32 {
        let Some((_, c)) = self.picker() else {
            return 0.0;
        };
        let efforts = c.current().is_some_and(|m| !m.efforts.is_empty());
        FIELD + 4.0 + if efforts { FIELD + 6.0 } else { 0.0 } + 20.0
    }
}

impl<'a> View<'a> {
    fn sides(&self) -> Vec<Side<'a>> {
        let (s, i) = (self.snap, self.icons);
        let shared = s.openai.shares_with_chatgpt();
        // Extra limits are for Codex's models. They come last.
        let general = &s.openai.limits;
        let general = &general[..general.partition_point(|l| !matches!(l.kind, Kind::Scoped(_)))];
        let all = [
            Side {
                name: "Claude",
                source: "Anthropic",
                tool: "Claude Code",
                p: &s.anthropic,
                limits: &s.anthropic.limits,
                agent: Some(&s.claude_code),
                shared_with: None,
                icon: i.claude.as_ref(),
                choice: Some((Which::Claude, &s.claude_choice)),
                app: Some(Which::Claude),
            },
            Side {
                name: "ChatGPT",
                source: "OpenAI",
                tool: "Codex",
                p: &s.openai,
                limits: if shared { general } else { &[] },
                agent: None,
                shared_with: shared.then_some("Codex"),
                icon: i.openai.as_ref(),
                choice: None,
                app: Some(Which::Codex),
            },
            Side {
                name: "Codex",
                source: "OpenAI",
                tool: "Codex",
                p: &s.openai,
                limits: &s.openai.limits,
                agent: Some(&s.codex),
                shared_with: shared.then_some("ChatGPT"),
                icon: i.codex.as_ref(),
                choice: Some((Which::Codex, &s.codex_choice)),
                app: None,
            },
        ];
        let shown = shown(self.show);
        all.into_iter()
            .zip(shown)
            .filter_map(|(side, on)| on.then_some(side))
            .collect()
    }

    fn fill(&self, side: &Side, l: &Limit) -> f32 {
        let target = l.remaining(self.now).unwrap_or(0.0) / 100.0;
        self.fills
            .get(&fill_key(side.source, l))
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

    pub fn draw(&self, c: &Canvas, size: Size, details: bool) {
        let (w, h) = self.size(size, details);
        self.touch.hits.borrow_mut().clear();
        let t = &self.theme;
        c.card(w, h, t.tint, self.wallpaper.filter(|_| t.glass));
        c.card_edge(w, h, RADIUS, t.shadow, t.light);
        match (details, size) {
            (true, _) => self.details(c, w),
            (_, Size::Small) => self.small(c),
            (_, Size::Medium) => self.columns(c, false),
            (_, Size::Large) => self.large(c, w, h),
        }
    }

    fn icon(&self, c: &Canvas, side: &Side, x: f32, y: f32, size: f32) {
        match side.icon {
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
                    &side.name[..1],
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

    fn ring(
        &self,
        c: &Canvas,
        side: &Side,
        l: Option<&Limit>,
        cx: f32,
        cy: f32,
        r: f32,
        width: f32,
    ) {
        c.arc(cx, cy, r, width, 1.0, self.theme.track);
        if let Some(l) = l {
            let f = self.fill(side, l);
            if f > 0.0 {
                c.arc(cx, cy, r, width, f, self.theme.level(side.p, l, self.now));
            }
        }
        let i = r * 0.98;
        self.icon(c, side, cx - i / 2.0, cy - i / 2.0, i);
    }

    fn bar(&self, c: &Canvas, side: &Side, l: &Limit, x: f32, y: f32, w: f32) {
        const H: f32 = 5.0;
        c.pill(x, y, w, H, self.theme.track);
        let f = self.fill(side, l);
        if f > 0.0 {
            c.pill(
                x,
                y,
                (w * f).max(H),
                H,
                self.theme.level(side.p, l, self.now),
            );
        }
    }

    fn small(&self, c: &Canvas) {
        let t = &self.theme;
        for (i, s) in self.sides().iter().enumerate() {
            let (x, w) = (PAD - 6.0 + i as f32 * 80.0, 76.0);
            let cx = x + w / 2.0;
            let l = tightest(s.limits, self.now);
            self.ring(c, s, l, cx, 50.0, 29.0, 6.5);
            match l {
                Some(l) => {
                    c.text(
                        &percent(Some(l), self.now),
                        x,
                        109.0,
                        w,
                        VALUE,
                        self.ink(s, l),
                        Align::Center,
                    );
                    c.text(&l.kind.label(), x, 126.0, w, BODY, t.second, Align::Center);
                    c.text(
                        &until(s.p, l, self.now),
                        x,
                        151.0,
                        w,
                        NOTE,
                        t.third,
                        Align::Center,
                    );
                }
                None => {
                    c.text("—", x, 109.0, w, VALUE, t.second, Align::Center);
                    c.text(
                        unreported(&s.p.status),
                        x,
                        126.0,
                        w,
                        NOTE,
                        t.third,
                        Align::Center,
                    );
                }
            }
        }
    }

    /// The provider columns shared by medium and large. Returns nothing drawn below y = 164.
    fn columns(&self, c: &Canvas, timestamps: bool) {
        let t = &self.theme;
        for (i, s) in self.sides().iter().enumerate() {
            let w = COLUMN;
            let x = PAD + i as f32 * STEP;
            let main = s.limits.iter().find(|l| !matches!(l.kind, Kind::Scoped(_)));
            let long = s.limits.iter().find(|l| {
                !matches!(l.kind, Kind::Scoped(_)) && Some(&l.kind) != main.map(|m| &m.kind)
            });

            c.text(s.name, x, 29.0, 90.0, NAME, t.text, Align::Left);
            let working = s.agent.map_or(0, |a| a.working);
            if working > 0 {
                let label = if working == 1 {
                    "Working".into()
                } else {
                    format!("{working} working")
                };
                let tw = c.width(&label, NOTE);
                c.text(&label, x, 29.0, w, NOTE, t.second, Align::Right);
                c.pill(x + w - tw - 10.0, 22.5, 6.0, 6.0, t.accent);
            }

            self.ring(c, s, main, x + 28.0, 71.0, 25.0, 6.0);
            let (tx, tw) = (x + 68.0, w - 68.0);
            match main {
                Some(l) => {
                    c.text(
                        &percent(Some(l), self.now),
                        tx,
                        71.0,
                        tw,
                        BIG,
                        self.ink(s, l),
                        Align::Left,
                    );
                    c.text(&l.kind.label(), tx, 87.0, tw, BODY, t.second, Align::Left);
                    let note = if timestamps {
                        until_clock(s.p, l, self.now)
                    } else {
                        until(s.p, l, self.now)
                    };
                    c.text(&note, tx, 101.0, tw + 6.0, NOTE, t.third, Align::Left);
                }
                None => {
                    c.text("—", tx, 71.0, tw, BIG, t.second, Align::Left);
                    c.text(
                        unreported(&s.p.status),
                        tx,
                        87.0,
                        tw,
                        NOTE,
                        t.third,
                        Align::Left,
                    );
                }
            }

            if let Some(l) = long {
                c.text(&l.kind.label(), x, 127.0, w, BODY, t.second, Align::Left);
                c.text(
                    &percent(Some(l), self.now),
                    x,
                    127.0,
                    w,
                    STRONG,
                    self.ink(s, l),
                    Align::Right,
                );
                self.bar(c, s, l, x, 134.0, w);
                let note = if timestamps {
                    until_clock(s.p, l, self.now)
                } else {
                    until(s.p, l, self.now)
                };
                c.text(&note, x, 154.0, w, NOTE, t.third, Align::Left);
            }
        }
    }

    fn large(&self, c: &Canvas, w: f32, h: f32) {
        let t = &self.theme;
        self.columns(c, true);
        let mut y = 166.0;
        let sides = self.sides();
        if let Some(rows) = scoped_rows(&sides) {
            for (i, s) in sides.iter().enumerate() {
                let x = PAD + i as f32 * STEP;
                for (j, l) in s
                    .limits
                    .iter()
                    .filter(|l| matches!(l.kind, Kind::Scoped(_)))
                    .take(rows)
                    .enumerate()
                {
                    let yy = y + j as f32 * 24.0;
                    c.text(
                        &l.kind.label(),
                        x,
                        yy + 8.0,
                        120.0,
                        BODY,
                        t.second,
                        Align::Left,
                    );
                    c.text(
                        &percent(Some(l), self.now),
                        x,
                        yy + 8.0,
                        COLUMN,
                        STRONG,
                        self.ink(s, l),
                        Align::Right,
                    );
                    self.bar(c, s, l, x, yy + 14.0, COLUMN);
                }
            }
            y += rows as f32 * 24.0 + 4.0;
        }
        c.rect(PAD, y, w - 2.0 * PAD, 1.0, t.line);

        let s = self.snap;
        // The split describes the weekly window, so it is only as good as that figure.
        let weekly_live = s.anthropic.limits.iter().any(|l| {
            l.kind == Kind::Weekly && s.anthropic.freshness(l, self.now) == Freshness::Live
        });
        let share = |code: bool| -> Option<f32> {
            weekly_live.then_some(())?;
            let mut it = s
                .anthropic
                .split
                .iter()
                .filter(|(n, _)| (n == "Claude Code") == code)
                .peekable();
            it.peek()?;
            Some(it.map(|(_, v)| v).sum())
        };
        let weekly = |v: Option<f32>| v.map(|v| format!("{v:.0}% of weekly")).unwrap_or_default();
        let agent = |a: &Agent| -> (String, String) {
            if !a.known {
                return ("No session records found".into(), String::new());
            }
            let mut left = if a.session.total() > 0 {
                format!("This session {}", tokens(a.session.total()))
            } else {
                "No session today".into()
            };
            if let Some(x) = a.context {
                left += &match x.window {
                    Some(w) => format!(" · Context {:.0}%", x.tokens as f64 * 100.0 / w as f64),
                    None => format!(" · Context {}", tokens(x.tokens)),
                };
            }
            (left, format!("{} today", tokens(a.today.total())))
        };
        let (cc, cc_day) = agent(&s.claude_code);
        let (cx, cx_day) = agent(&s.codex);
        let account = match &s.openai.account_day {
            Some((d, n)) => (format!("Account tokens, {}", short_date(d)), tokens(*n)),
            None => ("Account tokens".into(), "Unavailable".into()),
        };
        let model = |a: &Agent| a.model.clone().unwrap_or_default();
        let [claude, chatgpt, codex] = shown(self.show);
        let rows = [
            claude.then(|| {
                (
                    "Claude Code",
                    model(&s.claude_code),
                    weekly(share(true)),
                    cc,
                    cc_day,
                )
            }),
            claude.then(|| {
                (
                    "Claude",
                    String::new(),
                    weekly(share(false)),
                    "Chats, Cowork and other apps".into(),
                    String::new(),
                )
            }),
            chatgpt.then(|| {
                (
                    "ChatGPT",
                    String::new(),
                    String::new(),
                    account.0,
                    account.1,
                )
            }),
            codex.then(|| ("Codex", model(&s.codex), String::new(), cx, cx_day)),
        ];
        let step = (h - 26.0 - y - 6.0) / rows.iter().flatten().count() as f32;
        for (i, (name, model, right, note, note_right)) in rows.iter().flatten().enumerate() {
            let top = y + 6.0 + i as f32 * step;
            let (b1, b2) = (top + step / 2.0 - 2.5, top + step / 2.0 + 12.5);
            c.text(
                name,
                PAD,
                b1,
                200.0,
                Font {
                    size: 12.0,
                    weight: 620,
                },
                t.text,
                Align::Left,
            );
            let nx =
                PAD + c.width(
                    name,
                    Font {
                        size: 12.0,
                        weight: 620,
                    },
                ) + 6.0;
            c.text(model, nx, b1, 140.0, BODY, t.second, Align::Left);
            c.text(right, PAD, b1, w - 2.0 * PAD, STRONG, t.text, Align::Right);
            c.text(note, PAD, b2, 230.0, NOTE, t.third, Align::Left);
            c.text(
                note_right,
                PAD,
                b2,
                w - 2.0 * PAD,
                NOTE,
                t.second,
                Align::Right,
            );
        }
        c.text(
            &self.sync_text(),
            PAD,
            h - 13.0,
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
        match shown(self.show) {
            [true, false, false] => format!("Synced {a}"),
            [false, ..] => format!("Synced {b}"),
            _ if a == b => format!("Synced {a}"),
            _ => format!("Claude synced {a} · OpenAI {b}"),
        }
    }

    fn details(&self, c: &Canvas, w: f32) {
        let t = &self.theme;
        let mut y = 12.0;
        let sides = self.sides();
        let all = self.detail_rows(&sides);
        for (i, (s, rows)) in sides.iter().zip(all).enumerate() {
            if i > 0 {
                y += 8.0;
                c.rect(PAD, y, w - 2.0 * PAD, 1.0, t.line);
                y += 6.0;
            }
            self.icon(c, s, PAD, y + 4.0, 18.0);
            c.text(
                s.name,
                PAD + 26.0,
                y + 18.0,
                200.0,
                NAME,
                t.text,
                Align::Left,
            );
            c.text(
                s.p.plan.as_deref().unwrap_or(""),
                PAD,
                y + 18.0,
                w - 2.0 * PAD,
                BODY,
                t.second,
                Align::Right,
            );
            y += 26.0;
            if let Some((which, choice)) = s.picker() {
                self.picker(c, which, choice, y, w - 2.0 * PAD);
                y += s.picker_height();
            }
            for (label, note, value) in rows {
                if let Some(app) = s.app.filter(|_| value == OPEN) {
                    let tw = c.width(OPEN, STRONG);
                    let r = area(w - PAD - tw - 8.0, y - 2.0, tw + 16.0, ROW + 4.0);
                    self.link(c, OPEN, r, Hit::App(app));
                }
                c.text(&label, PAD, y + 13.0, 108.0, BODY, t.second, Align::Left);
                if value != OPEN {
                    c.text(
                        &value,
                        PAD,
                        y + 13.0,
                        w - 2.0 * PAD,
                        STRONG,
                        t.text,
                        Align::Right,
                    );
                }
                c.text(
                    &note,
                    PAD + 112.0,
                    y + 13.0,
                    // The value's own width at most, so long notes keep all the room there is.
                    w - 2.0 * PAD - 112.0 - 8.0 - 7.0 * value.chars().count() as f32,
                    NOTE,
                    t.third,
                    Align::Left,
                );
                y += ROW;
            }
        }
    }

    /// Text that does something when clicked.
    fn link(&self, c: &Canvas, text: &str, r: D2D_RECT_F, hit: Hit) {
        let t = &self.theme;
        if self.touch.over.as_ref() == Some(&hit) {
            c.round(r, 7.0, t.track, None);
        }
        let base = (r.top + r.bottom) / 2.0 + 4.0;
        c.text(
            text,
            r.left,
            base,
            r.right - r.left,
            STRONG,
            t.text,
            Align::Center,
        );
        self.touch.hits.borrow_mut().push((r, hit));
    }

    /// The model field, the efforts below it and one line on how the settings stand.
    fn picker(&self, c: &Canvas, which: Which, choice: &Choice, y: f32, w: f32) {
        let t = &self.theme;
        let model = choice.current();
        c.text("Model", PAD, y + 16.0, 108.0, BODY, t.second, Align::Left);
        let known = choice.saved.as_ref();
        let name = match (model, known.and_then(|s| s.model.as_ref())) {
            (Some(m), _) => model_title(choice, m),
            // Set to something the tool does not list.
            (None, Some(id)) => id.clone(),
            (None, None) if matches!(choice.state, State::Failed(_)) => "Unavailable".into(),
            (None, None) => "Checking".into(),
        };
        let ready = known.is_some() && !choice.models.is_empty();
        let field = area(PAD + 112.0, y, w - 112.0, FIELD);
        self.field(c, &name, field, ready.then_some(Hit::Models(which)));
        let mut y = y + FIELD + 4.0;

        let mut hint = None;
        if let Some(m) = model.filter(|m| !m.efforts.is_empty()) {
            y += 2.0;
            let now = choice.effort();
            let whole = area(PAD, y, w, FIELD);
            if let Some(xs) = segments(c, &m.efforts, w) {
                self.box_(c, whole);
                for (e, (x, sw)) in m.efforts.iter().zip(xs) {
                    let hit = Hit::Effort(which, m.key.clone(), e.id.clone());
                    let r = area(PAD + x, y, sw, FIELD);
                    let (on, over) = (now == Some(&e.id), self.touch.over.as_ref() == Some(&hit));
                    if on {
                        let thumb = area(r.left, y + 2.0, sw, FIELD - 4.0);
                        c.round(thumb, FIELD / 2.0 - 2.0, t.thumb(), None);
                    }
                    let ink = match () {
                        _ if on => t.on_thumb(),
                        _ if !e.savable => t.third,
                        _ if over => t.text,
                        _ => t.second,
                    };
                    let font = if on { STRONG } else { BODY };
                    let base = y + 16.0;
                    c.text(
                        &effort_name(&e.id),
                        r.left,
                        base,
                        sw,
                        font,
                        ink,
                        Align::Center,
                    );
                    if over {
                        hint = Some(e.about.as_str()).filter(|a| !a.is_empty());
                    }
                    self.touch.hits.borrow_mut().push((r, hit));
                }
            } else {
                c.text(
                    "Reasoning",
                    PAD,
                    y + 16.0,
                    108.0,
                    BODY,
                    t.second,
                    Align::Left,
                );
                let name = now.map_or("Default".into(), effort_name);
                let field = area(PAD + 112.0, y, w - 112.0, FIELD);
                self.field(c, &name, field, Some(Hit::Efforts(which)));
            }
            y += FIELD + 4.0;
        }

        // Undo right after a change, otherwise the way back to the tool's own defaults.
        let action = if choice.after(&Pick::Undo).is_some() {
            Some(("Undo", Hit::Undo(which)))
        } else if choice.customised() && choice.state != State::Pending {
            Some(("Restore defaults", Hit::Defaults(which)))
        } else {
            None
        };
        let mut room = w;
        if let Some((text, hit)) = action {
            let tw = c.width(text, STRONG);
            self.link(
                c,
                text,
                area(PAD + w - tw - 8.0, y - 2.0, tw + 16.0, FIELD),
                hit,
            );
            room -= tw + 16.0;
        }
        let (dot, text) = standing(which, choice);
        let mut x = PAD;
        if let (Some(level), None) = (dot, hint) {
            let color = [t.good, t.accent, t.warn, t.bad][level as usize];
            c.pill(x, y + 7.0, 6.0, 6.0, color);
            x += 10.0;
        }
        let text = hint.unwrap_or(&text);
        c.text(
            text,
            x,
            y + 13.5,
            room - (x - PAD),
            NOTE,
            t.second,
            Align::Left,
        );
    }

    /// The background of a control.
    fn box_(&self, c: &Canvas, r: D2D_RECT_F) {
        let t = &self.theme;
        if t.high_contrast {
            c.round(r, FIELD / 2.0, t.text, Some(1.0));
        } else {
            c.round(r, FIELD / 2.0, t.track, None);
        }
    }

    /// A field that opens a list. Without a hit it only shows its text.
    fn field(&self, c: &Canvas, text: &str, r: D2D_RECT_F, hit: Option<Hit>) {
        let t = &self.theme;
        self.box_(c, r);
        let ink = if hit.is_some() { t.text } else { t.second };
        if hit.is_some() && (self.touch.over == hit || self.touch.open == hit) {
            c.round(r, FIELD / 2.0, t.line, None);
        }
        let w = r.right - r.left;
        c.text(
            text,
            r.left + 10.0,
            r.top + 16.0,
            w - 34.0,
            STRONG,
            ink,
            Align::Left,
        );
        if let Some(hit) = hit {
            let (x, y) = (r.right - 20.0, r.top + 6.0);
            c.lines(
                &[(x + 3.0, y + 4.5), (x + 6.0, y + 7.5), (x + 9.0, y + 4.5)],
                1.5,
                t.second,
            );
            self.touch.hits.borrow_mut().push((r, hit));
        }
    }

    /// The rows of every section. On a screen too low for all of them only the limits stay.
    fn detail_rows(&self, sides: &[Side]) -> Vec<Vec<Row>> {
        let mut all: Vec<_> = sides.iter().map(|s| rows(s, self.now)).collect();
        for (s, rows) in sides.iter().zip(&mut all) {
            if let Some(app) = s.app {
                let (label, note) = match app {
                    Which::Claude => ("Claude app", "Model is chosen in the app"),
                    Which::Codex => ("Model", "Chosen in the ChatGPT app"),
                };
                let value = if self.touch.apps[app as usize] {
                    OPEN
                } else {
                    ""
                };
                let at = if s.choice.is_some() { rows.len() } else { 0 };
                rows.insert(at, (label.into(), note.into(), value.into()));
            }
        }
        if details_height(sides, &all) > self.room {
            for (s, rows) in sides.iter().zip(&mut all) {
                let keep = s.limits.len().max(1) + s.choice.is_none() as usize;
                let mut i = 0;
                rows.retain(|(label, ..)| {
                    i += 1;
                    i <= keep || label == FAILED
                });
            }
        }
        all
    }

    fn size(&self, size: Size, details: bool) -> (f32, f32) {
        if details {
            let sides = self.sides();
            return (380.0, details_height(&sides, &self.detail_rows(&sides)));
        }
        card_size(self.snap, self.show, size, self.now)
    }
}

/// Height of a field or a row of efforts.
const FIELD: f32 = 24.0;
const OPEN: &str = "Open";
const FAILED: &str = "Last attempt";
const ROW: f32 = 18.0;

/// (label, note, value)
type Row = (String, String, String);

fn details_height(sides: &[Side], rows: &[Vec<Row>]) -> f32 {
    let n = sides.len() as f32;
    let lines: usize = rows.iter().map(Vec::len).sum();
    let pickers: f32 = sides.iter().map(Side::picker_height).sum();
    12.0 + n * 26.0 + (n - 1.0) * 14.0 + lines as f32 * ROW + pickers + 14.0
}

/// The tool's default is named after the model it stands for at the moment.
fn model_title(c: &Choice, m: &Model) -> String {
    if m.value.is_some() {
        return m.name.clone();
    }
    let same = c
        .models
        .iter()
        .find(|o| o.value.is_some() && o.key == m.key);
    same.map_or("Default".into(), |o| format!("Default · {}", o.name))
}

/// Left edge and width of each effort in a control `w` wide, or `None` if they do not fit.
fn segments(c: &Canvas, efforts: &[Effort], w: f32) -> Option<Vec<(f32, f32)>> {
    // Measured bold throughout, so that choosing one moves nothing.
    let widths: Vec<f32> = (efforts.iter())
        .map(|e| c.width(&effort_name(&e.id), STRONG))
        .collect();
    spread(&widths, w)
}

fn spread(widths: &[f32], w: f32) -> Option<Vec<(f32, f32)>> {
    const INSET: f32 = 2.0;
    let (n, inner) = (widths.len() as f32, w - 2.0 * INSET);
    let widest = widths.iter().copied().fold(0.0, f32::max);
    let spare = (inner - widths.iter().sum::<f32>()) / n;
    let mut x = INSET;
    let mut place = |sw: f32| {
        x += sw;
        (x - sw, sw)
    };
    if widest + 12.0 <= inner / n {
        Some(widths.iter().map(|_| place(inner / n)).collect())
    } else if spare >= 10.0 {
        Some(widths.iter().map(|v| place(v + spare)).collect())
    } else {
        None
    }
}

/// How the settings stand: dot (good, pending, warning, bad) and text.
fn standing(which: Which, c: &Choice) -> (Option<u8>, String) {
    let scope = match which {
        Which::Claude => "new terminal sessions",
        Which::Codex => "new Codex threads",
    };
    match &c.state {
        _ if c.saved.is_none() && c.state == State::Ready => (None, "Reading the settings".into()),
        State::Ready => (None, format!("For {scope}, not running ones")),
        State::Pending => (Some(1), "Pending".into()),
        State::Saved => (Some(0), format!("Saved for {scope}")),
        State::Overridden(by) => (Some(2), format!("Overridden by {by}")),
        State::Failed(why) => (Some(3), why.clone()),
    }
}

/// The model controls in words, for screen readers.
pub fn choices(s: &Snapshot) -> String {
    [
        (Which::Claude, &s.claude_choice),
        (Which::Codex, &s.codex_choice),
    ]
    .into_iter()
    .filter_map(|(w, c)| {
        let effort = c
            .effort()
            .map(effort_name)
            .unwrap_or_else(|| "default".into());
        let name = if w == Which::Claude {
            "Claude Code"
        } else {
            "Codex"
        };
        Some(format!(
            "{name} model {}, reasoning {effort}. {}",
            model_title(c, c.current()?),
            standing(w, c).1
        ))
    })
    .collect::<Vec<_>>()
    .join(". ")
}

// The list that opens from a field ---------------------------------------------------------------

pub struct Item {
    pub name: String,
    pub about: String,
    /// The current choice.
    pub on: bool,
    pub enabled: bool,
    pub pick: Pick,
}

/// Models, or efforts of the current model, as entries of a list.
pub fn items(c: &Choice, efforts: bool) -> Vec<Item> {
    let Some(saved) = &c.saved else {
        return vec![];
    };
    if efforts {
        let now = c.effort();
        let all = (c.current()).map(|m| m.efforts.iter().map(|e| (m.key.clone(), e)));
        return (all.into_iter().flatten())
            .map(|(key, e)| Item {
                name: effort_name(&e.id),
                about: e.about.clone(),
                on: now == Some(&e.id),
                enabled: e.savable,
                pick: Pick::Effort(key, e.id.clone()),
            })
            .collect();
    }
    let current = c.current().map(|m| &m.value);
    (c.models.iter())
        .map(|m| Item {
            name: m.name.clone(),
            about: m.about.clone(),
            on: current == Some(&m.value) || (saved.model.is_some() && m.value == saved.model),
            enabled: true,
            pick: Pick::Model(m.value.clone()),
        })
        .collect()
}

pub struct List<'a> {
    /// Every entry, for a column width that stays while scrolling.
    pub all: &'a [Item],
    /// Entries in view, and the one the keyboard or pointer is on.
    pub items: &'a [&'a Item],
    pub selected: Option<usize>,
    /// The text searched for, when there is a search row.
    pub search: Option<&'a str>,
    /// Position and length of the scroll mark, as shares of the list, if not all fits.
    pub scroll: Option<(f32, f32)>,
}

pub const LIST_ROW: f32 = 24.0;
pub const LIST_INSET: f32 = 5.0;

impl List<'_> {
    pub fn draw(&self, c: &Canvas, t: &Theme, w: f32, h: f32) {
        let solid = Rgba { a: 1.0, ..t.tint };
        let whole = area(0.0, 0.0, w, h);
        c.round(whole, 12.0, solid, None);
        c.card_edge(w, h, 12.0, t.shadow, t.light);
        c.round(whole, 12.0, t.line, Some(1.0));
        let mut y = LIST_INSET;
        if let Some(q) = self.search {
            let (x, cy) = (LIST_INSET + 13.0, y + 11.0);
            c.arc(x, cy, 3.5, 1.4, 1.0, t.third);
            c.lines(&[(x + 2.8, cy + 2.8), (x + 5.0, cy + 5.0)], 1.4, t.third);
            let (text, ink) = if q.is_empty() {
                ("Search", t.third)
            } else {
                (q, t.text)
            };
            c.text(text, 30.0, y + 16.0, w - 44.0, BODY, ink, Align::Left);
            if !q.is_empty() {
                let end = 31.0 + c.width(q, BODY).min(w - 44.0);
                c.rect(end, y + 6.0, 1.0, 12.0, t.accent);
            }
            y += LIST_ROW;
            c.rect(LIST_INSET, y - 1.0, w - 2.0 * LIST_INSET, 1.0, t.line);
        }
        if self.items.is_empty() {
            c.text(
                "No match",
                30.0,
                y + 16.0,
                w - 44.0,
                BODY,
                t.second,
                Align::Left,
            );
        }
        let names = self.all.iter().map(|i| c.width(&i.name, STRONG));
        let x = 30.0 + names.fold(0.0, f32::max) + 12.0;
        for (i, item) in self.items.iter().enumerate() {
            let row = area(LIST_INSET, y, w - 2.0 * LIST_INSET, LIST_ROW);
            if self.selected == Some(i) {
                let outline = t.high_contrast.then_some(1.0);
                c.round(
                    row,
                    7.0,
                    if t.high_contrast { t.text } else { t.track },
                    outline,
                );
            }
            if item.on {
                let (x, y) = (LIST_INSET + 7.0, y + 6.0);
                let ink = if t.high_contrast { t.text } else { t.accent };
                c.lines(
                    &[(x + 10.0, y + 3.0), (x + 4.5, y + 8.5), (x + 2.0, y + 6.0)],
                    1.5,
                    ink,
                );
            }
            let font = if item.on { STRONG } else { BODY };
            let ink = if item.enabled { t.text } else { t.third };
            c.text(&item.name, 30.0, y + 16.0, w - 44.0, font, ink, Align::Left);
            c.text(
                &item.about,
                x,
                y + 16.0,
                w - 14.0 - x,
                NOTE,
                t.third,
                Align::Left,
            );
            y += LIST_ROW;
        }
        if let Some((at, len)) = self.scroll {
            let top = h - LIST_INSET - self.items.len() as f32 * LIST_ROW;
            let all = h - LIST_INSET - top;
            c.pill(w - 4.5, top + at * all, 2.5, (len * all).max(12.0), t.third);
        }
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
fn rows(s: &Side, now: i64) -> Vec<Row> {
    let mut v: Vec<Row> = vec![];
    for l in s.limits {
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
            Status::Ok => "Not reported for this plan".into(),
            other => status_text(other).into(),
        };
        v.push(("Allowance".into(), why, "—".into()));
    }
    let weekly = s
        .limits
        .iter()
        .any(|l| l.kind == Kind::Weekly && s.p.freshness(l, now) == Freshness::Live);
    for (name, pct) in s.p.split.iter().filter(|(_, p)| weekly && *p > 0.0) {
        v.push((
            name.clone(),
            "Share of weekly limit".into(),
            format!("{pct:.0}%"),
        ));
    }
    if let Some(other) = s.shared_with {
        v.push((
            "Shared limits".into(),
            format!("One allowance with {other}"),
            String::new(),
        ));
    }
    let split = |t: &Tokens| {
        format!(
            "In {} · Out {} · Cached {}",
            tokens(t.input + t.cache_write),
            tokens(t.output),
            tokens(t.cache_read)
        )
    };
    if let Some(a) = s.agent.filter(|a| a.known) {
        v.push((
            format!("{} today", s.tool),
            split(&a.today),
            tokens(a.today.total()),
        ));
    }
    // The newest session's own model, which its tool may have started it with.
    if let Some((a, m)) = s.agent.and_then(|a| Some((a, a.model.as_ref()?))) {
        v.push((
            if a.working > 0 {
                "Active session"
            } else {
                "Last session"
            }
            .into(),
            m.clone(),
            a.effort.as_deref().map(effort_name).unwrap_or_default(),
        ));
    }
    if let Some(a) = s.agent.filter(|a| a.session.total() > 0) {
        v.push((
            "This session".into(),
            split(&a.session),
            tokens(a.session.total()),
        ));
    }
    if let Some(x) = s.agent.and_then(|a| a.context) {
        let (note, value) = match x.window {
            Some(w) => (
                format!("{} of {} tokens", tokens(x.tokens), tokens(w)),
                format!("{:.0}%", x.tokens as f64 * 100.0 / w as f64),
            ),
            None => ("Window size not reported".into(), tokens(x.tokens)),
        };
        v.push(("Context".into(), note, value));
    }
    if let Some(cost) = s.agent.and_then(|a| a.cost_usd) {
        v.push((
            "Session cost".into(),
            "Estimate by Claude Code".into(),
            format!("${cost:.2}"),
        ));
    }
    if let Some((d, n)) = s.p.account_day.as_ref().filter(|_| s.agent.is_none()) {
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
        v.push((FAILED.into(), why.clone(), "Failed".into()));
    }
    let source = s
        .limits
        .iter()
        .max_by_key(|l| l.at)
        .map(|l| l.source.label())
        .unwrap_or_default();
    let at = s
        .limits
        .iter()
        .map(|l| l.at)
        .max()
        .map(|t| clock(t, now))
        .unwrap_or_else(|| "Never".into());
    v.push(("Updated".into(), source.into(), at));
    v
}

fn scoped_rows(sides: &[Side]) -> Option<usize> {
    let n = |s: &Side| {
        s.limits
            .iter()
            .filter(|l| matches!(l.kind, Kind::Scoped(_)))
            .count()
            .min(2)
    };
    sides.iter().map(n).max().filter(|n| *n > 0)
}

/// Claude, ChatGPT, Codex. An empty widget could not be found again, so with everything turned off
/// all three stay, marked as off.
fn shown(s: Show) -> [bool; 3] {
    match [s.claude, s.chatgpt, s.codex] {
        [false, false, false] => [true; 3],
        some => some,
    }
}

/// Whose allowance the OpenAI figures are, of what is shown.
pub fn openai_name(s: &Snapshot, show: Show) -> Option<&'static str> {
    let [_, chatgpt, codex] = shown(show);
    match (chatgpt && s.openai.shares_with_chatgpt(), codex) {
        (true, true) => Some("ChatGPT and Codex"),
        (true, false) => Some("ChatGPT"),
        (false, true) => Some("Codex"),
        (false, false) => None,
    }
}

/// Size of the card with the details open, in DIPs.
pub fn details_size(s: &Snapshot, show: Show, now: i64, room: f32, touch: &Touch) -> (f32, f32) {
    let v = View {
        snap: s,
        show,
        now,
        theme: Theme::new(true, false, false),
        icons: &Icons::default(),
        wallpaper: None,
        room,
        touch,
        fills: &BTreeMap::new(),
    };
    v.size(Size::Medium, true)
}

/// Card size in DIPs, without details.
pub fn card_size(s: &Snapshot, show: Show, size: Size, now: i64) -> (f32, f32) {
    let [claude, chatgpt, codex] = shown(show).map(|on| on as u8 as f32);
    let n = claude + chatgpt + codex;
    let v = View {
        snap: s,
        show,
        now,
        theme: Theme::new(true, false, false),
        icons: &Icons::default(),
        wallpaper: None,
        room: 0.0,
        touch: &Touch::default(),
        fills: &BTreeMap::new(),
    };
    let sides = v.sides();
    let w = 2.0 * PAD + COLUMN + (n - 1.0) * STEP;
    match size {
        Size::Small => (20.0 + n * 80.0, 180.0),
        Size::Medium => (w, 172.0),
        Size::Large => {
            // Claude has two of the four lines below the columns, which need the width of two.
            let lines = 2.0 * claude + chatgpt + codex;
            // Bars for extra limits take their room from four lines, or their share of it from fewer.
            let bars = scoped_rows(&sides).map_or(0.0, |r| r as f32 * 24.0 + 4.0);
            (
                w.max(380.0),
                198.0 + 45.5 * lines + bars * (1.0 - lines / 4.0),
            )
        }
    }
}

/// One line per allowance for the tray, which has room for 127 characters, and for screen readers.
pub fn summary(s: &Snapshot, show: Show, now: i64) -> String {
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
    let [claude, chatgpt, _] = shown(show);
    [
        claude.then(|| one("Claude", &s.anthropic)),
        openai_name(s, show).map(|n| one(n, &s.openai)),
        (chatgpt && !s.openai.shares_with_chatgpt())
            .then(|| format!("ChatGPT: {}", unreported(&s.openai.status))),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n")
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
        assert_eq!(tightest(&p.limits, 0).unwrap().kind, Kind::Weekly);
    }

    const ALL: Show = Show {
        claude: true,
        chatgpt: true,
        codex: true,
    };

    #[test]
    fn a_third_section_widens_the_card_and_nothing_else() {
        let size = |show, size| card_size(&Snapshot::default(), show, size, 0);
        // What version 1.0.1 drew for two.
        let two = Show {
            codex: false,
            ..ALL
        };
        assert_eq!(size(two, Size::Small), (180.0, 180.0));
        assert_eq!(size(two, Size::Medium), (380.0, 172.0));
        assert_eq!(size(ALL, Size::Small), (260.0, 180.0));
        assert_eq!(size(ALL, Size::Medium), (564.0, 172.0));
        assert_eq!(size(ALL, Size::Large), (564.0, 380.0));
        let none = Show {
            claude: false,
            chatgpt: false,
            codex: false,
        };
        assert_eq!(size(none, Size::Medium), size(ALL, Size::Medium));

        // The lines of the large view stay as far apart as with all sections, extra bars or not.
        let extra = Limit {
            kind: Kind::Scoped("Spark".into()),
            ..lim(4.0, None, 0)
        };
        let mut s = Snapshot::default();
        s.openai.limits = vec![lim(1.0, None, 0), extra.clone(), extra];
        let gap = |show, lines: f32| {
            (card_size(&s, show, Size::Large, 0).1 - 26.0 - 166.0 - 52.0 - 6.0) / lines
        };
        let codex = Show {
            codex: true,
            ..none
        };
        assert_eq!((gap(ALL, 4.0), gap(codex, 1.0)), (32.5, 32.5));
    }

    #[test]
    fn chatgpt_and_codex_share_limits_but_not_activity() {
        let mut s = Snapshot::default();
        s.openai.limits = vec![lim(16.0, None, 0)];
        s.openai.plan = Some("Plus".into());
        s.openai.status = Status::Ok;
        s.openai.account_day = Some(("2026-12-28".into(), 5));
        s.codex.known = true;
        s.codex.session.input = 7;
        let (icons, fills, touch) = (Icons::default(), BTreeMap::new(), Touch::default());
        let view = |snap| View {
            snap,
            show: ALL,
            now: 0,
            theme: Theme::new(true, false, false),
            icons: &icons,
            wallpaper: None,
            room: 2000.0,
            touch: &touch,
            fills: &fills,
        };
        let v = view(&s);
        let sides = v.sides();
        assert_eq!(
            sides.iter().map(|s| s.name).collect::<Vec<_>>(),
            ["Claude", "ChatGPT", "Codex"]
        );
        let labels = |i: usize| -> Vec<_> { rows(&sides[i], 0).into_iter().map(|r| r.0).collect() };
        let (chat, codex) = (labels(1), labels(2));
        assert_eq!(rows(&sides[1], 0)[0], rows(&sides[2], 0)[0], "same figure");
        assert!(chat.contains(&"Shared limits".into()) && codex.contains(&"Shared limits".into()));
        assert!(
            chat.contains(&"Account tokens".into()) && !codex.contains(&"Account tokens".into())
        );
        for once in ["Codex today", "This session"] {
            assert!(
                !chat.contains(&once.into()) && codex.contains(&once.into()),
                "{once}"
            );
        }
        let mut spark = s.clone();
        spark.openai.limits.push(Limit {
            kind: Kind::Scoped("Spark".into()),
            ..lim(4.0, None, 0)
        });
        let v = view(&spark);
        assert_eq!(
            (v.sides()[1].limits.len(), v.sides()[2].limits.len()),
            (1, 2)
        );
        assert_eq!(targets(&s, 0).len(), 1, "one gauge value, drawn twice");
        assert_eq!(summary(&s, ALL, 0).lines().count(), 2);

        // On a plan that does not share, the figure is Codex's alone.
        let mut free = s.clone();
        free.openai.plan = Some("Free".into());
        let v = view(&free);
        assert!(v.sides()[1].limits.is_empty() && v.sides()[2].limits.len() == 1);
        assert_eq!(rows(&v.sides()[1], 0)[0].1, "Not reported for this plan");
        assert_eq!(openai_name(&free, ALL), Some("Codex"));
        assert!(summary(&free, ALL, 0).ends_with("ChatGPT: Not reported"));
    }

    #[test]
    fn the_longest_summary_fits_the_tray() {
        let mut s = Snapshot::default();
        let now = 3 * 86_400_000;
        let weekly = Limit {
            kind: Kind::Weekly,
            ..lim(0.0, None, 1)
        };
        s.anthropic.limits = vec![lim(0.0, None, 1), weekly];
        s.openai.limits = s.anthropic.limits.clone();
        s.openai.plan = Some("Plus".into());
        let text = summary(&s, ALL, now);
        assert!(text.contains("ChatGPT and Codex left as of"), "{text}");
        assert!(text.encode_utf16().count() <= 127, "{}", text.len());
    }

    #[test]
    fn efforts_sit_side_by_side_only_when_they_fit() {
        // Low, Medium, High, Extra High, Max, Ultra, Persistent as measured, and one more.
        let seven = [24.0, 47.0, 26.0, 55.0, 23.0, 28.0, 54.0];
        let x = spread(&seven, 344.0).unwrap();
        assert_eq!(x.len(), 7);
        for (w, (_, sw)) in seven.iter().zip(&x) {
            assert!(sw - w >= 10.0);
        }
        let (at, last) = x[6];
        assert!((at + last - 342.0).abs() < 0.1, "to the edge");
        let four = spread(&seven[..4], 344.0).unwrap();
        assert!(four.iter().all(|s| s.1 == 85.0), "equal when there is room");
        assert!(spread(&[seven.as_slice(), &[60.0]].concat(), 344.0).is_none());
    }

    #[test]
    fn a_low_screen_keeps_the_limits_and_the_controls() {
        let mut s = Snapshot::default();
        s.anthropic.limits = vec![lim(10.0, None, 0)];
        s.claude_code.known = true;
        s.claude_choice = crate::choice::tests::choice();
        let touch = Touch::default();
        let height = |room| details_size(&s, ALL, 0, room, &touch).1;
        let (all, low) = (height(2000.0), height(300.0));
        assert!(low < all, "{low} {all}");
        // Without the controls, for a tool that is not there.
        let mut gone = s.clone();
        gone.anthropic.status = Status::NotInstalled;
        let less = details_size(&gone, ALL, 0, 2000.0, &touch).1;
        assert_eq!(all - less, 2.0 * FIELD + 30.0);
    }

    #[test]
    fn the_list_marks_the_choice_and_what_cannot_be_saved() {
        let mut c = crate::choice::tests::choice();
        let on = |c: &Choice| -> Vec<bool> { items(c, false).iter().map(|i| i.on).collect() };
        assert_eq!(on(&c), [true, false, false, false], "the default itself");
        c.saved.as_mut().unwrap().model = Some("big".into());
        assert_eq!(on(&c), [false, true, false, false]);
        let efforts: Vec<bool> = items(&c, true).iter().map(|i| i.enabled).collect();
        assert_eq!(efforts, [true, true, false]);
        c.saved = None;
        assert!(items(&c, false).is_empty());
    }
}
