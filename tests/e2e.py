"""End-to-end tests of thumbnails, switching and the settings file, and what e2e_all.py needs to run all tests:
the program is started with made-up game windows and used like a player would.

  cargo build && cargo build --example fake_client && python tests/e2e_all.py

It takes: [exe] [-k part_of_a_test_name] [-not part_of_a_test_name] [-from test_name] [-part 0/4]

Takes over the screen, mouse and keyboard for about 25 minutes. Close the game first.
Keys are only sent while a made-up window is active, so nothing is typed into other programs.
"""

import contextlib, ctypes as C, json, os, shutil, subprocess, sys, tempfile, time, traceback
from ctypes import wintypes as W

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
u = C.WinDLL("user32", use_last_error=True)
g = C.WinDLL("gdi32")
u.SetProcessDPIAware()
for f in (
    "FindWindowExW",
    "GetWindow",
    "GetShellWindow",
    "GetForegroundWindow",
    "GetDlgItem",
    "GetWindowDC",
    "GetDC",
    "WindowFromPoint",
):
    getattr(u, f).restype = W.HWND
u.FindWindowExW.argtypes = [W.HWND, W.HWND, W.LPCWSTR, W.LPCWSTR]
u.SendMessageW.argtypes = u.PostMessageW.argtypes = [
    W.HWND,
    W.UINT,
    C.c_size_t,
    C.c_ssize_t,
]
u.SendMessageW.restype = C.c_ssize_t
u.GetDlgItem.argtypes = [W.HWND, C.c_int]
u.GetWindow.argtypes = [W.HWND, W.UINT]
u.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, C.c_int]
u.WindowFromPoint.argtypes = [W.POINT]
for f in (
    "IsWindowVisible",
    "IsIconic",
    "IsZoomed",
    "IsWindow",
    "IsWindowEnabled",
    "SetForegroundWindow",
):
    getattr(u, f).argtypes = [W.HWND]
u.GetWindowRect.argtypes = [W.HWND, C.POINTER(W.RECT)]
u.GetWindowRgnBox.argtypes = [W.HWND, C.POINTER(W.RECT)]
u.GetWindowLongW.argtypes = [W.HWND, C.c_int]
u.SetWindowPos.argtypes = [W.HWND, W.HWND] + [C.c_int] * 4 + [W.UINT]
u.GetWindowThreadProcessId.argtypes = [W.HWND, C.POINTER(W.DWORD)]
u.ShowWindow.argtypes = [W.HWND, C.c_int]
u.GetMenuItemRect.argtypes = [W.HWND, C.c_void_p, W.UINT, C.POINTER(W.RECT)]
u.GetSubMenu.restype = C.c_void_p
u.GetMenuStringW.argtypes = [C.c_void_p, W.UINT, W.LPWSTR, C.c_int, W.UINT]
u.GetMenuItemCount.argtypes = [C.c_void_p]
u.GetMenuState.argtypes = [C.c_void_p, W.UINT, W.UINT]

NAMES = ["Aria Voss", "Bram Kestrel", "Cyra Noll", "Dax Orrin"]
APP_TRAY = 0x8000 + 3


def wins(cls, pid=None):
    h, out = None, []
    while h := u.FindWindowExW(None, h, cls, None):
        p = W.DWORD()
        u.GetWindowThreadProcessId(h, p)
        if pid is None or p.value == pid:
            out.append(h)
    return out


def title(h):
    b = C.create_unicode_buffer(500)
    u.GetWindowTextW(h, b, 500)
    return b.value


def ctext(h):
    """Text of a control in another program."""
    n = u.SendMessageW(h, 0x0E, 0, 0)
    b = C.create_unicode_buffer(n + 1)
    u.SendMessageW(h, 0x0D, n + 1, C.addressof(b))
    return b.value.replace("\r\n", "\n")


def rect(h):
    r = W.RECT()
    u.GetWindowRect(h, r)
    return (r.left, r.top, r.right - r.left, r.bottom - r.top)


def visible(h):
    return bool(u.IsWindowVisible(h))


def fg():
    return u.GetForegroundWindow()


def load(path):
    """A settings file, also when the program is just writing it."""
    for _ in range(50):
        with contextlib.suppress(OSError, ValueError):
            return json.load(open(path, encoding="utf-8-sig"))
        time.sleep(0.02)


@contextlib.contextmanager
def frozen(pid):
    """A process that does not answer for a while."""
    k, nt = C.WinDLL("kernel32"), C.WinDLL("ntdll")
    k.OpenProcess.restype = W.HANDLE
    k.CloseHandle.argtypes = nt.NtSuspendProcess.argtypes = (
        nt.NtResumeProcess.argtypes
    ) = [W.HANDLE]
    p = k.OpenProcess(0x800, False, pid)
    assert p and nt.NtSuspendProcess(p) == 0, "not frozen"
    try:
        yield
    finally:
        nt.NtResumeProcess(p)
        k.CloseHandle(p)


def until(cond, what, sec=3.0):
    end = time.perf_counter() + sec
    while time.perf_counter() < end:
        if r := cond():
            return r
        time.sleep(0.01)
    raise AssertionError("timeout: " + (what() if callable(what) else what))


def stays(cond, what, sec=0.4):
    end = time.perf_counter() + sec
    while time.perf_counter() < end:
        assert cond(), what() if callable(what) else what
        time.sleep(0.02)


VK = dict(
    esc=0x1B,
    ctrl=0x11,
    lctrl=0xA2,
    alt=0xA4,
    ralt=0xA5,
    shift=0xA0,
    **{f"f{i}": 0x6F + i for i in range(1, 25)},
    **{c: ord(c.upper()) for c in "abcdefghijklmnopqrstuvwxyz0123456789"},
)


def key(name, down):
    vk = VK[name]
    u.keybd_event(vk, u.MapVirtualKeyW(vk, 0), (0 if down else 2) | (vk == 0xA5), 0)


def mouse(flags, data=0):
    u.mouse_event(flags, 0, 0, data, 0)
    time.sleep(0.03)


def move(x, y):
    u.SetCursorPos(int(x), int(y))
    time.sleep(0.03)


def cursor():
    p = W.POINT()
    u.GetCursorPos(C.byref(p))
    return p.x, p.y


