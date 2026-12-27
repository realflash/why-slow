# Testing: EPIC_002_Understandability

## Testing matrix

Each row is a story from `stories.md`. For each acceptance criterion (AC), the matrix notes:

- **New tests** — tests to add for this story.
- **Changed tests** — existing tests (from Epic 1 or earlier EPIC 002 stories) that must be updated because behavior changed.
- **Where** — unit test (`src/core`, `src/platform/linux`), integration test (`tests/`), or UI/E2E test (headless GTK + Xvfb + dogtail/ydotool).

---

## US-001: CPU busy scenarios

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Single app pinned to one core flagged as stuck | Unit test: `evaluate()` marks Processor chart alerted when one app's smoothed CPU ≈ 100/ncpu% and total is low; top-process description labels it "possibly stuck" | None | Unit (`core/evaluate.rs`) |
| All cores saturated → whole pie highlighted | Unit test: `evaluate()` marks Processor alerted when aggregate smoothed CPU ≥ threshold | Existing `evaluate_flags_high_cpu_memory_and_disk` integration test already covers high CPU — keep, ensure it uses `used_percent` | Unit + Integration |
| Proportion reflects total possible CPU cycles; empty space = spare | Unit test: `draw_pie_chart` leaves empty wedge when segments sum < 100; pie total = 100 | Existing `build_segments*` unit tests remain valid (they test segment construction, not rendering) | Unit (`platform/linux/ui.rs`) |
| Pie never 100% unless usage near capacity | UI test: render pie with aggregate CPU at 40%, assert visible empty wedge | None | UI/E2E |

## US-002: Memory busy scenarios

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| 100% = MemTotal; swap excluded | Unit test: memory pie total = `read_system_memory_kb()` MemTotal; swap never added to used | Existing `memory_segments_sum_to_hundred_percent` integration test already sums to 60% of a fake total — keep, it tests segment construction not total | Unit (`platform/linux/proc.rs`) |
| Used = MemTotal − MemAvailable; cached counts as spare | Unit test: with MemTotal=2000, MemAvailable=1500 → used=25%; with high cached but low available → used stays high | None | Unit (`platform/linux/proc.rs`) |
| Empty space = spare | Unit test: `draw_pie_chart` with used=30% leaves 70% empty | None | Unit (`platform/linux/ui.rs`) |
| Pie never 100% unless exhausted | UI test: render memory pie with used=40%, assert empty wedge visible | None | UI/E2E |
| Sustained swap rate ≥ threshold → red highlight + suggestion | Unit tests: `evaluate(.., swap_active=true/false)`; `swap_alert_active` threshold comparison; single-page blip ignored by moving average; sustained rate triggers | Memory threshold tests replaced by swap-based tests; `mem_swap_threshold_kb_per_sec` added to Settings model/DB/dialog/tests | Unit + Integration + UI (`platform/linux/ui.rs`, `core/evaluate.rs`, `tests/ui/test_epic2_ui.py`) |

## US-003: Storage busy scenarios

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| 100% = auto-determined saturation threshold (not user-configurable) | Unit test: `disk_saturation_threshold()` returns computed value from /sys + /proc/diskstats | Existing integration tests construct `PieChartData` with explicit `total` — keep, they test segment rendering not threshold computation | Unit (`platform/linux/proc.rs`) |
| Disk rate not in settings dialogue | Unit test: `Settings` struct has no `disk_activity_threshold_bps` field; settings dialog does not offer disk rate input | Existing `save_and_load_settings_round_trip` test must drop `disk_activity_threshold_bps` assertions; `show_settings_dialog` UI test must not include disk rate entry | Unit (`core/model.rs`) + UI |
| Per-process I/O preserved for User/Background | Unit test: build_disk_segments still produces per-app segments from `/proc/pid/io` deltas | Existing `build_disk_segments_normalizes_to_percentages` test remains valid | Unit (`platform/linux/ui.rs`) |
| Unattributable I/O → System segment | Unit test: parse `/proc/diskstats`, subtract sum of per-process I/O, remainder → System segment | None | Unit (`platform/linux/proc.rs`) |
| /proc/pid/io vs /proc/diskstats differ; use higher | Unit test: when diskstats total > sum(pid/io), pie total = diskstats total; when sum(pid/io) > diskstats, pie total = sum(pid/io) | None | Unit (`platform/linux/proc.rs`) |
| Pie never 100% unless at threshold | UI test: render storage pie below threshold, assert empty wedge | None | UI/E2E |
| Swap activity excluded; points to Memory | Unit test: when swap-in/out detected, storage alert suppressed and UI shows Memory-focused message | None | Unit + UI |

