//! The widget window, tray icon, menu and system events.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Foundation::TypedEventHandler;
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::backdrop::Backdrop;
use crate::choice::{Pick, State};
use crate::engine::{self, Handle, Msg, Which};
use crate::gfx::{MARGIN, Surface};
use crate::model::{Provider, Snapshot, Status};
use crate::settings::{Appearance, Settings, Size};
use crate::time::now_ms;
use crate::ui::{self, Hit, Icons, Theme, Touch, View};
use crate::{alerts, integration, popover, startup};

pub const CLASS: PCWSTR = w!("UsageWidgetWindow");
const TITLE: PCWSTR = w!("Usage Widget");

const WM_UPDATE: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
pub const WM_SHOW: u32 = WM_APP + 3;
const WM_NETWORK: u32 = WM_APP + 4;
const WM_THEME: u32 = WM_APP + 5;

/// NIN_SELECT | NINF_KEY, a macro the bindings leave out.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
/// In a part of the bindings that nothing else here needs.
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Outside the state, so that the message is recognised while the state is in use.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

const TIMER_TEXT: usize = 1;
const TIMER_ANIMATE: usize = 2;
const TIMER_STACK: usize = 3;
const TIMER_SETTLE: usize = 4;
const TRANSITION_MS: i64 = 320;
/// Snap distance and the gap kept to the screen edge, in DIPs.
const SNAP: f32 = 18.0;
const EDGE: f32 = 12.0;

struct Drag {
    /// Cursor and window position when the button went down.
    cursor: POINT,
    window: (i32, i32),
    moved: bool,
}

struct App {
    hwnd: HWND,
    surface: Surface,
    wallpaper: Option<Backdrop>,
    icons: Icons,
    settings: Settings,
    engine: Handle,
    snap: Snapshot,
    details: bool,
    touch: Touch,
    /// Height for the card on its screen, in DIPs.
    room: f32,
    /// The list that this press of the button closed.
    closed: Option<Hit>,
    hidden: bool,
    dpi: u32,
    drag: Option<Drag>,
    fills: BTreeMap<String, f32>,
    /// Fill values at the start of a transition, and when it started.
    from: Option<(BTreeMap<String, f32>, i64)>,
    ui_settings: Option<UISettings>,
    display_off: bool,
    locked: bool,
    online: bool,
    /// A check of the stacking order is due.
    restacking: bool,
    tray_icon: HICON,
}

// The window procedure can be entered again while a menu or message box runs, so state is reached
// through short borrows only and never held across a call that pumps messages.
thread_local!(static APP: std::cell::RefCell<Option<App>> = const { std::cell::RefCell::new(None) });

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn run() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        let settings = Settings::load();
        // Later, Windows allows this only to a program that may take the foreground.
        let on_top = if settings.topmost {
            WS_EX_TOPMOST
        } else {
            WINDOW_EX_STYLE(0)
        };
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | on_top,
            CLASS,
            TITLE,
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(instance),
            None,
        )?;
        let surface = Surface::new()?;
        // Last verified values, drawn as stale until a provider answers.
        let restore = |on: bool, p: &Option<Provider>| match (on, p) {
            (false, _) => Provider {
                status: Status::Off,
                ..Default::default()
            },
            (_, Some(p)) => Provider {
                status: Status::Starting,
                unverified_since: Some(now_ms()),
                ..p.clone()
            },
            _ => Provider::default(),
        };
        let snap = Snapshot {
            anthropic: restore(settings.claude, &settings.last_anthropic),
            openai: restore(settings.show().openai(), &settings.last_openai),
            ..Default::default()
        };
        let target = hwnd.0 as usize;
        let engine = engine::start(
            snap.clone(),
            settings.claude,
            settings.show().openai(),
            settings.codex_efforts.clone(),
            move || {
                let _ = PostMessageW(Some(HWND(target as _)), WM_UPDATE, WPARAM(0), LPARAM(0));
            },
        );
        let fills = ui::targets(&snap, now_ms());
        let mut app = App {
            hwnd,
            surface,
            wallpaper: None,
            icons: crate::icons::load(),
            settings,
            engine,
            snap,
            details: false,
            touch: Touch::default(),
            room: 0.0,
            closed: None,
            hidden: false,
            dpi: 96,
            drag: None,
            fills,
            from: None,
            ui_settings: UISettings::new().ok(),
            display_off: false,
            locked: false,
            online: true,
            restacking: false,
            tray_icon: HICON::default(),
        };
        app.place();
        app.draw();
        app.apply_styles();
        app.add_tray();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        app.restack();
        let watch = app.ui_settings.clone();
        APP.with(|a| *a.borrow_mut() = Some(app));

        // System events. Each is optional: without it the widget still refreshes on its timer.
        if let Some(u) = &watch {
            let post = move || {
                let _ = PostMessageW(Some(HWND(target as _)), WM_THEME, WPARAM(0), LPARAM(0));
                Ok(())
            };
            let _ = u.ColorValuesChanged(&TypedEventHandler::new(move |_, _| post()));
            let _ = u.AdvancedEffectsEnabledChanged(&TypedEventHandler::new(move |_, _| post()));
        }
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let _ = RegisterPowerSettingNotification(
            HANDLE(hwnd.0),
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );
        let mut net = HANDLE::default();
        let _ =
            NotifyNetworkConnectivityHintChange(Some(network_changed), Some(hwnd.0), 0, &mut net);
        // Show Desktop minimises windows, and changes focus only when a program had it. A shell can
        // open, close or move its desktop without either, which only the object events report.
        for (first, last) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_REORDER), // Show, hide and order.
        ] {
            SetWinEventHook(
                first,
                last,
                None,
                Some(windows_changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
        }

        // The desktop and the taskbar can still be starting at sign-in.
        settle_later(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Release COM objects before the thread's own shutdown starts.
        drop(APP.with(|a| a.borrow_mut().take()));
        Ok(())
    }
}

unsafe extern "system" fn network_changed(
    ctx: *const core::ffi::c_void,
    hint: NL_NETWORK_CONNECTIVITY_HINT,
) {
    let online = [
        NetworkConnectivityLevelHintInternetAccess,
        NetworkConnectivityLevelHintConstrainedInternetAccess,
    ]
    .contains(&hint.ConnectivityLevel);
    let _ = unsafe {
        PostMessageW(
            Some(HWND(ctx as _)),
            WM_NETWORK,
            WPARAM(online as usize),
            LPARAM(0),
        )
    };
}

unsafe extern "system" fn windows_changed(
    _: HWINEVENTHOOK,
    event: u32,
    source: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if (EVENT_OBJECT_SHOW..=EVENT_OBJECT_REORDER).contains(&event) {
        // Controls inside programs send these too. Only top-level windows matter: their order is
        // reported for the desktop's root window, and a closed window has no parent any more.
        let root = unsafe { GetDesktopWindow() };
        let top_level = if event == EVENT_OBJECT_REORDER {
            source == root
        } else {
            let parent = unsafe { GetAncestor(source, GA_PARENT) };
            object == OBJID_WINDOW.0 && (parent == root || parent.is_invalid())
        };
        if top_level {
            with(App::restack_soon);
        }
        return;
    }
    // The list has normally closed by itself. It could not if it never got the keyboard.
    if event == EVENT_SYSTEM_FOREGROUND
        && let Some(list) = popover::window()
        && unsafe { GetForegroundWindow() } != list
    {
        popover::close();
    }
    // Explorer moves the desktop up to 200 ms after the last of these events.
    if let Some(hwnd) = with(|a| {
        a.restack();
        a.hwnd
    }) {
        unsafe { SetTimer(Some(hwnd), TIMER_STACK, 250, None) };
    }
}

/// Where the widget belongs: behind the window directly above the desktop, or at the top of the
/// normal windows. `None` without a desktop, for example while Explorer restarts.
fn desktop_slot(widget: HWND) -> Option<HWND> {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(widget, &mut r) };
    let screen = monitor_info(unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST) }).rcMonitor;
    let mut above = HWND_TOP;
    let mut next = unsafe { GetTopWindow(None) };
    while let Ok(h) = next {
        if h != widget {
            if is_desktop(h, &screen) {
                return Some(above);
            }
            above = anchor(h);
        }
        next = unsafe { GetWindow(h, GW_HWNDNEXT) };
    }
    None
}

