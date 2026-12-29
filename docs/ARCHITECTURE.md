# Architecture

One Rust process with two long-lived threads of its own.

```
 file changes ─┐                                    ┌─ layered window (Direct2D, software)
 claude.exe  ──┤  engine thread  ── snapshot ──▶ UI thread ─ tray icon, notifications
 codex.exe   ──┤  (one wait call)                   └─ menu, drag, system events
 status line ──┘
```

| File | Role |
|---|---|
| `model.rs` | Limits, freshness, and which report replaces which |
| `engine.rs` | When to ask and what to read; publishes snapshots |
| `claude.rs`, `codex.rs` | One adapter per provider: account query and local records |
| `watch.rs`, `tail.rs`, `child.rs` | Folder watching, reading appended lines, running a CLI briefly |
| `ui.rs`, `gfx.rs`, `backdrop.rs`, `icons.rs` | Layout, drawing, wallpaper material, product icons |
| `window.rs`, `alerts.rs`, `startup.rs`, `settings.rs`, `integration.rs` | Desktop behaviour and settings |

## Decisions

**Three sections, two sources.** ChatGPT and Codex are separate sections that refer to one OpenAI reading, so there is one `codex.exe` query, one gauge value and one notification. Hiding a section changes only the drawing; the reading stops when both are hidden. All sections go through the same drawing code. ChatGPT gets the general limits, and only on plans that share them; limits for single models and local activity belong to Codex. See [the accounting](CAPABILITIES.md#two-allowances-four-products).

**The Codex logo comes from inside the app.** The installed Codex app shows ChatGPT's icon to Windows and carries the Codex logo in its packed files. The widget reads that one entry once and keeps a copy next to its settings. Like the other icons it is not part of this repository. Without the app, a letter stands in.

**Ask through the installed CLIs.** Anthropic does not allow third-party programs to use subscription sign-ins, so the widget never touches credentials or private endpoints. The CLIs run for one to two seconds, send no prompt, and are ended with the widget.

**Date Claude's answers from its own record.** Claude Code repeats its last answer for about a minute, and for as long as it is offline, without saying so. It rewrites a record in `~/.claude.json` at every real fetch. The widget reads that record after each query: a repeated answer keeps its original time, and one older than 90 seconds counts as a failed read.

**Follow open logs directly.** Windows reports an append only when the folder entry is updated, which can wait until the writer closes the file, and Codex keeps its log open. For 30 minutes after a log grows, its real length is checked every 0.8 s.

**Software-drawn layered window.** Five approaches were built and measured ([results](../experiments/render-bench/RESULTS.md)). This one used the least memory and no GPU. The program sleeps until a displayed value changes; there is no frame loop.

**Plain Direct2D 1.0, and icons read from app packages.** The 1.1 interfaces and the Shell's icon loader pulled in Direct3D and the Windows UI stack. Dropping both cut private memory from 14.7 to about 8 MB.

**Always directly above the desktop window.** Show Desktop lifts the desktop over every normal window. The widget follows it both ways and never needs to be "topmost" for that.

**Several windows can be "the desktop".** Shells such as WacOS cover Explorer's desktop with a full-screen window of their own. The widget sits above the highest one on its screen: Explorer's, WacOS's, or any full-screen window with a desktop's style (borderless, no owner, not on the taskbar, not layered, click-through or always on top). Windows reports each time a window is shown, hidden or reordered, and one check follows each burst, so nothing is polled. The widget has no parent window, so a shell that closes cannot take it down. With no desktop at all it stays on screen as an ordinary window. See [the WacOS report](WACOS.md).

**Wallpaper material instead of live blur.** All six composition variants tried rendered black or flat on the test PC. A blurred copy of the wallpaper looks the same everywhere and costs nothing while idle.

## Privacy

Session files are filtered line by line: only rows with usage records are parsed, and only their numbers, model, IDs and times are kept in memory. The settings file holds the last limits, a hash of the account ID, and preferences. Nothing is logged or sent.
