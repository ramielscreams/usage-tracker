# Usage Widget

A small Windows 11 desktop widget that shows how much of your Claude and ChatGPT allowance is left, and when it resets, next to your use of NVIDIA's models through OpenCode. It covers Claude, Claude Code, ChatGPT, OpenAI Codex and every model on NVIDIA's API.

![Medium, dark](docs/screenshots/medium-dark.png) ![Medium, light](docs/screenshots/medium-light.png)

- One 1.9 MB executable. No runtime, browser engine or administrator rights needed.
- Every percentage comes from the provider. Nothing is estimated, and old values are marked.
- It never sends a prompt, so checking uses none of your allowance.
- It never reads your sign-in files or conversations. Its only request of its own fetches NVIDIA's public list of models once a day, without a key.

## Install

You need 64-bit Windows 11, plus Claude Code, the Codex CLI or OpenCode, already signed in.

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
| Click on NVIDIA | Usage by model, and the list of all models |
| Drag | Move; snaps to screen edges |
| Right-click, or right-click the tray icon | Menu |
| Hover over the tray icon | Summary |

The menu has Refresh, NVIDIA models, Widget size, Appearance, Always on top, Lock position, Click-through, Notifications, Launch at startup, Integration settings, Diagnostics, Hide widget and Quit. With click-through on, use the tray icon.

What the display means:

- **Colour:** green, then orange, then red as an allowance runs low.
- **Grey with "As of 14:05":** the last confirmed value. It has not been confirmed since then.
- **"—" with "Updating":** the window has reset and the new value is not in yet.
- **Dots around the NVIDIA icon:** the hours of today, lit when requests were made. NVIDIA reports no limits, so there is no gauge.
- **Notifications:** at 75%, 90% and 100% used, and when a limit that passed 75% resets. Each appears once per window. For NVIDIA, when a request is refused, at most once an hour per model and reason.

## Configure

Everything is in the menu. The choices are saved in `%LOCALAPPDATA%\UsageWidget\settings.json`, together with the last confirmed figures. No password or token is stored.

| Environment variable | Effect |
|---|---|
| `CLAUDE_CONFIG_DIR`, `CODEX_HOME` | Respected, if you keep Claude Code's or Codex's folder somewhere else |
| `USAGE_WIDGET_DATA` | Another folder for the widget's settings; used by the tests |

**NVIDIA models.** The list can be searched by name, developer or type and filtered; a click on a model shows its size, access and use, and the star marks a favourite. In the menu, *NVIDIA models* opens it ready for typing. Escape goes back.

![NVIDIA usage](docs/screenshots/medium-dark-nvidia.png) ![NVIDIA models](docs/screenshots/medium-light-models.png)

## Supported integrations

| Product | Shown | Source |
|---|---|---|
| Claude, Claude Code | Session and weekly limits, model limits, resets, share per product, tokens on this PC | Installed `claude.exe` (2.1.355 tested) and its session files |
| ChatGPT, Codex | Session and weekly limits, resets, credits, tokens | Installed `codex.exe` (0.177.3 tested) and its session files |
| NVIDIA API, through OpenCode | Requests, tokens, failures and rate-limit events per model; all hosted models. [Details](docs/NVIDIA.md) | OpenCode's local database (Desktop 2.6.7 tested), NVIDIA's public model list |
| Claude Code status line | Faster updates, context window, cost estimate | Optional, off by default |
| Desktops | Explorer, and WacOS (build 72 tested) | [Details](docs/WACOS.md) |

Nothing needs setting up. The widget asks the installed `claude.exe` and `codex.exe` for account usage and follows the session files they already write. OpenCode's records are read directly; OpenCode does not need to run.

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
| CPU, quiet | 0–0.4% of one core |
| GPU, disk writes when idle | 0 |
| New log entry to screen | about 0.3 s; OpenCode request 0.4 s |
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
| NVIDIA: "No OpenCode data" | OpenCode has not been used by this Windows account, or its data folder was moved without `XDG_DATA_HOME` |
| NVIDIA: "Not available" | NVIDIA refused the last request (404 or 410): the model is not open to your account, or is gone |
| Start over | Quit, delete `%LOCALAPPDATA%\UsageWidget\settings.json`, start again |

## Limitations

- The Claude reading uses a Claude Code interface that Anthropic marks **experimental**. If it changes, the widget shows "Unavailable" rather than a wrong number.
- NVIDIA reports no limits, credits or resets, so none are shown. Use of the same key outside OpenCode is not visible.
- Neither Anthropic nor OpenAI reports token counts for normal Claude or ChatGPT chats.
- Use on another device appears at the next read: at most 15 minutes, or 3 minutes while Claude Code is working. Local Codex use appears within a second.
- The background is a blurred copy of your wallpaper, not live blur of what is behind it. Windows' own blur rendered as flat black on the test PC.
- Not tested: several monitors, mixed scaling, virtual desktops and real sleep. The messages Windows sends in those cases were tested.

More: [capability and accuracy](docs/CAPABILITIES.md) · [NVIDIA](docs/NVIDIA.md) · [architecture](docs/ARCHITECTURE.md) · [benchmarks](docs/BENCHMARKS.md) · [building](docs/BUILD.md) · [WacOS](docs/WACOS.md) · [project report](docs/REPORT.md)

## Licence

[MIT](LICENSE). The Inter typeface is under the [SIL Open Font License](assets/fonts/Inter-LICENSE.txt). This is an independent project, not affiliated with Anthropic, OpenAI, NVIDIA or OpenCode; their names and logos belong to them.