/// Placed behind an always-on-top window, the widget could become one itself.
fn anchor(above: HWND) -> HWND {
    let ex = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(above, GWL_EXSTYLE) } as u32);
    if ex.contains(WS_EX_TOPMOST) {
        HWND_TOP
    } else {
        above
    }
}

/// Explorer's desktop, or the one a replacement shell draws over it on this screen. WacOS keeps
/// Explorer running and covers its desktop with a window of its own, so there can be several.
fn is_desktop(h: HWND, screen: &RECT) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let class = class_of(h);
        if matches!(class.as_str(), "Progman" | "WorkerW") {
            return true;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() || r != *screen {
            return false;
        }
        let style = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32);
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        let owned = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        class == "SequoiaMesa" || (!owned && looks_like_desktop(style, ex))
    }
}

/// For shells not known by name. Overlays are layered, topmost or click-through, and full-screen
/// programs are on the taskbar, so they are not tool windows.
fn looks_like_desktop(style: WINDOW_STYLE, ex: WINDOW_EX_STYLE) -> bool {
    let not =
        WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_APPWINDOW;
    style.contains(WS_POPUP)
        && (style & WS_CAPTION).0 == 0
        && ex.contains(WS_EX_TOOLWINDOW)
        && (ex & not).0 == 0
}

