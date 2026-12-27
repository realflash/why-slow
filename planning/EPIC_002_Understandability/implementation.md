# Implementation: EPIC_002_Understandability

## Technology selection

### GUI framework: GTK4 (via gtk4-rs) — unchanged from Epic 1
**Justification:** Already the chosen framework; all new EPIC 002 features (menu bar, drilldown, pause button, pink warning tiles) are expressible in GTK4 without adding dependencies.

### Moving-average smoothing: in-core Rust, no external crate
**Justification:** A small ring buffer of the last N samples per chart with a simple mean avoids adding a dependency. Core logic stays OS-agnostic and testable.

### Disk saturation threshold: /sys + /proc/diskstats — no new crate
**Justification:** Bus type/speed, rotational vs solid-state, and observed throughput are all available from existing Linux sysfs/procfs interfaces. No external tooling (`hdparm`, `nvme`) required for v1.

### "Test my disk speed" benchmark: background thread + temp file
**Justification:** Optional user-initiated calibration. Writes/reads a temporary file on a background thread to avoid freezing the UI. Listed in `planning/TODO.md`, not v1.

## Architectural design

### Layer separation (extends Epic 1)

```
src/
  core/           # OS-agnostic: DB schema, categorisation rules, pie-chart model,
                  # threshold evaluation, override storage/loading,
                  # moving-average ring buffers, disk saturation estimation
  platform/linux/ # Linux-specific: /proc scanning, /sys disk info, GTK UI,
                  # menu bar, drilldown view, pause control, app properties
  platform/win32/ # Future
  platform/macos/ # Future
  main.rs         # Entry point: wires core + platform together per target OS
```

### Process data flow (extends Epic 1)

1. **Enumerate**: Platform code lists running processes (PID, binary path, command line, window ownership).
2. **Categorise**: Core code matches each process against the definitions DB (launch identity + OS). Unknown binaries fall back to User/Background/System fallback rules.
3. **Aggregate**: Multiple windows of the same app/profile collapse into one app record; separately launched profiles are separate app records.
4. **Measure**: Platform code reads per-process CPU, memory (PSS/RSS), and disk activity from `/proc/<pid>/stat`, `/proc/<pid>/status`, `/proc/<pid>/io`; system-wide disk stats from `/proc/diskstats`; bus/device info from `/sys`.
5. **Smooth**: Core applies a moving-average ring buffer (last 3–5 samples, ~6–10s) to each chart value before modelling.
6. **Model**: Core builds pie-chart data — System segment, Background segment, individual User segments — for Processor, Memory, and Storage charts. Empty space = spare capacity.
7. **Evaluate**: Core checks each chart against its alert condition (CPU % threshold, active swapping for memory, disk saturation threshold) and sets alert state + warning text per segment.
8. **Render**: GTK UI draws the three pie charts side-by-side (or one expanded chart in drilldown) with plain-language labels, pink warning tiles for alerted resources, and red only on alerted segments.

### Definitions DB schema (extends Epic 1)

Table `app_allocations` (unchanged):
- `id`, `launch_identity`, `category`, `os`, `normal_ram_mb`, `override_source`

Table `app_properties` (new, US-010):
- `id` — primary key
- `launch_identity` — text, links to `app_allocations.launch_identity`
- `display_name` — text, user-editable display name
- `category` — User / Background / System
- `os` — text
- `archived` — boolean, true when merged into another application (undo candidate)
- `merged_into` — text, the `launch_identity` of the target application (null if not merged)

Table `settings` (unchanged; disk activity threshold key removed — see US-012):
- `key` / `value` — CPU threshold %, memory swap threshold (KB/s), window geometry, etc.

### Disk saturation threshold determination (US-012)

At startup:
1. Read bus type and speed from `/sys` (PCIe `current_link_speed`/`max_link_speed`/`current_link_width` for NVMe; SATA/USB speed class).
2. Detect rotational vs solid-state from `/sys/block/<device>/queue/rotational`.
3. Measure sustained throughput over time from `/proc/diskstats` (sectors read/written, I/O time, in-flight requests).
4. Per-device saturation threshold = percentage of the lower of (theoretical bus ceiling, observed sustained peak).
5. Combine per-device thresholds into a single system-wide threshold for the storage pie.
6. Fallback: conservative default if no reliable info is available.

The disk rate is **not** user-configurable in the settings dialogue.

## UI design

### Layout states

**Main view (three pies):**
- Menu bar at top (replaces standalone Settings button): Settings, Manage Allocations, About, Quit.
- Three pie charts side-by-side: Processor, Memory, Storage.
- Each chart has title + plain-language description underneath.
- Each chart's segment area is a tile; background is pink when alerted.
- Warning text in bold inside the tile when alerted.
- No "Refreshed" status label at the bottom.
- Pause/Resume button visible (top-level).

**Drill-down view (one expanded pie):**
- One pie chart occupies the whole application space.
- Close/return control always visible to return to main view.
- Pause/Resume button visible.
- Clicking a segment opens Application properties window.
- Hidden charts continue updating in the background.

**Looking... state (startup, before first moving average):**
- No pie charts shown.
- Main area shows "Looking..." message.
- No status label.

### Segment colours

