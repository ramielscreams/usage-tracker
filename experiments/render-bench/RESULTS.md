# Render benchmark

22 December 2026, Windows 11 build 26300. Codex wrote the first version but could not build it, because Rust's bundled `dlltool` needs an assembler that is not shipped. Claude fixed the toolchain (see [BUILD.md](../../docs/BUILD.md)), rewrote the prototypes and measured them with `measure.ps1`.

Each prototype draws the same card: rounded background, text and rings.

| | Approach | Private working set | Private bytes | Start | Idle CPU |
|---|---|---:|---:|---:|---:|
| A | Layered window, Direct2D software | **2.1 MB** | **3.2 MB** | 161 ms | 0 |
| B | Composition, WARP (software Direct3D) | 4.3 MB | 8.2 MB | 118 ms | 0 |
| C | Composition, GPU | 33.5 MB | 59 MB | 219 ms | 0 |
| D | As B, devices released after drawing | 4.3 MB | 8.0 MB | 104 ms | 0 |
| E | Composition behind a layered window | 2.3 MB | 3.3 MB | 135 ms | 0 |

## Live blur

Six backdrop variants, including system acrylic and one real foreground window, were placed over a striped background (`variants.ps1`). All rendered black or flat grey, although Windows reported the effects as supported, transparency was on and energy saver was off. The cause was not found.

![Six variants, none showing blur](variants.png)

**Result:** A, with a blurred copy of the wallpaper drawn into the card.
