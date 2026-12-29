# Building

The Rust toolchain lives inside the project, in `.toolchain`, so nothing is installed system-wide. Visual Studio is not needed.

## Set up once

1. Download `rustup-init.exe` for `x86_64-pc-windows-gnu` from <https://rustup.rs> and check its published SHA-256.
2. In Git Bash, in the project folder:

   ```bash
   # If the project is not in D:\usage-tracker, first change that path in env.sh and .cargo/config.toml.
   . ./env.sh
   ./rustup-init.exe -y --no-modify-path --profile minimal --default-host x86_64-pc-windows-gnu -c clippy -c rustfmt -c llvm-tools
   mkdir -p .toolchain/bin
   cp .toolchain/rustup/toolchains/stable-*/lib/rustlib/x86_64-pc-windows-gnu/bin/llvm-ar.exe .toolchain/bin/llvm-dlltool.exe
   cargo fetch
   ```

The copy is needed because the bundled `dlltool` calls an assembler that Rust does not ship. `llvm-ar` acts as `dlltool` when it has that name. `.cargo/config.toml` also calls LLVM's linker directly: GNU `ld` produced programs that crashed before `main` with those import libraries.

## Build, test, package

```bash
. ./env.sh
cargo test --offline
cargo clippy --offline --all-targets
cargo build --release --offline
```

```powershell
powershell -ExecutionPolicy Bypass -File tools\package.ps1
```

`package.ps1` builds, adds the icon, version and manifest, collects the licences, and writes `dist\`.

## Checks against the running program

Quit the widget first. Each script uses its own data folder.

| Script | What it does |
|---|---|
| `tools\stacking.ps1` | Where the widget goes when Explorer or another shell starts, stops or moves its desktop. Uses a private Windows desktop, so nothing on screen moves |
| `tools\behaviour.ps1 [-ShowDesktop]` | Focus, stacking, click, drag, single instance, messages. Moves the mouse for under a second |
| `tools\nvidia.ps1` | A stand-in on this PC answers in NVIDIA's place, also refusing, failing and asking to wait; then the views by mouse and keyboard. Needs the debug build. Under a minute |
| `tools\bench.ps1` | Size, start-up, CPU, GPU, memory, writes, helper cost, latency. About two minutes |
| `tools\shots.ps1` | Screenshots over a painted background, with invented figures. `-Page Details` or `Models` for the other views. Needs the debug build. Use the debug build for the coloured material |