## US-004: Refresh speed and smoothing

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Fixed 2s refresh interval | Unit test: timeout fires every 2s | None | Unit (`platform/linux/ui.rs`) |
| Moving average over 3–5 samples (~6–10s) | Unit test: ring buffer mean of last N samples; single-sample spike does not dominate | None | Unit (`core/model.rs` or new `core/smoothing.rs`) |
| Single-refresh burst doesn't spike to 100% | Unit test: feed samples [100, 0, 0, 0, 0], assert smoothed value < 30% | None | Unit |
| Sustained load reflected within seconds | Unit test: feed [0, 90, 90, 90], assert smoothed ≥ threshold by sample 3 or 4 | None | Unit |
| Smoothing doesn't force pie to 100% | Unit test: smoothed values never exceed actual capacity; empty wedge preserved | None | Unit |

## US-005: Traditional menu bar

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Settings button moved to menu bar | UI test: `Gtk.MenuBar` (or hamburger) contains Settings; no standalone Settings button in main box | `build_ui` UI tests (if any) must stop asserting a standalone Settings button | UI |
| Menu bar labelled and discoverable | UI test: menu bar accessible, contains expected items | None | UI |
| Additional menu options can be added | Unit test: `menu_items` vec is extensible; Manage Allocations, About, Quit present | None | Unit (`platform/linux/ui.rs`) |
| Main window no longer has standalone Settings button | UI test: assert `box_` children do not include a `Settings` button | None | UI |

## US-006: Startup state

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Before first average: "Looking...", no pies | Unit test: app state `has_first_sample == false` → UI shows Looking, no pie columns | None | Unit + UI |
| No "Refreshed" status label | UI test: assert no status label widget exists at startup | `update_warn`/`status_r.set_label("Refreshed")` calls removed or guarded; remove status label entirely | UI |
| After first average: pies drawn | UI test: after first `rebuild_charts`, pie columns present and drawing | None | UI |
| Subsequent refreshes update in place | UI test: second refresh updates existing pies, does not return to Looking | None | UI |

## US-007: Plain-language resource labels

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Exact label text per story | Unit test: `processor_description() == "Does the work your applications request. Apps share processors."` etc. | Existing description strings in `build_ui` (Epic 1) replaced with new exact text | Unit (`core/model.rs`) |
| Labels under each pie title | UI test: each chart column has description label below title | None | UI |
| Short sentences, common words | Manual QA / lint check on label strings | None | Manual |

## US-008: Resource drilldown

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Left or right click expands pie | UI test: click on pie → drilldown view shows one pie full-window | Existing right-click "Move to category" context menu removed (replaced by Manage Allocations menu); `GestureClick` handler for category menu replaced with drilldown toggle | UI |
| Right-click no longer opens category menu | Unit test: `show_category_menu` removed; category changes via Manage Allocations only | `segment_at_position` may be repurposed or removed; `right_click_target` state simplified | Unit + UI |
| Larger pie = easier to read | UI test (visual): screenshot drilldown view, assert pie radius larger than main view | None | UI/E2E (snapshot) |
| Click again / close returns to 3-pie | UI test: click close/return → back to three pies | None | UI |
| Works for all three charts | UI test: drilldown from Processor, Memory, Storage each works | None | UI |
| Hidden charts update in background | Unit test: while drilldown active, `rebuild_charts` still called for hidden charts | None | Unit |

