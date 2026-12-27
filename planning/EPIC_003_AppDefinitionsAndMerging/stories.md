# EPIC 003: App definitions and merging

This epic redesigns the application selection experience (used when merging app definitions and when browsing app definitions from the menu) and widens how binary entries in an app definition match processes.

## US-001: Show or hide System entries

As a user, I want a checkbox to show or hide System app entries in the app list so the list stays manageable unless I need to see them.

### Acceptance criteria

- The app list (merge selector and the app definitions dialog) has a checkbox labelled "Show System apps" (or similar).
- The checkbox is unchecked (disabled from showing System entries) by default each time the list is opened.
- When unchecked, app entries whose category is System are hidden from the list.
- When checked, System app entries are shown in the list (subject to the filter box, if any).
- Toggling the checkbox updates the list immediately without closing or re-opening the dialog.
- The checkbox applies in both the merge selector and the app definitions list.

## US-002: Show or hide Background entries

As a user, I want a checkbox to show or hide Background app entries in the app list so I can focus on the apps I am interested in.

### Acceptance criteria

- The app list has a checkbox labelled "Show Background apps" (or similar).
- The checkbox is unchecked (disabled from showing Background entries) by default each time the list is opened.
- When unchecked, app entries whose category is Background are hidden from the list.
- When checked, Background app entries are shown in the list (subject to the filter box, if any).
- Toggling the checkbox updates the list immediately without closing or re-opening the dialog.
- The checkbox applies in both the merge selector and the app definitions list.

## US-003: Scrollable list of app entries

As a user, I want the app list to be scrollable and fit within the dialog so that many app definitions can be browsed without entries falling off the screen.

### Acceptance criteria

- The list of app entries is shown in a scrollable container that fits within the dialog's content area.
- The list never extends the dialog beyond the screen / dialogue bounds; when there are more entries than fit, a scrollbar appears and all entries remain reachable by scrolling.
- Each entry is shown by its display name (falling back to the binary name / launch identity when no display name is set).
- The list is ordered deterministically and stably (entries do not jump around between opens), e.g. alphabetically by display name.
- The dialog can be resized and the list fills the available space accordingly.
- Keyboard navigation (arrow keys, Home/End, Page Up/Down) and mouse wheel scrolling work in the list.

## US-004: Filter box

As a user, I want to type in a filter box to narrow the list of app entries so I can find the app I want quickly.

### Acceptance criteria

- The app list has a text filter box above it.
- Typing in the filter box filters the visible entries as you type (no need to press Enter).
- The filter matches (case-insensitively) against: the app's display name, each binary name in the entry's binary list, and each binary path in the entry's binary list.
- An entry is shown if any of those fields matches the filter text; entries that match none are hidden.
- The filter combines with the System/Background visibility checkboxes (an entry is shown only if it passes both the checkbox visibility rules and the filter).
- Clearing the filter restores the full list (subject to the visibility checkboxes).
- An empty-result state is shown (e.g. a plain-language "No matching applications" message) when nothing matches.
- The filter box is focused by default when the dialog/selector opens so the user can start typing immediately.

## US-005: Merge with the selected app

As a user, I want to select exactly one target app from the redesigned list and confirm the merge so the merge selector is usable with many app definitions.

### Acceptance criteria

- The merge selector uses the list described in US-001–US-004 (System/Background checkboxes, scrollable list, filter box).
- Only one app entry can be selected at a time (single selection: choosing a different entry deselects the previous one).
- The merge action is only available (button enabled) when exactly one entry is selected.
- The merge control is clearly labelled (e.g. "Merge into selected app") and confirming it merges the originally selected application into the selected target app, as in US-010 of Epic 2.
- The source application is archived in the DB with `merged_into` recorded, exactly as before.
- Cancel closes the selector without merging anything.
- After a successful merge the dialog closes and the pie charts refresh to reflect the merged application.
- The source app itself is not offered as a merge target (it is excluded from the list as before).

## US-006: App definitions list from the menu

As a user, I want to open the list of app definitions from the menu and browse, filter, and edit entries in the same way as the merge selector so I can manage my app definitions from one place.

### Acceptance criteria

- The menu bar provides an option (e.g. Settings → Manage Allocations / App Definitions) that opens the app definitions dialog.
- The dialog presents app entries using the same list UI as the merge selector: System/Background show/hide checkboxes (disabled by default), scrollable list ordered by display name, filter box matching display name / binary name / binary path, single selection.
- Selecting an entry lets the user edit its properties (display name, category, binary list — as in Epic 2 US-010) using the same properties editing window as from the drilldown pie segment.
- Saving an edited definition updates the DB and immediately updates the pie charts (same behaviour as Epic 2 US-010).
- Cancelling an edit abandons changes; closing the dialog changes nothing.
- The dialog is reachable without going through a pie drilldown, and uses the same interaction pattern (look, filter, select, edit) as the merge selector.

## US-007: Wider binary matching

As a user, I want binary entries in an app definition to match more broadly so that one definition can cover binaries regardless of path or with wildcards.

### Acceptance criteria

- When a binary entry with no path (a bare binary name, e.g. `chrome`) is included in an app definition, it matches a process's binary wherever it is located on the filesystem (any directory/path).
- When the binary entry is a path with no wildcard (e.g. `/opt/google/chrome/chrome`), it matches only a process with that exact binary path.
- When an asterisk (`*`) appears in a binary entry — either in the path portion or in the binary name — the `*` is treated as a wildcard that matches greedily (zero or more characters), and the entry matches a process's binary path (or binary name) accordingly.
- Wildcard matching is applied against the process's full binary path (and, for a bare name entry, the binary name component anywhere).
- Multiple `*`s in an entry are each wildcards; matching is case-sensitive for paths and names.
- Matching entries are checked in the same order as before (launch identity, then binary entries); category override and application identity resolution work the same way for wildcard / bare-name matches as for exact matches.
- Existing exact-path and exact-name binary entries continue to match exactly as before.
