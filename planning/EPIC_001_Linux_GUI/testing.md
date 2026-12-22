# Testing: EPIC_001_Linux_GUI

## Target OS versions

### Linux
- Minimum kernel: **5.4 LTS** (covers Ubuntu 20.04+, Debian 10+, RHEL 8+).
- Pressure-stall information (`/proc/pressure/`) used for auto-launch requires kernel **4.20+**; on older kernels the app falls back to periodic polling of `/proc/meminfo` and `/proc/stat`.
- GTK4 userspace: glibc 2.28+, GTK 4.x available in distribution repos.
- Architectures: x86_64, aarch64 (ARM64).

### Windows
- Minimum: **Windows 10 version 21H2** (still in support window; Windows 11 also supported).
- GTK on Windows via MSYS2/win32 backend; same Rust core, platform-specific UI layer.
- Architectures: x86_64, ARM64.

### macOS
- Minimum: **macOS 10.15 Catalina** (Intel) / **macOS 11.0 Big Sur** (Apple Silicon).
- GTK on macOS via Quartz or X11 backend; same Rust core, platform-specific UI layer.
- Architectures: x86_64, arm64 (Apple Silicon).

**Justification:** These minimums balance broad coverage with the ability to use modern Rust toolchains and GTK without maintaining ancient userspace/kernel compatibility shims.

## Testing strategy

### 1. Unit tests (every commit, all platforms)
- **Scope:** `core` crate only — process categorisation rules, app grouping logic (multi-window collapse, separate-profile splitting), threshold evaluation, DB schema migration, override precedence (user vs system).
- **Tooling:** Rust `#[cfg(test)]`, `cargo test`.
- **Goal:** Catch logic regressions fast; run in seconds on every push/PR.
- **Coverage target:** ≥ 90% of `core` lines.

### 2. Integration tests (Linux CI)
- **Scope:** `platform/linux` crate — `/proc` scanning, process enumeration, window-ownership detection, pie-chart model building from live process data.
- **Method:** Spawn controlled helper processes with known CPU/memory/disk footprints; assert the app categorises and aggregates them correctly.
- **Goal:** Verify platform-specific enumeration works against real kernel interfaces.

### 3. UI tests (Linux CI, headless GTK)
- **Scope:** GTK window renders three pie charts with correct titles, segment labels, red highlighting, and warning messages at thresholds.
- **Method:** `gtk4-rs` test utilities / `cairo` snapshot rendering; compare rendered output against golden images for known inputs.
- **Goal:** Catch layout regressions and missing warning text early.

### 4. End-to-end tests (Linux CI)
- **Scope:** Full app flow — auto-launch trigger under simulated pressure, pie-chart rendering, right-click "Move to category" (US-009), end/pause confirmation dialog, settings persistence.
- **Method:**
  1. Start Xvfb on a virtual display (e.g. `Xvfb :99 -screen 0 1024x768x24`).
  2. Launch `target/release/why-slow` with `DISPLAY=:99`.
  3. Wait ~6s for the window to open and the first pie-chart refresh to complete.
  4. For US-009: drive the GUI with **dogtail** (AT-SPI accessibility, primary) or **ydotool** (raw input, fallback) to:
     - Right-click on a User pie-chart segment.
     - Select "Move to category > Background" from the context menu.
     - Assert the Definitions DB now contains an override row for that app's launch identity + os with category=Background and override_source=user.
     - Assert the pie chart redraws immediately with the segment moved to the Background group.
     - Restart the app and assert the override persists (segment still shows as Background).
  5. For settings/menus/text input: use dogtail to click settings controls, type into text boxes, and read back resulting values; assert DB/settings reflect changes.
  6. For visual assertions: capture screenshots with `import -window root` (ImageMagick) and compare against expectations.
- **Tooling required (install before running E2E):**
  - `Xvfb` / `xvfb-run` — virtual display (installed in this environment).
  - `imagemagick` (`import`) — screenshots (installed in this environment).
  - `python3-dogtail` — primary GUI automation (NOT installed; requires `sudo apt install python3-dogtail`).
  - `ydotool` — fallback input automation (NOT installed; requires `sudo apt install ydotool`).
- **Goal:** Verify the user-facing behavior works end-to-end, not just in isolation.

### 5. Resource-constrained testing (critical)
- **Scope:** Verify the app itself stays lightweight and responsive under load.
- **Method:** Run `stress-ng` or cgroups to constrain CPU/memory/disk while the app is open; measure app's own RSS/CPU; verify window opens within a few seconds and remains responsive.
- **Acceptance:** App under 50 MB RAM and under 2% CPU when idle; responsive under heavy system load.
- **Goal:** Ensure the tool does not make the problem it is meant to diagnose worse.

### 6. Cross-platform CI matrix
- GitHub Actions (or equivalent) running on:
  - Ubuntu 22.04 LTS (kernel 5.15+) — primary Linux target.
  - Windows Server 2022 / Windows 10 21H2 runner.
  - macOS 13 (Ventura) runner — covers macOS 11+.
- Each PR builds and runs unit + integration tests on all three OSes; UI/E2E run on Linux.

### 7. Target-version validation
- Periodically test against the exact minimum OS versions (kernel 5.4, Windows 10 21H2, macOS 10.15/11.0) in dedicated CI jobs or release-candidate VMs.
- Verify SQLite DB file portability: a DB created on Linux must open correctly on Windows/macOS builds.

### 8. Static analysis and sanitizers
- `cargo clippy` with `-D warnings` on every PR.
- `cargo fmt --check` on every PR.
- Debug builds run with AddressSanitizer / LeakSanitizer under CI to catch memory safety bugs in platform FFI code (GTK bindings, `/proc` parsing).

### 9. Performance regression testing
- Benchmark app startup time and steady-state CPU/RSS on each release candidate.
- Compare against previous release; fail CI if regression exceeds threshold (e.g. startup > 5s or idle RAM > 50 MB).

### 10. Release process
- Semantic versioning; changelog maintained.
- Release candidates tested on minimum OS versions before stable release.
- Staged rollout: ship to 10% of users first, monitor crash reports, then full release.
- Single binary distribution (no installer dependencies) for easy offline placement on slow machines.

## Bug-severity and response

- **Crash / data loss / app makes system slower:** block release; hotfix patch.
- **Wrong categorisation / missing warning highlight:** block release unless workaround documented.
- **UI layout cosmetic issue:** acceptable in release with follow-up fix.

## Non-goals for v1
- Automated UI testing on Windows/macOS (GTK backends there are less mature for headless testing; rely on unit + integration + manual QA).
- Storage space monitoring (explicitly out of scope per stories.md).
- Real-time process kill safety guarantees beyond a confirmation dialog.
