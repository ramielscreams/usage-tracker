//! The list that opens from a field in the details. A window of its own, because it can be larger
//! than the card and, unlike the widget, needs the keyboard while it is open. It exists only then.

use std::cell::RefCell;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::choice::{Choice, Pick};
use crate::engine::Which;
use crate::gfx::{Kit, MARGIN, Surface};
use crate::ui::{self, Item, LIST_INSET, LIST_ROW, List, Theme};

const CLASS: PCWSTR = w!("UsageWidgetList");
const WIDTH: f32 = 330.0;
/// Most entries in view, and how many a list needs before it starts with a search row.
const ROWS: usize = 9;
const SEARCH_FROM: usize = 13;

struct Popover {
    hwnd: HWND,
    surface: Surface,
    theme: Theme,
    scale: f32,
    which: Which,
    items: Vec<Item>,
    /// Entries that match `query`.
    found: Vec<usize>,
    query: String,
    searchable: bool,
    selected: Option<usize>,
    top: usize,
    rows: usize,
    wheel: i32,
    pointer: LPARAM,
    /// Gets the keyboard back.
    previous: HWND,
}

thread_local!(static OPEN: RefCell<Option<Popover>> = const { RefCell::new(None) });

fn with<R>(f: impl FnOnce(&mut Popover) -> R) -> Option<R> {
    OPEN.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn is_open() -> bool {
    with(|_| ()).is_some()
}

pub fn window() -> Option<HWND> {
    with(|p| p.hwnd)
}

/// `anchor`: the field, in screen pixels.
pub fn open(
    which: Which,
    efforts: bool,
    c: &Choice,
    kit: Kit,
    theme: Theme,
    scale: f32,
    anchor: RECT,
) {
    close();
    let items = ui::items(c, efforts);
    if items.is_empty() {
        return;
    }
    let searchable = items.len() >= SEARCH_FROM;
    unsafe {
        let px = |v: f32| (v * scale).round() as i32;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(
            MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST),
            &mut info,
        );
        let work = info.rcWork;
        // Below the field, or above it where there is more room.
        let gap = px(4.0);
        let (below, above) = (
            work.bottom - anchor.bottom - 2 * gap,
            anchor.top - work.top - 2 * gap,
        );
        let fixed = 2.0 * LIST_INSET + if searchable { LIST_ROW } else { 0.0 };
        let fits = |room: i32| ((room as f32 / scale - fixed) / LIST_ROW).max(1.0) as usize;
        let want = items.len().min(ROWS);
        let down = fits(below) >= want || below >= above;
        let rows = want.min(fits(if down { below } else { above }));
        let height = px(fixed + rows as f32 * LIST_ROW);
        let m = px(MARGIN);
        let (w, h) = (px(WIDTH + 2.0 * MARGIN), height + 2 * m);
        let x = (anchor.right - px(WIDTH))
            .min(work.right - px(WIDTH) - gap)
            .max(work.left + gap);
        let y = if down {
            anchor.bottom + gap
        } else {
            anchor.top - gap - height
        };
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: module.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class); // Fails harmlessly from the second time on.
        let previous = GetForegroundWindow();
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            w!("List"),
            WS_POPUP,
            x - m,
            y - m,
            w,
            h,
            None,
            None,
            Some(module.into()),
            None,
        ) else {
            return;
        };
        let mut p = Popover {
            hwnd,
            surface: Surface::with(kit),
            theme,
            scale,
            which,
            found: (0..items.len()).collect(),
            selected: items.iter().position(|i| i.on),
            items,
            query: String::new(),
            searchable,
            top: 0,
            rows,
            wheel: 0,
            pointer: LPARAM(-1),
            previous,
        };
        p.reveal();
        p.draw();
        OPEN.with(|o| *o.borrow_mut() = Some(p));
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn close() {
    // Taken out first: closing sends messages that come back here.
    let Some(p) = OPEN.with(|o| o.try_borrow_mut().ok()?.take()) else {
        return;
    };
    unsafe {
        let had_keyboard = GetForegroundWindow() == p.hwnd;
        let _ = DestroyWindow(p.hwnd);
        if had_keyboard && !p.previous.is_invalid() {
            let _ = SetForegroundWindow(p.previous);
        }
    }
    drop(p);
    crate::window::list_closed();
}

/// Entries whose name contains every word of `query`, in any order.
fn matches(items: &[Item], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    (0..items.len())
        .filter(|i| {
            let name = items[*i].name.to_lowercase();
            query.split_whitespace().all(|w| name.contains(w))
        })
        .collect()
}

