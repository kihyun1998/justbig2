# Toolchain

The Rust version the crate declares, and the CI jobs that hold it
(`Cargo.toml`, `.github/workflows/ci.yml`, issue #5).

## The declared version

- `Cargo.toml` declares `rust-version = "1.78.0"` because the tracked
  `Cargo.lock` is lockfile format version 4, and Cargo reads that format from
  1.78 on (Cargo changelog: 1.78, "Stabilize lockfile format v4"; 1.83, "Rust
  toolchains 1.78+ support lockfile v4"). The MSRV job runs
  `cargo check --all-features` on 1.78.0 against the committed lockfile.
- The library's code alone needs 1.73: `usize::div_ceil` in `src/mmr.rs` is
  stable from 1.73.0, and `let ... else` (1.65) and inline format arguments
  (1.58) are older. The lockfile, not the code, sets the floor at 1.78.
- The MSRV covers the library. The tests and benchmarks need Rust 1.85 or
  newer: criterion pulls in `clap_builder` 4.6.0, whose manifest says
  `edition = "2024"` and `rust-version = "1.85"`, and Cargo 1.78 fails on it
  with `feature edition2024 is required`. The MSRV job checks the library
  only, so it does not build them.
- Clippy reads `rust-version` to decide which suggestions it may make. At
  1.56 it did not suggest `div_ceil`; at 1.78 `manual_div_ceil` fires on
  `(x + 7) / 8`, and the Clippy job runs with `-D warnings`.

## The 32-bit job

- `test_32bit` runs `cargo test --lib` on `i686-unknown-linux-gnu`, so the
  tests compiled only where `target_pointer_width = "32"` run
  (`src/tests/budget.rs`).
- Linking for that target needs the 32-bit C runtime, which the job installs
  with `gcc-multilib`. Measured in WSL Ubuntu 24.04 without it: the link fails
  with `cannot open Scrt1.o`, `cannot open crti.o` and `unable to find library
  -lutil`. With the i386 libc and libgcc extracted into a sysroot in its place,
  the job's command passed, 168 tests. The job itself has not yet run on a
  GitHub runner.
