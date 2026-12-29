//! What the widget shows. Pure drawing from a snapshot: no window, no I/O.

use std::collections::BTreeMap;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::gfx::{Align, Canvas, Font, Pixels, Rgba, rgba};
use crate::model::*;
use crate::settings::{Show, Size};
use crate::time::{countdown, local};

const PAD: f32 = 18.0;
/// Width of a provider column, and the distance from one to the next.
const COLUMN: f32 = 160.0;
const STEP: f32 = 184.0;

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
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
    /// Bar and ring fill currently on screen, by limit. Differs from the snapshot mid-transition.
    pub fills: &'a BTreeMap<String, f32>,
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
        let (w, h) = card_size(self.snap, self.show, size, details, self.now);
        let t = &self.theme;
        c.card(w, h, t.tint, self.wallpaper.filter(|_| t.glass));
        c.card_edge(w, h, t.shadow, t.light, 1.0);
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
        for (i, s) in self.sides().iter().enumerate() {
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
            for (label, note, value) in rows(s, self.now) {
                c.text(&label, PAD, y + 13.0, 108.0, BODY, t.second, Align::Left);
                c.text(
                    &value,
                    PAD,
                    y + 13.0,
                    w - 2.0 * PAD,
                    STRONG,
                    t.text,
                    Align::Right,
                );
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
}

const ROW: f32 = 18.0;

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
fn rows(s: &Side, now: i64) -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = vec![];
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
        v.push(("Last attempt".into(), why.clone(), "Failed".into()));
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

/// Card size in DIPs.
pub fn card_size(s: &Snapshot, show: Show, size: Size, details: bool, now: i64) -> (f32, f32) {
    let [claude, chatgpt, codex] = shown(show).map(|on| on as u8 as f32);
    let n = claude + chatgpt + codex;
    let v = View {
        snap: s,
        show,
        now,
        theme: Theme::new(true, false, false),
        icons: &Icons::default(),
        wallpaper: None,
        fills: &BTreeMap::new(),
    };
    let sides = v.sides();
    if details {
        let lines: usize = sides.iter().map(|x| rows(x, now).len()).sum();
        let h = 12.0 + n * 26.0 + (n - 1.0) * 14.0 + lines as f32 * ROW + 14.0;
        return (380.0, h);
    }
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
        let size = |show, size| card_size(&Snapshot::default(), show, size, false, 0);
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
            (card_size(&s, show, Size::Large, false, 0).1 - 26.0 - 166.0 - 52.0 - 6.0) / lines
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
        let (icons, fills) = (Icons::default(), BTreeMap::new());
        let view = |snap| View {
            snap,
            show: ALL,
            now: 0,
            theme: Theme::new(true, false, false),
            icons: &icons,
            wallpaper: None,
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
}