class World:
    """The program under test, its folder and the made-up game windows."""

    def __init__(self, exe, fake):
        self.exe_src, self.fake_src = exe, fake
        self.dir = tempfile.mkdtemp(prefix="lps-e2e-")
        self.exe = shutil.copy(exe, os.path.join(self.dir, "EVE-X-Preview-Test.exe"))
        self.fake = shutil.copy(
            fake,
            os.path.join(
                self.dir,
                "testgame.exe"
                if "debug" in os.path.normpath(exe).split(os.sep)
                else "exefile.exe",
            ),
        )
        self.other = shutil.copy(fake, os.path.join(self.dir, "other.exe"))
        self.logs = os.path.join(self.dir, "logs")
        for d in ("Chatlogs", "Gamelogs"):
            os.makedirs(os.path.join(self.logs, d))
        self.json = os.path.join(self.dir, "EVE-X-Preview.json")
        self.clients, self.app, self.procs, self.env = {}, None, [], {}

    def client(self, title, exe=None):
        log = os.path.join(self.dir, f"keys-{len(self.procs)}.txt")
        p = subprocess.Popen([exe or self.fake, title, str(len(self.procs) % 12), log])
        self.procs.append(p)
        h = until(
            lambda: next(iter(wins("trinityWindow", p.pid)), None), "made-up window"
        )
        h_log[h] = log
        if not exe:
            self.clients[title.removeprefix("EVE - ")] = h
        return h

    def start(self, settings=None, wait=True, keep=False):
        if not keep:
            with contextlib.suppress(FileNotFoundError):
                os.remove(self.json)
            if settings is not None:
                with open(self.json, "w", encoding="utf-8") as f:
                    json.dump(settings, f)
        first = not os.path.exists(self.json)
        self.app = subprocess.Popen(
            [self.exe, "--diag"],
            env=dict(os.environ, LPS_TEST_LOGS=self.logs, APPDATA=self.dir, **self.env),
        )
        if first and wait:
            self.answer(7)
        if wait:
            until(
                lambda: self.main() and len(self.thumbs()) == len(self.clients),
                lambda: f"thumbnails, have {self.thumbs()}",
                5,
            )
            time.sleep(0.15)

    def stop(self):
        if self.app and self.app.poll() is None:
            for h in wins("LivePreviewSwitcher", self.app.pid):
                u.PostMessageW(h, 0x10, 0, 0)
            try:
                code = self.app.wait(3)
            except subprocess.TimeoutExpired:
                self.app.kill()
                raise AssertionError("the program did not close")
            assert code == 0, f"exit code {code}"
        elif self.app:
            assert self.app.returncode == 0, (
                f"the program crashed: {self.app.returncode}"
            )
        self.app = None

    def main(self):
        return next(iter(wins("LivePreviewSwitcher", self.app.pid)), None)

    def thumbs(self):
        return {
            n: h
            for h in wins("LpsThumb", self.app.pid)
            if (n := title(h)) != "Enlarged"
        }

    def owned(self, cls, name):
        t = self.thumbs()[name]
        return next(h for h in wins(cls, self.app.pid) if u.GetWindow(h, 4) == t)

    def border(self, name):
        r = W.RECT()
        return u.GetWindowRgnBox(self.owned("LpsBorder", name), r) > 1

    def saved(self):
        return load(self.json)

    def profile(self):
        s = self.saved()
        return s["_Profiles"][s["global_Settings"]["LastUsedProfile"]]

    def close(self):
        with contextlib.suppress(AssertionError):
            self.stop()
        for p in self.procs:
            if p.poll() is None:
                p.kill()
        time.sleep(0.2)
        shutil.rmtree(self.dir, ignore_errors=True)

    # --- acting like a player ---
    def focus(self, h):
        """Brings a window to the front by clicking its title bar."""
        if u.IsIconic(h):
            u.ShowWindow(h, 9)
        u.keybd_event(0xE7, 0, 0, 0)
        u.keybd_event(0xE7, 0, 2, 0)
        u.SetWindowPos(h, None, 0, 0, 0, 0, 3)
        u.SetForegroundWindow(h)
        try:
            until(lambda: fg() == h, "", 0.5)
        except AssertionError:
            u.SetWindowPos(h, -1, 0, 0, 0, 0, 0x13)
            x, y, w, _ = rect(h)
            move(x + w // 2, y + 12)
            mouse(2)
            mouse(4)
            u.SetWindowPos(h, -2, 0, 0, 0, 0, 0x13)
            until(lambda: fg() == h, "test window in front")
        time.sleep(0.12)

    def tap(self, *keys, up=True):
        mine = [*self.clients.values(), *h_log]
        assert fg() in mine, "another program is active, no keys sent"
        for k in keys:
            key(k, True)
            time.sleep(0.015)
        if up:
            self.release(*keys)

    def release(self, *keys):
        for k in reversed(keys):
            key(k, False)
            time.sleep(0.015)

    def active(self, name, sec=1.0):
        until(
            lambda: fg() == self.clients[name],
            lambda: f'{name} active, but it is "{title(fg() or 0)}"',
            sec,
        )

    def keys(self, h):
        # Windows hands only the release of the program's own unassigned key (vkE8) to the active window,
        # as "alt-up" when that has no focus
        time.sleep(0.05)
        return [
            l
            for l in open(h_log[h]).read().split("\n")
            if l and l not in ("up E8", "alt-up E8") and not l.startswith("command")
        ]

    def center(self, name):
        x, y, w, h = rect(self.thumbs()[name])
        return x + w // 2, y + h // 2

    def click(self, name):
        move(*self.center(name))
        mouse(2)
        mouse(4)

    def menu(self, *path):
        """Clicks an entry of the tray menu; returns whether it was checked."""
        move(700, 450)
        u.PostMessageW(
            self.main(), APP_TRAY, 0, 0x205
        )  # the menu opens here; in the corner of the screen a notification of Windows can cover it
        state = 0
        for depth, text in enumerate(path):
            m = until(
                lambda: (
                    len(w := wins("#32768", self.app.pid)) > depth
                    and visible(w[0])
                    and w[0]
                ),
                "menu",
            )
            hm = u.SendMessageW(m, 0x01E1, 0, 0)
            items = []
            for i in range(u.GetMenuItemCount(hm)):
                b = C.create_unicode_buffer(200)
                u.GetMenuStringW(hm, i, b, 200, 0x400)
                items.append(b.value)
            assert text in items, (
                f"no {text} in the menu: {items}, front {title(fg() or 0)!r}"
            )
            i = items.index(text)
            state = u.GetMenuState(hm, i, 0x400)
            r = W.RECT()
            time.sleep(0.05)
            u.GetMenuItemRect(None, hm, i, r)
            aim = ((r.left + r.right) // 2, (r.top + r.bottom) // 2)
            move(*aim)
            at = cursor()
            mouse(2)
            mouse(4)
        until(
            lambda: not any(map(visible, wins("#32768", self.app.pid))),
            lambda: (
                f"menu closed after a click on {text}; aimed {aim}, mouse at {at}, "
                f"now {cursor()}, menus {[rect(h) for h in wins('#32768', self.app.pid)]}"
            ),
            1,
        )
        time.sleep(0.15)
        return bool(state & 8)

    # --- the settings window ---
    def settings(self):
        u.PostMessageW(self.main(), APP_TRAY, 0, 0x203)
        return until(
            lambda: next(
                (h for h in wins("LpsSettings", self.app.pid) if visible(h)), None
            ),
            "settings window",
        )

    def answer(self, button):
        """Answers a message box."""

        def find():
            return next(
                (
                    h
                    for h in wins("#32770", self.app.pid)
                    if visible(h) and u.GetDlgItem(h, button)
                ),
                None,
            )

        d = until(find, "message box")
        said = " ".join(ctext(c) for i in (99, 0xFFFF) if (c := u.GetDlgItem(d, i)))
        u.PostMessageW(u.GetDlgItem(d, button), 0xF5, 0, 0)
        until(lambda: not u.IsWindow(d), "box closed")
        time.sleep(0.08)
        return said

    def choose(self, file):
        """Chooses a file in the dialog of Windows."""
        d = until(
            lambda: next(
                (
                    h
                    for h in wins("#32770", self.app.pid)
                    if visible(h) and u.GetDlgItem(h, 0x47C)
                ),
                None,
            ),
            "file dialog",
            40,
        )
        time.sleep(0.5)  # Windows loads it from the disk the first time
        b = C.create_unicode_buffer(file)
        u.SendMessageW(u.GetDlgItem(d, 0x47C), 0xC, 0, C.addressof(b))
        time.sleep(0.2)
        u.PostMessageW(u.GetDlgItem(d, 1), 0xF5, 0, 0)
        until(lambda: not u.IsWindow(d), "dialog closed")


h_log = {}


def base(**client_settings):
    """Settings with a profile, hotkeys and thumbnail places for the made-up characters."""
    d = json.load(open(os.path.join(ROOT, "src", "default.json"), encoding="utf-8"))
    p = json.loads(json.dumps(d["_Profiles"]["Default"]))
    p["Hotkeys"] = [{n: f"F{13 + i}"} for i, n in enumerate(NAMES)]
    p["Hotkey Groups"] = {
        "Main": {
            "Characters": NAMES[:3],
            "ForwardsHotkey": "^F13",
            "BackwardsHotkey": "^F14",
        }
    }
    p["Thumbnail Positions"] = {
        n: dict(x=20 + 300 * i, y=20, width=260, height=150)
        for i, n in enumerate(NAMES)
    }
    p["Client Settings"].update(client_settings)
    d["_Profiles"]["T"] = p
    d["global_Settings"].update(LastUsedProfile="T", Suspend_Hotkeys_Hotkey="F20")
    return d


def ts(s):
    return s["_Profiles"]["T"]["Thumbnail Settings"]


# ---------------------------------------------------------------- tests


def t_thumbnails(w):
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    for i, n in enumerate(NAMES):
        until(lambda: visible(w.thumbs()[n]), f"{n} visible")
        assert (
            rect(w.thumbs()[n])
            == (20 + 300 * i, 20, 260, 150)
            == rect(w.owned("LpsBorder", n))
            == rect(w.owned("LpsText", n))
        )
    until(
        lambda: [w.border(n) for n in NAMES] == [True, False, False, False],
        "one border",
    )


def t_click_switches(w):
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    for n in (NAMES[2], NAMES[1], NAMES[3], NAMES[0], NAMES[2]):
        w.click(n)
        w.active(n)
        until(lambda: w.border(n), "border")
        until(lambda: sum(w.border(m) for m in NAMES) == 1, "only one border")


def t_ctrl_click_minimizes(w):
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    move(*w.center(NAMES[1]))
    key("lctrl", True)
    mouse(2)
    mouse(4)
    key("lctrl", False)
    until(lambda: u.IsIconic(w.clients[NAMES[1]]), "minimized")
    w.click(NAMES[1])
    w.active(NAMES[1])
    assert not u.IsIconic(w.clients[NAMES[1]])


def t_hotkeys(w):
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    before = {n: len(w.keys(h)) for n, h in w.clients.items()}
    for n in (1, 3, 2, 0):
        w.tap(f"f{13 + n}")
        w.active(NAMES[n])
    for n in (1, 2, 0, 1):
        w.tap("ctrl", "f13")
        w.active(NAMES[n])
    for n in (0, 2, 1):
        w.tap("ctrl", "f14")
        w.active(NAMES[n])
    w.tap("f24")
    seen = [k for n, h in w.clients.items() for k in w.keys(h)[before[n] :]]
    assert "down 87" in seen, "a free key must reach the client"
    assert not [
        k for k in seen if k.split()[1] in ("7C", "7D", "7E", "7F", "E8")
    ] and not [k for k in seen if "hotkey" in k], seen


def t_group_fast(w):
    """Presses faster than Windows switches must not get lost or go to the wrong client."""
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    w.tap("ctrl", up=False)
    for _ in range(9):
        key("f13", True)
        time.sleep(0.01)
        key("f13", False)
        time.sleep(0.07)
    w.release("ctrl")
    w.active(NAMES[0])
    w.tap("ctrl", "f13")
    w.active(NAMES[1])


def t_held_key(w):
    s = base()
    s["_Profiles"]["T"]["Hotkeys"][1] = {NAMES[1]: "1"}
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    n0, n1 = (len(w.keys(w.clients[n])) for n in NAMES[:2])
    w.tap("1", up=False)
    for _ in range(15):
        key("1", True)
        time.sleep(0.03)
    key("1", False)
    w.active(NAMES[1])
    got = w.keys(w.clients[NAMES[0]])[n0:], w.keys(w.clients[NAMES[1]])[n1:]
    assert got == ([], []), f"the held key leaked: {got}"


def t_combination(w):
    s = base()
    s["_Profiles"]["T"]["Hotkeys"] = [{NAMES[1]: "XButton1 & 1"}, {NAMES[2]: "F15 & 2"}]
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    x, y, _, _ = rect(w.clients[NAMES[0]])
    move(x + 400, y + 200)
    mouse(0x80, 1)
    w.tap("1")
    mouse(0x100, 1)
    w.active(NAMES[1])
    w.tap("f15", "2")
    w.active(NAMES[2])
    n = len(w.keys(w.clients[NAMES[2]]))
    w.tap("1")
    w.tap("2")
    assert w.keys(w.clients[NAMES[2]])[n:] == [
        "down 31",
        "up 31",
        "down 32",
        "up 32",
    ], "without the first key the second is a normal key"


def t_alt_hotkey_no_menu(w):
    s = base()
    s["_Profiles"]["T"]["Hotkeys"] = [{NAMES[1]: "!F15"}, {NAMES[0]: "*F16"}]
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    for k, n in (("f15", 1), ("f15", 1), ("f16", 0), ("f16", 0)):
        w.tap("alt", k)
        w.active(NAMES[n])
        time.sleep(0.1)
        assert "command F100" not in open(h_log[w.clients[NAMES[n]]]).read(), (
            "the Alt menu opened"
        )


def t_alt_alone_as_hotkey(w):
    s = base()
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["ForwardsHotkey"] = "LAlt"
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    w.tap("alt", up=False)
    w.active(NAMES[1])
    n = len(w.keys(w.clients[NAMES[1]]))
    w.tap("f2")
    w.release("alt")
    w.tap("f3")
    assert w.keys(w.clients[NAMES[1]])[n:] == [
        "down 71",
        "up 71",
        "down 72",
        "up 72",
    ], "the next keys must not count as Alt+key"
    # first with Ctrl, which is let go before Alt: the held Alt switches, and must not stay down
    w.tap("lctrl", "alt", up=False)
    key("lctrl", False)
    time.sleep(0.03)
    key("alt", True)
    w.active(NAMES[2])
    w.release("alt")
    until(lambda: u.GetAsyncKeyState(0xA4) & 0x8000 == 0, "Alt is up again", 0.5)


def t_right_alt_alone(w):
    """On layouts with AltGr Windows adds a left Ctrl to right Alt."""
    s = base()
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"].update(
        ForwardsHotkey="RAlt", BackwardsHotkey="LCtrl"
    )
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    w.tap("ralt")
    w.active(NAMES[1])
    time.sleep(0.2)
    w.active(NAMES[1])
    w.tap("lctrl")
    w.active(NAMES[0])
    until(
        lambda: not any(u.GetAsyncKeyState(k) & 0x8000 for k in (0xA2, 0xA5)),
        "both are up again",
        0.5,
    )


def t_suspend(w):
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    w.tap("f20")
    time.sleep(0.1)
    n = len(w.keys(w.clients[NAMES[0]]))
    w.tap("f14")
    stays(lambda: fg() == w.clients[NAMES[0]], "suspended")
    assert w.keys(w.clients[NAMES[0]])[n:] == ["down 7D", "up 7D"], (
        "the key must reach the client"
    )
    assert w.menu("Suspend Hotkeys") is True
    w.focus(w.clients[NAMES[0]])
    w.tap("f14")
    w.active(NAMES[1])


def t_scope(w):
    s = base()
    s["global_Settings"]["Global_Hotkeys"] = 0
    w.start(s)
    o = w.client("Other program", w.other)
    w.focus(o)
    w.tap("f14")
    stays(lambda: fg() == o, "only in the game")
    assert w.keys(o)[-2:] == ["down 7D", "up 7D"]
    w.focus(w.clients[NAMES[0]])
    w.tap("f14")
    w.active(NAMES[1])
    w.stop()
    s["global_Settings"]["Global_Hotkeys"] = 1
    w.start(s)
    w.focus(o)
    w.tap("f15")
    w.active(NAMES[2])


def t_not_the_game(w):
    w.client("EVE - Impostor", w.other)
    w.start(base())
    time.sleep(0.2)
    assert set(w.thumbs()) == set(NAMES)


def t_hide_on_lost_focus(w):
    s = base()
    ts(s)["HideThumbnailsOnLostFocus"] = 1
    o = w.client("Other program", w.other)
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    until(lambda: all(map(visible, w.thumbs().values())), "shown")
    w.focus(o)
    time.sleep(0.1)
    assert all(map(visible, w.thumbs().values())), "hidden too early"
    until(
        lambda: (
            not any(
                map(
                    visible,
                    [
                        *w.thumbs().values(),
                        *wins("LpsText", w.app.pid),
                        *wins("LpsBorder", w.app.pid),
                    ],
                )
            )
        ),
        "hidden",
    )
    w.focus(w.clients[NAMES[1]])
    until(lambda: all(map(visible, w.thumbs().values())), "shown again")
    w.stop()
    ts(s)["HideThumbnailsOnLostFocus"] = 0
    w.start(s)
    w.focus(o)
    stays(lambda: all(map(visible, w.thumbs().values())), "always shown", 0.8)


def t_login_and_logout(w):
    w.start(base())
    h = w.client("EVE")
    w.focus(h)
    until(lambda: "" in w.thumbs(), "login thumbnail")
    t = w.thumbs()[""]
    until(lambda: visible(t), "login thumbnail visible")
    assert rect(t)[2:] == (250, 140), rect(t)
    w.clients["Dax Orrin Two"] = w.clients.pop("") if "" in w.clients else h
    b = C.create_unicode_buffer("EVE - Elin Marsh")
    u.SendMessageW(h, 0xC, 0, C.addressof(b))
    until(lambda: w.thumbs().get("Elin Marsh") == t, "renamed")
    b = C.create_unicode_buffer("EVE")
    u.SendMessageW(h, 0xC, 0, C.addressof(b))
    until(lambda: w.thumbs().get("") == t, "login screen again")
    u.PostMessageW(h, 0x10, 0, 0)
    until(lambda: not u.IsWindow(t), "thumbnail gone")
    w.clients = {n: v for n, v in w.clients.items() if v != h}
    assert set(w.thumbs()) == set(NAMES)


def t_late_login_hotkey(w):
    s = base()
    s["_Profiles"]["T"]["Hotkeys"].append({"Finn Tarrow": "F18"})
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    n = len(w.keys(w.clients[NAMES[0]]))
    w.tap("f18")
    assert len(w.keys(w.clients[NAMES[0]])) == n + 2, (
        "key of an offline character stays free"
    )
    h = w.client("EVE - Finn Tarrow")
    until(lambda: "Finn Tarrow" in w.thumbs(), "thumbnail")
    time.sleep(0.1)
    w.focus(w.clients[NAMES[0]])
    w.tap("f18")
    w.active("Finn Tarrow")
    u.PostMessageW(h, 0x10, 0, 0)
    del w.clients["Finn Tarrow"]


def drag(w, frm, to, ctrl=False, both=False):
    move(*frm)
    if ctrl:
        key("lctrl", True)
    mouse(8)
    if both:
        mouse(2)
    for i in range(1, 6):
        move(frm[0] + (to[0] - frm[0]) * i / 5, frm[1] + (to[1] - frm[1]) * i / 5)
    if both:
        mouse(4)
    mouse(0x10)
    if ctrl:
        key("lctrl", False)
    time.sleep(0.08)


def busy_drag(w, frm, to):
    """The program is busy when the button is released, and the mouse has moved on before it
    looks."""
    move(*frm)
    mouse(8)
    move(frm[0] + 10, frm[1] + 10)
    time.sleep(0.2)
    with frozen(w.app.pid):
        move(*to)
        mouse(0x10)
        move(to[0] + 70, to[1] + 60)


def t_drag(w):
    s = base()
    s["global_Settings"]["ThumbnailSnap"] = 0
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    R = lambda n: rect(w.thumbs()[NAMES[n]])
    c = w.center(NAMES[1])
    drag(w, c, (c[0] + 37, c[1] + 211))
    assert (
        R(1)
        == (357, 231, 260, 150)
        == rect(w.owned("LpsText", NAMES[1]))
        == rect(w.owned("LpsBorder", NAMES[1]))
    ), R(1)
    assert R(0) == (20, 20, 260, 150) and fg() == w.clients[NAMES[0]], (
        "dragging must not switch"
    )
    c = w.center(NAMES[0])
    drag(w, c, (c[0] + 10, c[1] + 15), ctrl=True)
    assert [R(i)[:2] for i in range(4)] == [(30, 35), (367, 246), (630, 35), (930, 35)]
    c = w.center(NAMES[0])
    drag(w, c, (c[0] + 30, c[1] + 20), both=True)
    assert {R(i)[2:] for i in range(4)} == {(290, 170)}, [R(i) for i in range(4)]
    c = w.center(NAMES[2])
    drag(w, c, (c[0] - 25, c[1] - 5), ctrl=True, both=True)
    assert [R(i)[2:] for i in range(4)] == [
        (290, 170),
        (290, 170),
        (265, 165),
        (290, 170),
    ], [R(i) for i in range(4)]
    w.menu("Save Thumbnail Positions")
    until(
        lambda: (
            w.profile()["Thumbnail Positions"][NAMES[1]]
            == dict(x=367, y=246, width=290, height=170)
        ),
        "saved",
    )
    c = w.center(NAMES[2])
    drag(w, c, (c[0] - 900, c[1] - 900), both=True)
    m = w.saved()["global_Settings"]["ThumbnailMinimumSize"]
    assert R(2)[2:] == (int(m["width"]), int(m["height"]))


def t_snap(w):
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[1])
    drag(w, c, (c[0] - 32, c[1] + 6))
    assert rect(w.thumbs()[NAMES[1]]) == (280, 20, 260, 150), rect(w.thumbs()[NAMES[1]])
    c = w.center(NAMES[1])
    move(*c)
    mouse(8)
    mouse(0x10)
    assert rect(w.thumbs()[NAMES[1]]) == (280, 20, 260, 150)


