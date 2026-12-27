"""Headless GTK UI/E2E test harness for why-slow.

Tooling (see README.md "End-to-end test tooling" and
planning/EPIC_001_Linux_GUI/testing.md):
  * Xvfb (virtual X display) — started by this script if not already present.
  * AT-SPI accessibility via pyatspi (the library dogtail wraps) — reads the
    GTK4 widget tree and invokes button actions.
  * ImageMagick `import` — screenshots for visual assertions.
  * XTest (libXtst) — synthetic pointer clicks for cairo-drawn pie surfaces
    and GTK MenuButtons that expose no AT-SPI action (the ydotool fallback
    equivalent, without requiring /dev/uinput).

The harness runs against the existing desktop session bus (DBUS_SESSION_BUS_ADDRESS)
with DISPLAY pointed at the Xvfb display. Running under a fresh `dbus-run-session`
was found to prevent GtkApplication activation in this environment.
"""

import ctypes
import os
import shutil
import sqlite3
import subprocess
import tempfile
import time

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
BINARY = os.path.join(REPO_ROOT, "release", "why-slow")
DB_PATH = os.path.expanduser("~/.local/share/why-slow/definitions.db")

DISPLAY_NUM = os.environ.get("WHY_SLOW_TEST_DISPLAY", ":99")
DISPLAY = DISPLAY_NUM


