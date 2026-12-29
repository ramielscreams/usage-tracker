# Architecture

One Rust process with two long-lived threads of its own.

```
 file changes ─┐                                    ┌─ layered window (Direct2D, software)
 claude.exe  ──┤  engine thread  ── snapshot ──▶ UI thread ─ tray icon, notifications
 codex.exe   ──┤  (one wait call)                   └─ menu, drag, system events
 status line ──┤
 NVIDIA      ──┘
```

| File | Role |
|---|---|
| `model.rs` | Limits, freshness, and which report replaces which |
| `engine.rs` | When to ask and what to read; publishes snapshots |
| `claude.rs`, `codex.rs` | One adapter per provider: account query and local records |
| `nvidia.rs` | NVIDIA adapter: account, published limits, hosted models |
| `net.rs`, `secret.rs` | HTTPS through WinHTTP; the API key in Credential Manager |
| `watch.rs`, `tail.rs`, `child.rs` | Folder watching, reading appended lines, running a CLI briefly |
| `panel.rs` | The list of NVIDIA's models |
| `ui.rs`, `gfx.rs`, `backdrop.rs`, `icons.rs` | Layout, drawing, wallpaper material, product icons |
| `window.rs`, `alerts.rs`, `startup.rs`, `settings.rs`, `integration.rs` | Desktop behaviour and settings |

## Decisions

**Ask through the installed CLIs.** Anthropic does not allow third-party programs to use subscription sign-ins, so the widget never touches credentials or private endpoints. The CLIs run for one to two seconds, send no prompt, and are ended with the widget.

**Date Claude's answers from its own record.** Claude Code repeats its last answer for about a minute, and for as long as it is offline, without saying so. It rewrites a record in `~/.claude.json` at every real fetch. The widget reads that record after each query: a repeated answer keeps its original time, and one older than 90 seconds counts as a failed read.

**Follow open logs directly.** Windows reports an append only when the folder entry is updated, which can wait until the writer closes the file, and Codex keeps its log open. For 30 minutes after a log grows, its real length is checked every 0.8 s.

**WinHTTP for NVIDIA.** It is part of Windows, follows its proxy settings and adds nothing to the download. A `curl.exe` started for the purpose would show the key on its command line. Redirects are off, so the key cannot travel on.

**Three equal providers.** Claude, ChatGPT and NVIDIA are the same `Provider` type and go through the same rings, rows, details and notifications. What NVIDIA does not report leaves the standard gauge empty; there is no drawing code of its own. See [NVIDIA](NVIDIA.md).

**The picture tells what can be clicked.** While drawing, the pages note each area and what it does, so a click always matches what is on screen.

**Software-drawn layered window.** Five approaches were built and measured ([results](../experiments/render-bench/RESULTS.md)). This one used the least memory and no GPU. The program sleeps until a displayed value changes; there is no frame loop.

**Plain Direct2D 1.0, and icons read from app packages.** The 1.1 interfaces and the Shell's icon loader pulled in Direct3D and the Windows UI stack. Dropping both cut private memory from 14.7 to about 8 MB.

**Always directly above the desktop window.** Show Desktop lifts the desktop over every normal window. The widget follows it both ways and never needs to be "topmost" for that.

**Several windows can be "the desktop".** Shells such as WacOS cover Explorer's desktop with a full-screen window of their own. The widget sits above the highest one on its screen: Explorer's, WacOS's, or any full-screen window with a desktop's style (borderless, no owner, not on the taskbar, not layered, click-through or always on top). Windows reports each time a window is shown, hidden or reordered, and one check follows each burst, so nothing is polled. The widget has no parent window, so a shell that closes cannot take it down. With no desktop at all it stays on screen as an ordinary window. See [the WacOS report](WACOS.md).

**Wallpaper material instead of live blur.** All six composition variants tried rendered black or flat on the test PC. A blurred copy of the wallpaper looks the same everywhere and costs nothing while idle.

## Privacy

Session files are filtered line by line: only rows with usage records are parsed, and only their numbers, model, IDs and times are kept in memory. The settings file holds the last limits, a hash of the account ID, and preferences. Nothing is logged. The only requests the widget makes itself go to NVIDIA, with your NVIDIA key where the account is concerned, and carry nothing else about you.
