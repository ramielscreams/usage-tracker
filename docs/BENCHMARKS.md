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

## Versions 1.3.0 and 1.4.0

29 December 2026, same PC, started in turns.

| Measure | 1.3.0 | 1.4.0, with model controls |
|---|---|---|
| Executable | 1.69 MB | 1.80 MB |
| Start to visible, empty profile, median of 7 | 152 ms | 137 ms |
| Start to visible, real folders, 5 starts | 144–318 ms | 144–164 ms |
| CPU, quiet for 4 s, details closed or open | 0% | 0% |
| Disk writes, quiet | 0 | 0 |
| Private bytes, details closed | 13.7–14.8 MB | 12.5–13.5 MB |
| Private bytes, details open | 12.8–16.6 MB | 17.4–18.4 MB |
| Written per Codex read | 564 KB | 631 KB |

- The table was measured just before two last small changes, the card stepping aside and the order of the first reading. The installed final build, with both tools at work, used 0.28% of one core over 45 s, wrote nothing and held 23 MB of private bytes after its details had been open.
- **Private working set** of 1.4.0 was 7.8 MB when quiet, as in version 1.0.0.
- **The list of models** raises private bytes to 26–34 MB while in use. After opening it 100 times there were 27 MB and two more handles: memory the drawing library keeps for reuse, without steady growth.
- **With Claude Code and Codex at work**, both versions used 0.2–2.2% of one core, for reading the growing session logs.
- **Each change** starts the tool once: Codex for under half a second, Claude Code for its usual read.
