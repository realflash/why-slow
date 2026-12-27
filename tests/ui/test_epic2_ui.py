"""EPIC 2 UI/E2E tests (headless GTK, AT-SPI + Xvfb + screenshots).

Run: python3 tests/ui/test_epic2_ui.py  (or `make ui-test`)
Requires the documented tooling: see README.md "End-to-end test tooling".

Assertions follow planning/EPIC_002_Understandability/testing.md (UI/E2E rows).
"""

import os
import subprocess
import sys
import time
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import ui_harness as h  # noqa: E402

from PIL import Image  # noqa: E402


class UiTestCase(unittest.TestCase):
    """Base: fresh app per test, cleaned up afterwards."""

    def setUp(self):
        h.ensure_display()
        self.app_proc = h.AppProcess().start()
        self.app, self.frame = h.wait_for_window_presented(timeout=20, pid=self.app_proc.proc.pid)
        self.assertIsNotNone(self.app, "why-slow window did not appear via AT-SPI")
        self._wait_for_charts()

    def _wait_for_charts(self):
        # Wait for the first 2s refresh tick: charts replace "Looking...".
        deadline = time.time() + 10
        while time.time() < deadline:
            names = h.collect_texts(self.app)
            if "Processor" in names and "Memory" in names and "Storage" in names:
                return
            time.sleep(0.15)
        self.fail("pie charts did not appear after the first refresh")

    def tearDown(self):
        if getattr(self, "app_proc", None) is not None:
            self.app_proc.stop()
        # Let the AT-SPI tree settle before the next test.
        time.sleep(0.3)

    def texts(self):
        return h.collect_texts(self.app)

    def _menubar_nodes(self):
        """The four top-level menu push buttons in the menubar."""
        panel = self.frame.getChildAtIndex(0)  # outer box
        menubar = panel.getChildAtIndex(0)
        out = {}
        for i in range(menubar.childCount):
            c = menubar.getChildAtIndex(i)
            if c.name:
                out[c.name] = c
        return out, menubar


class TestMenuBar(UiTestCase):
    """US-005: traditional menu bar."""

    def test_menu_bar_has_top_level_menus(self):
        names = self.texts()
        for menu in ("File", "View", "Settings", "Help"):
            self.assertIn(menu, names, f"menu bar missing {menu}")

    def test_no_standalone_settings_button(self):
        # The menubar has exactly File/View/Settings/Help top-level menus.
        menus, menubar = self._menubar_nodes()
        for menu in ("File", "View", "Settings", "Help"):
            self.assertIn(menu, menus, f"menu bar missing {menu}")
        # No standalone Settings button outside the menubar subtree.
        def walk_within(node, inside_menu):
            found = []
            try:
                nm = node.name
                role = node.getRoleName()
            except Exception:
                return found
            if nm == "Settings" and role == "push button" and not inside_menu:
                found.append(node)
            for i in range(getattr(node, "childCount", 0)):
                try:
                    child = node.getChildAtIndex(i)
                except Exception:
                    continue
                found.extend(walk_within(child, inside_menu or node == menubar))
            return found
        outside = walk_within(self.frame, False)
        self.assertEqual(outside, [], "Standalone Settings button exists outside the menu bar")
        # Menu-only entries are not standalone top-level buttons.
        names = self.texts()
        self.assertNotIn("Manage Allocations", names)
        self.assertNotIn("About", names)

    def test_no_refreshed_status_label(self):
        # US-006: no "Refreshed" status label at startup.
        self.assertFalse(any("Refreshed" in t for t in self.texts()))

    def test_file_menu_opens_with_quit(self):
        wx, wy, _, _, _ = h.window_geometry()

        def popover_open():
            shot = h.screenshot()
            im = Image.open(shot).convert("RGB")
            white = sum(
                1
                for y in range(wy + 40, wy + 130)
                for x in range(wx + 5, wx + 90)
                if im.getpixel((x, y)) == (255, 255, 255)
            )
            os.remove(shot)
            return white

        # The first click may only focus the window under the WM.
        h.click_screen(wx + 25, wy + 13)
        time.sleep(0.5)
        white = popover_open()
        if white <= 200:
            h.click_screen(wx + 25, wy + 13)
            time.sleep(0.5)
            white = popover_open()
        self.assertGreater(white, 200, "File menu popover did not open")


