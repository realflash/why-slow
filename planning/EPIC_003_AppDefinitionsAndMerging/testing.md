# Testing: EPIC_003_AppDefinitionsAndMerging

## Testing matrix

Each row is a story from `stories.md`. For each acceptance criterion (AC), the matrix notes:

- **New tests** — tests to add for this story.
- **Changed tests** — existing tests (from Epic 1/2 or earlier EPIC 003 stories) that must be updated because behavior changed.
- **Where** — unit test (`src/core`, `src/platform/linux`), integration test (`tests/`), or UI/E2E test (headless GTK + Xvfb + pyatspi/XTest).

---

## US-001: Show or hide System entries

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Checkbox present, unchecked by default | UI test: open merge selector → find "Show System apps" checkbox → assert not active | None | UI |
| Unchecked hides System entries | Unit test: visibility filter `visible_by_category(alloc, show_system=false, show_background=..)` excludes System | None | Unit (`platform/linux/ui.rs`) |
| Checked shows System entries | UI test: toggle checkbox on → System entries appear immediately; toggle off → hidden | None | UI |
| Applies to merge selector and definitions list | UI test: same checkbox behaviour in the definitions dialog (US-006) | None | UI |

## US-002: Show or hide Background entries

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Checkbox present, unchecked by default | UI test: open merge selector → assert "Show Background apps" not active | None | UI |
| Unchecked hides Background entries | Unit test: visibility filter excludes Background | None | Unit (`platform/linux/ui.rs`) |
| Checked shows Background entries | UI test: toggle on/off updates list immediately | None | UI |
| Applies to merge selector and definitions list | UI test: definitions dialog shows the same behaviour | None | UI |

## US-003: Scrollable list of app entries

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Scrollable container bounded by dialog | UI test: with many definitions (e.g. 60), list fits inside dialog bounds and a scrollbar appears; all entries reachable by scrolling | Old merge dialog test (flat buttons, no list) replaced | UI |
| Entries shown by display name (fallback binary name / identity) | Unit test: label helper returns display_name, else binary name, else identity | None | Unit (`platform/linux/ui.rs`) |
| Deterministic stable ordering | Unit test: entries sorted alphabetically by display name regardless of input order | None | Unit (`platform/linux/ui.rs`) |
| Resizable; list fills available space | UI test: dialog resize keeps list bounded and scrollable | None | UI |
| Keyboard + wheel scrolling | UI test: list widget accepts keyboard focus/navigation and scrolling | None | UI |

## US-004: Filter box

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Filter box above the list, filters as you type | UI test: set filter text → list updates without Enter | None | UI |
| Matches display name, binary name, binary path (case-insensitive) | Unit test: `app_matches_filter` matches each field; non-matching entry hidden; case-insensitive | None | Unit (`platform/linux/ui.rs`) |
| Combines with System/Background checkboxes | Unit/Integration test: entry shown only when both filter and checkbox visibility pass | None | Unit + UI |
| Clearing filter restores list | UI test: clear filter → list restored (subject to checkboxes) | None | UI |
| Empty-result message shown | UI test: filter with no matches → "No matching applications" visible | None | UI |
| Filter box focused on open | UI test: on open, filter entry is the focused widget | None | UI |

## US-005: Merge with the selected app

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Merge selector uses the US-001–004 list | UI test: open merge → list, checkboxes, filter present | Existing `test_merge_application_into_target` rewritten for the new list UI | UI |
| Single selection | UI test: selecting another entry deselects the first (only one selected row) | None | UI |
| Merge button enabled only when one selected | UI test: button insensitive before selection, sensitive after selecting one row | None | UI |
| Confirm merges into selected target (as US-010 Epic 2) | UI test: select target → confirm → DB shows source archived with `merged_into`, target binaries merged | Existing DB merge tests unchanged | UI + Unit (`core/db.rs`) |
| Cancel does nothing | UI test: cancel → DB unchanged | None | UI |
| Dialog closes and pies refresh after merge | UI test: after merge dialog closed and charts updated (segment merged) | None | UI |
| Source excluded from targets | Unit test: `merge_targets` excludes source (existing) + UI test source row absent from list | Keep existing `merge_targets_excludes_source_and_archived` | Unit + UI |

## US-006: App definitions list from the menu

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Menu option opens the definitions dialog | UI test: menu option opens the dialog | Existing "Manage Allocations" flow updated to new dialog | UI |
| Uses the same list UI as merge selector | UI test: checkboxes (default off), filter, scrollable list, single selection present | None | UI |
| Selecting an entry opens the same properties edit window | UI test: select entry → properties window with display name/category/binaries | Existing drilldown properties tests unchanged | UI |
| Save updates DB + immediate pie refresh | Integration/UI test: edit name/category → save → DB + chart updated | Reuses US-010 save test/behaviour | Integration + UI |
| Cancel abandons; closing changes nothing | UI test: cancel → DB unchanged | None | UI |
| Reachable without drilldown, same interaction pattern | UI test: open from menu → filter/select → edit | None | UI |

## US-007: Wider binary matching

| AC | New tests | Changed tests | Where |
|----|-----------|---------------|-------|
| Bare binary name matches any path | Unit test: entry `chrome` matches `/opt/google/chrome/chrome` and `/usr/bin/chrome` | Existing `categorize_matches_allocation_by_binary_name` — keep | Unit (`core/categorize.rs`) |
| Explicit path matches exact only | Unit test: entry `/opt/google/chrome/chrome` matches only that path | Existing `categorize_matches_allocation_by_full_binary_path` — keep | Unit (`core/categorize.rs`) |
| `*` wildcard greedy in path or name | Unit test: `wildcard_match` (`*.log`, `/opt/*/chrome`, `chrome*`, `*chrome*`, multiple `*`); entry with wildcard matches `/opt/google/chrome/chrome` etc. | None | Unit (`core/categorize.rs`) |
| Wildcard applied against full path / bare name | Unit test: `binary_entry_matches` cases | None | Unit (`core/categorize.rs`) |
| Multiple `*`, case-sensitive | Unit test: multiple stars; case-sensitivity checks | None | Unit (`core/categorize.rs`) |
| Matching order/override/identity unchanged | Unit test: categorize/resolve_app_identity with wildcard entries behave like exact ones | Existing categorize tests unchanged | Unit (`core/categorize.rs`) |
| Existing exact entries still match exactly | Existing tests remain green | None | Unit |

---

## Test levels

1. **Unit tests** (`cargo test`): filter matching, visibility checks, label/ordering helpers, wildcard + bare-name binary matching.
2. **Integration tests** (`tests/integration.rs`): merge DB semantics unchanged, categorize/resolve_app_identity with wildcard definitions.
3. **UI tests** (headless GTK + Xvfb + pyatspi + XTest): the selector/definitions dialog with many definitions: scroll, checkboxes default off/on, filter box, single selection, merge confirm/cancel, edit from menu.
4. **Snapshot tests**: list area bounded within the dialog when many entries exist.
