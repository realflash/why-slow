# Implementation: EPIC_001_Linux_GUI

## Technology selection

### Language: Rust
**Justification:** Compiles to a standalone native binary with no runtime dependency on the target machine. Minimal runtime footprint (no garbage collector, no VM). Strong safety guarantees reduce crashes on resource-constrained systems. Excellent GTK bindings (`gtk4-rs`/`gtk3-rs`). Cross-compilation support for Windows and Mac targets from a Linux host. Cargo makes dependency management and reproducible builds straightforward.

**Alternatives considered:**
- C: Small and portable, but manual memory management increases crash risk on low-memory systems; weaker ecosystem for GTK and structured data.
- C++: Viable, but larger runtime footprint than Rust and more complex build configuration for cross-platform targets.
- Go: Single binary, but garbage collector pauses and larger binary size are undesirable on already-slow machines.
- Python/Perl/Java: Rejected — require a heavy runtime environment on the target machine, violating the core constraint.

### GUI framework: GTK4 (via gtk4-rs)
**Justification:** Available on virtually all Linux desktop distributions (GNOME, XFCE, KDE via packages, etc.). Mature, accessible theming, and renders well even under load. GTK3 is the fallback if GTK4 is unavailable on older distros.

**Windows/Mac port:** GTK is available on both, though less native-feeling. For v1, the Linux GTK build ships first; Windows/Mac versions reuse the same `core` logic with platform-specific UI backends swapped in later (the same source tree compiles to each OS binary).

### Data store: SQLite (bundled via `rusqlite`, bundled SQLite)
**Justification:** Single file, zero server, zero configuration, portable across Linux/Windows/Mac. Small and battle-tested. Stores process allocation overrides, per-app properties (e.g. normal RAM), and user settings. SQLite is a C library bundled into the binary, so no separate runtime is needed on the target machine.

**Alternatives considered:**
- JSON/TOML file: Simpler initially, but harder to query and update atomically as the definitions DB grows.
- PostgreSQL/MySQL: Require a running server — unacceptable for a lightweight tool.

### Build system: Cargo
**Justification:** Rust's native build tool. Handles cross-compilation targets, dependency compilation, and reproducible releases. Produces distinct native binaries per target OS from one source tree.

### Auto-launch trigger: systemd user service + D-Bus (Linux v1)
**Justification:** On Linux, a systemd user unit can monitor resource pressure (via `pressure-stall-information` in `/proc/pressure/` or periodic lightweight polling) and launch the GTK app when thresholds are crossed. This avoids the app needing a resident daemon that itself consumes resources.

**Justification for polling over a resident daemon:** A permanently running watcher defeats the purpose of being lightweight on a slow machine. A systemd timer or on-demand trigger keeps the watcher footprint near zero until activation.

## Architectural design

### Layer separation

```
src/
  core/           # OS-agnostic: DB schema, categorisation rules, pie-chart model,
                  # threshold evaluation, override storage/loading
  platform/linux/ # Linux-specific: /proc scanning, GTK UI, systemd integration
  platform/win32/ # Future: Windows-specific UI and process scanning
  platform/macos/ # Future: Mac-specific UI and process scanning
  main.rs         # Entry point: wires core + platform together per target OS
```

**Justification:** Keeps OS-agnostic logic (DB, categorisation, pie-chart data model) in `core`, compiled identically into every OS binary. Platform-specific code (process enumeration, GUI toolkit binding, auto-launch) lives in `platform/<os>`. This satisfies the requirement that shared logic and the DB be usable by Linux, Windows, and Mac versions, while allowing each OS to compile its own native binary.

### Process data flow

1. **Enumerate**: Platform code lists running processes (PID, binary path, command line, window ownership).
2. **Categorise**: Core code matches each process against the definitions DB (binary path + launch identity + OS). Unknown binaries fall back to the User/Background/System definitions (GUI window = User, systray/no-window installed = Background, OS-installed = System).
3. **Aggregate**: Multiple windows of the same app/profile collapse into one app record; separately launched profiles (Chrome `--profile-directory`, Firefox `-P`) are separate app records.
4. **Measure**: Platform code reads per-process CPU, memory (PSS/RSS), and disk activity from `/proc/<pid>/stat`, `/proc/<pid>/status`, `/proc/<pid>/io` (Linux).
5. **Model**: Core builds pie-chart data — System segment, Background segment, individual User segments — for Processor, Memory, and Storage charts.
6. **Evaluate**: Core checks resource thresholds and sets red-highlight state + warning message per chart.
7. **Render**: GTK UI draws the three pie charts side-by-side with plain-language labels and warnings.

### Definitions DB schema

Table `app_allocations`:
- `id` — primary key
- `launch_identity` — text (binary path + profile/launch arguments where applicable, e.g. `/usr/bin/google-chrome-stable --profile-directory=Default`)
- `category` — User / Background / System
- `os` — linux / windows / macos
- `normal_ram_mb` — optional integer (expected normal RAM usage)
- `override_source` — system / user (user overrides take precedence)

Table `settings`:
- `key` / `value` — CPU threshold %, memory threshold %, disk activity threshold %, window geometry, etc.

**Justification:** `launch_identity` distinguishes separately-launched instances of the same binary (Chrome profiles). `os` field enables correct categorisation when porting to other OSes. `normal_ram_mb` supports the "what is normal" property. `override_source` lets user right-click moves persist as user overrides.

### UI design

- **Layout:** Three pie charts side-by-side, titled Processor / Memory / Storage, each with a one-line plain-language description underneath.
- **Segments:** System (one segment), Background (one segment), each User app (one segment each).
- **Labels:** Plain language, e.g. "Chrome Work Profile", "Firefox Personal", "System", "Background processes".
- **Warning state:** When a resource is likely causing slowness, that chart turns red and shows:
  - Processor: "Processors are very busy. Can you close some of these apps?"
  - Memory: "Working memory is fully used. Can you close some of these apps?"
  - Storage: "Data storage is very busy. Can you close some of these apps?"
- **Exclusions:** Storage space (free/total capacity) is not monitored. Storage activity caused by memory swapping is not flagged as busy.
- **Action:** Button to end/pause the top resource-consuming process with a confirmation dialog.
- **Window:** Opens focused and front-most on auto-launch.
- **Settings:** CPU/memory/disk threshold sliders, saved persistently.

### Auto-launch

A lightweight systemd user service (Linux v1) checks pressure-stall information or polls `/proc/meminfo` and `/proc/stat` at a low interval. When a threshold is crossed, it launches the GTK binary. The binary itself is not resident until triggered.

**Justification:** Avoids a resident daemon consuming RAM/CPU on an already-slow machine. The cost of checking is near-zero between triggers.

### Cross-platform strategy

- `core` is 100% OS-agnostic Rust; compiled into every target binary.
- `platform/<os>` contains OS-specific process enumeration and UI wiring.
- The DB file format (SQLite) is identical across OSes; user overrides and settings are portable.
- Build matrix produces `why-slow-linux`, `why-slow-windows.exe`, `why-slow-macos` binaries from the same source tree.

**Justification:** Meets the requirement for shared logic + portable DB usable by all three OSes, with distinct native binaries per OS and no heavy runtime.

## Build and distribution

- Release builds via `cargo build --release` per target target triple.
- Static linking where practical to reduce external dependencies on the target machine.
- Linux distribution: standalone binary + `.desktop` file + optional systemd user unit.
- Binary size target: small (tens of MB) so it can be placed on and run from a resource-constrained computer.