class TestLookingState(UiTestCase):
    """US-006: startup Looking... state."""

    def test_looking_then_pies(self):
        # Looking... is shown before the first moving-average sample; it is
        # replaced by the charts once the first refresh completes.
        # Poll quickly on a fresh instance.
        self.app_proc.stop()
        proc = h.AppProcess().start()
        try:
            saw_looking = False
            deadline = time.time() + 10
            while time.time() < deadline:
                app = h.find_app(timeout=0.3, pid=proc.proc.pid)
                if app is not None:
                    if "Looking..." in h.collect_texts(app):
                        saw_looking = True
                        break
                time.sleep(0.05)
            self.assertTrue(saw_looking, "Looking... was not shown at startup")
            # Wait for the first 2s refresh tick.
            time.sleep(3.0)
            app = h.find_app(timeout=2, pid=proc.proc.pid)
            self.assertIsNotNone(app)
            texts = h.collect_texts(app)
            self.assertNotIn("Looking...", texts, "Looking... persisted after first sample")
            self.assertIn("Processor", texts)
            self.assertIn("Memory", texts)
            self.assertIn("Storage", texts)
        finally:
            proc.stop()


class TestDescriptions(UiTestCase):
    """US-007: plain-language labels under each pie title."""

    def test_descriptions_present(self):
        names = self.texts()
        self.assertIn("Does the work your applications request. Apps share processors.", names)
        self.assertIn("Working memory in use. Apps share memory.", names)
        self.assertIn(
            "How busy your storage devices are saving and loading data. Apps share storage device(s).",
            names,
        )


class TestPause(UiTestCase):
    """US-009: Pause/Resume button."""

    def test_pause_toggles_label(self):
        btn = h.wait_for_node(self.app, "Pause", role="button", timeout=5)
        self.assertIsNotNone(btn)
        h.press(btn)
        self.assertIsNotNone(h.wait_for_node(self.app, "Resume", timeout=3))
        btn = h.wait_for_node(self.app, "Resume", role="button", timeout=2)
        h.press(btn)
        self.assertIsNotNone(h.wait_for_node(self.app, "Pause", timeout=3))