impl Popover {
    fn draw(&mut self) {
        let shown: Vec<&Item> = (self.found.iter().skip(self.top).take(self.rows))
            .map(|i| &self.items[*i])
            .collect();
        let all = self.found.len();
        let search = self.searchable || !self.query.is_empty();
        let list = List {
            all: &self.items,
            items: &shown,
            selected: self.selected.and_then(|s| s.checked_sub(self.top)),
            search: search.then_some(self.query.as_str()),
            scroll: (all > self.rows)
                .then(|| (self.top as f32 / all as f32, self.rows as f32 / all as f32)),
        };
        let search_row = if search { LIST_ROW } else { 0.0 };
        let (w, h) = (
            WIDTH,
            2.0 * LIST_INSET + search_row + self.rows as f32 * LIST_ROW,
        );
        let theme = self.theme;
        let _ = (self.surface).draw(self.hwnd, w, h, self.scale, |c| list.draw(c, &theme, w, h));
        // Read out by screen readers.
        let text = match self.selected.and_then(|s| Some((s, self.found.get(s)?))) {
            Some((s, &i)) => {
                let i = &self.items[i];
                format!(
                    "{}{}{}, {} of {all}",
                    i.name,
                    if i.on { ", selected" } else { "" },
                    if i.enabled { "" } else { ", unavailable" },
                    s + 1
                )
            }
            None if all == 0 => format!("No match for {}", self.query),
            None => format!("{all} entries"),
        };
        let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(text)) };
    }

    /// Scroll so that the selected entry is in view.
    fn reveal(&mut self) {
        let last = self.found.len().saturating_sub(self.rows);
        if let Some(s) = self.selected {
            self.top = self.top.clamp((s + 1).saturating_sub(self.rows), s);
        }
        self.top = self.top.min(last);
    }

    fn step(&mut self, by: i32) {
        let last = self.found.len().saturating_sub(1) as i32;
        let from = self
            .selected
            .map_or(if by > 0 { -1 } else { last + 1 }, |s| s as i32);
        if !self.found.is_empty() {
            self.selected = Some(from.saturating_add(by).clamp(0, last) as usize);
        }
        self.reveal();
        self.draw();
    }

    fn search(&mut self) {
        self.found = matches(&self.items, &self.query);
        self.top = 0;
        self.selected = if self.query.is_empty() {
            self.items.iter().position(|i| i.on)
        } else {
            (!self.found.is_empty()).then_some(0)
        };
        self.reveal();
        self.draw();
    }

    fn scroll(&mut self, by: i32) {
        let last = self.found.len().saturating_sub(self.rows) as i32;
        let top = (self.top as i32 + by).clamp(0, last) as usize;
        if top != self.top {
            self.top = top;
            self.draw();
        }
    }

    /// The entry at a position in the window.
    fn at(&self, lp: LPARAM) -> Option<usize> {
        let dip = |v: isize| (v as u16 as i16) as f32 / self.scale - MARGIN;
        let (x, y) = (dip(lp.0), dip(lp.0 >> 16));
        let search = self.searchable || !self.query.is_empty();
        let y = y - LIST_INSET - if search { LIST_ROW } else { 0.0 };
        if y < 0.0 || !(0.0..WIDTH).contains(&x) {
            return None;
        }
        let row = (y / LIST_ROW) as usize;
        (row < self.rows && self.top + row < self.found.len()).then_some(self.top + row)
    }

    fn picked(&self, entry: Option<usize>) -> Option<(Which, Pick)> {
        let item = &self.items[*self.found.get(entry?)?];
        item.enabled.then(|| (self.which, item.pick.clone()))
    }
}

fn choose(entry: impl FnOnce(&Popover) -> Option<usize>) {
    if let Some((which, pick)) = with(|p| p.picked(entry(p))).flatten() {
        close();
        crate::window::choose(which, pick);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE if wp.0 & 0xFFFF == 0 => close(),
        WM_CLOSE => close(),
        WM_MOUSEMOVE => drop(with(|p| {
            // Also sent when the list scrolls or opens under a pointer that rests.
            let moved = p.pointer != lp && p.pointer != LPARAM(-1);
            p.pointer = lp;
            let at = p.at(lp);
            if moved && at.is_some() && at != p.selected {
                p.selected = at;
                p.draw();
            }
        })),
        WM_LBUTTONUP => choose(|p| p.at(lp)),
        WM_MOUSEWHEEL => drop(with(|p| {
            p.wheel += (wp.0 >> 16) as u16 as i16 as i32 * 3;
            let rows = p.wheel / 120;
            p.wheel -= rows * 120;
            p.scroll(-rows);
        })),
        WM_KEYDOWN => match VIRTUAL_KEY(wp.0 as u16) {
            VK_DOWN => drop(with(|p| p.step(1))),
            VK_UP => drop(with(|p| p.step(-1))),
            VK_NEXT => drop(with(|p| p.step(p.rows as i32))),
            VK_PRIOR => drop(with(|p| p.step(-(p.rows as i32)))),
            VK_HOME => drop(with(|p| p.step(i32::MIN / 2))),
            VK_END => drop(with(|p| p.step(i32::MAX / 2))),
            VK_RETURN => choose(|p| p.selected),
            VK_ESCAPE | VK_TAB => close(),
            _ => {}
        },
        WM_CHAR => match char::from_u32(wp.0 as u32) {
            // Space chooses, unless a search is being typed.
            Some(' ') if with(|p| p.query.is_empty()) == Some(true) => choose(|p| p.selected),
            Some('\u{8}') => drop(with(|p| {
                if p.query.pop().is_some() {
                    p.search();
                }
            })),
            Some(c) if !c.is_control() => drop(with(|p| {
                if p.query.len() < 40 {
                    p.query.push(c);
                    p.search();
                }
            })),
            _ => {}
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_words_in_any_order() {
        let items: Vec<Item> = ["Opus 5.6", "Opus 5.5", "Sonnet 5.6"]
            .map(|n| Item {
                name: n.into(),
                about: String::new(),
                on: false,
                enabled: true,
                pick: Pick::Defaults,
            })
            .into();
        assert_eq!(matches(&items, ""), [0, 1, 2]);
        assert_eq!(matches(&items, "5.6"), [0, 2]);
        assert_eq!(matches(&items, "5.6 OP"), [0]);
        assert!(matches(&items, "gpt").is_empty());
    }
}
