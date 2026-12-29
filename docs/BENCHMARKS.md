# Benchmarks

Measured with version 1.0.0. Version 1.0.1 performs the same: see the comparison in [the WacOS report](WACOS.md#performance).

Packaged release executable, 23 December 2026. Intel Core i7-14650HX (24 logical processors), 16 GB, Windows 11 build 26300, real accounts, Claude Code working at the same time. Repeat with `tools\bench.ps1`.

## The widget

| Measure | Target | Result | |
|---|---|---|---|
| Executable | < 15 MB | 1.67 MB | met |
| Start to visible, 5 starts | < 500 ms | 162–216 ms | met; 436 ms was the slowest first start seen |
| CPU, nothing happening | < 0.1% | 0 ms in 12 s | met |
| CPU, agents working | < 0.5% | 0.04–0.22% of one core (0.002–0.009% of the PC) | met |
| GPU | near 0 | 0.00% | met |
| Memory, private | < 20 MB, max 40 | 7.7–8.0 MB working set, 13.3 MB committed | met |
| Memory, including shared Windows libraries | | 38.9 MB | |
| Disk writes, idle | 0 | 0 bytes | met |
| Log append to display | < 1 s | 280–477 ms; 791 ms once | met |
| Status line to display | < 1 s | 47–99 ms | met |

The display is checked through the window title, which changes together with the drawing.

## The provider commands

Account figures come from the providers' own commands, which the widget starts briefly. The targets include helpers, and **two are missed**:

| Per read | `claude.exe` | `codex.exe` |
|---|---|---|
| Duration | 1.3–2.0 s | 1.4–1.5 s |
| CPU time | 0.66–0.80 s | 0.39–0.50 s |
| Peak private memory | **171–185 MB** | 31–32 MB |
| Written | 31 KB measured | **612 KB** |

- **Memory:** the 40 MB limit is exceeded for about two seconds per Claude read.
- **Disk writes:** the routine limit of 1 MB per day is exceeded. With the display on around the clock, 96 Codex reads would write about 57 MB a day; eight hours come to about 19 MB. Codex writes this internally. Turning off its logging changed nothing, and moving its database raised it to 8 MB.
- **CPU:** averaged over the interval it stays small. Idle, one read of each every 15 minutes is 0.13% of one core (0.005% of the PC). While Claude Code works, a Claude read every 3 minutes at most is 0.4% of one core (0.02% of the PC).

Reads stop while the display is off or the session is locked. Reading less often would cut the writes but make the figures older; accuracy was ranked first, so the interval stayed.

## What the measurements changed

| Finding | Before | After |
|---|---|---|
| Appends to a log that stays open were not seen | not within 6 s | 0.3–0.8 s |
| Shell icon loader and Direct2D 1.1 loaded Direct3D and the Windows UI stack | 14.7 MB private, 59 MB total | 7.9 MB, 39 MB |
| Same change, start-up | 339–433 ms | 162–216 ms |

## Version 1.1.0

29 December 2026, the same PC, version 1.0.1 and 1.1.0 measured within the hour. Real accounts and real OpenCode data unless noted.

| Measure | 1.0.1 | 1.1.0 |
|---|---|---|
| Executable | 1.67 MB | 1.86 MB |
| Start to visible, 7 starts in turn, median | 152 ms | 152 ms |
| First start | 284 ms | 368 ms |
| CPU, quiet, 3 samples in turn, of one core | 0.18, 0.24, 0.21% | 2.18, 0.20, 0.37% |
| CPU, agents working, one run each | 0.73% | 0.32% |
| Private working set, Claude and ChatGPT off | 7.1–7.3 MB | 8.2–9.0 MB |
| Private working set, all providers | 6.3–8.0 MB | 10.0–10.1 MB |
| Private bytes, all providers | 13.5–13.7 MB | 18.8–18.9 MB |
| GPU; bytes written while idle | 0; 0 | 0; 0 |
| Codex log entry to display | 22–752 ms | 294–553 ms |
| OpenCode request to display | | 371–388 ms |

- **The 2.18%** is the first sample after a fresh start: OpenCode's 7.5 MB catalogue is read once, and again only after OpenCode has changed it.
- **CPU with agents** depends on what they were doing at that moment. The two runs do not show that 1.1.0 is faster.
- **Memory** grew by one to two megabytes, with SQLite and a third icon loaded. Limiting SQLite's page cache made no difference, so that was left out.
- With OpenCode's database open and no new requests, the widget used 0 ms of processor time in 10 seconds.