fn class_of(h: HWND) -> String {
    let mut b = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

impl App {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn theme(&self) -> Theme {
        let ui = self.ui_settings.as_ref();
        let dark = match self.settings.appearance {
            Appearance::Light => false,
            Appearance::Dark => true,
            // The documented test: light text means a dark theme.
            Appearance::Auto => ui
                .and_then(|u| u.GetColorValue(UIColorType::Foreground).ok())
                .is_some_and(|c| 5 * c.G as u32 + 2 * c.R as u32 + c.B as u32 > 8 * 128),
        };
        let mut hc = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                hc.cbSize,
                Some((&raw mut hc).cast()),
                Default::default(),
            )
        };
        let high = hc.dwFlags.contains(HCF_HIGHCONTRASTON);
        // The user's "Transparency effects" setting.
        let glass = !high
            && self.wallpaper.is_some()
            && ui.is_some_and(|u| u.AdvancedEffectsEnabled().unwrap_or(false));
        Theme::new(dark, glass, high)
    }

    fn motion(&self) -> bool {
        let mut on = BOOL(1);
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut on).cast()),
                Default::default(),
            )
        };
        on.as_bool() && !self.hidden && !self.display_off
    }

    fn card(&self) -> (f32, f32) {
        let (snap, show) = (&self.snap, self.settings.show());
        if self.details {
            ui::details_size(snap, show, now_ms(), self.room, &self.touch)
        } else {
            ui::card_size(snap, show, self.settings.size, now_ms())
        }
    }

    /// Window size in pixels, including the shadow margin.
    fn pixel_size(&self) -> (i32, i32) {
        let ((w, h), s) = (self.card(), self.scale());
        (
            ((w + 2.0 * MARGIN) * s).round() as i32,
            ((h + 2.0 * MARGIN) * s).round() as i32,
        )
    }

    fn draw(&mut self) {
        let now = now_ms();
        if self.hidden {
            return;
        }
        let ((w, h), scale) = (self.card(), self.scale());
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        let at = POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        };
        if self.wallpaper.as_ref().is_none_or(|b| !b.covers(at)) {
            self.wallpaper = Backdrop::load(at);
        }
        let theme = self.theme();
        let wallpaper = self.wallpaper.as_ref().map(|b| {
            let dip = |v: i32, origin: i32| (v - origin) as f32 / scale - MARGIN;
            let a = &b.area;
            let area = D2D_RECT_F {
                left: dip(a.left, r.left),
                top: dip(a.top, r.top),
                right: dip(a.right, r.left),
                bottom: dip(a.bottom, r.top),
            };
            (&b.image, area)
        });
        let view = View {
            snap: &self.snap,
            show: self.settings.show(),
            now,
            theme,
            icons: &self.icons,
            wallpaper,
            room: self.room,
            touch: &self.touch,
            fills: &self.fills,
        };
        let (size, details) = (self.settings.size, self.details);
        if let Err(e) = self
            .surface
            .draw(self.hwnd, w, h, scale, |c| view.draw(c, size, details))
        {
            crate::debug(format_args!("draw: {e}"));
        }
        if self.from.is_none() && self.drag.is_none() {
            self.surface.release();
        }
        self.schedule(now);
    }

    /// One timer, set for the moment some displayed text goes out of date.
    fn schedule(&self, now: i64) {
        unsafe {
            match ui::next_change(&self.snap, now).filter(|_| !self.hidden && !self.display_off) {
                Some(t) => {
                    SetCoalescableTimer(
                        Some(self.hwnd),
                        TIMER_TEXT,
                        (t - now).clamp(10, 86_400_000) as u32,
                        None,
                        500,
                    );
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), TIMER_TEXT);
                }
            }
        }
    }

    fn updated(&mut self) {
        let now = now_ms();
        let old = self.card();
        let before = std::mem::replace(&mut self.snap, self.engine.get());
        for (name, old, new) in [
            ("Claude", &before.anthropic, &self.snap.anthropic),
            ("ChatGPT", &before.openai, &self.snap.openai),
        ] {
            if old.account.is_some() && old.account != new.account {
                // Another sign-in: forget what was shown and saved for the previous one.
                self.settings.alerted.retain(|k, _| !k.starts_with(name));
                self.settings.last_anthropic = None;
                self.settings.last_openai = None;
                self.settings.save();
            }
        }
        self.notify(now);
        self.update_tray(NIM_MODIFY);
        if self
            .efforts()
            .is_some_and(|e| *e != self.settings.codex_efforts)
        {
            self.save();
        }
        if self.card() != old {
            self.place();
        }
        self.retarget(now);
    }

    /// Move gauges to their new values, over a short transition when motion is allowed.
    fn retarget(&mut self, now: i64) {
        let target = ui::targets(&self.snap, now);
        let moved = target
            .iter()
            .any(|(k, v)| self.fills.get(k).is_some_and(|c| (c - v).abs() > 0.004));
        if moved && self.motion() {
            self.from = Some((self.fills.clone(), now));
            unsafe { SetTimer(Some(self.hwnd), TIMER_ANIMATE, 16, None) };
        } else if self.from.is_none() {
            self.fills = target;
        }
        self.draw();
    }

    fn animate(&mut self) {
        let now = now_ms();
        let target = ui::targets(&self.snap, now);
        let Some((from, start)) = &self.from else {
            return;
        };
        let t = ((now - start) as f32 / TRANSITION_MS as f32).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        self.fills = target
            .iter()
            .map(|(k, v)| (k.clone(), from.get(k).map_or(*v, |f| f + (v - f) * ease)))
            .collect();
        if t >= 1.0 {
            self.from = None;
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_ANIMATE) };
        }
        self.draw();
    }

    // Position ---------------------------------------------------------------------------------

    /// Put the window at its saved position, pulled into view if that screen is gone or changed.
    /// The saved position is kept, so the widget returns when the screen does.
    fn place(&mut self) {
        unsafe {
            let saved = self.settings.position;
            let probe = saved.unwrap_or((0, 0));
            let r = RECT {
                left: probe.0 + 20,
                top: probe.1 + 20,
                right: probe.0 + 120,
                bottom: probe.1 + 120,
            };
            let monitor = MonitorFromRect(
                &r,
                if saved.is_some() {
                    MONITOR_DEFAULTTONEAREST
                } else {
                    MONITOR_DEFAULTTOPRIMARY
                },
            );
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            // Lets development builds draw at the scale of another display.
            let other = std::env::var("USAGE_WIDGET_DPI")
                .ok()
                .filter(|_| cfg!(debug_assertions));
            self.dpi = other.and_then(|d| d.parse().ok()).unwrap_or(dx);
            let work = work_area(monitor);
            self.room = (work.bottom - work.top) as f32 / self.scale() - 2.0 * EDGE;
            let (w, h) = self.pixel_size();
            let gap = ((EDGE - MARGIN) * self.scale()).round() as i32;
            // First run: top right, where macOS places widgets.
            let (x, y) = saved.unwrap_or((work.right - w - gap, work.top + gap));
            let (mut x, y) = clamp(x, y, w, h, &work, gap);
            // The sibling widget always stays in front of this one, and must not cover the controls.
            let mut other = RECT::default();
            if self.details
                && let Ok(o) = FindWindowW(w!("SystemMonitorWindow"), None)
                && IsWindowVisible(o).as_bool()
                && GetWindowRect(o, &mut other).is_ok()
            {
                let shadow = (MARGIN * self.scale()).round() as i32;
                x = beside(x, y, w, h, &other, &work, gap, shadow);
            }
            let mut old = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut old);
            if (old.left, old.top) != (x, y) {
                self.dismiss_list();
            }
            let _ = SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
        }
    }

    fn drag_to(&mut self, cursor: POINT) {
        let Some(d) = &mut self.drag else { return };
        let (dx, dy) = (cursor.x - d.cursor.x, cursor.y - d.cursor.y);
        if !d.moved && dx.abs().max(dy.abs()) < 5 {
            return;
        }
        if self.settings.locked {
            return;
        }
        d.moved = true;
        let (x, y) = (d.window.0 + dx, d.window.1 + dy);
        unsafe {
            let work = work_area(MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST));
            let (w, h) = self.pixel_size();
            let gap = ((EDGE - MARGIN) * self.scale()).round() as i32;
            let reach = (SNAP * self.scale()) as i32;
            let snap = |v: i32, lo: i32, hi: i32| match () {
                _ if (v - lo).abs() < reach => lo,
                _ if (v - hi).abs() < reach => hi,
                _ => v,
            };
            let x = snap(x, work.left + gap, work.right - w - gap);
            let y = snap(y, work.top + gap, work.bottom - h - gap);
            let _ = SetWindowPos(
                self.hwnd,
                None,
                x,
                y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
            );
        }
        self.restack_soon(); // The next screen's desktop can be higher in the order.
        if self.theme().glass {
            self.draw(); // The wallpaper stays still while the card moves over it.
        }
    }

    /// An open list belongs to where the card was. Posted, as closing it comes back to this state.
    fn dismiss_list(&self) {
        if let Some(list) = popover::window() {
            let _ = unsafe { PostMessageW(Some(list), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    fn dpi_changed(&mut self, dpi: u32) {
        if dpi == self.dpi {
            return;
        }
        self.dismiss_list();
        self.dpi = dpi;
        let (w, h) = self.pixel_size();
        let _ = unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE,
            )
        };
        self.draw();
    }

    // Stacking ---------------------------------------------------------------------------------

    /// Keep the widget directly above the desktop. Show Desktop lifts the desktop over every
    /// normal window, and the widget follows it there and back. Without a desktop it stays where it
    /// is, as an ordinary window.
    fn restack(&mut self) {
        if self.hidden {
            return;
        }
        const KEEP: SET_WINDOW_POS_FLAGS =
            SET_WINDOW_POS_FLAGS(SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0);
        unsafe {
            if !IsWindowVisible(self.hwnd).as_bool() {
                // Hidden by another program.
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            let put = |after| {
                let _ = SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, KEEP);
            };
            let style = WINDOW_EX_STYLE(GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32);
            let on_top = style.contains(WS_EX_TOPMOST);
            if self.settings.topmost {
                // Once is enough: raised again, it would cover other programs' menus.
                if !on_top {
                    put(HWND_TOPMOST);
                }
                return;
            }
            if on_top {
                put(HWND_NOTOPMOST);
            }
            let elsewhere =
                |slot| GetWindow(self.hwnd, GW_HWNDPREV).map_or(HWND_TOP, anchor) != slot;
            if let Some(slot) = desktop_slot(self.hwnd)
                && elsewhere(slot)
            {
                put(slot);
                // While an always-on-top window exists, Windows can ignore a move to the top.
                if slot == HWND_TOP && elsewhere(slot) {
                    put(HWND_TOPMOST);
                    put(HWND_NOTOPMOST);
                }
            }
        }
    }

    /// Order events come in bursts. One check follows each burst, at most ten a second.
    fn restack_soon(&mut self) {
        if !self.restacking {
            self.restacking = true;
            unsafe { SetTimer(Some(self.hwnd), TIMER_STACK, 100, None) };
        }
    }

    /// After the desktop, the screens or the session changed: check everything once more when it
    /// has calmed down.
    fn settle(&mut self) {
        if self.drag.is_none() {
            self.wallpaper = None;
            self.place();
        }
        self.update_tray(NIM_MODIFY);
        self.draw();
        self.restack();
    }

    fn apply_styles(&mut self) {
        unsafe {
            let old = WINDOW_EX_STYLE(GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32);
            // On a layered window this passes clicks to whatever is below, other programs included.
            let new = if self.settings.click_through {
                old | WS_EX_TRANSPARENT
            } else {
                old & !WS_EX_TRANSPARENT
            };
            if new != old {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new.0 as isize);
            }
        }
    }

    fn set_hidden(&mut self, hide: bool) {
        self.hidden = hide;
        let _ = unsafe { ShowWindow(self.hwnd, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
        if hide {
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_TEXT) };
        } else {
            self.place();
            self.restack();
            self.retarget(now_ms());
        }
    }

    // Tray and notifications ---------------------------------------------------------------------

    fn tray(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    fn add_tray(&mut self) {
        let old = std::mem::replace(&mut self.tray_icon, tray_icon());
        self.update_tray(NIM_ADD);
        let mut d = self.tray();
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &d) };
        if !old.is_invalid() {
            let _ = unsafe { DestroyIcon(old) };
        }
    }

    fn update_tray(&self, op: NOTIFY_ICON_MESSAGE) {
        let text = ui::summary(&self.snap, self.settings.show(), now_ms());
        let mut d = self.tray();
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = self.tray_icon;
        fill(&mut d.szTip, &text);
        unsafe {
            // The icon can be missing when the taskbar was not ready for it at sign-in.
            if !Shell_NotifyIconW(op, &d).as_bool()
                && op == NIM_MODIFY
                && Shell_NotifyIconW(NIM_ADD, &d).as_bool()
            {
                d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
            }
            let text = match self.details {
                true => format!("{text}. {}", ui::choices(&self.snap)),
                false => text,
            };
            // Screen readers announce the window title.
            let _ = SetWindowTextW(
                self.hwnd,
                &HSTRING::from(format!("Usage Widget. {}", text.replace('\n', ". "))),
            );
        }
    }

    fn notify(&mut self, now: i64) {
        let before = self.settings.alerted.clone();
        let mut all = alerts::check(
            "Claude",
            "Claude",
            &self.snap.anthropic,
            &mut self.settings.alerted,
            now,
        );
        // One allowance, so one notification, whichever of the two used it up.
        if let Some(name) = ui::openai_name(&self.snap, self.settings.show()) {
            let (p, seen) = (&self.snap.openai, &mut self.settings.alerted);
            all.extend(alerts::check("ChatGPT", name, p, seen, now));
        }
        if self.settings.notifications {
            for a in all {
                let mut d = self.tray();
                d.uFlags = NIF_INFO;
                d.dwInfoFlags = NIIF_NONE | NIIF_RESPECT_QUIET_TIME;
                fill(&mut d.szInfoTitle, &a.title);
                fill(&mut d.szInfo, &a.text);
                let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
            }
        }
        if before != self.settings.alerted {
            self.save();
        }
    }

    /// The effort last used with each Codex model, once confirmed.
    fn efforts(&self) -> Option<&BTreeMap<String, String>> {
        let c = &self.snap.codex_choice;
        let s = c.saved.as_ref().filter(|_| c.state != State::Pending)?;
        Some(&s.efforts)
    }

    fn save(&mut self) {
        if let Some(e) = self.efforts() {
            self.settings.codex_efforts = e.clone();
        }
        self.settings.last_anthropic =
            Some(self.snap.anthropic.clone()).filter(|p| !p.limits.is_empty());
        self.settings.last_openai = Some(self.snap.openai.clone()).filter(|p| !p.limits.is_empty());
        self.settings.save();
    }

    fn update_pause(&self) {
        self.engine
            .send(Msg::Paused(self.display_off || self.locked));
    }

    fn diagnostics(&self) -> String {
        use std::fmt::Write;
        let now = now_ms();
        let mut s = format!("Usage Widget {}\n", env!("CARGO_PKG_VERSION"));
        for (name, p) in [
            ("Claude", &self.snap.anthropic),
            ("ChatGPT and Codex", &self.snap.openai),
        ] {
            let _ = write!(
                s,
                "\n{name}: {:?}, plan {}\n",
                p.status,
                p.plan.as_deref().unwrap_or("unknown")
            );
            for l in &p.limits {
                let _ = writeln!(
                    s,
                    "  {}: {:.1}% used, {:?}, {:?}, {}, {}s ago",
                    l.kind.label(),
                    l.used,
                    p.freshness(l, now),
                    l.source.confidence(),
                    l.source.label(),
                    (now - l.at) / 1000
                );
            }
        }
        let path = |p: Option<std::path::PathBuf>| {
            p.map_or("not found".into(), |p| p.display().to_string())
        };
        let _ = write!(
            s,
            "\nClaude Code: {}\nCodex: {}\nStatus line feed: {}\nData folder: {}\n\n{}\n\nPress Ctrl+C to copy.",
            path(crate::claude::find_exe()),
            path(crate::codex::find_exe()),
            if integration::installed() {
                "installed"
            } else {
                "not installed"
            },
            crate::settings::data_dir().display(),
            self.engine
                .diagnostics
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        );
        s
    }
}

