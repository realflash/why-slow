
"""EPIC 3 UI/E2E tests: app definitions list, merge selector, filter, checkboxes
and wider binary matching (categorize covered by unit tests).

Run: python3 tests/ui/test_epic3_ui.py  (also part of `make ui-test`)
"""
import os
import sqlite3
import sys
import time
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import ui_harness as h  # noqa: E402

import pyatspi  # noqa: E402


def _insert_allocations(rows):
    """Insert test allocations (identity, display, category, binaries)."""
    conn = sqlite3.connect(h.DB_PATH)
    for identity, display, category, binaries in rows:
        conn.execute(
            "INSERT OR REPLACE INTO app_allocations "
            "(launch_identity, category, os, override_source, display_name, archived, binaries) "
            "VALUES (?, ?, 'linux', 'user', ?, 0, ?)",
            (identity, category, display, binaries),
        )
    conn.commit()
    conn.close()


def _open_definitions_dialog(app):
    """Open the App definitions dialog from the Settings menu."""
    wx, wy, ww, wd, _ = h.window_geometry()
    h.click_screen(wx + 153, wy + 13)  # Settings menubar item
    time.sleep(0.6)
    h.click_screen(wx + 150, wy + 90)  # "Manage Allocations" popover item
    time.sleep(1.0)
    return h.find_node(app, "Select an application to edit its definition.", timeout=3)


def _list_items(app):
    return [n for n in h._walk(app) if n.getRoleName() == "list item"]


def _item_label(item):
    try:
        ch = item.getChildAtIndex(0)
        return ch.name or ""
    except Exception:
        return ""


def _visible_items(app):
    out = []
    for it in _list_items(app):
        try:
            if it.getState().contains(pyatspi.STATE_SHOWING):
                out.append(it)
        except Exception:
            continue
    return out


def _find_checkbox(app, name):
    for n in h._walk(app):
        try:
            if n.name == name and n.getRoleName() == "check box":
                return n
        except Exception:
            continue
    return None


def _window_origin(title):
    """Top-left screen coords of a dialog window by title (xwininfo)."""
    import subprocess

    out = subprocess.run(
        ["xwininfo", "-name", title],
        env=dict(os.environ, DISPLAY=h.DISPLAY),
        capture_output=True,
        text=True,
    ).stdout
    x = y = None
    for line in out.splitlines():
        if "Absolute upper-left X" in line:
            x = int(line.split(":")[1])
        elif "Absolute upper-left Y" in line:
            y = int(line.split(":")[1])
    return x, y