## US-009: Pause button

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Pause button on main + drilldown | UI test: button present in both views | None | UI |
| Pause stops collection, freezes last average | Unit test: `paused == true` → `rebuild_charts` skipped, pies retain last values | None | Unit (`platform/linux/ui.rs`) |
| Toggle to Resume when paused | UI test: button label changes Pause ↔ Resume | None | UI |
| Resume resumes collection | Unit test: `paused == false` → `rebuild_charts` resumes on next tick | None | Unit |
| Paused: Looking/Refreshed unchanged, no samples | Unit test: no new `/proc` samples collected while paused | None | Unit |

## US-010: Application properties

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Segment click opens properties | UI test: click segment in drilldown → properties window opens | None | UI |
| Editable display name defaults to label | Unit test: properties window initial name = current segment label | None | Unit + UI |
| Category dropdown (User/Background/System) | Unit test: dropdown populated with 3 categories; current category selected | None | Unit + UI |
| Binary list with add/edit/delete | Unit test: `AppAllocation` CRD operations via DB; properties window reflects list | Existing `upsert_allocation`/`delete_allocation` DB tests remain valid | Unit (`core/db.rs`) + UI |
| All processes belong to one app; one app many processes | Unit test: grouping by `launch_identity` produces one app record per identity | Existing `group_into_apps` tests remain valid | Unit (`core/categorize.rs`) |
| Save updates DB + immediately redraws pie | Integration test: save properties → `rebuild_charts` called → pie reflects new category/name | None | Integration |
| Cancel abandons changes | Unit test: cancel → DB unchanged, pie unchanged | None | Unit |
| Merge: list of other apps | Unit test: `load_allocations` excludes self, returns candidates | None | Unit (`core/db.rs`) |
| Merge: binaries merged into target | Unit test: source binaries + target binaries → combined list on target | None | Unit (`core/db.rs`) |
| Merge: source archived, exists for undo | Unit test: source row `archived=true`, `merged_into=target`; not returned by normal `load_allocations` | None | Unit (`core/db.rs`) |

## US-011: Attention-grabbing warnings

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Red only for alerted segments | Unit test: `draw_pie_chart` uses red only when segment's app is alerted; normal segments use category colours | Existing color assertions in pie tests must not assume red for any large segment | Unit (`platform/linux/ui.rs`) |
| Alerted segment shows specific warning text | Unit test: warning text includes app name + "using all of a processor. Possibly stuck." (CPU variant); Memory/Storage variants | Existing `warning_message()` generic messages replaced by segment-specific text | Unit (`core/model.rs`) |
| Whole tile background pink when alerted | UI test: screenshot of alerted chart tile, assert pink background | None | UI/E2E (snapshot) |
| Warning text bold | UI test: assert warning label uses bold weight | None | UI |
| Tile encompasses title, explanation, pie, warning | UI test: layout asserts all four elements within pink container | None | UI |
| Warnings for Processor, Memory, Storage | Unit test: `evaluate()` sets alert state + warning text for all three chart types | Existing integration tests cover all three — keep | Unit + Integration |

## US-012: Automatic disk saturation threshold

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| /sys bus type/speed → theoretical ceiling | Unit test: parse PCIe link speed/width, SATA class, USB class → MB/s ceiling | None | Unit (`platform/linux/proc.rs`) |
| Rotational detection from /sys | Unit test: `queue/rotational == 1` → HDD, `== 0` → SSD/NVMe | None | Unit (`platform/linux/proc.rs`) |
| /proc/diskstats observed peak | Unit test: parse sectors read/written + I/O time → sustained MB/s per device | None | Unit (`platform/linux/proc.rs`) |
| Threshold = % of lower of ceiling vs peak | Unit test: compute threshold from synthetic /sys + diskstats inputs | None | Unit (`platform/linux/proc.rs`) |
| Per-device combined into system threshold | Unit test: combine multiple devices' thresholds into one system-wide value | None | Unit (`platform/linux/proc.rs`) |
| Conservative default when no info | Unit test: missing /sys or diskstats → fallback default used | None | Unit (`platform/linux/proc.rs`) |

