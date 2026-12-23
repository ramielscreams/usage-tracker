# The widget was running but invisible under WacOS

23 December 2026. Fixed in version 1.0.1. Tested on Windows 11 build 26300.10253 with WacOS build 72.

## Cause

WacOS keeps Explorer running and covers its desktop with a full-screen window of its own, class `SequoiaMesa`. The widget only knew Explorer's desktop (`Progman` and `WorkerW`), so it placed itself directly above that, which is **underneath** the WacOS desktop.

| Evidence | Result |
|---|---|
| Order of windows with version 1.0.0, top to bottom | `SequoiaMesa`, widget, `Progman` |
| What Windows reported | Window valid, visible, on screen at 1516,0, drawn correctly |
| Widget pixels actually on screen, clear desktop | **0%** |
| Time from start to being covered | 1–2 ms, by the widget's own stacking step |
| Same program with "Always on top" | 100% of pixels on screen |
| WacOS log, 13:36:03 | "Explorer in the background; the Shell's desktop stays on top of its" (translated) |

**Why it came and went.** WacOS lowers its desktop to the bottom at times and raises it when it is clicked. If it was lowered after the widget had settled, the widget showed. The next raise, WacOS restart or widget restart could hide it again.

**The Windows update was not the cause.** Explorer's own window structure is the standard one, version 1.0.0 works on build 26300.10253 once the WacOS desktop is out of the way, and the fault can be reproduced with stand-in windows and no WacOS. The update did restart the PC and WacOS, which changed the starting order.

**Ruled out:** window creation, position, scaling, transparency, drawing, the single-instance check, a hang and missing files. The earlier post-install check missed the fault because it asked the window for its picture, which works even when the window is covered.

## Changes

All in `src/window.rs`.

| Change | Effect |
|---|---|
| Recognises any desktop on its screen, and sits above the highest | Works with Explorer, WacOS, and shells that rename their window |
| Listens for windows being shown, hidden or reordered | Follows a desktop that starts, stops or moves without a focus change |
| Checks everything again 1.5 s after sign-in, wake, unlock, screen changes and a shell start | Covers late starters |
| Without any desktop, stays where it is | Visible as an ordinary window |
| Comes back if another program hides it | No invisible process |
| Adds the tray icon again if it is missing | Covers a taskbar that was not ready |
| "Always on top" is applied once, not after every focus change | No longer covers other programs' menus |

There is no polling, extra thread or logging, and WacOS, Windows and their settings were not changed.

## Tests

| Test | Version 1.0.0 | Version 1.0.1 |
|---|---|---|
| Stacking, 25 checks (`tools\stacking.ps1`) | 11 failed | All pass, settled within about 0.3 s |
| Desktop behaviour, 23 checks | Not run with the new checks | All pass |
| Clear desktop under WacOS, pixels on screen | 0% | 100% |
| WacOS closed, then started again | – | Follows both times |
| Explorer restarted, with and without WacOS | – | Recovers; tray icon registered again |

## Performance

| | 1.0.0 | 1.0.1 |
|---|---|---|
| Start to visible, 7 alternating launches | median 208 ms | median 203 ms |
| Private memory | 7.4–8.1 MB | 7.8–8.7 MB |
| CPU, nothing to read, 3 alternating runs | 0.13–0.18% of one core | 0.10–0.16% |
| CPU with agents working | 0.25% of one core | 0.29% |
| Log entry to screen | 285–313 ms (first 703) | 289–307 ms (first 621) |
| GPU, bytes written while idle | 0, 0 | 0, 0 |
| CPU on the real desktop, providers off | 0.13% of one core | 0.13% |
| CPU with about 42 forced window changes a second | 1.9% of one core | 2.5% |

## Limits

- Not tested: a real sign-in after a restart, real sleep, several monitors, mixed scaling and virtual desktops. Late shells, screen and wake messages were tested.
- A shell not known by name whose desktop is layered or click-through would not be recognised. "Always on top" works there.
- Like any desktop widget, it is covered by open windows. WacOS's own widgets are above it if they overlap.

## Going back

On the PC where this was fixed, the previous source, program and settings are in `backups\2026-12-23-before-wacos-fix`; run `install.ps1` from its `installed` folder. That folder is not published, because it holds account usage.
