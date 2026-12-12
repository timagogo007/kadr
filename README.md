# Kadr

Kadr is a work-in-progress Windows 11 x64 utility for diagnosing issues that can affect Fortnite frame pacing and connection stability. Its design prioritizes verified, reversible changes and measured results. Kadr is not affiliated with Epic Games.

The initial shell does not change system settings. Engine fixtures use an in-memory platform; no production tweak catalog or installer is available yet.

## Contributor checks

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
npm --prefix ui ci
npm --prefix ui run check
npm --prefix ui run build
```

The default Cargo members are `kadr-core` and `kadr-platform`. CI checks the Tauri shell separately on Windows MSVC. See [engineering decisions](docs/decisions.md) for design constraints and prerequisites for native writes.