## US-013: Stable segment order and colours

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| System/Background fixed position and colour | Unit test: System is first, Background second in every chart, with fixed colours | Existing build_*_segments tests remain valid | Unit (`platform/linux/ui.rs`) |
| Order independent of CPU sorting | Unit test: user segment order unchanged when CPU values change between refreshes | Replace any test assuming order-by-CPU | Unit (`platform/linux/ui.rs`) |
| Sizes use the chart's own resource (not CPU ordering for Memory/Storage) | Integration test: Memory pie segment sizes derived from memory, order from stable order | None | Integration |
| Persistent order: existing apps keep slots, new apps appended | Unit test: feed two refreshes with a new app and a dropped app → existing slots unchanged, new app appended, dropped app's slot retained | None | Unit (`platform/linux/ui.rs`) |
| Zero-usage app keeps slot/colour | Unit test: app usage 0 → still in order, colour unchanged | None | Unit (`platform/linux/ui.rs`) |
| Stable per-app colour across refreshes and charts | Unit test: colour(identity) same across refreshes/charts | None | Unit (`platform/linux/ui.rs`) |
| Adjacent segments differ in colour | Unit test: generated order has no equal adjacent colour | None | Unit (`platform/linux/ui.rs`) |
| Never System/Background colour; palette extended | Unit test: more apps than palette → colours extend, none equal System/Background | Existing palette wrap tests changed | Unit (`platform/linux/ui.rs`) |
| Alert red overrides only when alerted | Unit test: alerted segment red, reverts to its stable colour when not alerted | Existing US-011 tests remain valid | Unit (`platform/linux/ui.rs`) |
| Same in 3-pie and drilldown | UI test: capture two refreshes, assert segment order/colour stable; drilldown same | None | UI/E2E (snapshot) |

---

## How existing tests change

| Existing test | Change required | Reason |
|---------------|-----------------|--------|
| `tests/integration.rs::evaluate_flags_high_cpu_memory_and_disk` | Keep; already uses `used_percent` | Validated by Epic 1 capacity redesign |
| `tests/integration.rs::evaluate_leaves_low_usage_normal` | Keep; already uses `used_percent` | Validated by Epic 1 capacity redesign |
| `tests/integration.rs::is_busy_and_alert_state_agree` | Keep; already uses `used_percent` | Validated by Epic 1 capacity redesign |
| `core/db.rs::save_and_load_settings_round_trip` | Remove `disk_activity_threshold_bps` from Settings round-trip | Disk rate no longer user-configurable (US-012) |
| `core/db.rs::save_settings_overrides_existing` | Remove `disk_activity_threshold_bps` assertions | Same |
| `core/model.rs::clamp_settings_*` | Remove `disk_activity_threshold_bps` clamping | Same |
| `platform/linux/ui.rs::show_settings_dialog` tests | Remove disk rate entry row | Same |
| `platform/linux/ui.rs` pie rendering tests | Ensure `draw_pie_chart` uses `chart.total` for normalization, empty wedge preserved | Epic 1 capacity redesign already done |
| `platform/linux/ui.rs::show_category_menu` | Removed; replaced by drilldown + Manage Allocations | US-008 changes right-click behavior |

---

## Test levels

1. **Unit tests** (`cargo test`): core logic — smoothing ring buffer, threshold evaluation, DB schema (app_properties), /sys and /proc/diskstats parsing, category merge/archive, stable segment order and colours.
2. **Integration tests** (`tests/integration.rs`): cross-module pipeline — save properties → immediate pie redraw, drilldown state transitions, pause/resume freeze.
3. **UI tests** (headless GTK + Xvfb): render three pies, menu bar, drilldown expansion/return, Looking... state, pause button, pink warning tiles, bold warning text.
4. **E2E tests** (dogtail/ydotool): left/right-click segment → drilldown, click properties window controls, save/cancel/merge flows.
5. **Snapshot tests**: compare rendered pie charts against golden images for known smoothed inputs (detects layout/color regressions).

## Resource-constrained testing

- Verify smoothed values don't cause excessive CPU (moving average is O(1) per sample).
- Verify drilldown render doesn't spike memory (one large cairo surface vs three small ones).
- Verify pause stops `/proc` polling entirely (zero CPU while paused).

## Non-goals for v1

- Automated UI testing on Windows/macOS.
- "Test my disk speed" benchmark (see `planning/TODO.md`) — no tests until feature is implemented.