def t_minimize_inactive(w):
    w.start(base(MinimizeInactiveClients=1, Dont_Minimize_Clients=[NAMES[3]]))
    w.focus(w.clients[NAMES[0]])
    w.click(NAMES[1])
    w.active(NAMES[1])
    until(
        lambda: u.IsIconic(w.clients[NAMES[0]]) and u.IsIconic(w.clients[NAMES[2]]),
        "others minimized",
    )
    assert not u.IsIconic(w.clients[NAMES[3]]) and not u.IsIconic(w.clients[NAMES[1]])
    w.tap("f13")
    w.active(NAMES[0])
    until(lambda: u.IsIconic(w.clients[NAMES[1]]), "the old one minimized")
    assert not u.IsIconic(w.clients[NAMES[0]])


def t_always_maximize(w):
    w.start(base(AlwaysMaximize=1))
    w.focus(w.clients[NAMES[0]])
    for n in NAMES[1:3]:
        w.click(n)
        w.active(n)
        until(lambda: u.IsZoomed(w.clients[n]), "maximized")
    for h in w.clients.values():
        u.ShowWindow(h, 9)


def t_stays_maximized(w):
    """A maximized client that is slow to come back must not end up as a small window."""
    h = w.clients[NAMES[1]]
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    u.ShowWindow(h, 3)
    time.sleep(0.1)
    u.ShowWindow(h, 6)
    until(lambda: u.IsIconic(h), "minimized")
    w.focus(w.clients[NAMES[0]])
    w.tap("f14")
    w.tap("f14") if fg() == w.clients[NAMES[0]] else None
    w.active(NAMES[1])
    stays(lambda: u.IsZoomed(h), "must stay maximized", 0.5)
    w.menu("Save Client Positions")
    until(lambda: NAMES[1] in w.profile()["Client Possitions"], "saved")
    p = w.profile()["Client Possitions"][NAMES[1]]
    assert p["IsMaximized"] == 1 and p["width"] == 800, p
    u.ShowWindow(h, 9)