- System: blue-ish
- Background: green-ish
- User: per-app colours from palette
- Red: **only** used for alerted segments (never for normal segments)
- Non-alerted segments use their normal category colours regardless of size
- Colours are assigned per application identity and remain stable between refreshes (US-013)

### Stable segment order and colours (US-013)

- System and Background come first, in that fixed order, with fixed colours.
- User applications are kept in a persistent order held in app state: existing
  applications keep their slot; new ones are appended; an application that
  drops to zero usage keeps its slot (its wedge simply has zero sweep).
- A user application's colour is fixed for the session (per launch identity),
  assigned so it is not the System/Background colour and differs from adjacent
  segments; never wrapped by index. If the palette runs out, new colours are
  generated.
- Segment sizes still come from each chart's own resource (Processor CPU,
  Memory memory, Storage disk); order is not derived from any usage value.
- Alert red is applied at draw time only and reverts to the segment's stable
  colour when no longer alerted.

### Warning presentation (US-011)

When a resource chart is alerted:
- The whole tile (title + explanation + pie + warning text) background turns pink.
- Warning text is bold.
- Warning text is specific, e.g. "Application x is using all of a processor. Possibly stuck."
- Red appears only on the alerted pie segment itself.

### Plain-language labels (US-007)

- Processor: "Does the work your applications request. Apps share processors."
- Memory: "Working memory in use. Apps share memory."
- Storage: "How busy your storage devices are saving and loading data. Apps share storage device(s)."

## Per-story implementation notes

### US-001: CPU busy scenarios
- Moving average smooths CPU values; red highlight when aggregate smoothed CPU crosses threshold.
- Single-app-pinned-core flagged via per-app segment tracking and description.

### US-002: Memory busy scenarios
- Memory used = MemTotal − MemAvailable (kernel accounting; cached/buffer counts as spare).
- Swap excluded; 100% = MemTotal.
- Red highlight when the smoothed swap activity rate (swap-in/swap-out from /proc/vmstat, KB/s, 5-sample average) reaches the configurable `mem_swap_threshold_kb_per_sec` (default 50 KB/s), not on a usage percentage threshold.

### US-003: Storage busy scenarios
- Per-process `/proc/pid/io` for User/Background segments; `/proc/diskstats` unattributable remainder as System segment.
- Higher of the two sources used as pie total.
- Disk saturation threshold auto-determined (US-012), not user-configurable.
- Swap-induced activity excluded from busy determination; points user at Memory chart.

### US-004: Refresh speed and smoothing
- Refresh interval fixed at 2 seconds.
- Ring buffer of last 3–5 samples (~6–10s) per chart; mean used for pie values.
- Single-refresh bursts do not spike to 100%.
- Sustained load reflected within a few seconds.

### US-005: Traditional menu bar
- Gtk.MenuBar (or hamburger menu) replaces standalone Settings button.
- Menu items: Settings, Manage Allocations, About, Quit.
- Main window no longer has standalone Settings button.

### US-006: Startup state
- Before first moving-average sample: "Looking..." shown, no pies, no status label.
- After first sample: pies drawn; subsequent refreshes update in place.

### US-007: Plain-language resource labels
- Exact label text per story, shown underneath each pie chart title.

### US-008: Resource drilldown
- Left or right click on a pie at top level expands it to full window.
- Close/return control always visible in drilldown.
- Clicking empty space or a System/Background segment does nothing; the close/return control returns to the three-pie view.
- Works for all three charts; hidden charts update in background.

### US-009: Pause button
- Pause/Resume button on main and drilldown screens.
- Paused: no new samples, pies frozen on last average, states unchanged.

### US-010: Application properties
- Segment click in drilldown opens properties window.
- Editable display name, category dropdown, binary list (add/edit/delete), merge/save/cancel.
- Save updates DB + immediately redraws pie; Cancel abandons; Merge archives source app into target.

### US-011: Attention-grabbing warnings
- Pink tile background for alerted chart; bold warning text; red only on alerted segment.
- Specific per-segment warning text (e.g. stuck app using all of a processor).

### US-012: Automatic disk saturation threshold
- /sys bus info + rotational detection + /proc/diskstats observed peak.
- Fallback conservative default.

### US-013: Stable segment order and colours
- Persistent per-app order in `AppState` (kept across refreshes; zero-usage apps
  keep their slot; new apps appended).
- Per-identity colour cache in `AppState`; colours avoid System/Background and
  adjacent duplicates; palette extended when exhausted.
- Sizes remain per-chart from that chart's own resource; order no longer sorted
  by CPU.

## Build and distribution

- No new dependencies beyond Epic 1 (gtk4, glib, rusqlite, serde, cairo-rs, libc).
- Release builds via `cargo build --release`.
- Disk threshold auto-detection adds no runtime dependency.

## Testing strategy

- Unit tests for moving-average ring buffer (smoothing, burst rejection, convergence).
- Unit tests for disk threshold estimation from synthetic /sys and /proc/diskstats data.
- Unit tests for app properties merge/archive logic.
- Unit tests for stable segment order and colours (US-013).
- Integration tests for drilldown state transitions, pause/resume, Looking... state.
- Existing Epic 1 tests remain valid; pie total now = capacity not sum-of-used.
