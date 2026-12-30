# Project report

How each version was reviewed and tested, and what is still open. The first sections describe version 1.0.0 of 23 December 2026. Later versions: [1.0.1](WACOS.md), [1.3.0](#version-130-three-sections), [1.4.0](#version-140-model-and-reasoning), [1.4.1](#version-141-window-order).

## Code reviews

| Review | Outcome |
|---|---|
| First code review, 14 findings | Most accepted. Rejected with evidence: file replacement on Windows, reasoning tokens |
| Search for silent failures, 13 findings | Accepted; led to stricter marking of old values |
| Second code review, 7 findings | 3 accepted, 4 rejected: see the next table |

| Finding of the second review | Decision |
|---|---|
| Removing the status line feed discards edits made meanwhile | Fixed, with a test |
| A simultaneous edit of Claude Code's settings could be overwritten | Fixed, with a test: the file is compared just before writing. A gap of milliseconds remains |
| Folders created after start are noticed only after 15 minutes | Fixed: checked every minute |
| A new limit could be dated too old | Rejected: a real fetch rewrites the record before the answer is dated (measured) |
| An answer without limits could be read as offline | Rejected: refused before that step |
| Old figures stay if the new account has no ID | Rejected: a full read replaces every figure |
| Two stacking passes per window change | Kept: the first avoids flicker |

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

**Why the rollback was not visible.** The commit that removed the NVIDIA parts had not been installed. Windows starts the copy in `%LOCALAPPDATA%\Programs\UsageWidget`, which was still version 1.2.0, and starting another copy only shows the widget that is already running.

- Codex has its own section and shares one reading with ChatGPT: see [the accounting](CAPABILITIES.md#two-allowances-four-products).
- The released file contains no text of the NVIDIA, OpenCode, database or network parts, and the running widget has no network connection.
- **Status line input from PowerShell was dropped** if PowerShell put a byte order mark in front of it. Version 1.0.1 had the same fault.
- Fixed after review: the large view overprinted itself with sections hidden, model limits of Codex appeared under ChatGPT, and one plan had the wrong name.

## Version 1.4.0: model and reasoning

What each product allows is in [the capability matrix](CAPABILITIES.md#model-and-reasoning-control).

| Area | How | Result |
|---|---|---|
| Rules, parsers, editing of settings | 67 automated tests | Pass |
| Controls end to end | 37 checks with the installed Claude Code and Codex and empty settings folders | Pass |
| Desktop behaviour, stacking, sections | 23, 25 and 19 checks | Pass |
| Appearance | Light and dark, details, lists, 100, 150 and 200% scaling, low screen | Inspected |

**Fixed after review** (11 of 12 findings), among them:

- A check of the model could ignore the waiting time after failed reads.
- The list stayed where the card had been.
- An effort could be saved for a model chosen elsewhere in the meantime.
- Writing did not take Claude Code's lock.

**Kept:** "Saved" appears once the file has been read back. Claude Code confirms the value about a second later, and the text changes if something overrides it.

**Fixed after testing:**

- The widget did not exit while a list was open.
- A missing constant would have swallowed most window messages.
- System Monitor covered the controls. The open card now steps aside for it.
- After a start, the saved figures waited for the list of models.

**Not tested:** a saved choice arriving in a new session, which would use the allowance; several monitors; an organisation's policy; an expired sign-in; high contrast; a screen reader.

## Version 1.4.1: window order

Some desktop checks failed only in some runs. Two of the causes were faults of the widget, both present since version 1.0.1:

| Finding | Cause | Decision |
|---|---|---|
| The widget could stay behind the desktop when the desktop came to the front | Windows can ignore a move to the top while an always-on-top window exists | Fixed: the widget then goes through "always on top" and back. Reproduced in 9 of 9 tries before, 0 of 9 after |
| *Always on top* could have no effect after a start | Windows allows it later only to a program that may take the foreground, not to one started in the background | Fixed: the window is created that way |
| Show Desktop check | Windows sometimes ignores the command itself, also without the widget | The check is then reported as skipped |
| Drag check | The mouse was moved by somebody else | The script reports it |