def t_login_screen_in_background(w):
    s = base()
    ts(s)["HideThumbnailsOnLostFocus"] = 1
    o = w.client("Other program", w.other)
    w.start(s)
    w.focus(o)
    time.sleep(0.8)
    w.client("EVE")
    w.focus(o)
    until(lambda: "" in w.thumbs() and visible(w.thumbs()[""]), "login thumbnail")
    stays(
        lambda: visible(w.thumbs()[""]) and not visible(w.thumbs()[NAMES[0]]),
        "only the login screen",
        0.8,
    )


def t_login_while_away(w):
    s = base()
    ts(s)["HideThumbnailsOnLostFocus"] = 1
    h = w.client("EVE")
    o = w.client("Other program", w.other)
    w.start(s)
    w.focus(h)
    until(lambda: visible(w.thumbs()[""]), "login thumbnail")
    t = w.thumbs()[""]
    w.focus(o)
    until(lambda: not visible(w.thumbs()[NAMES[0]]), "others hidden")
    assert visible(t), "the login screen stays"
    b = C.create_unicode_buffer("EVE - Elin Marsh")
    u.SendMessageW(h, 0xC, 0, C.addressof(b))
    until(lambda: not visible(t), "hidden after login", 1.5)
    w.focus(h)
    until(lambda: visible(t), "shown")