fn fill(dst: &mut [u16], s: &str) {
    let max = dst.len() - 1;
    for (d, c) in dst[..max].iter_mut().zip(s.encode_utf16()) {
        *d = c;
    }
}

fn work_area(m: HMONITOR) -> RECT {
    monitor_info(m).rcWork
}

fn monitor_info(m: HMONITOR) -> MONITORINFO {
    let mut i = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetMonitorInfoW(m, &mut i) };
    i
}

fn clamp(x: i32, y: i32, w: i32, h: i32, work: &RECT, gap: i32) -> (i32, i32) {
    let fit = |v: i32, lo: i32, hi: i32| v.min(hi).max(lo);
    (
        fit(x, work.left + gap, work.right - w - gap),
        fit(y, work.top + gap, work.bottom - h - gap),
    )
}

/// `x`, or the nearest place left or right of `other` where the two do not overlap. Both windows
/// have an empty edge as wide as `shadow`. Without room on either side it stays.
fn beside(x: i32, y: i32, w: i32, h: i32, other: &RECT, work: &RECT, gap: i32, shadow: i32) -> i32 {
    let (l, r) = (other.left + shadow, other.right - shadow);
    let (t, b) = (other.top + shadow, other.bottom - shadow);
    if x + w - shadow <= l || x + shadow >= r || y + h - shadow <= t || y + shadow >= b {
        return x;
    }
    [l - w, r]
        .into_iter()
        .filter(|v| *v >= work.left + gap && *v + w <= work.right - gap)
        .min_by_key(|v| (v - x).abs())
        .unwrap_or(x)
}