def _click_node(node, window_title):
    """Click an accessible node using its WINDOW_COORDS extents and the dialog
    window's origin (AT-SPI widgets here expose 0,0 for desktop coords)."""
    ext = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
    wx, wy = _window_origin(window_title)
    h.click_screen(wx + ext.x + ext.width // 2, wy + ext.y + ext.height // 2)


def _toggle_checkbox(app, cb):
    # GTK4 CheckButton has no AT-SPI action: click it by coordinates.
    _click_node(cb, "App definitions")
    time.sleep(0.3)


def _set_filter(app, text):
    for n in h._walk(app):
        try:
            if n.getRoleName() in ("entry", "text"):
                n.queryEditableText().setTextContents(text)
                return True
        except Exception:
            continue
    return False


def _list_of_selected_parent(app):
    """The AT-SPI `list` container that exposes Selection (first list item's parent)."""
    items = _list_items(app)
    if not items:
        return None
    try:
        return items[0].parent
    except Exception:
        return None


def _select_item_index(app, index):
    lst = _list_of_selected_parent(app)
    sel = lst.querySelection()
    sel.selectChild(index)
    return sel


def _selected_index(app):
    lst = _list_of_selected_parent(app)
    sel = lst.querySelection()
    if sel.nSelectedChildren == 0:
        return None
    try:
        child = sel.getSelectedChild(0)
        return child.getIndexInParent()
    except Exception:
        return None


TEST_ROWS = [
    ("/opt/zzzzz/bgapp", "Zzzz Background App", "Background", "/opt/zzzzz/bgapp"),
    ("/opt/zzzzz/sysapp", "Zzzz System App", "System", "/opt/zzzzz/sysapp"),
    ("/opt/zzzzz/userapp", "Zzzz User App", "User", "/opt/zzzzz/userapp"),
] + [
    (f"/opt/zzzzz/item{i:02d}", f"Zzzz Item {i:02d}", "User", f"/opt/zzzzz/item{i:02d}")
    for i in range(40)
]


class Epic3UiCase(unittest.TestCase):
    """Start app with deterministic test allocations; restore the DB after."""

    def setUp(self):
        h.ensure_display()
        self.db_backup = h.backup_settings_db()
        _insert_allocations(TEST_ROWS)
        self.app_proc = h.AppProcess().start()
        self.app, self.frame = h.wait_for_window_presented(timeout=20, pid=self.app_proc.proc.pid)
        self.assertIsNotNone(self.app, "why-slow window did not appear")
        time.sleep(3.0)  # let the first refresh tick happen

    def tearDown(self):
        if getattr(self, "app_proc", None) is not None:
            self.app_proc.stop()
        h.restore_settings_db(self.db_backup)
        if self.db_backup is None and os.path.exists(h.DB_PATH):
            os.remove(h.DB_PATH)
        time.sleep(0.2)


class TestAppDefinitionsDialog(Epic3UiCase):
    """US-001..US-004 & US-006: app definitions dialog from the menu."""

    def test_dialog_opens_from_menu_with_checkboxes_off_by_default(self):
        self.assertIsNotNone(_open_definitions_dialog(self.app), "definitions dialog did not open")
        for name in ("Show System apps", "Show Background apps"):
            cb = _find_checkbox(self.app, name)
            self.assertIsNotNone(cb, f"missing checkbox {name}")
            self.assertFalse(
                cb.getState().contains(pyatspi.STATE_CHECKED),
                f"{name} should be unchecked by default",
            )

    def test_checkboxes_show_and_hide_system_and_background_entries(self):
        self.assertIsNotNone(_open_definitions_dialog(self.app))
        labels_default = [_item_label(i) for i in _visible_items(self.app)]
        self.assertIn("Zzzz User App", labels_default)
        self.assertNotIn("Zzzz System App", labels_default, "System shown while unchecked")
        self.assertNotIn("Zzzz Background App", labels_default, "Background shown while unchecked")

        sys_cb = _find_checkbox(self.app, "Show System apps")
        _toggle_checkbox(self.app, sys_cb)
        time.sleep(0.4)
        labels = [_item_label(i) for i in _visible_items(self.app)]
        self.assertIn("Zzzz System App", labels, "System not shown after checking box")
        self.assertNotIn("Zzzz Background App", labels)

        bg_cb = _find_checkbox(self.app, "Show Background apps")
        _toggle_checkbox(self.app, bg_cb)
        time.sleep(0.4)
        labels = [_item_label(i) for i in _visible_items(self.app)]
        self.assertIn("Zzzz Background App", labels, "Background not shown after checking box")

        # Unchecking hides again immediately.
        _toggle_checkbox(self.app, sys_cb)
        time.sleep(0.4)
        labels = [_item_label(i) for i in _visible_items(self.app)]
        self.assertNotIn("Zzzz System App", labels, "System not hidden after unchecking box")

    def test_list_is_sorted_alphabetically(self):
        self.assertIsNotNone(_open_definitions_dialog(self.app))
        labels = [_item_label(i) for i in _visible_items(self.app)]
        lower = [l.lower() for l in labels]
        self.assertEqual(lower, sorted(lower), f"list not sorted: {labels[:8]}")

    def test_filter_matches_display_name_and_binary(self):
        self.assertIsNotNone(_open_definitions_dialog(self.app))
        # By display name.
        self.assertTrue(_set_filter(self.app, "Zzzz User App"))
        time.sleep(0.4)
        labels = [_item_label(i) for i in _visible_items(self.app)]
        self.assertEqual(labels, ["Zzzz User App"])
        # By binary path component.
        self.assertTrue(_set_filter(self.app, "/opt/zzzzz/item03"))
        time.sleep(0.4)
        labels = [_item_label(i) for i in _visible_items(self.app)]
        self.assertEqual(labels, ["Zzzz Item 03"])
        # No match -> empty state message, no items visible.
        self.assertTrue(_set_filter(self.app, "no-such-application-zzz"))
        time.sleep(0.4)
        self.assertEqual(_visible_items(self.app), [])
        self.assertIn("No matching applications", h.collect_texts(self.app))
        # Clear filter restores the list.
        self.assertTrue(_set_filter(self.app, ""))
        time.sleep(0.4)
        self.assertGreater(len(_visible_items(self.app)), 20)

    def test_filter_combines_with_checkboxes(self):
        self.assertIsNotNone(_open_definitions_dialog(self.app))
        self.assertTrue(_set_filter(self.app, "Zzzz"))
        time.sleep(0.4)
        labels = [_item_label(i) for i in _visible_items(self.app)]
        self.assertIn("Zzzz User App", labels)
        self.assertNotIn("Zzzz System App", labels)
        sys_cb = _find_checkbox(self.app, "Show System apps")
        _toggle_checkbox(self.app, sys_cb)
        time.sleep(0.4)
        labels = [_item_label(i) for i in _visible_items(self.app)]
        self.assertIn("Zzzz System App", labels, "filter+checkbox should show System")

    def test_selecting_entry_opens_properties_dialog(self):
        self.assertIsNotNone(_open_definitions_dialog(self.app))
        self.assertTrue(_set_filter(self.app, "Zzzz User App"))
        time.sleep(0.4)
        items = _list_items(self.app)
        # Find the index of the visible Zzzz User App row in the ListBox.
        idx = next(
            (i for i, it in enumerate(items) if _item_label(it) == "Zzzz User App"),
            None,
        )
        self.assertIsNotNone(idx)
        _select_item_index(self.app, idx)
        time.sleep(1.0)
        self.assertIsNotNone(
            h.find_node(self.app, "Display name:", timeout=3),
            "selecting an entry did not open the properties window",
        )
        # Cancel closes properties; dialog reopens/refreshes.
        cancel = h.find_node(self.app, "Cancel", role="push button", timeout=2)
        self.assertIsNotNone(cancel)
        h.press(cancel)
        time.sleep(1.0)

    def test_dialog_fits_and_list_scrolls(self):
        self.assertIsNotNone(_open_definitions_dialog(self.app))
        # The definitions dialog must fit within the screen height.
        import subprocess

        env = dict(os.environ, DISPLAY=h.DISPLAY)
        out = subprocess.run(
            ["xwininfo", "-name", "App definitions"], env=env, capture_output=True, text=True
        ).stdout
        hgt = None
        for line in out.splitlines():
            if line.strip().startswith("Height:"):
                hgt = int(line.split(":")[1])
        self.assertIsNotNone(hgt, "App definitions dialog window not found")
        self.assertLessEqual(hgt, 900, "definitions dialog taller than the screen")
        # Many rows exist (scroll needed): more list items than would fit in the dialog.
        total = len(_list_items(self.app))
        self.assertGreaterEqual(total, 40)


class TestMergeSelector(Epic3UiCase):
    """US-005 + US-001..004: merge selector uses the shared app list."""

    def _open_merge_dialog(self):
        # Open a properties dialog via drilldown, then press Merge….
        wx, wy, ww, wd, _ = h.window_geometry()
        from PIL import Image

        h.click_screen(wx + ww // 2, wy + wd // 2 - 10)
        time.sleep(0.8)
        opened = False
        tried = set()
        for _ in range(60):
            if h.find_node(self.app, "Display name:", timeout=0.2) is not None:
                opened = True
                break
            if h.wait_for_node(self.app, "Return to all charts", timeout=0.2) is None:
                h.click_screen(wx + ww // 2, wy + wd // 2 - 10)
                time.sleep(0.6)
                continue
            shot = h.screenshot()
            im = Image.open(shot).convert("RGB")
            os.remove(shot)
            cands = [
                (x, y)
                for y in range(wy + 120, wy + wd - 100, 10)
                for x in range(wx + 120, wx + ww - 120, 10)
                if max(im.getpixel((x, y))) - min(im.getpixel((x, y))) > 90
                and max(im.getpixel((x, y))) > 140
                and (x, y) not in tried
            ]
            if not cands:
                break
            cands = [c for c in cands if c[1] > wy + wd // 2 + 20] or cands
            x, y = cands[0]
            for dx in range(-15, 16, 10):
                for dy in range(-15, 16, 10):
                    tried.add((x + dx, y + dy))
            tried.add((x, y))
            h.click_screen(x, y)
            time.sleep(0.6)
        self.assertTrue(opened, "properties dialog did not open")
        merge_btn = h.find_node(self.app, "Merge…", role="push button", timeout=3)
        self.assertIsNotNone(merge_btn, "Merge button missing")
        h.press(merge_btn)
        time.sleep(1.0)
        return next(
            (
                n.name
                for n in h._walk(self.app)
                if n.name and n.name.startswith("Merge ")
            ),
            None,
        )

    def test_merge_selector_has_filter_and_checkboxes(self):
        title = self._open_merge_dialog()
        self.assertIsNotNone(title, "merge dialog did not open")
        self.assertIsNotNone(_find_checkbox(self.app, "Show System apps"))
        self.assertIsNotNone(_find_checkbox(self.app, "Show Background apps"))
        self.assertTrue(_set_filter(self.app, "Zzzz User App"))
        time.sleep(0.4)
        labels = [_item_label(i) for i in _visible_items(self.app)]
        self.assertEqual(labels, ["Zzzz User App"])

    def test_single_selection_and_merge_into_selected(self):
        title = self._open_merge_dialog()
        self.assertIsNotNone(title)
        source_identity = title[len("Merge ") :].rsplit(" into", 1)[0]
        # Single selection: selecting another entry deselects the previous one.
        vis = _visible_items(self.app)
        if len(vis) >= 2:
            i0 = vis[0].getIndexInParent()
            i1 = vis[1].getIndexInParent()
            lst = vis[0].parent.querySelection()
            lst.selectChild(i0)
            time.sleep(0.2)
            lst.selectChild(i1)
            time.sleep(0.3)
            sel = _list_of_selected_parent(self.app).querySelection()
            self.assertEqual(sel.nSelectedChildren, 1, "more than one entry selected")
            self.assertTrue(sel.isChildSelected(i1), "newly selected entry is not selected")
            self.assertFalse(sel.isChildSelected(i0), "previous entry still selected")
        # Exclude the source; use our test target (make it a "User" entry).
        self.assertTrue(_set_filter(self.app, "Zzzz User App"))
        time.sleep(0.4)
        items = _list_items(self.app)
        idx = next(
            (i for i, it in enumerate(items) if _item_label(it) == "Zzzz User App"),
            None,
        )
        self.assertIsNotNone(idx, "test target not listed")
        merge_btn = h.find_node(self.app, "Merge into selected app", role="push button", timeout=2)
        self.assertIsNotNone(merge_btn)
        self.assertFalse(merge_btn.getState().contains(pyatspi.STATE_SENSITIVE))
        sel = _select_item_index(self.app, idx)
        time.sleep(0.5)
        # Single selection: only one child selected.
        self.assertEqual(sel.nSelectedChildren, 1)
        # Selecting a different entry (if another is visible before filtering): check single.
        merge_btn = h.find_node(self.app, "Merge into selected app", role="push button", timeout=2)
        self.assertTrue(merge_btn.getState().contains(pyatspi.STATE_SENSITIVE))
        h.press(merge_btn)
        time.sleep(1.0)
        conn = sqlite3.connect(h.DB_PATH)
        archived = conn.execute(
            "SELECT launch_identity, archived, merged_into FROM app_allocations WHERE launch_identity = ? AND archived = 1",
            (source_identity,),
        ).fetchall()
        conn.close()
        self.assertTrue(archived, f"source {source_identity!r} was not archived")
        self.assertTrue(archived[0][2], "merged_into not recorded")


if __name__ == "__main__":
    unittest.main(verbosity=2)