def t_positions(w):
    h = w.clients[NAMES[0]]
    w.start(base())
    w.focus(h)
    u.SetWindowPos(h, None, 333, 222, 700, 400, 0x14)
    assert w.menu("Restore Client Positions") is False
    w.menu("Save Client Positions")
    until(
        lambda: (
            w.profile()["Client Possitions"].get(NAMES[0], {}).get("x") == 333
            and w.profile()["Client Settings"]["TrackClientPossitions"] == 1
        ),
        "saved",
    )
    u.SetWindowPos(h, None, 500, 500, 640, 360, 0x14)
    w.stop()
    w.start(keep=True)
    until(lambda: rect(h) == (333, 222, 700, 400), lambda: f"restored, is {rect(h)}")
    assert w.menu("Restore Client Positions") is True


def t_hidden_and_text(w):
    s = base()
    s["_Profiles"]["T"]["Thumbnail Visibility"] = {NAMES[1]: 1}
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    until(lambda: visible(w.thumbs()[NAMES[0]]), "shown")
    stays(
        lambda: (
            not visible(w.thumbs()[NAMES[1]])
            and not visible(w.owned("LpsText", NAMES[1]))
        ),
        "hidden thumbnail",
    )
    w.tap("f14")
    w.active(NAMES[1])
    w.stop()
    ts(s)["ShowThumbnailTextOverlay"] = 0
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.1)
    assert visible(w.thumbs()[NAMES[0]]) and not visible(w.owned("LpsText", NAMES[0]))


def t_two_windows_of_one_character(w):
    w.start(base())
    old = w.clients[NAMES[0]]
    new = w.client("EVE - " + NAMES[0])
    until(lambda: len(wins("LpsThumb", w.app.pid)) == 5, "five thumbnails")
    for h in (new, old, new):
        w.focus(h)
        w.focus(w.clients[NAMES[1]])
        w.tap("f13")
        until(lambda: fg() == h, "the window used last")
        w.tap("f13")
        stays(lambda: fg() == h, "no jump to the other window")