/// A small ring, drawn at the tray's exact size so it needs no image resource.
fn tray_icon() -> HICON {
    unsafe {
        let n = GetSystemMetrics(SM_CXSMICON).max(16);
        let mut px = vec![0u8; (n * n * 4) as usize];
        let (c, r, half) = (n as f32 / 2.0, n as f32 * 0.36, n as f32 * 0.09);
        for y in 0..n {
            for x in 0..n {
                let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
                let ring = (half + 0.5 - ((dx * dx + dy * dy).sqrt() - r).abs()).clamp(0.0, 1.0);
                let angle = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
                let a = ring * if angle < 4.7 { 1.0 } else { 0.35 };
                let i = ((y * n + x) * 4) as usize;
                // Mid-green reads on both light and dark taskbars.
                px[i..i + 4].copy_from_slice(&[0x59, 0xC7, 0x34, (a * 255.0) as u8]);
            }
        }
        let color = CreateBitmap(n, n, 1, 32, Some(px.as_ptr().cast()));
        let mask = CreateBitmap(n, n, 1, 1, None);
        let info = ICONINFO {
            fIcon: TRUE,
            hbmMask: mask,
            hbmColor: color,
            ..Default::default()
        };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

// Menu -------------------------------------------------------------------------------------------

mod cmd {
    pub const REFRESH: u32 = 1;
    pub const HIDE: u32 = 2;
    pub const DETAILS: u32 = 3;
    pub const SIZE: u32 = 10; // +0..=2
    pub const LOOK: u32 = 20; // +0..=2
    pub const TOPMOST: u32 = 30;
    pub const LOCK: u32 = 31;
    pub const CLICK: u32 = 32;
    pub const NOTIFY: u32 = 33;
    pub const STARTUP: u32 = 34;
    pub const CLAUDE: u32 = 40;
    pub const CHATGPT: u32 = 41;
    pub const CODEX: u32 = 42;
    pub const STATUSLINE: u32 = 43;
    pub const PICK: u32 = 60; // +0..=3: Claude Code model and effort, Codex model and effort
    pub const DIAG: u32 = 50;
    pub const QUIT: u32 = 51;
}

fn show_menu(hwnd: HWND, at: POINT) {
    let Some((s, hidden, details)) = with(|a| (a.settings.clone(), a.hidden, a.details)) else {
        return;
    };
    unsafe {
        let item = |m: HMENU, id: u32, text: PCWSTR, on: bool| {
            let _ = AppendMenuW(
                m,
                if on { MF_CHECKED } else { MF_UNCHECKED },
                id as usize,
                text,
            );
        };
        let sub = |m: HMENU, child: HMENU, text: PCWSTR| {
            let _ = AppendMenuW(m, MF_POPUP, child.0 as usize, text);
        };
        let line = |m: HMENU| {
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        };
        let (Ok(m), Ok(size), Ok(look), Ok(integ), Ok(pick)) = (
            CreatePopupMenu(),
            CreatePopupMenu(),
            CreatePopupMenu(),
            CreatePopupMenu(),
            CreatePopupMenu(),
        ) else {
            return;
        };
        for (i, (t, v)) in [
            (w!("Small"), Size::Small),
            (w!("Medium"), Size::Medium),
            (w!("Large"), Size::Large),
        ]
        .into_iter()
        .enumerate()
        {
            item(size, cmd::SIZE + i as u32, t, s.size == v);
        }
        for (i, (t, v)) in [
            (w!("Automatic"), Appearance::Auto),
            (w!("Light"), Appearance::Light),
            (w!("Dark"), Appearance::Dark),
        ]
        .into_iter()
        .enumerate()
        {
            item(look, cmd::LOOK + i as u32, t, s.appearance == v);
        }
        let show = s.show();
        item(integ, cmd::CLAUDE, w!("Show Claude"), show.claude);
        item(integ, cmd::CHATGPT, w!("Show ChatGPT"), show.chatgpt);
        item(integ, cmd::CODEX, w!("Show Codex"), show.codex);
        line(integ);
        item(
            integ,
            cmd::STATUSLINE,
            w!("Claude Code status line feed"),
            integration::installed(),
        );

        // The way to the model controls without a mouse.
        for (i, (t, on)) in [
            (w!("Claude Code model…"), show.claude),
            (w!("Claude Code reasoning…"), show.claude),
            (w!("Codex model…"), show.codex),
            (w!("Codex reasoning…"), show.codex),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 2 {
                line(pick);
            }
            let state = if on { MF_ENABLED } else { MF_GRAYED };
            let _ = AppendMenuW(pick, state, (cmd::PICK + i as u32) as usize, t);
        }

        item(m, cmd::REFRESH, w!("Refresh"), false);
        line(m);
        item(m, cmd::DETAILS, w!("Show details"), details);
        sub(m, pick, w!("Model and reasoning"));
        sub(m, size, w!("Widget size"));
        sub(m, look, w!("Appearance"));
        line(m);
        item(m, cmd::TOPMOST, w!("Always on top"), s.topmost);
        item(m, cmd::LOCK, w!("Lock position"), s.locked);
        item(m, cmd::CLICK, w!("Click-through"), s.click_through);
        item(m, cmd::NOTIFY, w!("Notifications"), s.notifications);
        item(m, cmd::STARTUP, w!("Launch at startup"), startup::enabled());
        line(m);
        sub(m, integ, w!("Integration settings"));
        item(m, cmd::DIAG, w!("Diagnostics"), false);
        line(m);
        item(
            m,
            cmd::HIDE,
            if hidden {
                w!("Show widget")
            } else {
                w!("Hide widget")
            },
            false,
        );
        item(m, cmd::QUIT, w!("Quit"), false);

        // A menu only closes on an outside click if its owner is in the foreground. Give focus
        // back to whatever had it when the menu closes.
        let previous = GetForegroundWindow();
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenuEx(
            m,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0,
            at.x,
            at.y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(m);
        if !previous.is_invalid() && previous != hwnd {
            let _ = SetForegroundWindow(previous);
        }
        with(|a| a.restack());
        command(hwnd, id.0 as u32);
    }
}

fn command(hwnd: HWND, id: u32) {
    let message = |text: &str, icon: MESSAGEBOX_STYLE| unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            TITLE,
            MB_OK | MB_SETFOREGROUND | icon,
        );
    };
    match id {
        0 => {}
        cmd::DIAG => {
            if let Some(t) = with(|a| a.diagnostics()) {
                message(&t, MB_ICONINFORMATION);
            }
        }
        cmd::STATUSLINE => {
            let r = if integration::installed() {
                integration::uninstall()
            } else {
                confirm_statusline()
            };
            if let Err(e) = r {
                message(&e, MB_ICONWARNING);
            }
        }
        cmd::STARTUP => {
            if let Err(e) = startup::set(!startup::enabled()) {
                message(&format!("Could not change startup: {e}"), MB_ICONWARNING);
            }
        }
        cmd::QUIT => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        _ if (cmd::PICK..cmd::PICK + 4).contains(&id) => {
            let i = id - cmd::PICK;
            let which = [Which::Claude, Which::Codex][i as usize / 2];
            with(|a| {
                if a.hidden {
                    a.set_hidden(false);
                }
                a.show_details(true);
            });
            open_list(which, i % 2 == 1);
        }
        _ => {
            with(|a| a.setting(id));
        }
    }
}

fn confirm_statusline() -> std::result::Result<(), String> {
    let text = "This adds a small command to the status line in Claude Code's settings.json, so terminal sessions \
                send usage to the widget as it changes.\n\nYour current status line keeps working, and turning this \
                off restores the setting exactly. Continue?";
    let ok = unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            TITLE,
            MB_OKCANCEL | MB_SETFOREGROUND | MB_ICONQUESTION,
        )
    };
    if ok == IDOK {
        integration::install()
    } else {
        Ok(())
    }
}

