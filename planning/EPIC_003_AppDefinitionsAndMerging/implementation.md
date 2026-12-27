# Implementation: EPIC_003_AppDefinitionsAndMerging

## Technology selection

### GUI: GTK4 widgets already in use (no new dependency)
**Justification:** The redesigned selector uses widgets already in use elsewhere in the app: `gtk4::ListBox` (single selection) inside a `gtk4::ScrolledWindow` (fills a bounded dialog area), `gtk4::CheckButton` for the System/Background visibility toggles, and `gtk4::SearchEntry` (or `Entry`) for the filter box. No new crate is needed.

### Wildcard matching: in-core Rust matcher, no new crate
**Justification:** A small, testable `glob`-style matcher (`*` greedy, otherwise literal) in `core/categorize.rs` is ~20 lines and avoids adding a dependency (the `globset`/`fnmatch` crates are unnecessary for this simple `*`-only syntax). Core logic stays OS-agnostic and unit-testable.

## Architectural design

### Layer separation (extends Epic 1 and 2)

```
src/
  core/           # OS-agnostic: DB schema, categorisation rules (now with wider
                  # binary matching), pie-chart model, threshold evaluation,
                  # override storage/loading, smoothing, disk threshold
  platform/linux/ # Linux-specific: /proc scanning, /sys disk info, GTK UI,
                  # menu bar, drilldown, app properties, app-list selector
  main.rs         # Entry point: wires core + platform
```

### Shared app-list widget/flow

The merge selector and the app definitions dialog share one app-list view
(so the two stay "extremely similar" as US-006 requires):

- **Filter row**: `SearchEntry` (focused on open) + two `CheckButton`s
  ("Show System apps", "Show Background apps"), both unchecked by default.
- **List**: `ListBox` with `SelectionMode::Single`, inside a
  `ScrolledWindow` that `hexpand`/`vexpand`s within the dialogue content
  area. Entries are `ListBoxRow`s showing the display name (fallback: binary
  name / launch identity), sorted alphabetically by display name for stable
  ordering.
- **Visibility rule** per entry: shown iff
  (checkbox-visible by category) AND (filter matches display name OR any
  binary name OR any binary path, case-insensitive).
- **Empty state**: a plain-language "No matching applications" label when
  the filtered list is empty.
- **Merge mode**: bottom-left "Merge into selected app" button, sensitive
  only when exactly one row is selected; Cancel button. Confirming calls
  `DefinitionsDb::merge_applications(os, source_identity, target_identity)`
  as today (exact same DB semantics: archive source with `merged_into`,
  merge binaries into target), closes the dialog and calls
  `rebuild_charts`.
- **Definitions (edit) mode**: opened from the menu ("Manage Allocations" /
  "App Definitions"); selecting an entry opens the existing US-010
  Application properties window for that entry (reused — same UI), so edit
  behaviour (display name, category, binaries, merge, save/cancel) is
  identical to the drilldown path. Save updates DB + `rebuild_charts`.

### Where the code lives

- `src/platform/linux/ui.rs`:
  - New shared app-list builder used by both `show_merge_targets_dialog`
    (replacing the current flat button list) and
    `show_allocation_manager` (replacing its current list dialog), e.g.
    `build_app_selector(...)` returning the list widget + selected
    identity + filter controls, or a shared dialog builder parameterised by
    mode (Merge / Browse).
  - Filter matching is a pure helper, e.g.
    `app_matches_filter(alloc, display_label, filter) -> bool`, unit-tested.
- `src/core/categorize.rs`:
  - Binary matching extended: bare binary name matches the process binary
    name anywhere; explicit path matches exact; entries containing `*` are
    matched as greedy wildcards (against the full binary path, and against
    the binary name for bare names). Implemented via a small pure
    `binary_entry_matches(entry, binary_path) -> bool` + a
    `wildcard_match(pattern, text) -> bool` helper, both unit-tested.
  - Existing behaviour (exact path entry, exact name entry, merge/identity
    resolution) preserved.
- `src/core/db.rs`: no schema change expected (`load_allocations` already
  returns active allocations with display_name, category, binaries).
  `merge_targets` already excludes source and archived entries — reused.

### Tests/docs touched

- Add unit tests for filter matching, wildcard matching, and bare-name
  matching; update existing `categorize_matches_allocation_by_binary_name`
  / `..._by_full_binary_path` tests to add wildcard cases.
- UI/E2E tests for the selector: scroll list with many definitions,
  checkboxes default off/on toggling, filter by display name / binary name /
  binary path, single selection enabling the merge button, merge flow, and
  the menu-driven definitions list editing.