def t_warnings_of_the_shown_profile(w):
    s = base()
    s["_Profiles"]["T"]["Hotkeys"][0] = {NAMES[0]: "nonsense"}
    s["_Profiles"]["Two"] = json.loads(json.dumps(s["_Profiles"]["T"]))
    s["_Profiles"]["Two"]["Hotkeys"][0] = {NAMES[0]: "rubbish"}
    w.start(s, wait=False)
    assert "nonsense" in w.answer(2)
    until(lambda: len(w.thumbs()) == 4, "thumbnails")
    for path, word, not_word in (
        (("Reload",), "nonsense", "rubbish"),
        (("Profiles", "Two"), "rubbish", "nonsense"),
    ):
        w.menu(*path)
        said = w.answer(2)
        assert (
            word in said and said.count("Invalid hotkey") == 1 and not_word not in said
        ), said


def t_all_borders(w):
    s = base()
    ts(s)["ShowAllColoredBorders"] = 1
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.1)
    assert all(w.border(n) for n in NAMES)
    w.stop()
    ts(s)["ShowClientHighlightBorder"] = 0
    w.start(s)
    w.focus(w.clients[NAMES[1]])
    time.sleep(0.1)
    assert [n for n in NAMES if not w.border(n)] == [NAMES[1]], "only the inactive ones"
    w.stop()
    ts(s)["ShowAllColoredBorders"] = 0
    w.start(s)
    w.focus(w.clients[NAMES[1]])
    time.sleep(0.1)
    assert not any(w.border(n) for n in NAMES)


def t_profiles_menu(w):
    s = base()
    s["_Profiles"]["Other & more"] = json.loads(json.dumps(s["_Profiles"]["T"]))
    s["_Profiles"]["Other & more"]["Thumbnail Positions"][NAMES[0]]["y"] = 500
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    w.menu("Profiles", "Other && more")
    until(
        lambda: NAMES[0] in w.thumbs() and rect(w.thumbs()[NAMES[0]])[1] == 500,
        "other profile used",
    )
    until(
        lambda: w.saved()["global_Settings"]["LastUsedProfile"] == "Other & more",
        "saved",
    )


def t_exit_and_restart(w):
    w.start(base())
    first = w.app
    w.start(keep=True)
    assert first.wait(1) == 0, "the old program must close"
    w.menu("Reload")
    until(lambda: len(w.thumbs()) == 4, "thumbnails")
    w.menu("Exit")
    assert w.app.wait(2) == 0


def t_close_all(w):
    w.start(base())
    w.menu("Close all EVE Clients")
    until(lambda: not any(u.IsWindow(h) for h in w.clients.values()), "clients closed")
    w.clients = {}
    until(lambda: not w.thumbs(), "no thumbnails")
    assert w.app.poll() is None


def has(now, old):
    """All of the old settings, unchanged; there can be additional ones."""
    return (
        all(k in now and has(now[k], v) for k, v in old.items())
        if isinstance(old, dict) and isinstance(now, dict)
        else now == old
    )


def t_first_start(w):
    u.keybd_event(0xE7, 0, 0, 0)
    u.keybd_event(0xE7, 0, 2, 0)
    u.AllowSetForegroundWindow(-1)  # as after a double click in the Explorer
    w.start(None)
    assert has(
        w.saved(),
        json.load(open(os.path.join(ROOT, "src", "default.json"), encoding="utf-8")),
    )
    h = until(
        lambda: next((h for h in wins("LpsSettings", w.app.pid) if visible(h)), None),
        "the settings open by themselves",
    )
    until(lambda: fg() == h, "in front")
    w.stop()
    w.start(keep=True)
    time.sleep(0.5)
    assert not wins("LpsSettings", w.app.pid), "only the first time"


def t_first_start_next_to_an_old_version(w):
    """The old version still runs and has the key: nothing is asked and written, and the next start
    is the first one."""
    assert u.RegisterHotKey(None, 99, 0, 0xE8), "the key is free"
    try:
        w.start(None, wait=False)
        assert "Another version" in w.answer(2)
        until(lambda: w.app.poll() is not None, "ended")
        assert not os.path.exists(w.json)
    finally:
        u.UnregisterHotKey(None, 99)
    w.start(None)
    until(
        lambda: any(map(visible, wins("LpsSettings", w.app.pid))),
        "the settings open by themselves",
    )


def t_import_old_settings(w):
    old = os.path.join(w.dir, "old version")
    os.makedirs(old)
    f = os.path.join(old, "EVE-X-Preview.json")
    s = base()
    s["global_Settings"]["Unknown setting"] = "kept"
    with open(f, "w", encoding="utf-8") as o:
        json.dump(s, o)
    groups = os.path.join(old, "EVE-X-Preview-Fleet.json")
    json.dump(dict(groups={"Logi": [7]}), open(groups, "w"))
    before = open(f, "rb").read()
    w.start(None, wait=False)
    assert "older version" in w.answer(6)
    wrong = os.path.join(old, "other.json")
    open(wrong, "w").write('{"a": 1}')
    w.choose(wrong)
    assert "not an EVE-X-Preview settings file" in w.answer(2)
    assert not os.path.exists(w.json)
    w.answer(6)
    w.choose(f)
    until(lambda: w.main() and len(w.thumbs()) == 4, "started", 5)
    until(
        lambda: any(map(visible, wins("LpsSettings", w.app.pid))),
        "the settings open by themselves",
    )
    time.sleep(0.3)
    assert has(w.saved(), s) and open(f, "rb").read() == before
    w.focus(w.clients[NAMES[0]])
    w.tap("f14")
    w.active(NAMES[1])
    assert json.load(open(os.path.join(w.dir, "EVE-X-Preview-Fleet.json")))[
        "groups"
    ] == {"Logi": [7]}, "the fleet comes along"


def t_import_with_other_computers(w):
    """Folders and sounds on other computers in the settings of somebody else are only used after a
    question."""
    s = base()
    there, own = r"\\127.0.0.1\lps-none\a.wav", r"C:\own.wav"
    s["global_Settings"]["SoundLibrary"] = [there, own]
    s["_Profiles"]["T"]["Client Settings"]["chatLogsDirectory"] = (
        "//127.0.0.1/lps-none/logs"
    )
    f = os.path.join(w.dir, "other.json")
    before = json.dumps(s)
    with open(f, "w", encoding="utf-8") as o:
        o.write(before)
    for answer, sounds, folder in (
        (7, [own], ""),
        (6, [there, own], "//127.0.0.1/lps-none/logs"),
    ):
        w.start(None, wait=False)
        w.answer(6)
        w.choose(f)
        said = w.answer(answer)
        assert (
            there in said and "//127.0.0.1/lps-none/logs" in said and own not in said
        ), said
        until(lambda: w.main() and len(w.thumbs()) == 4, "started", 8)
        assert (
            w.saved()["global_Settings"]["SoundLibrary"],
            w.profile()["Client Settings"]["chatLogsDirectory"],
        ) == (sounds, folder)
        assert open(f, encoding="utf-8").read() == before, "the old file stays"
        w.stop()


