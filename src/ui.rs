//! What the widget shows. Pure drawing from a snapshot: no window, no I/O.

use std::collections::BTreeMap;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::gfx::{Align, Canvas, Font, Pixels, Rgba, rgba};
use crate::model::*;
use crate::settings::Size;
use crate::time::{countdown, local};

const PAD: f32 = 18.0;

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

    pub fn draw(&self, c: &Canvas, size: Size, details: bool) {
        let (w, h) = card_size(self.snap, size, details, self.now);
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
            let l = tightest(s.p, self.now);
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
                        status_text(&s.p.status),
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

    /// The two provider columns shared by medium and large. Returns nothing drawn below y = 164.
    fn columns(&self, c: &Canvas, timestamps: bool) {
        let t = &self.theme;
        for (i, s) in self.sides().iter().enumerate() {
            let w = 160.0;
            let x = PAD + i as f32 * (380.0 - 2.0 * PAD - w);
            let main =
                s.p.limits
                    .iter()
                    .find(|l| !matches!(l.kind, Kind::Scoped(_)));
            let long = s.p.limits.iter().find(|l| {
                !matches!(l.kind, Kind::Scoped(_)) && Some(&l.kind) != main.map(|m| &m.kind)
            });

            c.text(s.name, x, 29.0, 90.0, NAME, t.text, Align::Left);
            if s.agent.working > 0 {
                let label = if s.agent.working == 1 {
                    "Working".into()
                } else {
                    format!("{} working", s.agent.working)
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
                        status_text(&s.p.status),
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
        if let Some(rows) = scoped_rows(self.snap) {
            for (i, s) in self.sides().iter().enumerate() {
                let x = PAD + i as f32 * (w - 2.0 * PAD - 160.0);
                for (j, l) in
                    s.p.limits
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
                        160.0,
                        STRONG,
                        self.ink(s, l),
                        Align::Right,
                    );
                    self.bar(c, s, l, x, yy + 14.0, 160.0);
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
        let rows = [
            (
                "Claude Code",
                model(&s.claude_code),
                weekly(share(true)),
                cc,
                cc_day,
            ),
            (
                "Claude",
                String::new(),
                weekly(share(false)),
                "Chats, Cowork and other apps".into(),
                String::new(),
            ),
            ("Codex", model(&s.codex), String::new(), cx, cx_day),
            (
                "ChatGPT",
                String::new(),
                String::new(),
                account.0,
                account.1,
            ),
        ];
        let step = (h - 26.0 - y - 6.0) / 4.0;
        for (i, (name, model, right, note, note_right)) in rows.iter().enumerate() {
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
        if a == b {
            format!("Synced {a}")
        } else {
            format!("Claude synced {a} · ChatGPT {b}")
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
    let split = |t: &Tokens| {
        format!(
            "In {} · Out {} · Cached {}",
            tokens(t.input + t.cache_write),
            tokens(t.output),
            tokens(t.cache_read)
        )
    };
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

fn scoped_rows(s: &Snapshot) -> Option<usize> {
    let n = |p: &Provider| {
        p.limits
            .iter()
            .filter(|l| matches!(l.kind, Kind::Scoped(_)))
            .count()
            .min(2)
    };
    Some(n(&s.anthropic).max(n(&s.openai))).filter(|n| *n > 0)
}

/// Card size in DIPs.
pub fn card_size(s: &Snapshot, size: Size, details: bool, now: i64) -> (f32, f32) {
    if details {
        let v = View {
            snap: s,
            now,
            theme: Theme::new(true, false, false),
            icons: &Icons::default(),
            wallpaper: None,
            fills: &BTreeMap::new(),
        };
        let n: usize = v.sides().iter().map(|x| rows(x, now).len()).sum();
        return (380.0, 12.0 + 2.0 * 26.0 + 14.0 + n as f32 * ROW + 14.0);
    }
    match size {
        Size::Small => (180.0, 180.0),
        Size::Medium => (380.0, 172.0),
        Size::Large => (380.0, 380.0),
    }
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
    format!(
        "{}\n{}",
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