def ensure_display():
    """Ensure an Xvfb display + window manager are running on DISPLAY."""
    env = dict(os.environ, DISPLAY=DISPLAY)
    # AT-SPI/pyatspi requires the accessibility bridge to be enabled.
    try:
        subprocess.run(
            ["gsettings", "set", "org.gnome.desktop.interface", "toolkit-accessibility", "true"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except Exception:
        pass
    try:
        subprocess.run(
            ["xdpyinfo"],
            env=env,
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except Exception:
        subprocess.Popen(
            ["Xvfb", DISPLAY, "-screen", "0", "1280x900x24", "-nolisten", "tcp"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        for _ in range(50):
            time.sleep(0.1)
            try:
                subprocess.run(
                    ["xdpyinfo"],
                    env=env,
                    check=True,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
                break
            except Exception:
                continue
    # A window manager is required for the GTK window to get its default size
    # and for click-to-focus to deliver the first click to the app.
    wm_ok = False
    try:
        probe = subprocess.run(
            ["xprop", "-root", "_NET_SUPPORTING_WM_CHECK"],
            env=env,
            capture_output=True,
            text=True,
        ).stdout
        wm_ok = "window id" in probe
    except Exception:
        wm_ok = False
    if not wm_ok:
        subprocess.Popen(
            ["xfwm4", "--replace"],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        for _ in range(20):
            time.sleep(0.2)
            try:
                probe = subprocess.run(
                    ["xprop", "-root", "_NET_SUPPORTING_WM_CHECK"],
                    env=env,
                    capture_output=True,
                    text=True,
                ).stdout
                if "window id" in probe:
                    break
            except Exception:
                continue


class AppProcess:
    """Runs the why-slow binary on DISPLAY and cleans up on exit."""

    def __init__(self, env_extra=None):
        self.env = dict(os.environ, DISPLAY=DISPLAY)
        # Use a distinct D-Bus application id so a real running why-slow
        # instance (same session bus) doesn't swallow this test instance
        # via single-instance activation forwarding.
        self.env.setdefault("WHY_SLOW_APP_ID", f"com.why-slow.app.test{os.getpid()}")
        if env_extra:
            self.env.update(env_extra)
        self.log = tempfile.NamedTemporaryFile(prefix="why-slow-ui-", suffix=".log", delete=False)
        self.proc = None

    def start(self):
        ensure_display()
        self.proc = subprocess.Popen(
            [BINARY],
            env=self.env,
            stdout=self.log,
            stderr=subprocess.STDOUT,
        )
        return self

    def stop(self):
        if self.proc is not None:
            try:
                self.proc.terminate()
                self.proc.wait(timeout=5)
            except Exception:
                try:
                    self.proc.kill()
                except Exception:
                    pass
            self.proc = None
        try:
            self.log.close()
        except Exception:
            pass

    @property
    def log_path(self):
        return self.log.name


def _x11():
    x11 = ctypes.CDLL("libX11.so.6")
    xtst = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x11.XOpenDisplay(DISPLAY.encode()))
    return x11, xtst, display


def click_screen(x, y, button=1):
    """Synthesise a pointer click at absolute screen coordinates via XTest."""
    x11, xtst, display = _x11()
    xtst.XTestFakeMotionEvent(display, -1, int(x), int(y), 0)
    x11.XSync(display, 0)
    time.sleep(0.15)
    xtst.XTestFakeButtonEvent(display, button, 1, 0)
    x11.XSync(display, 0)
    time.sleep(0.08)
    xtst.XTestFakeButtonEvent(display, button, 0, 0)
    x11.XSync(display, 0)
    time.sleep(0.25)


def key(name):
    """Send a key press+release by X keysym name (e.g. 'Tab', 'Down', 'Return',
    'space') to the focused widget via XTest."""
    x11, xtst, display = _x11()
    x11.XStringToKeysym.restype = ctypes.c_ulong
    x11.XKeysymToKeycode.restype = ctypes.c_ubyte
    keysym = x11.XStringToKeysym(name.encode())
    keycode = x11.XKeysymToKeycode(display, ctypes.c_ulong(keysym))
    xtst.XTestFakeKeyEvent(display, keycode, 1, 0)
    x11.XSync(display, 0)
    time.sleep(0.05)
    xtst.XTestFakeKeyEvent(display, keycode, 0, 0)
    x11.XSync(display, 0)
    time.sleep(0.3)


def window_geometry(title="Why Slow"):
    """Return (x, y, width, height, xid) of the top-level window by title."""
    env = dict(os.environ, DISPLAY=DISPLAY)
    out = subprocess.run(
        ["xwininfo", "-name", title], env=env, capture_output=True, text=True
    ).stdout
    x = y = w = h = None
    xid = None
    for line in out.splitlines():
        if "Window id:" in line:
            xid = line.split()[3].strip()
        elif "Absolute upper-left X" in line:
            x = int(line.split(":")[1])
        elif "Absolute upper-left Y" in line:
            y = int(line.split(":")[1])
        elif "Width:" in line:
            w = int(line.split(":")[1])
        elif "Height:" in line:
            h = int(line.split(":")[1])
    return x, y, w, h, xid


def screenshot(filename=None):
    """Capture the X root window using ImageMagick `import` and return path."""
    ensure_display()
    if filename is None:
        fd, filename = tempfile.mkstemp(prefix="why-slow-shot-", suffix=".png")
        os.close(fd)
    env = dict(os.environ, DISPLAY=DISPLAY)
    subprocess.run(
        ["import", "-window", "root", filename], env=env, check=True
    )
    return filename


def _walk(node, max_depth=12):
    """Yield accessible nodes depth-first, tolerating tree churn."""
    stack = [(node, 0)]
    while stack:
        n, d = stack.pop()
        yield n
        if d < max_depth:
            try:
                count = n.childCount
            except Exception:
                continue
            for i in range(count - 1, -1, -1):
                try:
                    stack.append((n.getChildAtIndex(i), d + 1))
                except Exception:
                    continue


def find_app(timeout=15, pid=None):
    """Find the why-slow AT-SPI application node, waiting up to timeout.
    When several instances run (e.g. the user's own app), `pid` selects
    the accessible tree of the specific process."""
    import pyatspi

    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            desktop = pyatspi.Registry.getDesktop(0)
            for i in range(desktop.childCount):
                try:
                    c = desktop.getChildAtIndex(i)
                    if c is None or "why" not in (c.name or "").lower():
                        continue
                    if pid is not None:
                        try:
                            if c.get_process_id() != pid:
                                continue
                        except Exception:
                            continue
                    return c
                except Exception:
                    continue
        except Exception:
            pass
        time.sleep(0.2)
    return None


def find_node(app, name=None, role=None, timeout=5.0):
    """Find a descendant accessible node by name and/or role name."""
    if app is None:
        return None
    deadline = time.time() + timeout
    while time.time() < deadline:
        for n in _walk(app):
            try:
                if name is not None and n.name != name:
                    continue
                if role is not None:
                    try:
                        r = n.getRoleName()
                    except Exception:
                        r = str(n.role)
                    if role.lower() not in (r or "").lower():
                        continue
                return n
            except Exception:
                continue
        time.sleep(0.1)
    return None


def collect_texts(app):
    """Return the set of non-empty accessible names in the app tree."""
    names = set()
    for n in _walk(app):
        try:
            if n.name:
                names.add(n.name)
        except Exception:
            continue
    return names


def press(node):
    """Invoke the primary AT-SPI action (e.g. 'click') on a node."""
    act = node.queryAction()
    act.doAction(0)


def wait_for_node(app, name, timeout=8.0, role=None):
    return find_node(app, name=name, role=role, timeout=timeout)


def wait_for_window_presented(timeout=20, pid=None):
    """Wait until the 'Why Slow' window is mapped and accessible."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        app = find_app(timeout=1, pid=pid)
        if app is not None:
            frame = find_node(app, name="Why Slow", role="frame", timeout=1)
            if frame is not None:
                return app, frame
        time.sleep(0.2)
    return None, None


# Backups taken during UI tests that have not yet been restored. If the test
# process is killed (e.g. `timeout` sends SIGTERM), restore them so a temporary
# setting (like cpu_threshold_percent=0) never leaks into the user's DB.
_outstanding_backups = set()


def _restore_outstanding_backups(*_args):
    for backup in list(_outstanding_backups):
        try:
            if backup and os.path.exists(backup):
                shutil.copy2(backup, DB_PATH)
                os.remove(backup)
        except Exception:
            pass
        _outstanding_backups.discard(backup)
    if _args:
        # Called from a signal handler: exit after restoring.
        os._exit(128 + (_args[0] if isinstance(_args[0], int) else 15))


def _install_restore_hooks():
    import atexit
    import signal

    atexit.register(_restore_outstanding_backups)
    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        try:
            signal.signal(sig, _restore_outstanding_backups)
        except Exception:
            pass


def backup_settings_db():
    """Back up the real settings DB, returning path of the backup (or None)."""
    _install_restore_hooks()
    if os.path.exists(DB_PATH):
        fd, path = tempfile.mkstemp(prefix="why-slow-db-", suffix=".bak")
        os.close(fd)
        shutil.copy2(DB_PATH, path)
        _outstanding_backups.add(path)
        return path
    return None


def restore_settings_db(backup):
    if backup and os.path.exists(backup):
        shutil.copy2(backup, DB_PATH)
        os.remove(backup)
        _outstanding_backups.discard(backup)


def set_setting(key, value):
    """Set a row in the settings table (creating the DB dir/table if needed)."""
    os.makedirs(os.path.dirname(DB_PATH), exist_ok=True)
    conn = sqlite3.connect(DB_PATH)
    conn.execute(
        "CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)"
    )
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)", (key, str(value))
    )
    conn.commit()
    conn.close()


def read_settings():
    if not os.path.exists(DB_PATH):
        return {}
    conn = sqlite3.connect(DB_PATH)
    try:
        rows = conn.execute("SELECT key, value FROM settings").fetchall()
    except sqlite3.Error:
        rows = []
    conn.close()
    return dict(rows)