impl App {
    fn setting(&mut self, id: u32) {
        match id {
            cmd::REFRESH => return self.engine.send(Msg::Refresh),
            cmd::HIDE => return self.set_hidden(!self.hidden),
            cmd::DETAILS => return self.show_details(!self.details),
            cmd::TOPMOST => {
                self.settings.topmost ^= true;
                self.restack();
            }
            cmd::LOCK => self.settings.locked ^= true,
            cmd::CLICK => {
                self.settings.click_through ^= true;
                self.apply_styles();
            }
            cmd::NOTIFY => self.settings.notifications ^= true,
            cmd::CLAUDE | cmd::CHATGPT | cmd::CODEX => {
                let mut show = self.settings.show();
                match id {
                    cmd::CLAUDE => show.claude ^= true,
                    cmd::CHATGPT => show.chatgpt ^= true,
                    _ => show.codex ^= true,
                }
                self.settings.claude = show.claude;
                self.settings.chatgpt = Some(show.chatgpt);
                self.settings.codex = show.codex;
                self.engine.send(Msg::Enabled {
                    claude: show.claude,
                    openai: show.openai(),
                });
                self.update_tray(NIM_MODIFY);
                self.place();
                self.draw();
            }
            _ if (cmd::SIZE..cmd::SIZE + 3).contains(&id) => {
                self.settings.size =
                    [Size::Small, Size::Medium, Size::Large][(id - cmd::SIZE) as usize];
                self.show_details(false);
            }
            _ if (cmd::LOOK..cmd::LOOK + 3).contains(&id) => {
                self.settings.appearance = [Appearance::Auto, Appearance::Light, Appearance::Dark]
                    [(id - cmd::LOOK) as usize];
                self.draw();
            }
            _ => return,
        }
        self.save();
    }
}

// Model controls ---------------------------------------------------------------------------------

