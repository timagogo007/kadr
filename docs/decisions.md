# Engineering decisions

## P1 — workspace and mutation boundary

- Keep Tauri and WebView dependencies out of the default Rust members so core and platform tests run on Linux without a desktop session. Compile the shell on Windows MSVC CI; no non-Windows desktop build is supported.
- Ship no IPC commands or production tweak writes in the P1 shell. Build on a strict CSP, an empty capability, and a single-instance plugin. Windows version/architecture gating, ACLs, interactive SID resolution, and emergency CLI are prerequisites to wiring any real write path.
- Use synthetic fake-only fixtures for the P1 engine, not unverified Windows registry settings. Later catalog entries require evidence and platform integration before exposure.
