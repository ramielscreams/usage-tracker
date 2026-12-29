# Usage Widget

A small Windows 11 desktop widget that shows how much of your Claude, ChatGPT and Codex allowance is left, and when it resets. It also sets which model and reasoning effort new Claude Code and Codex sessions start with.

![Medium, dark](docs/screenshots/medium-dark.png)

![Medium, light](docs/screenshots/medium-light.png)

- One 1.8 MB executable. No runtime, browser engine or administrator rights needed.
- Every percentage comes from the provider. Nothing is estimated, and old values are marked.
- It never sends a prompt, so neither checking nor choosing a model uses your allowance.
- It makes no network requests of its own and never reads your sign-in files.

## Install

You need 64-bit Windows 11, plus Claude Code and/or the Codex CLI, already signed in.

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
| Click | Show or hide details of every section, with the model controls |
| Drag | Move; snaps to screen edges |
| Right-click, or right-click the tray icon | Menu |
| Hover over the tray icon | Summary |

The menu has Refresh, Show details, Model and reasoning, Widget size, Appearance, Always on top, Lock position, Click-through, Notifications, Launch at startup, Integration settings, Diagnostics, Hide widget and Quit. With click-through on, use the tray icon.

What the display means:

- **The same figure for ChatGPT and Codex:** on Plus, Pro and Business, OpenAI gives both [one shared allowance](https://help.openai.com/en/articles/20001625). Each section shows it, and what is known about that product alone is in its details. On other plans the figure is only shown for Codex.
- **Colour:** green, then orange, then red as an allowance runs low.
- **Grey with "As of 14:05":** the last confirmed value. It has not been confirmed since then.
- **"—" with "Updating":** the window has reset and the new value is not in yet.
- **Notifications:** at 75%, 90% and 100% used, and when a limit that passed 75% resets. Each appears once per window, and once for ChatGPT and Codex together.

## Choose model and reasoning

![Details with the model controls](docs/screenshots/medium-dark-details.png)

Click the widget to open the details. Claude Code and Codex each have a model field and a row of reasoning levels, filled with what your account and version offer. A choice is saved at once, and *Undo* takes it back.

- **It applies to new sessions, not to running ones.** Neither tool lets another program change a session that is open. The details show separately which model the newest session uses.
- **Claude Code:** new sessions in a terminal. Sessions in the Claude desktop app get their model from the app's own selector.
- **Codex:** new threads in the CLI, and in the Codex app unless you choose another model there.
- **Every model keeps its own level.** Switching back restores it.
- **Max for Claude Code is greyed out**, because Claude Code accepts it only inside a session: type `/effort max` there.
- **Claude and ChatGPT chats:** their apps have no interface for this. *Open* brings up the app.

The line below the controls says how things stand: *Saved*, *Pending*, *Overridden by …* or the reason for a failure. *Saved* means the value was read back from the tool's own settings.

![List of models](docs/screenshots/medium-dark-models.png)

By keyboard: tray icon, menu, *Model and reasoning*. In the list, type to search, use the arrow keys, Enter to choose and Esc to close.

## Configure

Everything is in the menu. *Integration settings* shows or hides Claude, ChatGPT and Codex separately. The choices are saved in `%LOCALAPPDATA%\UsageWidget\settings.json`, together with the last confirmed figures. No password or token is stored.

For the model controls the widget changes two settings of each tool and nothing else: `model` and `modelSettings.<model>.effortLevel` in Claude Code's `settings.json`, and `model` and `model_reasoning_effort` in Codex's `config.toml`, which Codex itself edits. The previous Claude values are kept in `claude-model-backup.json` in the widget's folder.

| Environment variable | Effect |
|---|---|
| `CLAUDE_CONFIG_DIR`, `CODEX_HOME` | Respected, if you keep Claude Code's or Codex's folder somewhere else |
| `USAGE_WIDGET_DATA` | Another folder for the widget's settings; used by the tests |

## Supported integrations

| Product | Shown | Source |
|---|---|---|
| Claude, Claude Code | Session and weekly limits, model limits, resets, share per product, tokens on this PC | Installed `claude.exe` (2.1.355 tested) and its session files |
| ChatGPT | Session and weekly limits, resets, credits, account tokens per day | Installed `codex.exe` (0.177.3 tested) |
| Codex | The same limits, model limits, tokens and context on this PC, running sessions | The same reading, and its session files |
| Claude Code status line | Faster updates, context window, cost estimate | Optional, off by default |
| Desktops | Explorer, and WacOS (build 72 tested) | [Details](docs/WACOS.md) |

Nothing needs setting up. The widget asks the installed `claude.exe` and `codex.exe` for account usage and follows the session files they already write.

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
| Memory, private | about 8 MB (39 MB with shared Windows libraries) |
| CPU, quiet | 0.10–0.16% of one core |
| GPU, disk writes when idle | 0 |
| New log entry to screen | about 0.3 s |
| **Provider commands, per read** | **`claude.exe` up to 186 MB for 2 s; `codex.exe` writes 631 KB** |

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
| Start over | Quit, delete `%LOCALAPPDATA%\UsageWidget\settings.json`, start again |

## Limitations

- Running sessions keep their model. A model set for one project, by your organisation, or with a start option wins over the widget's choice.
- The widget sees `ANTHROPIC_MODEL` and `CLAUDE_CODE_EFFORT_LEVEL` only if they are set for your Windows account, not in one terminal.
- The model list announces its entries through the window title only; there is no full screen reader support.
- The Claude reading uses a Claude Code interface that Anthropic marks **experimental**. If it changes, the widget shows "Unavailable" rather than a wrong number.
- Neither provider reports token counts for normal Claude or ChatGPT chats.
- Use on another device appears at the next read: at most 15 minutes, or 3 minutes while Claude Code is working. Local Codex use appears within a second.
- The background is a blurred copy of your wallpaper, not live blur of what is behind it. Windows' own blur rendered as flat black on the test PC.
- Not tested: several monitors, mixed scaling, virtual desktops and real sleep. The messages Windows sends in those cases were tested.

More: [capability and accuracy](docs/CAPABILITIES.md) · [architecture](docs/ARCHITECTURE.md) · [benchmarks](docs/BENCHMARKS.md) · [building](docs/BUILD.md) · [WacOS](docs/WACOS.md) · [project report](docs/REPORT.md)

## Licence

[MIT](LICENSE). The Inter typeface is under the [SIL Open Font License](assets/fonts/Inter-LICENSE.txt). The chevron and the check mark follow [Lucide](assets/icons/Lucide-LICENSE.txt) (ISC). This is an independent project, not affiliated with Anthropic or OpenAI; their names and logos belong to them.