def t_broken_file(w):
    open(w.json, "w").write('{"_Profiles": {')
    w.start(keep=True, wait=False)
    w.answer(2)
    assert w.app.wait(2) == 0 and open(w.json).read() == '{"_Profiles": {', (
        "Cancel must keep the file"
    )
    w.start(keep=True, wait=False)
    w.answer(1)
    until(lambda: w.main() and len(w.thumbs()) == 4, "started")
    assert "Default" in w.saved()["_Profiles"]
    kept = [f for f in os.listdir(w.dir) if f.endswith(".broken")]
    assert (
        len(kept) == 1
        and open(os.path.join(w.dir, kept[0])).read() == '{"_Profiles": {'
    ), kept


def t_reload_reads_the_file(w):
    w.start(None)
    s = base()
    with open(w.json, "w", encoding="utf-8") as f:
        json.dump(s, f)
    w.menu("Reload")
    until(
        lambda: NAMES[1] in w.thumbs() and rect(w.thumbs()[NAMES[1]])[:2] == (320, 20),
        "new positions",
    )
    w.focus(w.clients[NAMES[0]])
    w.tap("f14")
    w.active(NAMES[1])
    w.menu("Save Thumbnail Positions")
    time.sleep(0.4)
    assert has(w.saved(), s)


def t_file_in_use(w):
    """Another program has the settings file open for a moment."""
    w.start(base())
    f = open(w.json)
    w.menu("Restore Client Positions")
    time.sleep(0.8)
    f.close()
    assert int(w.profile()["Client Settings"]["TrackClientPossitions"]) == 0
    until(
        lambda: w.profile()["Client Settings"]["TrackClientPossitions"] == 1,
        "saved later",
    )
    f = open(w.json)
    w.menu("Restore Client Positions")
    time.sleep(0.3)
    u.PostMessageW(w.main(), 0x10, 0, 0)
    time.sleep(0.25)
    f.close()
    w.app.wait(2)
    assert w.profile()["Client Settings"]["TrackClientPossitions"] == 0, "saved at exit"


def t_no_pull_back(w):
    """Right after a switch the player goes to a third client by hand: it must stay there."""
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    for back in (NAMES[2], NAMES[0]):
        w.tap("f14")
        w.active(NAMES[1])
        time.sleep(0.09)
        u.keybd_event(0xE7, 0, 0, 0)
        u.keybd_event(0xE7, 0, 2, 0)
        u.SetForegroundWindow(w.clients[back])
        until(lambda: fg() == w.clients[back], "third client")
        stays(lambda: fg() == w.clients[back], "pulled back", 0.6)


def t_bad_hotkey_warning(w):
    s = base()
    s["_Profiles"]["T"]["Hotkeys"][0] = {NAMES[0]: "nonsense"}
    w.start(s)
    said = (
        w.answer(1)
        if u.GetDlgItem(next(iter(wins("#32770", w.app.pid)), 0) or 0, 1)
        else w.answer(2)
    )
    assert "nonsense" in said and NAMES[0] in said, said
    w.focus(w.clients[NAMES[0]])
    w.tap("f14")
    w.active(NAMES[1])


def t_garbage_settings(w):
    s = base()
    t = ts(s)
    for k in t:
        t[k] = {"a": 1} if k.startswith("Show") else "garbage"
    s["global_Settings"].update(
        ThumbnailMinimumSize=5,
        ThumbnailStartLocation=[],
        ThumbnailSnap_Distance=99999999999,
        Minimize_Delay="x",
        ThumbnailBackgroundColor=None,
    )
    s["_Profiles"]["T"].update(
        {
            "Hotkeys": {NAMES[0]: "F13"},
            "Hotkey Groups": [1],
            "Custom Colors": "x",
            "Thumbnail Positions": {NAMES[0]: {"x": "a"}},
            "Client Possitions": 3,
            "Thumbnail Visibility": [],
        }
    )
    w.start(s)
    w.answer(2) if not u.GetDlgItem(
        next(iter(wins("#32770", w.app.pid)), 0) or 0, 1
    ) else w.answer(1)
    c = w.center(NAMES[1])
    drag(w, c, (c[0] + 90, c[1] + 90))
    w.settings()
    assert w.app.poll() is None


