# Project report

23 December 2026, version 1.0.0. Version 1.0.1 fixes the widget being hidden under WacOS: see [the WacOS report](WACOS.md). Version 1.2.0 adds NVIDIA as a third provider: see [its page](NVIDIA.md) and the last section here.

## What was built

A native Windows 11 widget in Rust: one 1.67 MB executable in three sizes, light and dark, showing live Claude and ChatGPT allowances with the products that share them. Also included: a per-user installer, tests, measurement scripts and documentation.

## Who did what

| Contributor | Work | Outcome |
|---|---|---|
| Claude (main) | Research, design, all shipped code, testing, packaging, documents | |
| Codex | Five drawing prototypes | Written but never built; Claude fixed the toolchain, rewrote and measured them |
| Codex | First code review, 14 findings | Most accepted. Rejected with evidence: file replacement on Windows, reasoning tokens |
| Claude review agent | Search for silent failures, 13 findings | Accepted; led to stricter marking of old values |
| Codex | Second code review, 7 findings | 3 accepted, 4 rejected (below) |

**Second Codex review**

| Finding | Decision |
|---|---|
| Removing the status line feed discards edits made meanwhile | Fixed, with a test |
| A simultaneous edit of Claude Code's settings could be overwritten | Fixed, with a test: the file is compared just before writing. A gap of milliseconds remains |
| Folders created after start are noticed only after 15 minutes | Fixed: checked every minute |
| A new limit could be dated too old | Rejected: a real fetch rewrites the record before the answer is dated (measured) |
| An answer without limits could be read as offline | Rejected: refused before that step |
| Old figures stay if the new account has no ID | Rejected: a full read replaces every figure |
| Two stacking passes per window change | Kept: the first avoids flicker |

Main tools: Rust, clippy, PowerShell and Node.js test scripts, Codex CLI, Claude review agents, and Windows performance counters.

## Problems found by testing

1. **Claude Code repeats old answers when offline, without saying so.** The widget would have shown them as live. Answers are now dated from Claude Code's own record.
2. **Windows does not report appends to a log that stays open.** Codex works that way. Such logs are now followed directly.
3. **Show Desktop hid the widget** when the desktop already had the focus. Stacking was redesigned.
4. **After a reset, a repeated answer could leave "Updating" on screen for 15 minutes.** Seen during a real reset; the widget now asks again after a minute.
5. **Memory was twice what it needed to be**, because of two Windows libraries.

## Validation

| Area | How | Result |
|---|---|---|
| Rules and parsers | 46 automated tests | Pass |
| Figures | Compared with direct queries to both providers | Match |
| Desktop behaviour | 23 checks on the packaged program | Pass |
| Shells and restarts | 25 stacking checks, and real WacOS and Explorer restarts | Pass |
| Offline, reconnect | Both commands run through a dead proxy | Values marked old; live again in 2 s |
| Signed out, not installed | Empty and missing setups | Stated, no numbers shown |
| Several agents, damaged and truncated records | Live, separate folders | Newest value wins; program keeps running |
| Session reset | Watched live | Old value removed at the reset, new one shown 6.5 s later |
| Account change, changed formats | Automated tests only | Pass |
| Install, upgrade, remove | In a real terminal | Nothing left behind; Claude Code settings unchanged |
| Performance | [Benchmarks](BENCHMARKS.md) | Met, except two helper targets |

## Open limitations

- The Claude reading depends on an interface Anthropic marks experimental.
- The provider commands exceed the memory target for about two seconds per read, and the daily write target. See the benchmarks.
- Not tested: several monitors, mixed scaling, virtual desktops, real sleep, a real account switch. Model-specific limits and paid extra usage were tested with fixtures only, because the test accounts have neither.
- The status line feed was tested in Git Bash and with direct input, but never switched on in the real Claude Code settings.
- No live blur, the menu follows Windows' own style, notifications use the tray, and the program is not code-signed.
- Tiled and spanned wallpapers use the plain card. A wallpaper slideshow updates the card only when Windows announces the change.
- Any program running as the same user could send the widget a false status line value.
- Screenshots use the debug build over a painted background, with invented figures, so that nothing private is captured. The drawing code is the same.

## Version 1.2.0: NVIDIA as an equal provider

29 December 2026. Version 1.1.0 had counted NVIDIA use from another program's records on the PC. That was incomplete by design and has been removed, with its database reader, model catalogue, usage page and hour dots. NVIDIA is now asked directly and uses the same rings, rows, details and notifications as Claude and ChatGPT.

The search for usage figures, with the answers of NVIDIA's servers, is on [its page](NVIDIA.md): there are none for an API key. Its published limits are shown, use is not.

| Check | Result |
|---|---|
| Automated tests | 56 pass |
| `tools\nvidia.ps1`, a stand-in for NVIDIA's servers | 31 of 31 |
| Behaviour and stacking, packaged program | 23 of 23 and 25 of 25 |
| Real account | Key, membership, limits, models and states read |
| Before and after | [Benchmarks](BENCHMARKS.md#version-120) |

One Claude agent researched NVIDIA's interfaces, Codex reviewed the change.

| Review finding | Decision |
|---|---|
| Limits that could not be read counted as a success | Fixed: a failed read, old figures marked |
| `claude.exe` and `codex.exe` inherited the NVIDIA key | Fixed: removed from their environment |
| A new key left the old account's figures on disk | Fixed |
| Off and on again during a read took the old answer | Fixed, for all three providers |
| The development build could be pointed at any server | Fixed: only at this PC |
| An empty entry in Credential Manager | Already handled |

Found by testing: a pause NVIDIA asks for was not recognised, and *Refresh* would have ignored it. Both fixed.

Not tested: a real refusal or pause from NVIDIA, and typing a key into Windows' password dialog, which other programs cannot operate. The processing of what is typed has a test. WacOS was not running; the stacking code is unchanged.