impl App {
    fn show_details(&mut self, open: bool) {
        if open != self.details {
            self.details = open;
            self.touch.over = None;
            if open {
                self.touch.apps = [w!("claude"), w!("chatgpt")].map(registered);
            }
            self.engine.send(Msg::Details(open));
        }
        self.place();
        self.update_tray(NIM_MODIFY);
        self.draw();
    }

    /// What is drawn at a position in the window that can be clicked.
    fn hit(&self, lp: LPARAM) -> Option<Hit> {
        let dip = |v: isize| (v as u16 as i16) as f32 / self.scale() - MARGIN;
        let at = self.touch.at(dip(lp.0), dip(lp.0 >> 16));
        at.filter(|_| self.details).map(|(_, h)| h)
    }

    fn hover(&mut self, over: Option<Hit>) {
        if over.is_some() {
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut t) };
        }
        if over != self.touch.over {
            self.touch.over = over;
            self.draw();
        }
    }
}

/// Whether some program opens links of this kind.
fn registered(protocol: PCWSTR) -> bool {
    let name = w!("URL Protocol");
    unsafe {
        let r = RegGetValueW(
            HKEY_CLASSES_ROOT,
            protocol,
            name,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        );
        r == ERROR_SUCCESS
    }
}

/// Outside `with`, as opening and closing windows sends messages.
fn open_list(which: Which, efforts: bool) {
    let found = with(|a| {
        let field = Hit::Models(which);
        let hits = a.touch.hits.borrow();
        // Side by side, the efforts have no field of their own.
        let own = hits.iter().find(|(_, h)| match h {
            Hit::Efforts(w) | Hit::Effort(w, ..) => efforts && *w == which,
            _ => false,
        });
        let (r, _) = own.or_else(|| hits.iter().find(|(_, h)| *h == field))?;
        let (mut at, s) = (RECT::default(), a.scale());
        let _ = unsafe { GetWindowRect(a.hwnd, &mut at) };
        let px = |v: f32, origin: i32| origin + ((v + MARGIN) * s).round() as i32;
        let (card, _) = a.card();
        let anchor = RECT {
            left: px(r.left, at.left),
            top: px(r.top, at.top),
            right: px(card - 18.0, at.left),
            bottom: px(r.bottom, at.top),
        };
        let choice = match which {
            Which::Claude => &a.snap.claude_choice,
            Which::Codex => &a.snap.codex_choice,
        };
        Some((choice.clone(), a.surface.kit.clone(), a.theme(), s, anchor))
    });
    if let Some((choice, kit, theme, scale, anchor)) = found.flatten() {
        popover::open(which, efforts, &choice, kit, theme, scale, anchor);
        with(|a| {
            let field = if efforts { Hit::Efforts } else { Hit::Models };
            a.touch.open = popover::is_open().then(|| field(which));
            a.draw();
        });
    }
}

pub fn list_closed() {
    with(|a| {
        a.closed = a.touch.open.take();
        a.draw();
    });
}

pub fn choose(which: Which, pick: Pick) {
    with(|a| a.engine.send(Msg::Choose(which, pick)));
}

fn clicked(hit: Hit) {
    match hit {
        Hit::Models(w) => open_list(w, false),
        Hit::Efforts(w) => open_list(w, true),
        Hit::Effort(w, model, e) => choose(w, Pick::Effort(model, e)),
        Hit::Undo(w) => choose(w, Pick::Undo),
        Hit::Defaults(w) => choose(w, Pick::Defaults),
        Hit::App(w) => {
            let link = match w {
                Which::Claude => w!("claude://claude.ai/new"),
                Which::Codex => w!("chatgpt://"),
            };
            unsafe { ShellExecuteW(None, w!("open"), link, None, None, SW_SHOWNORMAL) };
        }
    }
}

// Window procedure -------------------------------------------------------------------------------