class TestPauseBackdrop(unittest.TestCase):
    """The Pause button must not look greyed out when the app window is not
    focused (GTK `:backdrop` state, e.g. right after the app starts while
    another window has focus). Theme backdrop rules dim button text to grey;
    the pause button overrides that.

    Uses GTK_THEME=Greybird, whose backdrop rule `button:backdrop label
    { color: #858585 }` reproduces the reported symptom under headless Xvfb.
    """

    def _text_darkness(self, wx, wy, ww, wd):
        """Darkest pixel sum in the Pause label region (right of the icon)."""
        shot = h.screenshot()
        im = Image.open(shot).convert("RGB")
        crop = im.crop((wx + ww // 2 - 10, wy + wd - 70, wx + ww // 2 + 55, wy + wd - 5))
        os.remove(shot)
        return min(sum(px) for px in crop.getdata())

    def test_pause_text_not_greyed_when_window_unfocused(self):
        h.ensure_display()
        proc = h.AppProcess(env_extra={"GTK_THEME": "Greybird"}).start()
        other = None
        try:
            app, frame = h.wait_for_window_presented(timeout=20, pid=proc.proc.pid)
            self.assertIsNotNone(app, "why-slow window did not appear")
            time.sleep(3.5)
            wx, wy, ww, wd, _ = h.window_geometry()
            focused_darkest = self._text_darkness(wx, wy, ww, wd)

            # Give focus to another window (a real WM focus change, so GTK
            # puts the why-slow window into the :backdrop state).
            other = subprocess.Popen(
                ["xmessage", "focus-stealer"],
                env=dict(os.environ, DISPLAY=h.DISPLAY),
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            time.sleep(1.5)
            import pyatspi

            self.assertFalse(
                frame.getState().contains(pyatspi.STATE_ACTIVE),
                "why-slow window did not lose focus (backdrop state not entered)",
            )
            unfocused_darkest = self._text_darkness(wx, wy, ww, wd)

            # Before the fix the backdrop theme rule dimmed the label to
            # #858585 (sum ~399); with the .pause-button:backdrop override it
            # stays dark like the focused state (difference small).
            self.assertLess(
                abs(unfocused_darkest - focused_darkest),
                80,
                f"Pause label greys out in backdrop: focused={focused_darkest} "
                f"unfocused={unfocused_darkest}",
            )
        finally:
            if other is not None:
                other.terminate()
            proc.stop()


class TestAlertTile(UiTestCase):
    """US-011: pink alert tile, bold specific warning text."""

    def test_alert_pink_tile_and_warning(self):
        # Force the Processor to alert by setting its threshold to 0.
        backup = h.backup_settings_db()
        try:
            self.app_proc.stop()
            h.set_setting("cpu_threshold_percent", "0")
            proc = h.AppProcess().start()
            try:
                app, _ = h.wait_for_window_presented(timeout=20, pid=proc.proc.pid)
                self.assertIsNotNone(app)
                # Wait for the first refresh tick + evaluation.
                time.sleep(4.0)
                texts = h.collect_texts(app)
                warned = any("Processors are very busy" in t for t in texts)
                self.assertTrue(warned, "Processor warning text missing")
                # Pink tile: screenshot the window and check the Processor column.
                shot = h.screenshot()
                im = Image.open(shot).convert("RGB")
                wx, wy, ww, wd, _ = h.window_geometry()
                # Processor column is the left third of the charts area.
                x0 = wx + 20
                x1 = wx + ww // 3 - 20
                y0, y1 = wy + 180, wy + wd - 150
                pink = sum(
                    1
                    for y in range(y0, y1, 4)
                    for x in range(x0, x1, 4)
                    if _is_pink(im.getpixel((x, y)))
                )
                total = ((x1 - x0) // 4) * ((y1 - y0) // 4)
                os.remove(shot)
                self.assertGreater(pink, total * 0.15, "Processor alert tile is not pink")
            finally:
                proc.stop()
        finally:
            h.restore_settings_db(backup)
            # Detect and warn if a fresh settings DB grew where none existed.
            if backup is None and os.path.exists(h.DB_PATH):
                os.remove(h.DB_PATH)

    def test_memory_alert_only_when_swapping(self):
        """Memory alerts on active swapping, not a usage percentage: with no
        swap activity occurring there must be no pink Memory tile/warning."""

        def swap_count():
            total = 0
            with open("/proc/vmstat") as f:
                for line in f:
                    if line.startswith("pswpin ") or line.startswith("pswpout "):
                        total += int(line.split()[1])
            return total

        # Let the app run for several refresh ticks while watching swap counters.
        time.sleep(4.5)
        before = swap_count()
        time.sleep(4.0)
        swapped = swap_count() - before
        if swapped != 0:
            self.skipTest("machine swapped during the test; cannot assert no-alert")
        texts = self.texts()
        self.assertFalse(
            any("Working memory is fully used" in t for t in texts),
            "Memory warning shown while no swapping is occurring",
        )
        shot = h.screenshot()
        im = Image.open(shot).convert("RGB")
        wx, wy, ww, wd, _ = h.window_geometry()
        x0 = wx + ww // 3 + 20
        x1 = wx + 2 * ww // 3 - 20
        y0, y1 = wy + 180, wy + wd - 150
        pink = sum(
            1
            for y in range(y0, y1, 4)
            for x in range(x0, x1, 4)
            if _is_pink(im.getpixel((x, y)))
        )
        total = ((x1 - x0) // 4) * ((y1 - y0) // 4)
        os.remove(shot)
        self.assertLess(
            pink,
            total * 0.05,
            "Memory tile is pink although no swapping is occurring",
        )

    def test_memory_alert_with_zero_swap_threshold(self):
        """The memory swap threshold setting is usable: setting it to 0 makes
        the Memory alert fire (pink Memory tile + Memory warning)."""
        backup = h.backup_settings_db()
        try:
            self.app_proc.stop()
            h.set_setting("mem_swap_threshold_kb_per_sec", "0")
            proc = h.AppProcess().start()
            try:
                app, _ = h.wait_for_window_presented(timeout=20, pid=proc.proc.pid)
                self.assertIsNotNone(app)
                time.sleep(4.0)
                texts = h.collect_texts(app)
                self.assertTrue(
                    any("Working memory is fully used" in t for t in texts),
                    "Memory warning missing with swap threshold 0",
                )
                shot = h.screenshot()
                im = Image.open(shot).convert("RGB")
                wx, wy, ww, wd, _ = h.window_geometry()
                x0 = wx + ww // 3 + 20
                x1 = wx + 2 * ww // 3 - 20
                y0, y1 = wy + 180, wy + wd - 150
                pink = sum(
                    1
                    for y in range(y0, y1, 4)
                    for x in range(x0, x1, 4)
                    if _is_pink(im.getpixel((x, y)))
                )
                total = ((x1 - x0) // 4) * ((y1 - y0) // 4)
                os.remove(shot)
                self.assertGreater(pink, total * 0.15, "Memory alert tile is not pink")
            finally:
                proc.stop()
        finally:
            h.restore_settings_db(backup)
            if backup is None and os.path.exists(h.DB_PATH):
                os.remove(h.DB_PATH)


def _is_pink(pixel):
    """True for the pink alert-tile background (251,228,228): high red, low
    green/blue but equal-ish (excludes orange/red pie segments)."""
    r, g, b = pixel
    return r > 240 and (r - g) > 5 and abs(g - b) <= 12 and g > 200


def _colored_pixels_in_window(shot, wx, wy, ww, wd):
    """Return candidate (x, y) screen coords on saturated pie-colour pixels."""
    im = Image.open(shot).convert("RGB")
    out = []
    for y in range(wy + 80, wy + wd - 80, 6):
        for x in range(wx + 20, wx + ww - 20, 6):
            r, g, b = im.getpixel((x, y))
            # Saturated colours (not grey/white/pink-tile/pastel): the pie
            # palette has strong channel separation.
            mx, mn = max(r, g, b), min(r, g, b)
            if mx - mn > 80 and mx > 120:
                out.append((x, y, r, g, b))
    return out


class TestDrilldownAndProperties(UiTestCase):
    """US-008 drilldown + US-010 Application properties window."""

    def _drilldown_memory(self, button=1):
        wx, wy, ww, wd, _ = h.window_geometry()
        # Memory pie centre ≈ middle third; click centre toggles drilldown.
        h.click_screen(wx + ww // 2, wy + wd // 2 - 10, button=button)
        time.sleep(0.7)
        return h.wait_for_node(self.app, "Return to all charts", timeout=3)

    def test_right_click_also_expands_pie(self):
        # US-008: left-clicking OR right-clicking expands the pie; right-click
        # no longer opens a "Move to category" context menu.
        ret = self._drilldown_memory(button=3)
        self.assertIsNotNone(ret, "right-clicking a pie did not enter drilldown")

    def test_click_expands_pie_and_return_restores(self):
        ret = self._drilldown_memory()
        self.assertIsNotNone(ret, "clicking a pie did not enter drilldown")
        # The close control returns to the three-pie view; view visibility is
        # applied on the next 2s refresh tick.
        h.press(ret)
        deadline = time.time() + 4
        while time.time() < deadline:
            if h.wait_for_node(self.app, "Return to all charts", timeout=0.5) is None:
                break
        self.assertIsNone(h.wait_for_node(self.app, "Return to all charts", timeout=1))
        # All three chart titles visible again in the main view.
        names = self.texts()
        for t in ("Processor", "Memory", "Storage"):
            self.assertIn(t, names)

    def test_empty_area_click_in_drilldown_does_nothing(self):
        """Clicking empty space (outside the pie) in drilldown must not
        return to the main view and must not open anything."""
        ret = self._drilldown_memory()
        self.assertIsNotNone(ret, "drilldown did not activate")
        wx, wy, ww, wd, _ = h.window_geometry()
        # Left edge at mid-height: inside the chart drawing area but well
        # outside the pie circle (empty space).
        h.click_screen(wx + 30, wy + wd // 2)
        time.sleep(1.0)
        self.assertIsNotNone(
            h.wait_for_node(self.app, "Return to all charts", timeout=1),
            "clicking empty space exited drilldown",
        )
        self.assertIsNone(
            h.find_node(self.app, name="Display name:", timeout=0.3),
            "clicking empty space opened a properties dialog",
        )

    def test_segment_click_opens_properties_dialog(self):
        ret = self._drilldown_memory()
        self.assertIsNotNone(ret, "drilldown did not activate")
        wx, wy, ww, wd, _ = h.window_geometry()
        opened = False
        tried = set()
        cx, cy = wx + ww // 2, wy + wd // 2 - 10
        for _attempt in range(60):
            if h.find_node(self.app, name="Display name:", timeout=0.3) is not None:
                opened = True
                break
            # Ensure drilldown (re-enter if a click fell on a System segment and
            # returned to the main view).
            if h.wait_for_node(self.app, "Return to all charts", timeout=0.2) is None:
                h.click_screen(cx, cy)
                time.sleep(0.6)
                continue
            shot = h.screenshot()
            candidates = _colored_pixels_in_window(shot, wx, wy, ww, wd)
            os.remove(shot)
            candidates = [c for c in candidates if (c[0], c[1]) not in tried]
            if not candidates:
                break
            # System and Background segments sit at the top of the pie (palette
            # index order); user-application segments are lower. Prefer the
            # bottom half and spread attempts over distinct angles so we hit a
            # user-app wedge that has a launch_identity.
            lower = [c for c in candidates if c[1] > cy + 20]
            pool = lower if lower else candidates
            # Compute angle bucket to prefer diversity; pick the candidate with
            # the least-tried angle bucket.
            import math

            def angle_bucket(c):
                a = math.atan2(c[1] - cy, c[0] - cx)
                return int(((a + math.pi) / (2 * math.pi)) * 24) % 24

            buckets = {}
            for c in pool:
                buckets.setdefault(angle_bucket(c), []).append(c)
            tried_buckets = {}
            for tx, ty in tried:
                tried_buckets[angle_bucket((tx, ty))] = tried_buckets.get(angle_bucket((tx, ty)), 0) + 1
            bucket = min(buckets, key=lambda b: tried_buckets.get(b, 0))
            cand = buckets[bucket][0]
            x, y = cand[0], cand[1]
            tried.add((x, y))
            h.click_screen(x, y)
            time.sleep(0.6)
        self.assertTrue(opened, "clicking a pie segment did not open properties window")
        # The properties window contains name/category/binary list + buttons.
        texts = self._all_texts()
        self.assertTrue(any("Application properties" in t or "Display name:" in t for t in texts))
        self.assertIn("Category:", texts)
        self.assertIn("Save", texts)
        self.assertIn("Cancel", texts)
        self.assertIn("Merge", " ".join(texts))
        # Dialogs must have a transient parent: GTK warns otherwise.
        time.sleep(0.3)
        log = open(self.app_proc.log_path).read()
        self.assertNotIn(
            "mapped without a transient parent",
            log,
            "GTK warned the dialog was mapped without a transient parent",
        )

    def _open_properties_dialog(self):
        """Enter Memory drilldown and click a user-app segment to open the
        Application properties window. Returns the dialog app name, or None."""
        ret = self._drilldown_memory()
        if ret is None:
            return None
        wx, wy, ww, wd, _ = h.window_geometry()
        cx, cy = wx + ww // 2, wy + wd // 2 - 10
        tried = set()
        for _attempt in range(60):
            if h.find_node(self.app, name="Display name:", timeout=0.3) is not None:
                title = next(
                    (
                        n.name
                        for n in h._walk(self.app)
                        if n.name and n.name.startswith("Application properties: ")
                    ),
                    None,
                )
                return title
            if h.wait_for_node(self.app, "Return to all charts", timeout=0.2) is None:
                h.click_screen(cx, cy)
                time.sleep(0.6)
                continue
            shot = h.screenshot()
            candidates = _colored_pixels_in_window(shot, wx, wy, ww, wd)
            os.remove(shot)
            candidates = [c for c in candidates if (c[0], c[1]) not in tried]
            if not candidates:
                return None
            pool = [c for c in candidates if c[1] > cy + 20] or candidates
            x, y = pool[0][0], pool[0][1]
            tried.add((x, y))
            h.click_screen(x, y)
            time.sleep(0.6)
        return None

    def _focused(self):
        import pyatspi

        for n in h._walk(self.app):
            try:
                if n.getState().contains(pyatspi.STATE_FOCUSED):
                    return n
            except Exception:
                continue
        return None

    def test_save_category_updates_db_and_pie(self):
        """Saving a category change in Application properties persists to the
        DB immediately and the process moves to its new category segment."""
        import sqlite3

        backup = h.backup_settings_db()
        try:
            title = self._open_properties_dialog()
            self.assertIsNotNone(title, "properties dialog did not open")
            dialog_label = title.split("Application properties: ", 1)[1].strip()
            # Snapshot existing System allocations so we can identify the new one.
            conn = sqlite3.connect(h.DB_PATH)
            before_system = {
                r[0]
                for r in conn.execute(
                    "SELECT launch_identity FROM app_allocations "
                    "WHERE archived = 0 AND category = 'System'"
                ).fetchall()
            }
            conn.close()

            # Tab to the category drop-down's toggle button and open it.
            for _ in range(8):
                f = self._focused()
                if f is not None and f.getRoleName() == "toggle button":
                    break
                h.key("Tab")
            f = self._focused()
            self.assertIsNotNone(f)
            self.assertEqual(f.getRoleName(), "toggle button")
            h.key("space")
            time.sleep(0.5)
            # Pick System (last of User / Background / System).
            for _ in range(3):
                combo = next(
                    (n for n in h._walk(self.app) if n.getRoleName() == "combo box"), None
                )
                if combo is not None and combo.name == "System":
                    break
                h.key("Down")
                time.sleep(0.3)
            h.key("Return")
            time.sleep(0.4)
            combo = next(
                (n for n in h._walk(self.app) if n.getRoleName() == "combo box"), None
            )
            self.assertIsNotNone(combo)
            self.assertEqual(combo.name, "System", "category drop-down did not select System")

            # Tab to Save and activate it.
            for _ in range(8):
                f = self._focused()
                if f is not None and f.name == "Save":
                    break
                h.key("Tab")
            f = self._focused()
            self.assertIsNotNone(f)
            self.assertEqual(f.name, "Save")
            h.press(f)
            time.sleep(1.0)
            self.assertIsNone(
                h.find_node(self.app, name="Display name:", timeout=1),
                "properties dialog did not close after Save",
            )

            # The change is persisted to the DB immediately, including the
            # pre-filled binary path in the binaries field.
            conn = sqlite3.connect(h.DB_PATH)
            rows = conn.execute(
                "SELECT launch_identity, category, binaries FROM app_allocations "
                "WHERE archived = 0 AND category = 'System'"
            ).fetchall()
            conn.close()
            new_rows = [r for r in rows if r[0] not in before_system]
            self.assertTrue(
                new_rows,
                f"no new System allocation persisted for {dialog_label!r}: {rows}",
            )
            identity, _, binaries = new_rows[0]
            binaries = binaries or ""
            self.assertTrue(
                binaries.strip(),
                f"binaries field was saved empty for {identity!r}; rows={rows}",
            )
            # The pre-filled entry is the application's binary path (the
            # launch identity minus any profile arguments).
            expected_bin = identity.split(" -", 1)[0]
            self.assertIn(
                expected_bin,
                binaries,
                f"binaries should contain the binary path {expected_bin!r} "
                f"for {identity!r}, got {binaries!r}; rows={rows}",
            )
        finally:
            self.app_proc.stop()
            h.restore_settings_db(backup)
            if backup is None and os.path.exists(h.DB_PATH):
                os.remove(h.DB_PATH)

    def test_merge_application_into_target(self):
        """US-010: merging an application into an existing one archives the
        source and merges its binaries into the target — even when the source
        segment was never saved before (no DB row yet)."""
        import sqlite3

        backup = h.backup_settings_db()
        try:
            title = self._open_properties_dialog()
            self.assertIsNotNone(title, "properties dialog did not open")
            merge_btn = h.wait_for_node(self.app, "Merge…", role="push button", timeout=3)
            self.assertIsNotNone(merge_btn, "Merge button missing")
            h.press(merge_btn)
            time.sleep(1.0)
            merge_dialog = next(
                (
                    n.name
                    for n in h._walk(self.app)
                    if n.name and n.name.startswith("Merge ")
                ),
                None,
            )
            self.assertIsNotNone(merge_dialog, "merge targets dialog did not open")
            source_identity = merge_dialog[len("Merge ") :].rsplit(" into", 1)[0]

            # Select an entry in the shared app list (single selection via the
            # list's AT-SPI Selection) and confirm the merge.
            import pyatspi

            items = [n for n in h._walk(self.app) if n.getRoleName() == "list item"]
            visible = []
            for it in items:
                try:
                    if it.getState().contains(pyatspi.STATE_SHOWING):
                        visible.append(it)
                except Exception:
                    continue
            self.assertTrue(visible, "no merge target entries listed")
            sel = visible[0].parent.querySelection()
            sel.selectChild(visible[0].getIndexInParent())
            time.sleep(0.5)
            merge_go = h.find_node(self.app, "Merge into selected app", role="push button", timeout=2)
            self.assertIsNotNone(merge_go, "merge confirm button missing")
            h.press(merge_go)
            time.sleep(1.0)

            conn = sqlite3.connect(h.DB_PATH)
            archived = conn.execute(
                "SELECT launch_identity, archived, merged_into, category FROM app_allocations "
                "WHERE launch_identity = ? AND archived = 1",
                (source_identity,),
            ).fetchall()
            conn.close()
            self.assertTrue(
                archived,
                f"source {source_identity!r} was not archived by the merge",
            )
            self.assertTrue(
                archived[0][2],
                f"archived source has no merged_into target: {archived}",
            )
        finally:
            self.app_proc.stop()
            h.restore_settings_db(backup)
            if backup is None and os.path.exists(h.DB_PATH):
                os.remove(h.DB_PATH)

    def _all_texts(self):
        # Properties dialog is a separate window/application frame; gather
        # names from every accessible app whose name mentions why-slow or
        # from all windows in the why-slow app tree.
        names = set()
        try:
            import pyatspi

            desktop = pyatspi.Registry.getDesktop(0)
            for i in range(desktop.childCount):
                try:
                    c = desktop.getChildAtIndex(i)
                except Exception:
                    continue
                if c is not None and "why" in (c.name or "").lower():
                    for n in h._walk(c):
                        try:
                            if n.name:
                                names.add(n.name)
                        except Exception:
                            continue
        except Exception:
            pass
        return names


if __name__ == "__main__":
    unittest.main(verbosity=2)
