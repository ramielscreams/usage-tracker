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

## Version 1.2.0

29 December 2026, the same PC, the published 1.1.0 and 1.2.0 started in turn. 1.2.0 asks NVIDIA's servers directly instead of reading another program's database.

| Measure | 1.1.0 | 1.2.0 |
|---|---|---|
| Executable | 1.86 MB | 1.77 MB |
| Start to visible, 7 starts, median | 165 ms | 165 ms |
| CPU 3 to 8 s after the start, of one core | 2.0–2.2% | 0.17–0.21% |
| CPU, quiet, 12 s; with agents working, 34 s | | 0 ms; 0 ms |
| Private working set, all providers | 9.4–9.6 MB | 9.6–10.4 MB |
| Private bytes, all providers | 15.7–17.5 MB | 16.9–18.0 MB |
| GPU; bytes written while idle | 0; 0 | 0; 0 |
| NVIDIA's first answer after the start | 0.6 s | 2.5–2.7 s |
| Codex log entry to display | | 278–525 ms |

- **Memory** did not fall with SQLite gone: Windows' network and encryption libraries take about the same.
- **NVIDIA's answer** is five requests over the internet, each time about 100 KB. Windows keeps the connections for about a minute afterwards, then closes them.
- **CPU after the start:** 1.1.0 was still reading a 7.5 MB model catalogue then.
- Sixty reads within eleven seconds added about one handle each. Windows had released all of them a minute later, so nothing builds up at one read in 15 minutes.