/// A timer, because a message that arrives while the state is in use would be lost.
fn settle_later(hwnd: HWND) {
    unsafe { SetTimer(Some(hwnd), TIMER_SETTLE, 1500, None) };
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_UPDATE => drop(with(App::updated)),
            WM_TIMER if wp.0 == TIMER_ANIMATE => drop(with(App::animate)),
            WM_TIMER if wp.0 == TIMER_TEXT => drop(with(|a| {
                a.update_tray(NIM_MODIFY);
                a.retarget(now_ms())
            })),
            WM_TIMER if wp.0 == TIMER_STACK => {
                // Stopped only once it was handled, so a check is never lost.
                with(|a| {
                    let _ = KillTimer(Some(hwnd), TIMER_STACK);
                    a.restacking = false;
                    a.restack();
                });
            }
            WM_TIMER if wp.0 == TIMER_SETTLE => {
                with(|a| {
                    let _ = KillTimer(Some(hwnd), TIMER_SETTLE);
                    a.settle();
                });
            }
            WM_THEME => drop(with(App::draw)),
            WM_SETTINGCHANGE => drop(with(|a| {
                if wp.0 as u32 == SPI_SETDESKWALLPAPER.0 {
                    a.wallpaper = None;
                }
                a.place(); // The work area may have changed.
                a.draw();
            })),
            WM_DISPLAYCHANGE => {
                settle_later(hwnd);
                with(App::settle);
            }
            WM_DPICHANGED => drop(with(|a| a.dpi_changed(wp.0 as u32 & 0xFFFF))),
            WM_WINDOWPOSCHANGING => {
                // Clicks and other programs must not lift the widget over normal windows.
                let bottom = with(|a| !a.settings.topmost).unwrap_or(false);
                let pos = &mut *(lp.0 as *mut WINDOWPOS);
                if bottom
                    && !pos.flags.contains(SWP_NOZORDER)
                    && pos.hwndInsertAfter != HWND_NOTOPMOST
                    && let Some(slot) = desktop_slot(hwnd)
                {
                    pos.hwndInsertAfter = slot;
                }
                return LRESULT(0);
            }
            WM_SHOWWINDOW => {
                if wp.0 == 0 {
                    // Another program hid the widget: `hidden` is set when the user did.
                    with(|a| {
                        if !a.hidden {
                            a.restack_soon();
                        }
                    });
                }
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                with(|a| a.closed = None);
                popover::close();
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                SetCapture(hwnd);
                with(|a| {
                    a.drag = Some(Drag {
                        cursor: cursor(),
                        window: (r.left, r.top),
                        moved: false,
                    })
                });
            }
            WM_MOUSEMOVE => drop(with(|a| {
                if a.drag.is_some() {
                    a.drag_to(cursor());
                } else {
                    a.hover(a.hit(lp));
                }
            })),
            WM_MOUSELEAVE => drop(with(|a| a.hover(None))),
            WM_LBUTTONUP => {
                // Taken first: releasing the capture sends WM_CAPTURECHANGED, which cancels a drag.
                let drag = with(|a| a.drag.take()).flatten();
                let _ = ReleaseCapture();
                // A click that closed a list does nothing else, unless it is on another control.
                let (hit, closed) = with(|a| (a.hit(lp), a.closed.take())).unwrap_or_default();
                if drag.as_ref().is_some_and(|d| !d.moved) && (hit.is_some() || closed.is_some()) {
                    if hit != closed
                        && let Some(h) = hit
                    {
                        clicked(h);
                    }
                    return LRESULT(0);
                }
                with(|a| {
                    let Some(d) = drag else { return };
                    if d.moved {
                        let mut r = RECT::default();
                        let _ = GetWindowRect(hwnd, &mut r);
                        a.settings.position = Some((r.left, r.top));
                        a.save();
                        a.restack(); // Another screen can have a desktop of its own.
                    } else {
                        a.show_details(!a.details);
                    }
                });
            }
            WM_CAPTURECHANGED => drop(with(|a| a.drag.take_if(|_| lp.0 != hwnd.0 as isize))),
            WM_RBUTTONUP => show_menu(hwnd, cursor()),
            // Lets the test scripts choose menu entries.
            WM_COMMAND if cfg!(debug_assertions) => command(hwnd, wp.0 as u32),
            WM_TRAY => match lp.0 as u32 & 0xFFFF {
                WM_CONTEXTMENU => show_menu(hwnd, cursor()),
                NIN_SELECT | NIN_KEYSELECT => drop(with(|a| a.set_hidden(!a.hidden))),
                _ => {}
            },
            WM_SHOW => drop(with(|a| a.set_hidden(false))),
            WM_NETWORK => drop(with(|a| {
                let online = wp.0 != 0;
                if online && !a.online {
                    a.engine.send(Msg::Reconnected);
                }
                a.online = online;
            })),
            WM_POWERBROADCAST => {
                match wp.0 as u32 {
                    PBT_APMRESUMEAUTOMATIC => {
                        settle_later(hwnd);
                        with(|a| {
                            a.engine.send(Msg::Reconnected);
                            a.retarget(now_ms());
                        });
                    }
                    PBT_POWERSETTINGCHANGE => {
                        let s = &*(lp.0 as *const POWERBROADCAST_SETTING);
                        if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                            with(|a| {
                                a.display_off = s.Data[0] == 0;
                                a.update_pause();
                                a.retarget(now_ms());
                            });
                        }
                    }
                    _ => {}
                }
                return LRESULT(1);
            }
            WM_WTSSESSION_CHANGE => drop(with(|a| {
                match wp.0 as u32 {
                    WTS_SESSION_LOCK => a.locked = true,
                    WTS_SESSION_UNLOCK => {
                        a.locked = false;
                        settle_later(hwnd);
                    }
                    _ => return,
                }
                a.update_pause();
            })),
            WM_COPYDATA => {
                let d = &*(lp.0 as *const COPYDATASTRUCT);
                if d.dwData == integration::COPYDATA_ID
                    && !d.lpData.is_null()
                    && d.cbData <= 1 << 20
                {
                    let bytes =
                        std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize);
                    if let Ok(s) = serde_json::from_slice(bytes) {
                        with(|a| a.engine.send(Msg::StatusLine(Box::new(s))));
                    }
                }
                return LRESULT(1);
            }
            WM_ENDSESSION if wp.0 != 0 => drop(with(App::save)),
            WM_DESTROY => {
                popover::close(); // Its drawing objects must go before the thread does.
                with(|a| {
                    a.save();
                    a.engine.send(Msg::Quit);
                    let _ = Shell_NotifyIconW(NIM_DELETE, &a.tray());
                    let _ = WTSUnRegisterSessionNotification(hwnd);
                });
                PostQuitMessage(0);
            }
            _ if msg == TASKBAR_CREATED.load(Relaxed) => {
                // Explorer or another shell started: the tray is empty and the desktop is new.
                settle_later(hwnd);
                with(|a| {
                    a.add_tray();
                    a.restack();
                });
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_desktops_look_like_desktops() {
        let ex = |v: u32| WINDOW_EX_STYLE(v);
        let popup = WINDOW_STYLE(0x9600_0000);
        // Styles read from real windows: WacOS's desktop, its Mission Control and a window shadow.
        assert!(looks_like_desktop(popup, ex(0x80)));
        assert!(!looks_like_desktop(popup, ex(0x0020_00A8)));
        assert!(!looks_like_desktop(popup, ex(0x0808_00A0)));
        // A borderless game, and a maximised program.
        assert!(!looks_like_desktop(popup, ex(0)));
        assert!(!looks_like_desktop(WINDOW_STYLE(0x15CF_0000), ex(0x100)));
    }

    #[test]
    fn the_open_card_steps_aside_for_the_sibling() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let work = rect(0, 0, 1920, 1200);
        let at = |x, other| beside(x, 420, 404, 780, &other, &work, 0, 12);
        // As found on the desktop: the monitor above the closed card, at the right edge.
        assert_eq!(at(1516, rect(1516, 528, 1920, 724)), 1516 + 12 - 404);
        assert_eq!(at(20, rect(0, 528, 404, 724)), 392, "to the right");
        assert_eq!(at(1516, rect(1000, 528, 1404, 724)), 1516, "no overlap");
        assert_eq!(at(1516, rect(1516, 100, 1920, 400)), 1516, "above it");
        assert_eq!(at(700, rect(100, 528, 1800, 724)), 700, "no room");
    }

    #[test]
    fn off_screen_positions_are_pulled_into_view() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(clamp(5000, -300, 400, 200, &work, 0), (1520, 0));
        assert_eq!(clamp(100, 100, 400, 200, &work, 0), (100, 100));
        // Larger than the screen: keep the top-left corner visible.
        assert_eq!(clamp(50, 50, 3000, 2000, &work, 0), (0, 0));
    }
}