def white(w, name, part):
    """White text pixels in the lower, middle or upper third of a thumbnail."""
    x, y, ww, h = rect(w.thumbs()[name])
    dc = u.GetDC(None)
    top = y + h * part // 3
    n = sum(
        g.GetPixel(W.HDC(dc), i, j) == 0xFFFFFF
        for i in range(x + 10, x + ww - 10, 5)
        for j in range(top + 12, top + h // 3 - 8, 9)
    )
    u.ReleaseDC(None, W.HDC(dc))
    return n


def t_system_and_dps(w):
    now = time.gmtime()
    stamp = time.strftime("%Y%m%d_%H%M%S", now)
    log = lambda: time.strftime("%Y.%m.%d %H:%M:%S", time.gmtime())
    chat = os.path.join(w.logs, "Chatlogs", f"Local_{stamp}_1.txt")
    game = os.path.join(w.logs, "Gamelogs", f"{stamp}_1.txt")
    n = NAMES[1]
    with open(chat, "w", encoding="utf-16", newline="") as f:
        f.write(
            f"\r\n  Channel Name:    Local\r\n  Listener:        {n}\r\n\r\n"
            f"\ufeff[ {log()} ] EVE System > Channel changed to Local : Kino\r\n"
        )
    with open(game, "w", newline="") as f:
        f.write(
            f"---\r\n  Gamelog\r\n  Listener: {n}\r\n  Session Started: {log()}\r\n---\r\n"
        )
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    until(lambda: white(w, n, 2) > 5, "system name", 4)
    assert white(w, NAMES[2], 2) == 0 and white(w, n, 1) == 0
    for _ in range(4):
        with open(game, "a", newline="") as f:
            f.write(
                f"[ {log()} ] (combat) <color=0xff00ffff><b>500</b> "
                f"<color=0x77ffffff><font size=10>to</font> <b><color=0xffffffff>Test Target</b>"
                f"<font size=10><color=0x77ffffff> - Gun - Hits\r\n"
            )
        time.sleep(0.6)
    until(lambda: white(w, n, 1) > 5, "DPS", 3)
    assert white(w, NAMES[2], 1) == 0


def t_moved_client_and_resize(w):
    w.start(base())
    h = w.clients[NAMES[0]]
    w.focus(h)
    u.SetWindowPos(h, None, 100, 400, 500, 500, 0x14)
    time.sleep(0.2)
    u.ShowWindow(h, 6)
    time.sleep(0.2)
    u.ShowWindow(h, 9)
    time.sleep(0.1)
    assert w.app.poll() is None
    u.SetWindowPos(h, None, 300, 360, 800, 450, 0x14)


RANDOM = int(os.environ.get("RANDOM_SECONDS") or 25)


def t_random_actions(w):
    """Random use for a while; after every step the thumbnails, the border and the settings file
    must agree."""
    import random

    seed = int(os.environ.get("SEED") or time.time())
    r = random.Random(seed)
    print(f"      seed {seed}", flush=True)
    s = base(
        MinimizeInactiveClients=r.randint(0, 1),
        AlwaysMaximize=r.randint(0, 1),
        TrackClientPossitions=r.randint(0, 1),
    )
    t = ts(s)
    t["HideThumbnailsOnLostFocus"] = r.randint(0, 1)
    t["ShowThumbnailsAlwaysOnTop"] = 1
    s["_Profiles"]["Two"] = json.loads(json.dumps(s["_Profiles"]["T"]))
    w.start(s)
    o = w.client("Other program", w.other)
    w.focus(w.clients[NAMES[0]])
    extra = 0
    end = time.time() + RANDOM
    done = []

    def step():
        nonlocal extra
        a = r.choice(
            [
                "key",
                "key",
                "key",
                "group",
                "click",
                "click",
                "drag",
                "login",
                "new",
                "close",
                "other",
                "settings",
                "profile",
                "reload",
                "save",
                "minimize",
            ]
        )
        done.append(a)
        n = r.choice(list(w.clients))
        h = w.clients[n]
        if fg() not in w.clients.values():
            w.focus(w.clients[NAMES[0]])
        if a == "key":
            i = r.randrange(4)
            w.tap(f"f{13 + i}")
            w.active(NAMES[i], 1.5)
        elif a == "group":
            [
                w.tap("ctrl", r.choice(["f13", "f14"])) or time.sleep(r.random() / 10)
                for _ in range(5)
                if fg() in w.clients.values()
            ]
        elif a == "click":
            until(lambda: visible(w.thumbs()[n]), "thumbnail to click")
            u.PostMessageW(w.thumbs()[n], 0x201, 1, 0)
            w.active(n, 1.5)
        elif a == "drag":
            c = w.center(n)
            drag(
                w,
                c,
                (c[0] + r.randint(-60, 60), c[1] + r.randint(-15, 90)),
                ctrl=r.random() < 0.3,
                both=r.random() < 0.3,
            )
        elif a == "login":
            for x in ("EVE", "EVE - " + n):
                b = C.create_unicode_buffer(x)
                u.SendMessageW(h, 0xC, 0, C.addressof(b))
                time.sleep(r.random() / 5)
        elif a == "new" and len(w.clients) < 8:
            extra += 1
            h = w.client(f"EVE - Extra {extra}")
            with contextlib.suppress(AssertionError):
                until(lambda: fg() == h, "in front")  # later it would close a menu
        elif a == "close" and n not in NAMES:
            u.PostMessageW(h, 0x10, 0, 0)
            del w.clients[n]
        elif a == "other":
            w.focus(o)
            time.sleep(r.random())
        elif a == "settings":
            g_ = w.settings()
            u.PostMessageW(g_, 0x10, 0, 0)
            until(lambda: not u.IsWindow(g_), "closed")
        elif a == "profile":
            w.menu("Profiles", r.choice(["T", "Two"]))
        elif a == "reload":
            w.menu("Reload")
        elif a == "save":
            w.menu(r.choice(["Save Thumbnail Positions", "Save Client Positions"]))
        elif a == "minimize":
            u.ShowWindow(h, 6)

    def agree():
        assert w.app.poll() is None, "crashed"
        act = fg()
        if set(w.thumbs()) != set(w.clients):
            return False
        if act not in w.clients.values():
            return True
        with contextlib.suppress(StopIteration, KeyError):
            return (
                all(map(visible, w.thumbs().values()))
                and [n for n in w.clients if w.border(n)]
                == [n for n, h in w.clients.items() if h == act]
                and all(
                    rect(t)
                    == rect(w.owned("LpsBorder", n))
                    == rect(w.owned("LpsText", n))
                    for n, t in w.thumbs().items()
                )
            )

    while time.time() < end:
        try:
            step()
            until(
                lambda: agree(),
                lambda: (
                    f"agreement; thumbnails {sorted(w.thumbs())}, clients {sorted(w.clients)}, "
                    f"borders {[n for n in w.thumbs() if w.border(n)]}, front {title(fg() or 0)!r}"
                ),
                2,
            )
        except Exception as e:
            raise AssertionError(f"{e!r} after {done[-6:]} (seed {seed})") from e
    assert len(done) > 20 and set(w.saved()["_Profiles"]) == {"Default", "T", "Two"}


def shot(name):
    """Saves a picture of the screen into the folder E2E_SHOTS, if there is one."""
    if d := os.environ.get("E2E_SHOTS"):
        os.makedirs(d, exist_ok=True)
        w, h = u.GetSystemMetrics(0), u.GetSystemMetrics(1)
        subprocess.run(
            [
                "powershell",
                "-NoProfile",
                "-Command",
                f"Add-Type -A System.Drawing; $b = New-Object Drawing.Bitmap {w}, {h}; "
                f"[Drawing.Graphics]::FromImage($b).CopyFromScreen(0, 0, 0, 0, $b.Size); "
                f"$b.Save('{os.path.join(d, name)}.png')",
            ]
        )


def main(tests):
    args = sys.argv[1:]
    opt = lambda o: args.pop(args.index(o) + 1) if o in args else ""
    pick, skip, first, part = opt("-k"), opt("-not"), opt("-from"), opt("-part")
    args = [a for a in args if a not in ("-k", "-not", "-from", "-part")]
    exe = (
        args[0] if args else os.path.join(ROOT, "target", "debug", "EVE-X-Preview.exe")
    )
    fake = os.path.join(ROOT, "target", "debug", "examples", "fake_client.exe")
    busy = subprocess.run(
        ["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True
    ).stdout.lower()
    if '"exefile.exe"' in busy or '"eve-x' in busy:
        sys.exit("Close the game and EVE-X-Preview first.")
    tests = [
        (n, f)
        for n, f in tests.items()
        if n.startswith("t_") and pick in n and not (skip and skip in n)
    ]
    failed = []
    tests = tests[[n for n, _ in tests].index(first) if first else 0 :]
    if part:
        i, n = map(int, part.split("/"))
        tests = tests[i::n]
    for n, f in tests:
        w = World(exe, fake)
        t0 = time.perf_counter()
        try:
            for c in NAMES:
                w.client("EVE - " + c)
            f(w)
            w.stop()
            print(f"ok    {n}  {time.perf_counter() - t0:.1f} s", flush=True)
        except Exception as e:
            shot(n)
            failed.append(n)
            print(
                f"FAIL  {n}: {e}\n      "
                + traceback.format_exc().strip().split("\n")[-3].strip(),
                flush=True,
            )
            with contextlib.suppress(OSError):
                print(
                    "      log: "
                    + " | ".join(
                        open(os.path.join(w.dir, "EVE-X-diag.log"))
                        .read()
                        .split("\n")[-6:]
                    ),
                    flush=True,
                )
        finally:
            for k in ("ctrl", "lctrl", "alt", "ralt", "shift"):
                key(k, False)
            w.close()
    print(f"{len(tests) - len(failed)} of {len(tests)} passed")
    sys.exit(bool(failed))
