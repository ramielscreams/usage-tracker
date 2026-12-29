# Usage Widget

A small Windows 11 desktop widget that shows how much of your Claude and ChatGPT allowance is left, and when it resets, with NVIDIA's API limits next to them. It covers Claude, Claude Code, ChatGPT, OpenAI Codex and the models NVIDIA hosts.

![Medium, dark](docs/screenshots/medium-dark.png) ![Medium, light](docs/screenshots/medium-light.png)

- One 1.8 MB executable. No runtime, browser engine or administrator rights needed.
- Every percentage comes from the provider. Nothing is estimated, and old values are marked.
- It never sends a prompt, so checking uses none of your allowance.
- It never reads your sign-in files or conversations. An NVIDIA API key is kept in Windows Credential Manager and sent to NVIDIA only.

## Install

You need 64-bit Windows 11, plus Claude Code or the Codex CLI, already signed in, or an NVIDIA API key.

Download `UsageWidget-<version>-x64.zip` from [Releases](https://github.com/ramielscreams/usage-tracker/releases/latest) and unpack it. The release page lists the SHA-256 of the file.

**Portable:** run `usage-widget.exe`.

**Installed** (current user, with a Start menu entry), from the unpacked folder:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

Add `-Startup` to start it when you sign in. To update, run the new version's `install.ps1`; settings are kept. The program is not code-signed, so Windows may ask before the first run.

**Remove:** Settings > Apps > Installed apps > Usage Widget. This also restores the Claude Code status line, if you had connected it, and deletes the widget's settings.
For the portable version, turn off *Launch at startup* and *Claude Code status line feed* in the menu, quit, then delete the file and `%LOCALAPPDATA%\UsageWidget`.

## Use

| Action | Result |
|---|---|
| Click | Show or hide details |
| Drag | Move; snaps to screen edges |
| Right-click, or right-click the tray icon | Menu |
| Hover over the tray icon | Summary |

The menu has Refresh, NVIDIA models, Widget size, Appearance, Always on top, Lock position, Click-through, Notifications, Launch at startup, Integration settings, Diagnostics, Hide widget and Quit. With click-through on, use the tray icon.

What the display means:

- **Colour:** green, then orange, then red as an allowance runs low.
- **Grey with "As of 14:05":** the last confirmed value. It has not been confirmed since then.
- **"—" with "Updating":** the window has reset and the new value is not in yet.
- **An empty ring with "—" and "Max 10,000":** NVIDIA publishes this limit but does not report how much of it is used. [Why](docs/NVIDIA.md)
- **Notifications:** at 75%, 90% and 100% used, and when a limit that passed 75% resets. Each appears once per window.

## Configure

Everything is in the menu. The choices are saved in `%LOCALAPPDATA%\UsageWidget\settings.json`, together with the last confirmed figures. No password, token or key is in it.

| Environment variable | Effect |
|---|---|
| `CLAUDE_CONFIG_DIR`, `CODEX_HOME` | Respected, if you keep Claude Code's or Codex's folder somewhere else |
| `NVIDIA_API_KEY` | Used for NVIDIA, unless you save a key in the widget |
| `USAGE_WIDGET_DATA` | Another folder for the widget's settings; used by the tests |

**NVIDIA.** With `NVIDIA_API_KEY` set there is nothing to do. Otherwise choose *Integration settings > NVIDIA API key* and paste your key into Windows' password dialog; it goes to Windows Credential Manager. Leave the field empty to remove it.

*NVIDIA models* in the menu lists what NVIDIA hosts and which models are running, with search, filters and favourites. Escape goes back.

![Details](docs/screenshots/medium-dark-details.png) ![NVIDIA models](docs/screenshots/medium-light-models.png)

## Supported integrations

| Product | Shown | Source |
|---|---|---|
| Claude, Claude Code | Session and weekly limits, model limits, resets, share per product, tokens on this PC | Installed `claude.exe` (2.1.355 tested) and its session files |
| ChatGPT, Codex | Session and weekly limits, resets, credits, tokens | Installed `codex.exe` (0.177.3 tested) and its session files |
| NVIDIA API | Daily and per-minute limits, key and membership, hosted models and their state. No usage: NVIDIA does not report it. [Details](docs/NVIDIA.md) | NVIDIA's servers, with your API key |
| Claude Code status line | Faster updates, context window, cost estimate | Optional, off by default |
| Desktops | Explorer, and WacOS (build 72 tested) | [Details](docs/WACOS.md) |

For Claude and ChatGPT nothing needs setting up. The widget asks the installed `claude.exe` and `codex.exe` for account usage and follows the session files they already write.

**Optional: Claude Code status line feed** (Integration settings). It adds the context window size and Claude Code's own cost estimate, and updates limits as soon as a terminal session gets a reply. It is off by default.

- It changes only `statusLine` in Claude Code's `settings.json`. A status line you already have keeps running and gets exactly the same input.
- Turning it off puts your previous command back. Other edits you made in the meantime stay.
- Keeping an existing status line needs Git for Windows. Without it, the widget declines and changes nothing.
- It only helps with sessions in a terminal. The Claude desktop app draws no status line.

## Architecture

One Rust process, no browser engine. One thread gathers the figures: it runs the providers' commands briefly, follows their session files and publishes a snapshot. The other draws it with Direct2D in software and handles the desktop, tray and menu. Nothing is redrawn until a displayed value changes. More in [ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Performance

Release build on an Intel Core i7-14650HX with Windows 11 build 26300:

| | Result |
|---|---|
| Start to visible | about 0.2 s |
| Memory, private | 8–10 MB (40 MB with shared Windows libraries) |
| CPU, quiet | 0–0.2% of one core |
| GPU, disk writes when idle | 0 |
| New log entry to screen | about 0.3 s |
| **Provider commands, per read** | **`claude.exe` up to 186 MB for 2 s; `codex.exe` writes 612 KB** |

The widget starts those commands at most every 15 minutes, or every 3 minutes for Claude while Claude Code is working. Method and details: [BENCHMARKS.md](docs/BENCHMARKS.md).

## Build

Needs only a project-local Rust toolchain, no Visual Studio. After the [one-time setup](docs/BUILD.md):

```bash
. ./env.sh
cargo test
cargo build --release
```

`tools\package.ps1` then creates the program folder and zip in `dist`.

## Troubleshooting

| Problem | What to do |
|---|---|
| Running, but nothing on the desktop | Close or move windows covering it, or turn on *Always on top* from the tray icon. Start the program again to show a hidden widget. Version 1.0.0 could hide under WacOS: update |
| It ignores the mouse | *Click-through* is on. Turn it off from the tray icon's menu |
| "Signed out" | Sign in with `claude` or `codex` in a terminal, then choose Refresh |
| "Not installed" | Install Claude Code or the Codex CLI. The ChatGPT and Claude apps alone are not enough |
| "Unavailable", or grey figures | The provider did not answer. Check the connection and update the CLI; *Diagnostics* in the menu names the reason |
| Windows warns before the first run | The program is not code-signed. Compare the zip's SHA-256 with the release page: `Get-FileHash <file>` |
| NVIDIA: "No API key" | Add it under *Integration settings*, or set `NVIDIA_API_KEY` |
| NVIDIA: "Key refused" | The key is wrong, expired or deleted. Create one on build.nvidia.com and save it |
| Start over | Quit, delete `%LOCALAPPDATA%\UsageWidget\settings.json`, start again |

## Limitations

- The Claude reading uses a Claude Code interface that Anthropic marks **experimental**. If it changes, the widget shows "Unavailable" rather than a wrong number.
- NVIDIA reports no usage, remaining allowance, credits or resets for an API key, so the widget shows none. Its published limits are "up to" and can be lower for a model.
- Neither Anthropic nor OpenAI reports token counts for normal Claude or ChatGPT chats.
- Use on another device appears at the next read: at most 15 minutes, or 3 minutes while Claude Code is working. Local Codex use appears within a second.
- The background is a blurred copy of your wallpaper, not live blur of what is behind it. Windows' own blur rendered as flat black on the test PC.
- Not tested: several monitors, mixed scaling, virtual desktops and real sleep. The messages Windows sends in those cases were tested.

More: [capability and accuracy](docs/CAPABILITIES.md) · [NVIDIA](docs/NVIDIA.md) · [architecture](docs/ARCHITECTURE.md) · [benchmarks](docs/BENCHMARKS.md) · [building](docs/BUILD.md) · [WacOS](docs/WACOS.md) · [project report](docs/REPORT.md)

## Licence

[MIT](LICENSE). The Inter typeface is under the [SIL Open Font License](assets/fonts/Inter-LICENSE.txt). This is an independent project, not affiliated with Anthropic, OpenAI or NVIDIA; their names and logos belong to them.
