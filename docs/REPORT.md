# Project report

23 December 2026, version 1.0.0. Version 1.0.1 fixes the widget being hidden under WacOS: see [the WacOS report](WACOS.md). Version 1.3.0 gives Codex its own section: see the end.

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

## Version 1.3.0: three sections

**Why the rollback was not visible.** The commit that removed the NVIDIA parts was in the repository, but nobody had installed it. Windows starts the installed copy in `%LOCALAPPDATA%\Programs\UsageWidget`, and that was still version 1.2.0. Starting another copy did not help: a second start only shows the widget that is already running.

- Codex has a section of its own. It shares one reading with ChatGPT; see [the accounting](CAPABILITIES.md#two-allowances-four-products).
- The released file contains no text of the NVIDIA, OpenCode, database or network parts, and the running widget has no network connection.
- **Status line input from PowerShell was dropped** if PowerShell put a byte order mark in front of it. Found because a check passed from one shell and failed from another; version 1.0.1 had the same fault.
- The reviews found that the large view overprinted itself with sections hidden, that model limits belonging to Codex appeared under ChatGPT, and that a plan was named wrongly. All fixed.

## Version 1.4.0: model and reasoning

What each product allows is in [the capability matrix](CAPABILITIES.md#model-and-reasoning-control).

| Area | How | Result |
|---|---|---|
| Rules, parsers, editing of settings | 67 automated tests | Pass |
| Controls end to end | 37 checks with the installed Claude Code and Codex and empty settings folders | Pass |
| Desktop behaviour, stacking, sections | 23, 25 and 19 checks | Pass |
| Appearance | Light and dark, details, lists, 100, 150 and 200% scaling, low screen | Inspected |

**Reviews.** A Claude agent reported eight defects and Codex four. Eleven were fixed, among them: a check of the model could ignore the waiting time after failed reads; the list stayed where the card had been; an effort could land on a model chosen elsewhere meanwhile; writing did not take Claude Code's lock. Not changed: "Saved" appears once the file was read back, before Claude Code itself has confirmed the value about a second later. If something overrides it, the text changes then.

**Found by testing.** The widget did not exit while a list was open, and one missing constant would have swallowed most window messages; the compiler warned about it. On the real desktop the sibling widget, System Monitor, covered the controls; the open card now steps aside for it. After a start, the saved figures waited for the list of models; they are shown first again.

**Checks that failed at times.** With somebody working on the PC, the desktop checks failed in some runs: "visible during Show Desktop" and the check next to an always-on-top window in 1.3.0 as well as in 1.4.0, the drag only in runs of 1.4.0. The drag was then repeated in turns, three times with each version, without a failure. The script now says when somebody else moved the mouse. The last full run of every suite passed.

**Not tested:** a real choice arriving in a new session, as that would use the allowance; several monitors; a policy of an organisation; an expired sign-in, apart from no sign-in at all; high contrast on screen; a screen reader.
