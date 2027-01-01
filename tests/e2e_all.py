"""Runs all end-to-end tests: the ones here (settings window, alerts, groups, mouse actions) and the ones of e2e.py,
which also says how to start them."""

import base64
import e2e
from e2e import *
from fleet_server import *

LAYOUT = 0x8000 + 77
g.GetPixel.argtypes = [W.HDC, C.c_int, C.c_int]
u.ReleaseDC.argtypes = [W.HWND, W.HDC]


def color_at(x, y):
    dc = u.GetDC(None)
    c = g.GetPixel(dc, x, y)
    u.ReleaseDC(None, dc)
    return f"{c & 255:02X}{c >> 8 & 255:02X}{c >> 16 & 255:02X}"


def edge(w, name, inset=1):
    if not (h := w.thumbs().get(name)):
        return None  # they are made again after a changed setting
    x, y, _, b = rect(h)
    return color_at(x + inset, y + b // 2)


def new(**sections):
    """Test settings; sections like Hotkeys_Settings={'key': value} go into the profile."""
    s = base()
    for k, v in sections.items():
        s["_Profiles"]["T"].setdefault(k.replace("_", " "), {}).update(v)
    return s


def gesture(lmb=0, rmb=0, shift=0, ctrl=0):
    return dict(lmb=lmb, rmb=rmb, shift=shift, ctrl=ctrl)


def shift_click(w, name, right=False):
    move(*w.center(name))
    key("shift", True)
    mouse(8 if right else 2)
    mouse(0x10 if right else 4)
    key("shift", False)
    time.sleep(0.08)


def rename(h, text):
    b = C.create_unicode_buffer(text)
    u.SendMessageW(h, 0xC, 0, C.addressof(b))
    time.sleep(0.1)


class Log:
    """Log files of one character."""

    def __init__(self, w, name):
        self.now = lambda: time.strftime("%Y.%m.%d %H:%M:%S", time.gmtime())
        stamp = time.strftime("%Y%m%d_%H%M%S", time.gmtime())
        i = NAMES.index(name)
        self.chat = os.path.join(w.logs, "Chatlogs", f"Local_{stamp}_{i}.txt")
        self.game = os.path.join(w.logs, "Gamelogs", f"{stamp}_{i}.txt")
        with open(self.chat, "w", encoding="utf-16", newline="") as f:
            f.write(
                f"\r\n  Channel Name:    Local\r\n  Listener:        {name}\r\n\r\n"
            )
        with open(self.game, "w", newline="") as f:
            f.write(
                f"---\r\n  Gamelog\r\n  Listener: {name}\r\n  Session Started: {self.now()}\r\n---\r\n"
            )

    def write(self, text):
        with open(self.game, "a", newline="") as f:
            f.write(f"[ {self.now()} ] {text}\r\n")


class Gui:
    """The settings window. Everything on it is found by the list a debug build writes."""

    def __init__(self, w):
        self.w = w
        self.h = w.settings()

    def items(self):
        u.SendMessageW(self.h, LAYOUT, 0, 0)
        return [
            l.split("\t")
            for l in open(os.path.join(self.w.dir, "layout.txt"), encoding="utf-8")
            .read()
            .split("\n")
            if l
        ]

    def find(self, act):
        """The first item whose action starts with this text."""
        return next((i for i in self.items() if i[6].startswith("Some(" + act)), None)

    def has(self, text):
        return any(text in i[5] for i in self.items())

    def scroll_to(self, act):
        for _ in range(60):
            i = self.find(act)
            assert i, f"{act} is not on the page"
            _, _, _, height = rect(self.h)
            y = int(i[1])
            top, x = {"Page": (56, 400), "Menu": (104, 100)}.get(i[4], (0, 0))
            if not x or top <= y and y + int(i[3]) < height - 90:
                return i
            u.SendMessageW(
                self.h,
                0x20A,
                ((120 if y < top else -120) & 0xFFFF) << 16,
                self.at(x, 300, True),
            )
        raise AssertionError(f"{act} cannot be reached")

    def at(self, x, y, screen=False):
        if screen:
            a = rect(self.h)
            x += a[0]
            y += a[1]
        return (y & 0xFFFF) << 16 | x & 0xFFFF

    def click(self, act, wait=True):
        x, y, a, b, *_ = self.scroll_to(act)
        p = self.at(int(x) + int(a) // 2, int(y) + int(b) // 2)
        (u.SendMessageW if wait else u.PostMessageW)(self.h, 0x201, 1, p)
        (u.SendMessageW if wait else u.PostMessageW)(self.h, 0x202, 0, p)
        time.sleep(0.03)

    def page(self, name):
        i = next(i for i in self.items() if i[5].startswith(f'MenuPage("{name}"'))
        self.click(i[6][5:-1])

    def field(self):
        return next(iter([h for h in self.children("EDIT")]), None)

    def children(self, cls):
        h, out = None, []
        while h := u.FindWindowExW(self.h, h, cls, None):
            out.append(h)
        return out

    def type(self, act, text, end=0x0D):
        """Types into a field; `end` = the key that ends it."""
        if act:
            self.click(act)
        e = until(self.field, "input field")
        b = C.create_unicode_buffer(text.replace("\n", "\r\n"))
        u.SendMessageW(e, 0xB1, 0, -1)
        u.SendMessageW(e, 0xC2, 1, C.addressof(b))
        if end:
            u.PostMessageW(e, 0x100, end, 1)
            until(lambda: self.field() != e, "input ended")

    def pick(self, act, entry):
        """Chooses an entry of the menu of a button or list."""
        if act:
            self.click(act, False)
        m = until(
            lambda: next(
                iter(h for h in wins("#32768", self.w.app.pid) if visible(h)), None
            ),
            "menu",
        )
        hm = u.SendMessageW(m, 0x01E1, 0, 0)
        names = []
        for i in range(u.GetMenuItemCount(hm)):
            b = C.create_unicode_buffer(200)
            u.GetMenuStringW(hm, i, b, 200, 0x400)
            names.append(b.value)
        assert entry in names, f"{entry} not in {names}"
        r = W.RECT()
        u.GetMenuItemRect(None, hm, names.index(entry), r)
        time.sleep(0.05)
        move((r.left + r.right) // 2, (r.top + r.bottom) // 2)
        mouse(2)
        mouse(4)
        until(
            lambda: not any(map(visible, wins("#32768", self.w.app.pid))), "menu closed"
        )
        time.sleep(0.1)

    def apply(self):
        self.click("Apply")
        time.sleep(0.3)


# ---------------------------------------------------------------- the settings window


def t_apply_and_discard(w):
    w.start(new())
    s = Gui(w)
    on = 'Toggle(Path(["p", "Thumbnail Settings", "ShowClientHighlightBorder"]))'
    assert not s.find("Apply")
    s.click(on)
    assert s.has("Changes not applied yet")
    time.sleep(0.3)
    assert ts(w.saved())["ShowClientHighlightBorder"] is True, "only a draft"
    s.click("Discard")
    assert not s.find("Apply")
    s.type(
        'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])', "9"
    )
    s.type('Edit(Path(["p", "Thumbnail Settings", "ClientHighligtColor"])', "#12aB34")
    s.click(on)
    s.apply()
    until(lambda: ts(w.saved())["ShowClientHighlightBorder"] == 0, "saved")
    t = ts(w.saved())
    assert (t["ClientHighligtBorderthickness"], t["ClientHighligtColor"]) == (
        9,
        "12AB34",
    ), t
    assert not s.find("Apply") and not s.has("Changes not")
    s.type(
        'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])',
        "7",
        0,
    )
    x, y, a, b = (
        int(v) for v in next(i for i in s.items() if i[5] == 'Main("Apply")')[:4]
    )
    u.SendMessageW(s.h, 0x201, 1, s.at(x + a // 2, y + b // 2))
    until(
        lambda: ts(w.saved())["ClientHighligtBorderthickness"] == 7,
        "one click applies what is still being typed",
    )


def t_wrong_input(w):
    w.start(new())
    s = Gui(w)
    size = 'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])'
    s.type(size, "1000")
    assert s.has("is not a whole number from 1 to 100") and not s.find("Apply")
    s.type(size, "1000", 0x26)
    assert s.has("is not a whole number from 1 to 100") and not s.find("Apply"), (
        "also with an arrow"
    )
    s.type(size, "7", 0x1B)
    assert not s.find("Apply"), "Esc leaves the old value"
    s.type(size, "7", 0)
    s.click('Toggle(Path(["p", "Thumbnail Settings", "ShowThumbnailTextOverlay"]))')
    assert s.has('Input("7")'), "a click elsewhere keeps the text"
    s.type('Edit(Path(["p", "Thumbnail Settings", "ClientHighligtColor"])', "pinkish")
    assert s.has("is not a color")
    s.page("Keyboard shortcuts")
    s.type(
        'Edit(Path(["p", "Hotkeys Settings", "SwitchToPreviousWindow_Hotkey"])',
        "^nokey",
    )
    assert s.has("is not a shortcut")
    s.type(
        'Edit(Path(["p", "Hotkeys Settings", "SwitchToPreviousWindow_Hotkey"])', "^!F7"
    )
    assert s.has('Input("Ctrl + Alt + F7")')
    s.click("Discard")


def t_draft_and_program(w):
    """The tray menu changes settings while the window has a draft: both count."""
    w.start(new())
    s = Gui(w)
    s.type(
        'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])', "9"
    )
    w.menu("Hide Thumbnails")
    until(lambda: not any(map(visible, w.thumbs().values())), "hidden")
    s.page("Visibility")
    assert any(
        'HideThumbnails"' in i[6] and i[5] == "Switch(true)" for i in s.items()
    ), "the window follows the program"
    s.apply()
    p = until(
        lambda: (
            (p := w.profile())
            and p["Thumbnail Settings"]["ClientHighligtBorderthickness"] == 9
            and p
        ),
        "saved",
    )
    assert p["Thumbnails Behavior"]["HideThumbnails"] == 1


def t_rows_that_move(w):
    """The click that ends the input must hit the row it was meant for, also when rows move or go
    away."""
    s = new(Thumbnail_Visibility={"Bob Hill": 1, "Cid Lane": 1})
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["Characters"] = ["Ann", "Bob", "Cid"]
    w.start(s)
    s = Gui(w)
    s.page("Visibility")
    names = lambda t: [
        i[5][7:-2] for i in s.items() if i[6].startswith(f"Some(Edit(Cell({t}, ")
    ]
    s.pick("Add(Hidden)", "Other name, spelled as in EVE\u2026")
    assert names("Hidden") == ["", "Bob Hill", "Cid Lane"]
    s.click("Remove(Hidden, 0)")
    assert names("Hidden") == ["Bob Hill", "Cid Lane"]
    s.pick("Add(Hidden)", "Other name, spelled as in EVE\u2026")
    s.click("Remove(Hidden, 1)")
    assert names("Hidden") == ["Cid Lane"], names("Hidden")
    s.pick("Add(Hidden)", "Other name, spelled as in EVE\u2026")
    s.type("", NAMES[2].lower())
    assert NAMES[2] in names("Hidden"), "spelled as in EVE"
    s.type(f"Edit(Cell(Hidden, {names('Hidden').index('Cid Lane')}, 0)", "cid LANE")
    assert "cid LANE" in names("Hidden"), "an unknown name stays as it was typed"
    before = names("Hidden")
    s.type("Edit(Cell(Hidden, 0, 0)", "")
    assert names("Hidden") == before and s.has("The name cannot be empty"), names(
        "Hidden"
    )
    s.type("Edit(Cell(Hidden, 0, 0)", "EVE -")
    assert names("Hidden") == before and s.has("The name cannot be empty"), names(
        "Hidden"
    )
    s.pick("Add(Hidden)", "Other name, spelled as in EVE\u2026")
    s.type("", NAMES[1].upper(), 0)
    w.click(NAMES[0])
    w.active(NAMES[0])
    until(lambda: not s.field(), "input ended")
    assert NAMES[1] in names("Hidden"), (
        f"also when a click on a thumbnail ends it: {names('Hidden')}"
    )
    s.page("Character groups")
    s.type('Edit(Cell(Group("Main"), 0', "", 0)
    s.click('Remove(Group("Main"), 0)')
    assert names('Group("Main")') == ["Bob", "Cid"]
    s.click("NewGroup(false)")
    s.type("", "Third", 0)
    s.pick('Add(Group("New group"))', NAMES[1])
    assert names('Group("Third")') == [NAMES[1]], "the click after a new name counts"
    s.type('Edit(Path(["p", "Hotkey Groups", "Third", "ForwardsHotkey"])', "nokey", 0)
    s.click("Apply")
    assert s.has("is not a shortcut") and s.find("Apply"), "the message stays"
    u.PostMessageW(s.h, 0x10, 0, 0)
    w.answer(7)
    until(lambda: not u.IsWindow(s.h), "closed")


def t_apply_leaves_the_clients(w):
    """Saved positions come back after a login, a reload and with another profile, not with every
    changed setting."""
    place = dict(x=333, y=222, width=700, height=400, IsMaximized=0)
    s = new(
        Client_Possitions={n: place for n in NAMES[:2]},
        Client_Settings=dict(TrackClientPossitions=1),
        Tray_Menu_Settings=dict(TrayMenuShortcuts={"Show Thumbnails Always on Top": 1}),
    )
    a, b = (w.clients[n] for n in NAMES[:2])
    w.start(s)
    until(lambda: rect(a) == rect(b) == (333, 222, 700, 400), "restored")
    top = lambda: bool(u.GetWindowLongW(w.thumbs()[NAMES[2]], -20) & 8)
    assert top()
    u.SetWindowPos(a, None, 500, 500, 640, 360, 0x14)
    u.ShowWindow(b, 6)
    g = Gui(w)
    g.click('Toggle(Path(["p", "Thumbnail Settings", "ShowThumbnailTextOverlay"]))')
    g.apply()
    w.menu("Show Thumbnails Always on Top")
    until(lambda: not top(), "no longer on top")
    stays(
        lambda: rect(a) == (500, 500, 640, 360) and u.IsIconic(b),
        "the clients stay",
        0.6,
    )
    w.menu("Reload")
    until(lambda: rect(a) == (333, 222, 700, 400) and not u.IsIconic(b), "restored")


def t_rename_profile(w):
    w.start(new())
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[1])
    e2e.drag(w, c, (c[0] + 50, c[1] + 200))
    r = rect(w.thumbs()[NAMES[1]])
    s = Gui(w)
    s.page("Profile management")
    s.type("Edit(Profile", "Renamed")
    s.page("Layout")
    s.click("Do(SaveThumbs)")
    assert s.has("Click Apply first")
    w.menu("Save Thumbnail Positions")
    s.apply()
    until(lambda: list(w.saved()["_Profiles"]) == ["Default", "Renamed"], "renamed")
    assert rect(w.thumbs()[NAMES[1]]) == r
    p = w.profile()["Thumbnail Positions"][NAMES[1]]
    assert (p["x"], p["y"]) == r[:2], "positions saved meanwhile stay"


def t_profile_with_the_name_of_a_deleted_one(w):
    """The profile in use is deleted, and another one gets its name: it is not the same profile, so
    its places count."""
    s = new()
    s["_Profiles"]["Other"] = json.loads(json.dumps(s["_Profiles"]["T"]))
    places = s["_Profiles"]["Other"]["Thumbnail Positions"] = {
        n: dict(x=20 + 300 * i, y=500, width=200, height=120)
        for i, n in enumerate(NAMES)
    }
    w.start(s)
    s = Gui(w)
    s.page("Profile management")
    s.click("DeleteProfile")
    s.pick("PickProfile", "Other")
    s.type("Edit(Profile", "T")
    s.page("Layout")
    s.click("Do(SaveThumbs)")
    assert s.has("Click Apply first")
    s.apply()
    until(
        lambda: (
            {n: rect(h) for n, h in w.thumbs().items()}
            == {n: tuple(p.values()) for n, p in places.items()}
        ),
        "the places of the other profile",
    )
    until(
        lambda: (
            sorted(w.saved()["_Profiles"]) == ["Default", "T"]
            and w.profile()["Thumbnail Positions"] == places
        ),
        "saved",
    )


def t_number_colors(w):
    s = new(
        Custom_Colors=dict(
            cColorActive=1,
            cColors=dict(
                CharNames=[NAMES[0]],
                Bordercolor=[5722190],
                IABordercolor=[0],
                TextColor=[0],
            ),
        )
    )
    w.start(s)
    s = Gui(w)
    s.page("Character colors")
    assert s.has('Input("57504E")') and s.has('Input("000000")')
    s.type("Edit(Cell(Colors, 0, 3)", "")
    s.apply()
    c = w.profile()["Custom Colors"]["cColors"]
    assert (c["Bordercolor"], c["IABordercolor"], c["TextColor"]) == (
        ["57504e"],
        ["000000"],
        [""],
    ), c
    w.focus(w.clients[NAMES[0]])
    until(lambda: edge(w, NAMES[0]) == "57504E", "border")


def t_close_with_changes(w):
    w.start(new())
    s = Gui(w)
    t = 'Toggle(Path(["p", "Thumbnail Settings", "ShowThumbnailTextOverlay"]))'
    s.click(t)
    u.PostMessageW(s.h, 0x10, 0, 0)
    assert "apply the changes" in w.answer(2)
    assert u.IsWindow(s.h), "Cancel"
    u.PostMessageW(s.h, 0x10, 0, 0)
    w.answer(6)
    until(lambda: not u.IsWindow(s.h), "closed")
    until(lambda: ts(w.saved())["ShowThumbnailTextOverlay"] == 0, "saved")
    s = Gui(w)
    s.click(t)
    u.PostMessageW(s.h, 0x10, 0, 0)
    w.answer(7)
    until(lambda: not u.IsWindow(s.h), "closed")
    time.sleep(0.3)
    assert ts(w.saved())["ShowThumbnailTextOverlay"] == 0
    s = Gui(w)
    u.PostMessageW(s.h, 0x10, 0, 0)
    until(lambda: not u.IsWindow(s.h), "closed without a question")


def t_second_start_with_changes(w):
    """The running program asks first, the new one waits for the answer."""
    w.start(new())
    s = Gui(w)
    s.click('Toggle(Path(["p", "Thumbnail Settings", "ShowThumbnailTextOverlay"]))')
    old = w.app
    for button in (2, 7):
        w.start(keep=True, wait=False)
        second = w.app
        time.sleep(4)
        assert second.poll() is None and not wins("#32770", second.pid), "it waits"
        w.app = old
        assert "apply the changes" in w.answer(button)
        if button == 2:
            assert second.wait(6) == 0 and old.poll() is None and u.IsWindow(s.h), (
                "Cancel"
            )
    assert old.wait(3) == 0
    w.app = second
    until(lambda: w.main() and len(w.thumbs()) == 4, "the new one runs", 5)


def t_input_next_to_a_box(w):
    """Enter and Esc work in an input field while a warning is on the screen."""
    s = new()
    s["_Profiles"]["T"]["Hotkeys"] = [{NAMES[0]: "nonsense"}]
    w.start(s)
    s = Gui(w)
    s.page("Profile management")
    box = until(
        lambda: next((h for h in wins("#32770", w.app.pid) if visible(h)), None),
        "warning",
    )
    time.sleep(0.3)  # it takes the focus when it comes
    s.type("Edit(Profile", "Renamed")
    assert s.has("Renamed")
    s.type("Edit(Profile", "Unwanted", 0x1B)
    assert s.has("Renamed") and not s.has("Unwanted") and u.IsWindow(box)
    w.focus(box)
    w.answer(2)
    s.click("Discard")


def t_menu_waits_for_a_choice(w):
    """With no room below it a menu opens over the mouse. Letting go of the button must not choose
    something."""
    w.start(new())
    s = Gui(w)
    menu = lambda: any(map(visible, wins("#32768", w.app.pid)))
    for page, act in (
        ("Mouse actions", 'Choose(Gesture("CloseClient")'),
        ("Event alerts", "EventSound("),
    ):
        s.page(page)
        w.focus(s.h)
        x, y = spot(s, act)
        r = rect(s.h)
        down = u.GetSystemMetrics(1) - 80 - y
        u.SetWindowPos(s.h, None, r[0], r[1] + down, 0, 0, 0x15)
        time.sleep(0.6)
        move(x, y + down)
        mouse(2)
        time.sleep(0.1)
        u.mouse_event(1, 4, 0, 0, 0)
        time.sleep(0.05)
        mouse(4)
        time.sleep(0.3)
        assert menu(), "the menu is open"
        key("esc", True)
        key("esc", False)
        until(lambda: not menu(), "closed")
        assert not s.has("Changes not applied yet")


def spot(s, act, dx=None, dy=None):
    """A point of an item on the screen, its middle by default. The window goes below the thumbnails
    first."""
    u.SetWindowPos(s.h, None, 40, 180, 1180, 800, 4)
    x, y, a, b, *_ = s.scroll_to(act)
    p = W.POINT(
        int(x) + (int(a) // 2 if dx is None else dx),
        int(y) + (int(b) // 2 if dy is None else dy),
    )
    u.ClientToScreen(W.HWND(s.h), C.byref(p))
    return p.x, p.y


def t_held_key_after_its_modifier(w):
    """Ctrl+F13 is the group, F13 a character. Ctrl is let go before F13, which goes on
    repeating."""
    w.start(new())
    w.focus(w.clients[NAMES[1]])
    key("ctrl", True)
    key("f13", True)
    w.active(NAMES[2])
    time.sleep(0.3)
    key("ctrl", False)
    for _ in range(5):
        time.sleep(0.03)
        key("f13", True)
    time.sleep(0.3)
    w.active(NAMES[2])
    key("f13", False)
    w.tap("f13")
    w.active(NAMES[0])
    got = w.keys(w.clients[NAMES[2]])
    assert got == ["up 11"], got


def t_shortcut_after_profile_change(w):
    """A shortcut right after the one for a profile, while the thumbnails are made again."""
    s = new()
    s["_Profiles"]["Other"] = json.loads(json.dumps(s["_Profiles"]["T"]))
    s["_Profiles"]["Other"]["ActivationHotkey"] = "F21"
    s["_Profiles"]["T"]["ActivationHotkey"] = "F22"
    w.start(s)
    for i, k in enumerate(("f21", "f22") * 5):
        a, b = NAMES[i % 2], NAMES[1 - i % 2]
        w.focus(w.clients[a])
        key(k, True)
        key(k, False)
        time.sleep(0.012 * i)
        w.tap(f"f{14 - i % 2}")
        w.active(b)
        got = [k for k in w.keys(w.clients[a]) if not k.endswith("E7")]
        assert not got, got
        time.sleep(0.4)


def t_modifier_alone_and_mouse(w):
    """Ctrl as a shortcut does nothing after a click with Ctrl."""
    s = new()
    s["_Profiles"]["T"]["Hotkeys"] = [{NAMES[1]: "Ctrl"}]
    w.start(s)
    h = w.clients[NAMES[0]]
    w.focus(h)
    x, y, a, b = rect(h)
    move(x + a // 2, y + b // 2)
    key("lctrl", True)
    mouse(2)
    mouse(4)
    key("lctrl", False)
    time.sleep(0.3)
    assert fg() == h, title(fg())
    for _ in range(2):
        key("lctrl", True)
        time.sleep(0.03)
    mouse(2)
    mouse(4)
    key("lctrl", True)
    time.sleep(0.03)
    key("lctrl", False)
    time.sleep(0.3)
    assert fg() == h, "a longer hold: " + title(fg())
    w.tap("lctrl")
    w.active(NAMES[1])


def t_double_clicks(w):
    """With the real mouse."""

    def twice(at):
        move(*at)
        mouse(2)
        mouse(4)
        mouse(2)
        mouse(4)
        time.sleep(0.2)

    w.start(new())
    s = Gui(w)
    w.focus(s.h)
    s.page("Event alerts")
    at = spot(s, "EditEvent")
    time.sleep(0.6)
    twice(at)
    assert s.has("All alerts"), "the second press does not go back"
    s.page("Layout")
    time.sleep(0.6)
    twice(spot(s, 'Edit(Path(["g", "ThumbnailStartLocation", "width"])', 40))
    [(key(k, True), key(k, False)) for k in "345"]
    time.sleep(0.1)
    b = C.create_unicode_buffer(20)
    u.SendMessageW(s.field(), 0xD, 20, C.addressof(b))
    assert b.value == "345", b.value
    key("esc", True)
    key("esc", False)
    time.sleep(0.1)
    s.page("Character groups")
    at = spot(s, "NewGroup(false)")
    time.sleep(0.6)
    twice(at)
    assert s.has("New group") and not s.has("New group 2"), "one group"
    s.click("Discard")
    names = lambda: [i[5] for i in s.items() if any(n in i[5] for n in NAMES)]
    old = names()
    at = spot(
        s,
        "Move(Members(false), 1, -1)"
        if s.find("Move(Members(false), 1, -1)")
        else "Move(",
    )
    time.sleep(0.6)
    twice(at)
    assert names() != old, "moved once, not back"
    s.click("Discard")
    s.page("Mouse actions")
    at = spot(s, 'Choose(Gesture("CloseClient")')
    menu = lambda: any(map(visible, wins("#32768", w.app.pid)))
    time.sleep(0.6)
    move(*at)
    mouse(2)
    mouse(4)
    until(menu, "menu")
    time.sleep(0.6)
    mouse(2)
    mouse(4)
    time.sleep(0.3)
    assert not menu(), "the second click closes it"


def t_open_field(w):
    """Clicks around a field that is open."""
    w.start(new())
    s = Gui(w)
    w.focus(s.h)
    s.page("Visibility")
    spot(s, "Add(Hidden)")
    s.pick("Add(Hidden)", "Other name, spelled as in EVE\u2026")
    f = until(s.field, "field of the new row")
    act = "Edit(Cell(Hidden, 0, 0)"
    for dy in (1, -2):
        x, y = spot(s, act, 40, dy if dy > 0 else int(s.find(act)[3]) + dy)
        move(x, y)
        mouse(2)
        mouse(4)
        time.sleep(0.1)
        assert s.field() == f, "the field stays open"
    time.sleep(0.6)
    move(*spot(s, "Add(Hidden)"))
    mouse(2)
    mouse(4)
    until(
        lambda: any(map(visible, wins("#32768", w.app.pid))),
        "the button has moved, its menu opens",
    )
    key("esc", True)
    key("esc", False)
    time.sleep(0.2)
    assert not s.find("Remove(Hidden, 0)")


def t_note_stays_on_the_screen(w):
    w.start(base())
    w.focus(w.clients[NAMES[0]])
    sw, sh = u.GetSystemMetrics(0), u.GetSystemMetrics(1)
    for at in ((sw - 2, 500), (400, sh - 2), (sw - 2, sh - 2), (400, 500)):
        move(*at)
        w.tap("f20")
        t = until(
            lambda: next(
                (h for h in wins("tooltips_class32", w.app.pid) if visible(h)), None
            ),
            "note",
        )
        x, y, a, b = rect(t)
        assert (
            a > 40 and b > 10 and 0 <= x and x + a <= sw and 0 <= y and y + b <= sh
        ), (at, (x, y, a, b))
        u.ShowWindow(t, 0)


def t_loading_client(w):
    """A client that is loading does not answer for seconds. The next press goes on from it."""
    s = base()
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["Characters"] = NAMES
    w.start(s)
    w.focus(w.clients[NAMES[1]])
    u.PostMessageW(w.clients[NAMES[2]], 0x8001, 3000, 0)
    time.sleep(0.05)
    w.tap("ctrl", "f13")
    time.sleep(1)
    assert not fg(), title(fg())
    for k in ("ctrl", "f13"):
        key(k, True)
        time.sleep(0.015)
    w.release("ctrl", "f13")
    w.active(NAMES[3])
    time.sleep(3)
    assert fg() == w.clients[NAMES[3]], title(fg())


def press(w, *keys):
    """Like `World.tap`, also while no window is in front."""
    for k in keys:
        key(k, True)
        time.sleep(0.015)
    w.release(*keys)


def busy(h, ms):
    u.PostMessageW(h, 0x8001, ms, 0)
    time.sleep(0.05)


def t_loading_and_minimized(w):
    """Commands wait in a client that is loading. The one chosen last stays open, and nothing takes
    the focus back."""
    s = base(MinimizeInactiveClients=1)
    s["_Profiles"]["T"]["Thumbnails Behavior"] = dict(ThumbnailPollingInterval=1000)
    w.start(s)
    a, b, c = (w.clients[n] for n in NAMES[:3])
    w.focus(a)
    busy(a, 2500)
    press(w, "f14")
    time.sleep(0.5)
    press(w, "f13")
    time.sleep(3)
    assert not u.IsIconic(a) and fg() == a, (bool(u.IsIconic(a)), title(fg() or 0))
    until(lambda: u.IsIconic(b), "the other one is minimized")
    busy(b, 2500)
    press(w, "f14")
    time.sleep(0.6)
    press(w, "f15")
    time.sleep(3.2)
    assert fg() == c, title(fg() or 0)
    until(lambda: u.IsIconic(b), "minimized again")
    press(w, "f14")
    w.active(NAMES[1])
    until(lambda: not u.IsIconic(b), "opens again at once")


def t_slow_clients_and_fast_presses(w):
    """Minimized clients that open late come to the front by themselves. They neither keep the front
    nor count as the place in the group."""
    import random

    r = random.Random(3)
    s = base(MinimizeInactiveClients=1)
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["Characters"] = NAMES
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    at = 0
    time.sleep(1)
    for _ in range(45):
        slow = {
            n: r.randint(30, 300) for n in NAMES if n != NAMES[at] and r.random() < 0.6
        }
        steps = [r.choice([1, -1]) for _ in range(r.randint(2, 6))]
        want = (at + sum(steps)) % 4
        for n, ms in slow.items():
            u.PostMessageW(w.clients[n], 0x8001, ms, 0)
        time.sleep(0.03)
        for x in steps:
            press(w, "ctrl", "f13" if x > 0 else "f14")
            time.sleep(r.random() * 0.06)
        time.sleep(0.9)
        assert fg() == w.clients[NAMES[want]], (
            f"{NAMES[want]} after {steps} from {NAMES[at]} with {slow}, but {title(fg() or 0)}"
        )
        at = want
    until(
        lambda: all(u.IsIconic(h) for n, h in w.clients.items() if n != NAMES[at]),
        "the others are minimized",
        3,
    )


def t_press_while_no_window_is_in_front(w):
    """That is so for a moment while a client opens late. The press still goes on from the client
    chosen last."""
    s = base()
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["Characters"] = NAMES
    w.start(s)
    a, d = w.clients[NAMES[0]], w.clients[NAMES[3]]
    w.focus(a)
    press(w, "ctrl", "f13")
    w.active(NAMES[1])
    busy(d, 700)
    u.keybd_event(0xE7, 0, 0, 0)
    u.keybd_event(0xE7, 0, 2, 0)
    u.SetForegroundWindow(d)
    assert not fg(), title(fg())
    press(w, "ctrl", "f13")
    w.active(NAMES[2], 0.4)


def t_back_to_a_client_that_is_being_minimized(w):
    """The command to minimize it is still on its way when the player goes back to it."""
    s = base(MinimizeInactiveClients=1)
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["Characters"] = NAMES
    w.start(s)
    a, b = (w.clients[n] for n in NAMES[:2])
    for nap, wait in (500, 0.15), (500, 0.35), (120, 0.12), (120, 0.16):
        w.focus(a)
        press(w, "ctrl", "f13")
        w.active(NAMES[1])
        time.sleep(0.6)
        u.PostMessageW(b, 0x8002, nap, 0)
        press(w, "ctrl", "f14")
        time.sleep(wait)
        press(w, "ctrl", "f13")
        time.sleep(1.8)
        assert fg() == b and not u.IsIconic(b), (
            nap,
            wait,
            title(fg() or 0),
            bool(u.IsIconic(b)),
        )


def t_left_before_it_is_minimized(w):
    """A client that hangs and is left again with a click on another window does not come back to
    the front when it wakes up."""
    s = base(MinimizeInactiveClients=1, Dont_Minimize_Clients=[NAMES[0]])
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["Characters"] = NAMES
    w.start(s)
    a, b = (w.clients[n] for n in NAMES[:2])
    w.focus(a)
    press(w, "ctrl", "f13")
    w.active(NAMES[1])
    time.sleep(0.6)
    u.PostMessageW(b, 0x8002, 3000, 0)
    press(w, "ctrl", "f14")
    time.sleep(0.35)
    press(w, "ctrl", "f13")
    time.sleep(1)
    w.focus(a)
    stays(
        lambda: fg() == a,
        lambda: f"the window that was clicked, not {title(fg() or 0)}",
        3,
    )


def t_profile_changed_while_it_is_minimized(w):
    """The client chosen last also comes back when the profile is changed meanwhile."""
    s = base(MinimizeInactiveClients=1)
    p = s["_Profiles"]["T"]
    p["Hotkey Groups"]["Main"]["Characters"] = NAMES
    s["_Profiles"]["Two"] = dict(json.loads(json.dumps(p)), ActivationHotkey="F21")
    w.start(s)
    a, b = (w.clients[n] for n in NAMES[:2])
    w.focus(a)
    press(w, "ctrl", "f13")
    w.active(NAMES[1])
    time.sleep(0.6)
    u.PostMessageW(b, 0x8002, 1500, 0)
    press(w, "ctrl", "f14")
    time.sleep(0.35)
    press(w, "ctrl", "f13")
    time.sleep(0.3)
    press(w, "f21")
    until(
        lambda: w.saved()["global_Settings"]["LastUsedProfile"] == "Two",
        "the other profile",
    )
    time.sleep(2.5)
    assert fg() == b and not u.IsIconic(b), (title(fg() or 0), bool(u.IsIconic(b)))


def t_loading_only_in_game(w):
    """Shortcuts that work only in the game do so also on the way to a client that is loading."""
    s = base()
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["Characters"] = NAMES
    s["global_Settings"]["Global_Hotkeys"] = 0
    w.start(s)
    w.focus(w.clients[NAMES[1]])
    busy(w.clients[NAMES[2]], 2500)
    press(w, "ctrl", "f13")
    time.sleep(0.8)
    press(w, "ctrl", "f13")
    w.active(NAMES[3])
    time.sleep(2.5)
    assert "down 7C" not in w.keys(w.clients[NAMES[2]]), (
        "the key does not go to the game"
    )


def t_close_all_while_loading(w):
    s = new(
        Hotkeys_Settings=dict(Close_All_EVE_Win_Hotkey="F18"),
        Client_Settings=dict(dontCloseActiveClient=1),
    )
    w.start(s)
    a, b = (w.clients[n] for n in NAMES[:2])
    w.focus(a)
    busy(b, 2000)
    press(w, "f14")
    time.sleep(0.5)
    press(w, "f18")
    time.sleep(3)
    assert u.IsWindow(b) and not u.IsWindow(a), (u.IsWindow(a), u.IsWindow(b))


def t_switch_that_did_not_come(w):
    """The client is loading, so the player goes on in the old one: that is the active client, which
    is not closed."""
    s = new(
        Hotkeys_Settings=dict(Close_All_EVE_Win_Hotkey="F18"),
        Client_Settings=dict(dontCloseActiveClient=1),
    )
    w.start(s)
    a, b = (w.clients[n] for n in NAMES[:2])
    w.focus(a)
    busy(b, 3000)
    press(w, "f14")
    time.sleep(0.3)
    x, y, m, n = rect(a)
    u.SetWindowPos(a, 0, 0, 0, 0, 0, 0x4013)
    move(x + m // 2, y + n // 2)
    mouse(2)
    mouse(4)
    time.sleep(0.2)
    assert fg() == a, title(fg() or 0)
    time.sleep(3.5)
    assert fg() == a, title(fg() or 0)
    press(w, "f18")
    time.sleep(1)
    assert u.IsWindow(a) and not u.IsWindow(b), "the active client stays open"


def t_snapped_client(w):
    """A client at the edge of the screen (Win + arrow) that is minimized keeps its place."""
    w.start(base(MinimizeInactiveClients=1))
    a, b = w.clients[NAMES[0]], w.clients[NAMES[1]]

    def to_edge(h):
        w.focus(h)
        u.keybd_event(0x5B, 0, 0, 0)
        u.keybd_event(0x25, 0, 0, 0)
        u.keybd_event(0x25, 0, 2, 0)
        u.keybd_event(0x5B, 0, 2, 0)
        time.sleep(0.6)
        return u.IsWindowArranged(h)

    for h in (a, b):
        until(lambda: to_edge(h), "at the edge", 4)
        time.sleep(0.4)
        key("esc", True)
        key("esc", False)
        time.sleep(0.6)
    place = rect(b)
    assert rect(a) == place
    w.click(NAMES[0])
    w.active(NAMES[0])
    until(lambda: u.IsIconic(b), "minimized", 3)
    u.PostMessageW(b, 0x8001, 400, 0)
    time.sleep(0.05)
    w.click(NAMES[1])
    time.sleep(0.15)
    w.click(NAMES[1])
    until(lambda: not u.IsIconic(b), "back", 3)
    w.active(NAMES[1])
    time.sleep(0.5)
    assert rect(b) == place, (rect(b), place)
    until(lambda: u.IsIconic(a), "minimized", 3)
    w.menu("Reload")
    time.sleep(1)
    w.menu("Save Client Positions")
    until(lambda: NAMES[0] in w.profile()["Client Possitions"], "saved")
    at = w.profile()["Client Possitions"]
    assert at[NAMES[0]] == at[NAMES[1]], at


def t_invisible_thumbnails(w):
    s = base()
    ts(s)["ThumbnailOpacity"] = 0
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    w.click(NAMES[1])
    w.active(NAMES[1])


def t_long_page_menu(w):
    """A small window shows that the list of pages goes on."""
    w.start(new())
    s = Gui(w)
    u.SetWindowPos(s.h, None, 0, 0, 900, 1000, 0x16)
    assert not s.find("Scroll(Menu)")
    u.SetWindowPos(s.h, None, 0, 0, 900, 500, 0x16)
    assert s.find("Scroll(Menu)")


def t_record(w):
    w.start(new())
    s = Gui(w)
    s.page("Keyboard shortcuts")
    w.focus(s.h)
    path = '(Path(["p", "Hotkeys Settings", "SwitchToPreviousWindow_Hotkey"]))'
    for keys, stored in (
        (("f14",), "F14"),
        (("ctrl", "shift", "f13"), "^+F13"),
        (("alt", "f2"), "!F2"),
        (("alt",), "LAlt"),
        (("lctrl",), "LCtrl"),
        (("a",), "a"),
    ):
        s.click("Record" + path)
        assert s.has('Main("Press')
        assert fg() == s.h
        for k in keys:
            key(k, True)
            time.sleep(0.02)
        for k in reversed(keys):
            key(k, False)
            time.sleep(0.02)
        time.sleep(0.05)
        assert not s.has('Main("Press') and fg() == s.h, keys
        s.apply()
        until(
            lambda: (
                w.profile()["Hotkeys Settings"]["SwitchToPreviousWindow_Hotkey"]
                == stored
            ),
            lambda: (
                f"{keys}: {w.profile()['Hotkeys Settings']['SwitchToPreviousWindow_Hotkey']}"
            ),
        )
        w.focus(s.h)
    # keys without a code of their own (Fn), and Shift as some programs send it
    s.click("Record" + path)
    u.keybd_event(0xFF, 0x55, 0, 0)
    u.keybd_event(0xFF, 0x55, 2, 0)
    u.keybd_event(0x10, 0, 0, 0)
    key("f14", True)
    key("f14", False)
    u.keybd_event(0x10, 0, 2, 0)
    time.sleep(0.05)
    s.apply()
    until(
        lambda: (
            w.profile()["Hotkeys Settings"]["SwitchToPreviousWindow_Hotkey"] == "+F14"
        ),
        "other keys are passed over",
    )
    w.focus(s.h)
    s.click("Record" + path)
    u.SendMessageW(s.h, 0x207, 0, 0)
    s.apply()
    until(
        lambda: (
            w.profile()["Hotkeys Settings"]["SwitchToPreviousWindow_Hotkey"]
            == "MButton"
        ),
        "middle button",
    )
    s.click("Clear" + path)
    s.apply()
    until(
        lambda: w.profile()["Hotkeys Settings"]["SwitchToPreviousWindow_Hotkey"] == "",
        "cleared",
    )


def t_groups(w):
    w.start(new())
    s = Gui(w)
    s.page("Character groups")
    s.click("NewGroup(false)")
    s.type("", "Main")
    assert s.has("There is already one")
    s.type('Edit(Group("New group")', "Scouts")
    s.type('Edit(Path(["p", "Hotkey Groups", "Scouts", "ForwardsHotkey"])', "F18")
    s.pick('Add(Group("Scouts"))', NAMES[3])
    s.pick('Add(Group("Scouts"))', NAMES[1])
    s.pick('Add(Group("Scouts"))', "Other name, spelled as in EVE\u2026")
    s.type("", "Finn Tarrow")
    s.click('Move(Group("Scouts"), 1, -1)')
    s.pick('Add(Group("Scouts"))', "Other name, spelled as in EVE\u2026")
    s.type("", "")
    s.apply()
    p = until(lambda: w.profile()["Hotkey Groups"].get("Scouts"), "saved")
    assert (p["Characters"], p["ForwardsHotkey"]) == (
        [NAMES[1], NAMES[3], "Finn Tarrow"],
        "F18",
    ), p
    w.focus(w.clients[NAMES[0]])
    w.tap("f18")
    w.active(NAMES[1])
    w.tap("f18")
    w.active(NAMES[3])
    w.focus(s.h)
    s.click('Remove(Group("Scouts"), 0)')
    s.pick("PickGroup(false)", "Main")
    s.click("DeleteGroup(false)")
    s.apply()
    until(lambda: list(w.profile()["Hotkey Groups"]) == ["Scouts"], "deleted")
    assert w.profile()["Hotkey Groups"]["Scouts"]["Characters"] == [
        NAMES[3],
        "Finn Tarrow",
    ]


def t_names_in_other_case(w):
    """Names typed by hand count everywhere, also when upper and lower case differ from EVE."""
    low = [n.lower() for n in NAMES]
    s = new(
        Client_Settings=dict(MinimizeInactiveClients=1, Dont_Minimize_Clients=[low[2]]),
        Thumbnail_Visibility={low[3]: 1},
    )
    p = s["_Profiles"]["T"]
    p["Hotkeys"] = [{low[0]: "F17"}]
    p["Hotkey Groups"]["Main"].update(Characters=low[1:3], ForwardsHotkey="F18")
    w.start(s)
    assert not visible(w.thumbs()[NAMES[3]]), "hidden"
    w.focus(w.clients[NAMES[3]])
    w.tap("f17")
    w.active(NAMES[0])
    w.tap("f18")
    w.active(NAMES[1])
    until(lambda: u.IsIconic(w.clients[NAMES[0]]), "minimized")
    w.tap("f18")
    w.active(NAMES[2])
    w.tap("f17")
    w.active(NAMES[0])
    time.sleep(0.5)
    assert not u.IsIconic(w.clients[NAMES[2]]), "never minimized"


def t_character_tables(w):
    w.start(new())
    s = Gui(w)
    s.page("Character shortcuts")
    s.type("Edit(Cell(Keys, 1, 1)", "F13")
    assert s.has("Also used for: " + NAMES[1]) and s.has("Also used for: " + NAMES[0])
    s.type("Edit(Cell(Keys, 1, 1)", "F17")
    assert not s.has("Also used")
    s.page("Character colors")
    s.click('Toggle(Path(["p", "Custom Colors", "cColorActive"]))')
    s.pick("Add(Colors)", NAMES[0])
    s.type("Edit(Cell(Colors, 1, 1)", "00ff00")
    s.page("Labels")
    s.pick("Add(Labels)", NAMES[2])
    s.type("Edit(Cell(Labels, 0, 1)", "Boss")
    s.page("Visibility")
    s.pick("Add(Hidden)", NAMES[3])
    s.apply()
    w.focus(w.clients[NAMES[1]])
    w.tap("f17")
    until(lambda: not visible(w.thumbs()[NAMES[3]]), "hidden")
    w.focus(w.clients[NAMES[0]])
    until(lambda: edge(w, NAMES[0]) == "00FF00", "own border color")
    p = w.profile()
    assert (
        p["Hotkeys"][1] == {NAMES[1]: "F17"}
        and p["Thumbnails Visuals"]["CustomThumbnailNames"]
        == dict(Characters=NAMES[2], Names="Boss")
        and p["Thumbnail Visibility"] == {NAMES[3]: 1}
    ), p
    assert ink(w, NAMES[2], "FFFFFF", 0) and columns(
        ink(w, NAMES[2], "FFFFFF", 0)
    ) != columns(ink(w, NAMES[0], "FFFFFF", 0)), "own label"


def t_profiles(w):
    w.start(new())
    s = Gui(w)
    s.page("Profile management")
    s.pick("NewProfile", "Copy of this profile")
    s.type("", "Mining")
    s.type('Edit(Path(["p", "ActivationHotkey"])', "F21")
    s.page("Shared sections")
    s.click('Toggle(Share(false, "Thumbnail Settings"))')
    s.page("Appearance")
    assert s.has("Shared with the profile Default")
    s.type("Edit(Search", "opacity", 0)
    assert s.has("Shared with the profile Default"), "also in the search"
    s.type("", "", 0x1B)
    s.apply()
    until(lambda: w.saved()["global_Settings"]["LastUsedProfile"] == "Mining", "active")
    s.pick("PickProfile", "T")
    s.page("Profile management")
    s.type('Edit(Path(["p", "ActivationHotkey"])', "F22")
    s.apply()
    w.focus(w.clients[NAMES[0]])
    w.tap("f21")
    until(
        lambda: w.saved()["global_Settings"]["LastUsedProfile"] == "Mining",
        "by shortcut",
    )
    assert s.has('List("Mining")')
    w.focus(w.clients[NAMES[0]])
    w.tap("f22")
    until(lambda: w.saved()["global_Settings"]["LastUsedProfile"] == "T", "by shortcut")
    w.focus(s.h)
    s.pick("PickProfile", "Mining")
    s.click("DeleteProfile")
    assert s.has('List("Default")')
    s.apply()
    until(lambda: "Mining" not in w.saved()["_Profiles"], "deleted")


def t_without_a_name(w):
    """Older versions could make a profile and a group without a name: they can be chosen and get
    one."""
    s = new()
    s["_Profiles"][""] = json.loads(json.dumps(s["_Profiles"]["T"]))
    s["_Profiles"][""]["Hotkey Groups"][""] = dict(
        s["_Profiles"]["T"]["Hotkey Groups"]["Main"]
    )
    w.start(s)
    s = Gui(w)
    s.pick("PickProfile", "(no name)")
    assert s.has('List("(no name)")')
    s.page("Character groups")
    s.pick("PickGroup(false)", "Main")
    s.pick("PickGroup(false)", "(no name)")
    assert s.has('List("(no name)")')
    s.page("Profile management")
    s.type("Edit(Profile", "Named")
    s.apply()
    until(
        lambda: "Named" in w.saved()["_Profiles"] and "" not in w.saved()["_Profiles"],
        "renamed",
    )
    assert "" in w.saved()["_Profiles"]["Named"]["Hotkey Groups"]


def t_profile_behind_a_dialog(w):
    """The profile changes by shortcut while a color is being chosen: the color is not for the other
    profile."""
    s = new()
    s["_Profiles"]["Other"] = json.loads(json.dumps(s["_Profiles"]["T"]))
    s["_Profiles"]["Other"]["ActivationHotkey"] = "F21"
    w.start(s)
    s = Gui(w)
    pick = 'Pick(Path(["p", "Thumbnail Settings", "ClientHighligtColor"])'
    dialog = lambda: next((h for h in wins("#32770", w.app.pid) if visible(h)), None)
    ok = lambda: (
        time.sleep(0.4),
        u.PostMessageW(dialog(), 0x111, 1, 0),
        until(lambda: not dialog(), "dialog closed"),
        time.sleep(0.2),
    )
    s.click(pick, False)
    until(dialog, "dialog")
    w.focus(w.clients[NAMES[0]])
    w.tap("f21")
    until(
        lambda: w.saved()["global_Settings"]["LastUsedProfile"] == "Other",
        "other profile",
    )
    ok()
    assert s.has("The profile has changed") and not s.find("Apply")
    s.click(pick, False)
    until(dialog, "dialog")
    ok()
    assert not s.has("The profile has changed") and s.find("Apply"), "used"
    s.click("Discard")


def t_search_and_keyboard(w):
    w.start(new())
    s = Gui(w)
    w.focus(s.h)
    s.type("Edit(Search", "snap dist", 0)
    assert (
        s.has('Heading("Thumbnails: Layout")')
        and s.find('Edit(Path(["g", "ThumbnailSnap_Distance"])')
        and not s.has('Heading("Switching')
    )
    s.type("", "zzz", 0)
    assert s.has("Nothing found")
    s.type("", "smartbomb", 0x1B)
    assert s.has('Title("Appearance")'), "Esc ends the search"
    for text, page in (
        ("undocked", "Monitoring & alerts: Event alerts"),
        ("Conduit jump", "Monitoring & alerts: Event alerts"),
        ("reset sizes", "Thumbnails: Layout"),
        ("resize all", "Thumbnails: Mouse actions"),
        ("Close all EVE", "Application: Tray menu"),
        ("under the mouse", "Thumbnails: Client list and alert history"),
        ("minimize all of", "Switching: Character groups"),
    ):
        s.type("Edit(Search", text, 0)
        assert s.has(f'Heading("{page}")'), text
    s.type("", "", 0x1B)
    s.click("Page(0)")
    e = None
    for k, n in ((0x09, 60),):
        for _ in range(n):
            u.PostMessageW(s.field() or s.h, 0x100, k, 1)
            time.sleep(0.01)
    time.sleep(0.2)
    assert w.app.poll() is None and not s.find("Apply"), "Tab changes nothing"


def filled(s, more):
    for k, v in more.items():
        if isinstance(v, dict):
            filled(s.setdefault(k, {}), v)
        else:
            s.setdefault(k, v)
    return s


def t_every_page(w):
    s = new()
    more = json.load(open(os.path.join(ROOT, "src", "extra.json"), encoding="utf-8"))
    filled(s, more)
    filled(s["_Profiles"]["T"], more["_Profiles"]["Default"])
    w.start(s)
    s = Gui(w)
    pages = [i[6][5:-1] for i in s.items() if i[5].startswith("MenuPage")]
    assert len(pages) == 33, len(pages)
    for p in pages:
        s.click(p)
        acts = {i[6] for i in s.items() if "Toggle(" in i[6]}
        for a in sorted(acts):
            s.click(a[5:-1])
            s.click(a[5:-1])
        if s.find("Discard") and any("Share(" in a for a in acts):
            s.click("Discard")  # these can end in another order
        assert not s.find("Apply"), f"{p}: on and off again is no change"
    s.click("Test")
    t = until(
        lambda: next(
            iter(
                h for h in wins("LpsThumb", w.app.pid) if title(h) == "Test thumbnail"
            ),
            None,
        ),
        "test thumbnail",
    )
    assert visible(t)
    s.page("Appearance")
    s.click("Slide(")
    s.click("Test")
    until(lambda: "Test thumbnail" not in w.thumbs(), "closed")
    s.click("Discard")
    u.SetWindowPos(s.h, None, 0, 0, 500, 300, 6)
    time.sleep(0.1)
    assert rect(s.h)[2] >= 780
    u.ShowWindow(s.h, 6)
    time.sleep(0.1)
    u.ShowWindow(s.h, 9)
    assert s.has("Title(")


# ---------------------------------------------------------------- thumbnails and switching


def t_quick_group(w):
    w.start(
        new(
            Hotkeys_Settings=dict(
                QuickGroupHotkey="F17",
                QuickGroupColor="00ffff",
                dynamicGroupsColor="ff00ff",
            )
        )
    )
    w.focus(w.clients[NAMES[3]])
    shift_click(w, NAMES[2], True)
    shift_click(w, NAMES[0], True)
    until(lambda: edge(w, NAMES[2]) == "00FFFF", "colored")
    assert fg() == w.clients[NAMES[3]]
    for n in (2, 0, 2):
        w.tap("f17")
        w.active(NAMES[n])
    w.focus(w.clients[NAMES[3]])
    w.tap("ctrl", "f13")
    w.active(NAMES[1])
    w.tap("ctrl", "f13")
    stays(lambda: fg() == w.clients[NAMES[1]], "members are skipped in other groups")
    shift_click(w, NAMES[2], True)
    shift_click(w, NAMES[0], True)
    shift_click(w, NAMES[2])
    until(lambda: edge(w, NAMES[2]) == "FF00FF", "excluded")
    w.tap("ctrl", "f13")
    w.active(NAMES[0])
    w.tap("ctrl", "f13")
    w.active(NAMES[1])
    w.tap("f15")
    w.active(NAMES[2])
    time.sleep(0.5)
    h = w.clients.pop(NAMES[2])
    w.focus(w.clients[NAMES[0]])
    rename(h, "EVE")
    rename(h, "EVE - " + NAMES[2])
    w.clients[NAMES[2]] = h
    until(lambda: edge(w, NAMES[2]) == "FF00FF", "still excluded after a logout")
    rename(h, "EVE - Finn Tarrow")
    w.clients["Finn Tarrow"] = w.clients.pop(NAMES[2])
    until(
        lambda: "Finn Tarrow" in w.thumbs() and edge(w, "Finn Tarrow") != "FF00FF",
        "another character is not",
    )


def t_quick_group_keeps_places(w):
    """After the Quick Group a group goes on from the client before it, also from a clicked one, but
    not after a click on another client."""
    w.start(
        new(Hotkeys_Settings=dict(QuickGroupHotkey="F17", QuickGroupResetsPosition=0))
    )
    w.focus(w.clients[NAMES[0]])
    shift_click(w, NAMES[3], True)
    w.tap("ctrl", "f13")
    w.active(NAMES[1])
    w.tap("f17")
    w.active(NAMES[3])
    w.tap("ctrl", "f13")
    w.active(NAMES[2])
    w.tap("ctrl", "f14")
    w.active(NAMES[1])
    w.tap("f17")
    w.active(NAMES[3])
    w.click(NAMES[2])
    w.active(NAMES[2])
    w.tap("ctrl", "f13")
    w.active(NAMES[0])
    w.click(NAMES[2])
    w.active(NAMES[2])
    w.tap("f17")
    w.active(NAMES[3])
    w.tap("ctrl", "f13")
    w.active(NAMES[0])


def t_more_switching(w):
    s = new(
        Hotkeys_Settings=dict(
            SwitchToPreviousWindow_Hotkey="F17",
            CycleEveryLoggedIn_Hotkey="F18",
            Login_Screen_Cycle_Hotkey="F19",
            Close_Active_EVE_Win_Hotkey="F21",
        )
    )
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["FirstCharHotkey"] = "F22"
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    w.tap("f15")
    w.active(NAMES[2])
    w.tap("f17")
    w.active(NAMES[0])
    w.tap("f17")
    w.active(NAMES[2])
    w.tap("f22")
    w.active(NAMES[0])
    seen = set()
    for _ in NAMES:
        w.tap("f18")
        time.sleep(0.25)
        seen.add(fg())
    assert seen == set(w.clients.values())
    w.focus(w.clients[NAMES[0]])
    n = len(w.keys(w.clients[NAMES[0]]))
    w.tap("f19")
    assert len(w.keys(w.clients[NAMES[0]])) == n + 2, "free without a login screen"
    a, b = w.client("EVE"), None
    until(lambda: "" in w.thumbs(), "login")
    w.clients.pop("EVE")
    w.focus(w.clients[NAMES[0]])
    w.tap("f19")
    until(lambda: fg() == a, "login screen")
    time.sleep(0.5)  # the program checks for a moment that its last switch holds
    w.focus(w.clients[NAMES[1]])
    w.tap("f20")
    time.sleep(0.1)
    w.tap("f21")
    until(
        lambda: not u.IsWindow(w.clients[NAMES[1]]),
        "closed, also while switching is suspended",
    )
    w.clients.pop(NAMES[1])
    u.PostMessageW(a, 0x10, 0, 0)


def t_shortest_time(w):
    w.start(new(Hotkeys_Settings=dict(GroupsHoldDelay=600)))
    w.focus(w.clients[NAMES[0]])
    w.tap("ctrl", "f13", up=False)
    w.active(NAMES[1])
    for _ in range(6):
        key("f13", True)
        time.sleep(0.04)
    assert fg() == w.clients[NAMES[1]], "a held key waits"
    time.sleep(0.4)
    key("f13", True)
    w.active(NAMES[2])
    w.release("ctrl", "f13")
    for n in (0, 1, 2):
        w.tap("ctrl", "f13")
        w.active(NAMES[n])
    w.stop()
    w.start(new(Hotkeys_Settings=dict(HideThumbnailsHotkey="F18")))
    w.focus(w.clients[NAMES[0]])
    t = w.thumbs()[NAMES[1]]
    for _ in range(4):
        key("f18", True)
        time.sleep(0.04)
    key("f18", False)
    until(lambda: not visible(t), "a held switch counts once")


def t_other_keys_held(w):
    w.start(new(Hotkeys_Settings=dict(AutoWildcardWindowHotkeys=1)))
    w.focus(w.clients[NAMES[0]])
    w.tap("shift", "f14")
    w.active(NAMES[1])
    w.stop()
    w.start(new())
    w.focus(w.clients[NAMES[0]])
    w.tap("shift", "f14")
    stays(lambda: fg() == w.clients[NAMES[0]], "off")


def t_switches_by_hotkey(w):
    w.start(
        new(
            Hotkeys_Settings=dict(
                Suspend_All_Hotkeys_Hotkey="F17",
                HideThumbnailsHotkey="F18",
                ClickThroughHotkey="F19",
                ToggleLivePreviewsHotkey="F21",
            )
        )
    )
    w.focus(w.clients[NAMES[0]])
    T = lambda: w.thumbs()[NAMES[1]]
    w.tap("f18")
    until(lambda: not visible(T()), "hidden")
    w.tap("f18")
    until(lambda: visible(T()), "shown")
    w.tap("f21")
    until(lambda: not visible(T()), "paused")
    w.tap("f21")
    until(lambda: visible(T()), "on")
    w.tap("f19")
    until(lambda: u.GetWindowLongW(T(), -20) & 0x20, "click-through")
    w.tap("f19")
    until(lambda: not u.GetWindowLongW(T(), -20) & 0x20, "normal")
    w.tap("f17")
    time.sleep(0.1)
    w.tap("f14")
    w.tap("f18")
    stays(lambda: fg() == w.clients[NAMES[0]] and visible(T()), "all suspended")
    w.tap("f17")
    time.sleep(0.1)
    w.tap("f14")
    w.active(NAMES[1])


def t_smooth_wheel(w):
    """A smooth wheel or a touchpad sends a notch in small parts: one switch for each notch, and the
    game gets nothing of it."""
    s = base()
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"].update(
        Characters=NAMES, ForwardsHotkey="^WheelDown", BackwardsHotkey="^WheelUp"
    )
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    key("lctrl", True)
    try:
        for parts, n in (
            ((-120,), 1),
            ((-15,) * 8, 2),
            ((-15,) * 8, 3),
            ((60, 60), 2),
            ((120,), 1),
        ):
            for p in parts:
                u.mouse_event(0x800, 0, 0, C.c_uint32(p), 0)
                time.sleep(0.01)
            w.active(NAMES[n])
            time.sleep(0.35)
            assert fg() == w.clients[NAMES[n]], f"{parts} is one notch"
    finally:
        key("lctrl", False)


def t_slow_scrolling(w):
    """A touchpad sends a notch in very small parts: together they scroll as far as the notch."""
    w.start(new())
    s = Gui(w)
    u.SetWindowPos(s.h, None, 0, 0, 1000, 600, 0x14)
    s.page("Appearance")
    act = next(
        i[6]
        for i in s.items()
        if i[4] == "Page" and i[6] != "None" and 300 < int(i[1]) < 450
    )
    y = lambda: int(next(i[1] for i in s.items() if i[6] == act))
    roll = lambda by: u.SendMessageW(
        s.h, 0x20A, (by & 0xFFFF) << 16, s.at(400, 300, True)
    )
    start = y()
    roll(-120)
    far = start - y()
    assert far > 60, far
    roll(120)
    assert y() == start
    for by, n, goal in ((-1, 120, far), (1, 120, 0), (-40, 3, far)):
        [roll(by) for _ in range(n)]
        assert start - y() == goal, f"{n} times {by}: {start - y()}, not {goal}"


def on_page(s, act, part=0.5):
    """Point of an item on the screen, at a part of its width."""
    x, y, a, b = (int(v) for v in s.scroll_to(act)[:4])
    p = W.POINT(x + int(a * part), y + b // 2)
    u.ClientToScreen(W.HWND(s.h), C.byref(p))
    return p.x, p.y


def arrow(h, vk):
    u.SendMessageW(h, 0x100, vk, 1)
    time.sleep(0.03)


def t_slider_and_arrows(w):
    """A slider follows the mouse and the arrow keys. The small arrows and the arrow keys in a field
    change a number by one and stop at the end."""
    w.start(new())
    s = Gui(w)
    w.focus(s.h)
    opacity, size = (
        '(Path(["p", "Thumbnail Settings", "ThumbnailOpacity"])',
        '(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])',
    )
    now = lambda act: int(s.find("Edit" + act)[5][7:-2].rstrip("%"))
    at = lambda part: on_page(s, "Slide" + opacity, part)
    near = lambda goal: until(
        lambda: abs(now(opacity) - goal) <= 2, lambda: f"{goal}, {now(opacity)}", 1
    )
    move(*at(0.5))
    mouse(2)
    near(50)
    for part, goal in ((1.3, 100), (-0.5, 0), (0.3, 28)):
        move(*at(part))
        near(goal)
    mouse(4)
    n = now(opacity)
    move(*at(0.9))
    stays(lambda: now(opacity) == n, "let go", 0.1)
    for vk, goal in ((0x27, n + 1), (0x25, n), (0x25, n - 1)):
        arrow(s.h, vk)
        assert now(opacity) == goal, (vk, now(opacity))
    up, down = (i[6][5:-1] for i in s.items() if i[6].startswith("Some(Step" + size))
    s.type("Edit" + size, "99")
    for act, goal in ((up, 100), (up, 100), (down, 99), (down, 98)):
        s.click(act)
        assert now(size) == goal, (act, now(size))
    s.click("Edit" + size)
    [
        (u.PostMessageW(until(s.field, "input field"), 0x100, 0x26, 1), time.sleep(0.1))
        for _ in range(3)
    ]
    assert ctext(s.field()) == "100", ctext(s.field())
    u.PostMessageW(s.field(), 0x100, 0x1B, 1)
    until(lambda: not s.field(), "input ended")
    s.apply()
    until(
        lambda: (
            (t := ts(w.saved()))
            and (t["ThumbnailOpacity"], t["ClientHighligtBorderthickness"])
            == (n - 1, 100)
        ),
        lambda: str(ts(w.saved())),
    )


def t_scroll_bar_and_keys(w):
    """The bar at the side goes with the mouse to the end and back, the keys scroll too. Ctrl+F
    searches, Tab and Shift+Tab go to the next and the last field."""
    w.start(new())
    s = Gui(w)
    u.SetWindowPos(s.h, None, 0, 0, 1000, 600, 0x14)
    s.page("Appearance")
    w.focus(s.h)
    y = lambda: min(
        int(i[1]) for i in s.items() if i[4] == "Page" and "Scroll(" not in i[6]
    )
    start = y()
    a, b = on_page(s, "Scroll(Page)")
    bar = lambda: [int(v) for v in s.find("Scroll(Page)")[:4]]
    top, height = bar()[1], bar()[3]
    move(a, b)
    mouse(2)
    move(a, b + 40)
    time.sleep(0.05)
    assert abs(bar()[1] - top - 40) <= 2, "the bar stays under the mouse"
    move(a, b + 1000)
    time.sleep(0.05)
    end = y()
    assert end < start - 200 and bar()[1] + bar()[3] > 500, (start, end, bar())
    move(a, b)
    time.sleep(0.05)
    assert y() == start
    mouse(4)
    move(a, b + 60)
    assert y() == start, "let go"
    for vk, goal in (
        (0x23, lambda v: v == end),
        (0x24, lambda v: v == start),
        (0x28, lambda v: start - 100 < v < start - 20),
        (0x26, lambda v: v == start),
        (0x22, lambda v: end <= v < start - 200),
        (0x21, lambda v: v == start),
        (0x21, lambda v: v == start),
    ):
        arrow(s.h, vk)
        assert goal(y()), (vk, start, y(), end)
    key("lctrl", True)
    key("f", True)
    key("f", False)
    key("lctrl", False)
    until(s.field, "search field")
    s.type("", "smartbomb", 0)
    assert s.has('Title("Search")')
    s.type("", "x", 0x1B)
    assert s.has('Title("Appearance")')

    def tab(back):
        old = s.field()
        if back:
            key("shift", True)
        u.keybd_event(9, 0, 0, 0)
        u.keybd_event(9, 0, 2, 0)
        until(lambda: s.field() != old, "field left")
        time.sleep(0.1)
        if back:
            key("shift", False)

    text = lambda: s.field() and ctext(s.field())
    size = 'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])'
    s.type(size, "31", 0)
    tab(True)
    assert text() and text().upper().strip("#") == "E36A0D", text()
    tab(False)
    assert text() == "31", text()
    s.click("Discard")


def t_positions_at_once(w):
    """The buttons that save where thumbnails and clients are, and the one that brings thumbnails
    back."""
    s = new()
    s["_Profiles"]["T"]["Thumbnail Positions"][NAMES[1]]["x"] = 9000
    w.start(s)
    s = Gui(w)
    s.page("Layout")
    t = w.thumbs()
    u.SetWindowPos(t[NAMES[2]], None, 444, 333, 0, 0, 0x15)
    s.click("Do(SaveThumbs)")
    assert s.has("The thumbnail positions are saved.")
    until(
        lambda: (
            (p := w.profile()["Thumbnail Positions"][NAMES[2]])
            and (p["x"], p["y"]) == (444, 333)
        ),
        "saved",
    )
    s.click("Do(Recover)")
    assert s.has("Thumbnails brought back: 1.") and rect(t[NAMES[1]])[0] < 9000
    s.click("Do(Recover)")
    assert s.has("No thumbnail is outside the screens.")
    assert not s.find("Apply")
    s.page("Activation and placement")
    u.SetWindowPos(w.clients[NAMES[0]], None, 321, 234, 640, 400, 0x14)
    time.sleep(0.2)
    s.click("Do(SaveClients)")
    assert s.has("The client positions are saved.")
    until(
        lambda: (
            (p := w.profile()["Client Possitions"].get(NAMES[0]))
            and (p["x"], p["y"], p["width"], p["height"]) == (321, 234, 640, 400)
        ),
        "saved",
    )
    s.pick("PickProfile", "Default")
    s.click("Do(SaveClients)")
    assert s.has("Click Apply first")
    s.click("Discard")


def t_click_through_thumbnail_and_border(w):
    """With click-through every part of a thumbnail lets the click through to the game behind it."""
    s = new(
        Thumbnails_Behavior=dict(ClickThroughActive=1),
        Hotkeys_Settings=dict(ClickThroughHotkey="F19"),
    )
    p = s["_Profiles"]["T"]
    p["Thumbnail Settings"].update(
        ShowClientHighlightBorder=1, ClientHighligtBorderthickness=30
    )
    a = w.clients[NAMES[0]]
    x, y, *_ = rect(a)
    p["Thumbnail Positions"][NAMES[0]].update(x=x + 100, y=y + 100)
    w.start(s)
    w.focus(a)
    time.sleep(0.3)
    x, y, width, height = rect(w.thumbs()[NAMES[0]])
    clicks = lambda: open(e2e.h_log[a]).read().count("mouse")
    for at in (
        (x + width // 2, y + height // 2),
        (x + 10, y + height // 2),
        (x + width // 2, y + height - 10),
    ):
        n = clicks()
        move(*at)
        mouse(2)
        mouse(4)
        until(
            lambda: clicks() == n + 1,
            f"click at {at[0] - x}, {at[1] - y} in the game",
            1,
        )
    w.tap("f19")
    w.focus(w.clients[NAMES[1]])
    time.sleep(0.3)
    n = clicks()
    move(x + 10, y + height // 2)
    mouse(2)
    mouse(4)
    w.active(NAMES[0])
    assert clicks() == n, "the frame belongs to the thumbnail again"
    w.tap("f19")
    time.sleep(0.3)
    n = clicks()
    mouse(2)
    mouse(4)
    until(lambda: clicks() == n + 1, "click through the frame again", 1)


def at_point(x, y):
    return u.GetAncestor(u.WindowFromPoint(W.POINT(int(x), int(y))), 2)


def middle(h):
    x, y, a, b = rect(h)
    return x + a // 2, y + b // 2


def t_saved_position_in_the_background(w):
    """A client that gets its saved place, also a maximized one, does not come in front of the one
    in use."""
    a, b = w.clients[NAMES[0]], w.clients[NAMES[1]]
    x, y, *_ = rect(a)
    for big in (1, 0):
        s = new()
        p = s["_Profiles"]["T"]
        p["Client Settings"]["TrackClientPossitions"] = 1
        p["Client Possitions"] = {
            NAMES[1]: dict(x=x + 20, y=y + 30, width=700, height=400, IsMaximized=big)
        }
        p["ActivationHotkey"] = "F21"
        s["_Profiles"]["Other"] = json.loads(json.dumps(p))
        s["_Profiles"]["Other"]["ActivationHotkey"] = "F22"
        rename(b, "EVE")
        u.ShowWindow(b, 9)
        w.start(s, wait=False)
        until(
            lambda: w.app and w.main() and len(wins("LpsThumb", w.app.pid)) == 4,
            "thumbnails",
            5,
        )
        w.focus(a)
        same = lambda what: (
            until(lambda: bool(u.IsZoomed(b)) == bool(big), "saved size"),
            stays(
                lambda: fg() == a and at_point(*middle(a)) == a,
                f"{what}, maximized {big}: the client in use stays in front",
                0.5,
            ),
        )
        rename(b, "EVE - " + NAMES[1])
        same("login")
        w.tap("f22")
        same("profile")
        w.menu("Reload")
        time.sleep(0.6)
        assert fg() != b and at_point(*middle(a)) == a
        w.stop()


def t_minimized_client_keeps_its_picture(w):
    """A thumbnail that is made again shows a minimized client as before."""
    s = new()
    ts(s).update(ThumbnailOpacity=100, ShowThumbnailTextOverlay=0)
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    h = w.clients[NAMES[1]]
    x, y, a, b = rect(w.thumbs()[NAMES[1]])
    look = lambda: [
        color_at(x + a * i // 8, y + b * k // 8)
        for i, k in ((1, 1), (4, 1), (7, 1), (1, 4), (1, 7), (7, 7))
    ]
    until(
        lambda: set(look()) == {"2D1B33"},
        lambda: f"the picture of the client, not {look()}",
    )
    u.ShowWindow(h, 6)
    same = lambda what: stays(lambda: set(look()) == {"2D1B33"}, what, 0.4)
    time.sleep(0.3)
    same("minimized")
    w.menu("Reload")
    time.sleep(0.4)
    same("after Reload")
    w.focus(h)
    time.sleep(0.3)
    same("back")


def t_not_in_screenshots(w):
    """Thumbnails that are left out of screenshots show what is behind them there."""
    s = new(
        Thumbnails_Behavior=dict(ExcludeThumbnailsFromCapture=1),
        Hotkeys_Settings=dict(HideThumbnailsHotkey="F18"),
    )
    s["_Profiles"]["T"]["Thumbnail Settings"].update(
        ThumbnailOpacity=100, ClientHighligtBorderthickness=20
    )
    a = w.clients[NAMES[0]]
    x, y, *_ = rect(a)
    s["_Profiles"]["T"]["Thumbnail Positions"][NAMES[1]].update(x=x + 60, y=y + 60)
    w.start(s)
    w.focus(a)
    points = [(x + 65, y + 135), (x + 190, y + 135), (x + 190, y + 75)]
    look = lambda: {color_at(*p) for p in points}
    assert at_point(*points[1]) == w.thumbs()[NAMES[1]]
    gone = lambda what: stays(lambda: look() == {"1B2A41"}, what, 0.3)
    gone("start")
    w.tap("f18")
    time.sleep(0.2)
    w.tap("f18")
    gone("hidden and shown")
    w.tap("f14")
    w.active(NAMES[1])
    time.sleep(0.3)
    w.focus(a)
    gone("after a switch")
    w.menu("Reload")
    time.sleep(0.4)
    w.focus(a)
    gone("after Reload")
    assert at_point(*points[1]) == w.thumbs()[NAMES[1]]


def t_warning_in_front(w):
    """The message that the settings cannot be saved is not hidden behind the game."""
    w.start(new())
    a = w.clients[NAMES[0]]
    u.ShowWindow(a, 3)
    w.focus(a)
    k32 = C.WinDLL("kernel32")
    k32.CreateFileW.restype = W.HANDLE
    f = W.HANDLE(k32.CreateFileW(w.json, 0x80000000, 0, None, 3, 0, None))
    w.menu("Save Thumbnail Positions")
    w.focus(a)
    for _ in range(45):
        w.tap("f24")
        time.sleep(0.07)
    b = until(
        lambda: next((h for h in wins("#32770", w.app.pid) if visible(h)), None),
        "message",
        3,
    )
    assert fg() == a and at_point(*middle(b)) == b
    k32.CloseHandle(f)
    w.answer(2)


def box(w):
    return next((h for h in wins("#32770", w.app.pid) if visible(h)), None)


def t_exit_question_in_front(w):
    """The question about changes that are not applied yet is in front of the game, and there is
    only one."""
    s = new(Hotkeys_Settings=dict(Exit_Program_Hotkey="F23"))
    w.start(s)
    s = Gui(w)
    s.type(
        'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])', "9"
    )
    a = w.clients[NAMES[0]]
    u.ShowWindow(a, 3)
    w.focus(a)
    w.tap("f23")
    b = until(lambda: box(w), "question")
    time.sleep(0.3)
    assert at_point(*middle(b)) == b, title(at_point(*middle(b)))
    w.focus(a)
    w.tap("f23")
    time.sleep(0.4)
    assert len([h for h in wins("#32770", w.app.pid) if visible(h)]) == 1
    w.answer(2)
    time.sleep(0.2)
    assert w.app.poll() is None and not box(w)
    u.ShowWindow(s.h, 6)
    w.focus(a)
    w.menu("Exit")
    b = until(lambda: box(w), "question")
    time.sleep(0.3)
    assert at_point(*middle(b)) == b, "also while the settings window is minimized"
    w.answer(7)
    assert w.app.wait(3) == 0


def t_slow_disk(w):
    """The program goes on while Windows still writes the settings, saves what is changed meanwhile,
    and waits for it at the end."""
    k = C.WinDLL("kernel32", use_last_error=True)
    k.CreateFileW.restype = k.CreateEventW.restype = W.HANDLE
    k.DeviceIoControl.argtypes = [
        W.HANDLE,
        W.DWORD,
        C.c_void_p,
        W.DWORD,
        C.c_void_p,
        W.DWORD,
        C.c_void_p,
        C.c_void_p,
    ]
    k.CloseHandle.argtypes = [W.HANDLE]
    over = []

    def busy():
        """Whoever opens the file waits until this handle is closed: it has an oplock."""
        f = os.path.join(w.dir, "EVE-X-Preview.json.tmp")
        open(f, "w").close()
        h = k.CreateFileW(f, 0x80000000, 7, None, 3, 0x40000000, None)
        over.append((C.c_size_t * 4)(0, 0, 0, k.CreateEventW(None, 1, 0, None)))
        assert (
            not k.DeviceIoControl(h, 0x90008, None, 0, None, 0, None, over[-1])
            and C.get_last_error() == 997
        ), f"oplock, {C.get_last_error()}"
        return h

    keys = "AutoSaveThumbnailPositions", "LockThumbnailPositions"
    menu = "Auto Save Thumbnail Positions", "Lock Thumbnail Positions"
    w.start(
        new(
            Thumbnails_Behavior=dict.fromkeys(keys, 0),
            Tray_Menu_Settings=dict(TrayMenuShortcuts=dict.fromkeys(menu, 1)),
        )
    )
    saved = lambda: [int(w.profile()["Thumbnails Behavior"][n]) for n in keys]
    h = busy()
    w.menu(menu[0])
    time.sleep(0.5)
    w.focus(w.clients[NAMES[0]])
    t = time.perf_counter()
    w.click(NAMES[1])
    w.active(NAMES[1], 1)
    w.menu(menu[1])
    assert time.perf_counter() - t < 2.5, "the program waits for the disk"
    time.sleep(0.6)
    assert saved() == [0, 0], "nothing is written yet"
    k.CloseHandle(h)
    until(lambda: saved() == [1, 1], lambda: f"both saved, {saved()}")
    time.sleep(0.5)
    h = busy()
    w.menu(menu[1])
    time.sleep(0.4)
    u.PostMessageW(w.main(), 0x10, 0, 0)
    time.sleep(0.6)
    assert w.app.poll() is None, "it waits"
    k.CloseHandle(h)
    assert w.app.wait(3) == 0 and saved() == [1, 0], saved()


def t_reload_while_not_saved(w):
    """Reload does not go back to the old file when the last changes could not be saved yet."""
    w.start(looks())
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[1])
    e2e.drag(w, c, (c[0] + 100, c[1] + 200))
    r = rect(w.thumbs()[NAMES[1]])
    k32 = C.WinDLL("kernel32")
    k32.CreateFileW.restype = W.HANDLE
    f = W.HANDLE(k32.CreateFileW(w.json, 0x80000000, 1, None, 3, 0, None))
    w.menu("Save Thumbnail Positions")
    w.menu("Reload")
    assert "could not be saved" in w.answer(2)
    until(
        lambda: NAMES[1] in w.thumbs() and rect(w.thumbs()[NAMES[1]]) == r,
        "the new place",
    )
    k32.CloseHandle(f)
    until(
        lambda: w.profile()["Thumbnail Positions"][NAMES[1]]["y"] == r[1],
        "saved later",
        5,
    )


def t_save_fails_at_exit(w):
    """Settings that cannot be saved at the end are not lost without a word."""
    w.start(new())
    w.focus(w.clients[NAMES[0]])
    k32 = C.WinDLL("kernel32")
    k32.CreateFileW.restype = W.HANDLE
    f = W.HANDLE(k32.CreateFileW(w.json, 0x80000000, 0, None, 3, 0, None))
    w.menu("Save Thumbnail Positions")
    w.menu("Exit")
    assert "could not be saved" in w.answer(2)
    k32.CloseHandle(f)
    assert w.app.wait(3) == 0


def t_suspended_by_the_other_switch(w):
    w.start(new(Hotkeys_Settings=dict(Suspend_All_Hotkeys_Hotkey="F17")))
    w.focus(w.clients[NAMES[0]])
    tips = lambda: [ctext(h) for h in wins("tooltips_class32", w.app.pid) if visible(h)]
    for k, said in (
        ("f20", "Hotkeys disabled"),
        ("f17", "Hotkeys disabled"),
        ("f17", 'Still disabled by "Suspend Hotkeys"'),
        ("f20", "Hotkeys enabled"),
    ):
        w.tap(k)
        until(lambda: tips() == [said], lambda: f"{said}, not {tips()}")
        time.sleep(0.05)


def t_logs_are_off(w):
    s = new(Game_Logs_Monitoring=dict(gameLogsMonitoringEnabled=0))
    w.start(s)
    s = Gui(w)
    for p in ("DPS", "Event alerts", "Alert behavior"):
        s.page(p)
        assert s.has("The game logs are not read"), p
    s.page("Log sources")
    s.click('Toggle(Path(["p", "Game Logs Monitoring", "gameLogsMonitoringEnabled"]))')
    s.page("DPS")
    assert not s.has("The game logs are not read")
    s.click("Discard")


def t_press_after_a_client_closed(w):
    """A shortcut right after a client was closed goes on to the next one."""
    s = new(Hotkeys_Settings=dict(SwitchToPreviousWindow_Hotkey="F17"))
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["Characters"] = NAMES
    w.start(s)
    for n in (2, 0, 1):
        w.focus(w.clients[NAMES[n]])

    def closed(n):
        h = w.clients.pop(n)
        u.PostMessageW(h, 0x10, 0, 0)
        until(lambda: not u.IsWindow(h), "closed")

    closed(NAMES[1])
    w.focus(w.clients[NAMES[0]])
    w.tap("ctrl", "f13")
    w.active(NAMES[2], 0.4)
    time.sleep(0.8)
    w.focus(w.clients[NAMES[0]])
    w.focus(w.clients[NAMES[3]])
    closed(NAMES[0])
    w.tap("f17")
    w.active(NAMES[2], 0.4)


def t_minimize_right_after_a_switch(w):
    w.start(new())
    w.focus(w.clients[NAMES[0]])
    h = w.clients[NAMES[1]]
    w.click(NAMES[1])
    w.active(NAMES[1])
    key("lctrl", True)
    mouse(2)
    mouse(4)
    key("lctrl", False)
    until(lambda: u.IsIconic(h), "minimized")
    stays(lambda: u.IsIconic(h), "and stays so", 0.8)


def t_two_minimized_windows_of_one_character(w):
    """Also when the clients are minimized the window used last counts."""
    s = base(MinimizeInactiveClients=1)
    w.start(s)
    a = w.clients[NAMES[0]]
    b = w.client("EVE - " + NAMES[0])
    until(lambda: len(wins("LpsThumb", w.app.pid)) == 5, "five thumbnails")
    time.sleep(0.3)
    for h in (b, a, b, a):
        w.focus(h)
        time.sleep(0.4)
        w.tap("f14")
        w.active(NAMES[1])
        until(lambda: u.IsIconic(h), "minimized")
        time.sleep(0.3)
        w.tap("f13")
        until(
            lambda: fg() == h,
            f"the window used last ({'first' if h == a else 'second'})",
        )
        time.sleep(0.4)


def t_maximized_and_minimized(w):
    """A maximized client that the program minimized comes back maximized."""
    s = base(MinimizeInactiveClients=1)
    w.start(s)
    a = w.clients[NAMES[0]]
    w.focus(a)
    u.ShowWindow(a, 3)
    time.sleep(0.3)
    w.click(NAMES[1])
    until(lambda: u.IsIconic(a), "minimized")
    w.click(NAMES[0])
    w.active(NAMES[0])
    time.sleep(0.3)
    assert u.IsZoomed(a)


def t_mouse_actions(w):
    w.start(
        new(
            Thumbnails_Interactions=dict(
                ActivateThumbnail=gesture(lmb=1, ctrl=1),
                HideThumbnail=gesture(lmb=1),
                MinimizeClient=gesture(),
                CloseClient=gesture(lmb=1, ctrl=1, shift=1),
            )
        )
    )
    w.focus(w.clients[NAMES[0]])
    move(*w.center(NAMES[1]))
    key("lctrl", True)
    mouse(2)
    mouse(4)
    key("lctrl", False)
    w.active(NAMES[1])
    t = w.thumbs()[NAMES[2]]
    w.click(NAMES[2])
    until(lambda: not visible(t), "hidden")
    assert fg() == w.clients[NAMES[1]]
    w.menu("Hide Thumbnails")
    w.menu("Hide Thumbnails")
    until(lambda: visible(t), "back")
    w.click(NAMES[2])
    until(lambda: not visible(t), "hidden again")
    h = w.clients[NAMES[2]]
    rename(h, "EVE")
    rename(h, "EVE - Another Pilot")
    until(
        lambda: visible(w.thumbs().get("Another Pilot", 0)),
        "the next character has a thumbnail",
    )
    rename(h, "EVE - " + NAMES[2])
    w.click(NAMES[2])
    until(lambda: not visible(t), "hidden")
    g_ = Gui(w)
    g_.page("Visibility")
    b = 'Toggle(Path(["p", "Thumbnails Behavior", "HideThumbnails"]))'
    g_.click(b)
    g_.apply()
    g_.click(b)
    g_.apply()
    until(lambda: visible(w.thumbs()[NAMES[2]]), "back by the settings window")
    u.PostMessageW(g_.h, 0x10, 0, 0)
    until(lambda: not u.IsWindow(g_.h), "closed")
    w.focus(w.clients[NAMES[1]])
    move(*w.center(NAMES[3]))
    key("lctrl", True)
    key("shift", True)
    mouse(2)
    mouse(4)
    key("shift", False)
    key("lctrl", False)
    until(lambda: not u.IsWindow(w.clients[NAMES[3]]), "closed")
    w.clients.pop(NAMES[3])


def t_action_with_both_buttons(w):
    """The right button comes first and begins to move the thumbnail; the action of both buttons
    counts all the same, but not after a real move."""
    w.start(
        new(
            Thumbnails_Interactions=dict(
                HideThumbnail=gesture(lmb=1, rmb=1),
                ResizeThumbnail=gesture(),
                ResizeAllThumbnails=gesture(),
            )
        )
    )
    w.focus(w.clients[NAMES[0]])
    t = w.thumbs()[NAMES[1]]
    r = rect(t)
    x, y = w.center(NAMES[1])
    move(x, y)
    mouse(8)
    time.sleep(0.05)
    move(x + 2, y + 1)
    time.sleep(0.05)
    mouse(2)
    until(lambda: not visible(t), "hidden")
    assert rect(t) == r, "at its place"
    mouse(4)
    mouse(16)
    assert fg() == w.clients[NAMES[0]]
    w.menu("Hide Thumbnails")
    w.menu("Hide Thumbnails")
    until(lambda: visible(t), "back")
    w.focus(w.clients[NAMES[0]])
    move(x, y)
    mouse(8)
    time.sleep(0.05)
    move(x, y + 200)
    time.sleep(0.05)
    mouse(2)
    mouse(4)
    mouse(16)
    time.sleep(0.2)
    assert visible(t) and rect(t)[1] > r[1] + 150, rect(t)


def t_lock_and_auto_save(w):
    w.start(new(Thumbnails_Behavior=dict(LockThumbnailPositions=1)))
    w.focus(w.clients[NAMES[0]])
    r = rect(w.thumbs()[NAMES[1]])
    c = w.center(NAMES[1])
    e2e.drag(w, c, (c[0] + 50, c[1] + 200))
    assert rect(w.thumbs()[NAMES[1]]) == r
    w.stop()
    w.start(new(Thumbnails_Behavior=dict(AutoSaveThumbnailPositions=1)))
    w.focus(w.clients[NAMES[0]])
    e2e.drag(w, c, (c[0] + 50, c[1] + 200))
    r = rect(w.thumbs()[NAMES[1]])
    until(
        lambda: (
            (p := w.profile()["Thumbnail Positions"][NAMES[1]])
            and (p["x"], p["y"]) == r[:2]
        ),
        "saved",
    )


def t_automatic_placement(w):
    s = new()
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    s["global_Settings"]["ThumbnailStartLocation"] = dict(
        x=30, y=40, width=200, height=100
    )
    w.start(s)
    assert sorted(rect(h) for h in w.thumbs().values()) == [
        (30 + 200 * i, 40, 200, 100) for i in range(4)
    ]
    w.stop()
    s["_Profiles"]["T"]["Thumbnails Behavior"] = dict(
        ShiftThumbsDirection=5, ShiftThumbVerticalStep=130
    )
    s["_Profiles"]["T"]["Thumbnail Visibility"] = {NAMES[1]: 1}
    w.start(s)
    assert sorted(rect(h)[1] for n, h in w.thumbs().items() if n != NAMES[1]) == [
        40,
        170,
        300,
    ], "a character without a thumbnail takes no place"
    at = {n: rect(h) for n, h in w.thumbs().items() if n != NAMES[1]}
    g_ = Gui(w)
    g_.page("Visibility")
    g_.click("Remove(Hidden, 0)")
    g_.apply()
    now = {n: rect(h) for n, h in w.thumbs().items()}
    assert now.pop(NAMES[1])[1] == 430 and now == at, (
        "shown again: a free place, and the others stay"
    )
    w.stop()
    w.start(s)
    w.menu("Save Thumbnail Positions")
    time.sleep(0.4)
    assert NAMES[1] not in w.profile()["Thumbnail Positions"]
    s = Gui(w)
    s.page("Visibility")
    s.click("Remove(Hidden, 0)")
    s.apply()
    assert sorted(rect(h)[1] for h in w.thumbs().values()) == [40, 170, 300, 430], (
        "it gets one when it is shown"
    )


def t_remembered_places(w):
    s = new(
        Hotkeys_Settings=dict(
            KeepGroupsPositions=1,
            QuickGroupHotkey="F17",
            Login_Screen_Cycle_Hotkey="F19",
        )
    )
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"].update(
        Characters=NAMES, FirstCharHotkey="F22"
    )
    w.start(s)
    w.focus(w.clients[NAMES[3]])
    go = lambda key_, n: (w.tap(*key_.split()), w.active(NAMES[n]), time.sleep(0.3))
    go("ctrl f13", 0)
    go("ctrl f13", 1)
    g = Gui(w)
    g.type(
        'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])', "9"
    )
    g.apply()
    w.focus(w.clients[NAMES[1]])
    go("f16", 3)
    go("ctrl f13", 2)
    go("f16", 3)
    go("ctrl f13", 0)
    go("ctrl f13", 1)
    go("f22", 0)
    go("ctrl f13", 1)
    shift_click(w, NAMES[3], True)
    go("f17", 3)
    go("ctrl f13", 0)
    a, b, c = (w.client("EVE") for _ in range(3))
    w.clients.pop("EVE")
    until(lambda: len(wins("LpsThumb", w.app.pid)) == 7, "login screens")
    w.focus(w.clients[NAMES[0]])
    seen = []
    for n in ("Gwen Holt", "Finn Tarrow", "Elin Marsh"):
        w.tap("f19")
        until(lambda: fg() in (a, b, c) and fg() not in seen, "next login screen")
        h = fg()
        seen.append(h)
        w.clients[n] = h
        rename(h, "EVE - " + n)
        until(lambda: n in w.thumbs(), "logged in")
        time.sleep(0.3)


def t_move_all(w):
    s = new()
    p = s["_Profiles"]["T"]["Thumbnail Positions"]
    for i, n in enumerate(NAMES):
        p[n]["x"] = 20 + 270 * i
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[1])
    e2e.drag(w, c, (c[0] + 40, c[1] + 200), ctrl=True)
    x = [rect(w.thumbs()[n])[0] for n in NAMES]
    assert [b - a for a, b in zip(x, x[1:])] == [270] * 3 and x[0] == 60, (
        f"the distances stay: {x}"
    )


def t_places_when_a_row_is_full(w):
    """The start position near the corner has two places. The other thumbnails go to the rest of the
    screen, not on top of each other."""
    s = new()
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    W_, H = u.GetSystemMetrics(0), u.GetSystemMetrics(1)
    s["global_Settings"]["ThumbnailStartLocation"] = dict(
        x=W_ - 450, y=H - 180, width=200, height=100
    )
    w.start(s)
    assert sorted(rect(h) for h in w.thumbs().values()) == [
        (0, 0, 200, 100),
        (200, 0, 200, 100),
        (W_ - 450, H - 180, 200, 100),
        (W_ - 250, H - 180, 200, 100),
    ], sorted(rect(h) for h in w.thumbs().values())


def t_login_while_moving_all(w):
    """A character that logs in while all thumbnails are being moved gets its saved place and keeps
    it."""
    s = new(Thumbnails_Behavior=dict(AutoSaveThumbnailPositions=1))
    s["_Profiles"]["T"]["Thumbnail Positions"]["Elin Marsh"] = dict(
        x=900, y=600, width=260, height=150
    )
    h = w.client("EVE")
    w.clients.pop("EVE")
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    w.focus(w.clients[NAMES[0]])
    r = rect(w.thumbs()[NAMES[1]])
    x, y = w.center(NAMES[1])
    move(x, y)
    key("lctrl", True)
    mouse(8)
    move(x + 20, y + 100)
    w.clients["Elin Marsh"] = h
    rename(h, "EVE - Elin Marsh")
    until(lambda: "Elin Marsh" in w.thumbs(), "logged in")
    move(x + 30, y + 250)
    mouse(0x10)
    key("lctrl", False)
    until(lambda: rect(w.thumbs()[NAMES[1]])[:2] == (r[0] + 30, r[1] + 250), "moved")
    assert rect(w.thumbs()["Elin Marsh"]) == (900, 600, 260, 150), rect(
        w.thumbs()["Elin Marsh"]
    )
    until(
        lambda: (
            (at := w.profile()["Thumbnail Positions"].get("Elin Marsh"))
            and (at["x"], at["y"]) == (900, 600)
        ),
        "saved",
    )


def t_closed_while_moving_all(w):
    """When the client of the held thumbnail closes, the others stay where they are, also when the
    mouse comes back later."""
    w.start(looks())
    w.focus(w.clients[NAMES[0]])
    x, y = w.center(NAMES[1])
    t = w.thumbs()[NAMES[1]]
    move(x, y)
    key("lctrl", True)
    mouse(8)
    move(x + 20, y + 40)
    u.PostMessageW(w.clients.pop(NAMES[1]), 0x10, 0, 0)
    until(lambda: not u.IsWindow(t), "its thumbnail is gone")
    move(900, 700)
    mouse(0x10)
    key("lctrl", False)
    places = lambda: {n: rect(h) for n, h in w.thumbs().items()}
    at = places()
    assert at[NAMES[2]][:2] == (640, 60), at
    move(*w.center(NAMES[2]))
    stays(lambda: places() == at, lambda: f"{at} is {places()}")


def t_apply_keeps_places(w):
    w.start(new())
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[1])
    e2e.drag(w, c, (c[0] + 50, c[1] + 200))
    r = rect(w.thumbs()[NAMES[1]])
    s = Gui(w)
    s.click('Toggle(Path(["p", "Thumbnail Settings", "ShowAllColoredBorders"]))')
    s.apply()
    assert rect(w.thumbs()[NAMES[1]]) == r
    s.page("Layout")
    s.type('Edit(Path(["g", "ThumbnailStartLocation", "x"])', "33")
    s.apply()
    assert rect(w.thumbs()[NAMES[1]]) == r, (
        "the start position is not for a thumbnail with a place"
    )
    s.page("Layout")
    s.click('Toggle(Path(["p", "Thumbnails Behavior", "AutoSaveThumbnailPositions"]))')
    s.apply()
    until(
        lambda: (
            tuple(
                w.profile()["Thumbnail Positions"][NAMES[1]][k]
                for k in ("x", "y", "width", "height")
            )
            == r
        ),
        "saved when it is turned on",
    )
    s.click("Do(ResetSizes)")
    s.apply()
    until(
        lambda: {rect(h)[2:] for h in w.thumbs().values()} == {(250, 140)}, "start size"
    )
    w.stop()
    s = new()
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    w.start(s)
    s = Gui(w)
    s.page("Layout")
    s.type('Edit(Path(["g", "ThumbnailStartLocation", "x"])', "45")
    s.click('Toggle(Path(["p", "Thumbnails Behavior", "AutoSaveThumbnailPositions"]))')
    s.apply()
    until(
        lambda: set(NAMES) <= set(w.profile()["Thumbnail Positions"]),
        "saved together with a new start position",
    )


def t_logout(w):
    w.start(
        new(
            Thumbnails_Behavior=dict(PreserveCharNameOnLogout=1),
            Hotkeys_Settings=dict(PreserveHotkeysOnLogout=1),
        )
    )
    h = w.clients[NAMES[1]]
    r = rect(w.thumbs()[NAMES[1]])
    w.focus(w.clients[NAMES[0]])
    rename(h, "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    assert rect(w.thumbs()[""]) == r, "the place stays"
    w.tap("f14")
    until(lambda: fg() == h, "the shortcut still finds it")
    rename(h, "EVE - " + NAMES[1])


def t_same_character_again(w):
    """A thumbnail moved by hand but not saved stays there when the character logs out and in again,
    also when it covers a bit of the next one."""
    s = new(Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=1))
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[1])
    e2e.drag(w, c, (c[0] + 60, c[1] + 330))
    e2e.drag(w, w.center(NAMES[2]), (c[0] + 270, c[1] + 330))
    h, r = w.clients[NAMES[1]], rect(w.thumbs()[NAMES[1]])
    rename(h, "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    rename(h, "EVE - " + NAMES[1])
    until(lambda: NAMES[1] in w.thumbs(), "logged in")
    time.sleep(0.2)
    assert rect(w.thumbs()[NAMES[1]]) == r, (rect(w.thumbs()[NAMES[1]]), r)
    w.stop()
    s["_Profiles"]["T"]["Thumbnails Behavior"].update(
        ShiftThumbsCollisionCheck=0, ShiftThumbHorizontalStep=100
    )
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    r = {n: rect(h) for n, h in w.thumbs().items()}
    assert sorted(q[0] for q in r.values()) == [20, 120, 220, 320], r
    for n in NAMES[1:]:
        h = w.clients[n]
        rename(h, "EVE")
        until(lambda: "" in w.thumbs(), "login screen")
        rename(h, "EVE - " + n)
        until(lambda: n in w.thumbs(), "logged in")
        time.sleep(0.2)
        assert rect(w.thumbs()[n]) == r[n], "placed over each other on purpose"


def t_places_of_offline_characters(w):
    """A new character does not get the place of one that is not running. Saved, both would be at
    the same place."""
    s = new(Thumbnails_Behavior=dict(AutoSaveThumbnailPositions=1))
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    w.start(s)
    first, moved, *_ = sorted(NAMES, key=lambda n: rect(w.thumbs()[n]))
    w.focus(w.clients[moved])
    old = rect(w.thumbs()[first])
    c = w.center(moved)
    e2e.drag(w, c, (c[0] + 60, c[1] + 330))
    until(lambda: first in w.profile()["Thumbnail Positions"], "saved")
    u.PostMessageW(w.clients.pop(first), 0x10, 0, 0)
    until(lambda: len(w.thumbs()) == 3, "closed")
    w.client("EVE - Finn Tarrow")
    until(lambda: "Finn Tarrow" in w.thumbs(), "another one")
    time.sleep(0.2)
    assert rect(w.thumbs()["Finn Tarrow"]) not in (
        old,
        *(rect(h) for n, h in w.thumbs().items() if n != "Finn Tarrow"),
    ), rect(w.thumbs()["Finn Tarrow"])


def t_login_screen_moved_by_hand(w):
    """A login screen that was moved stays there when a character without a saved place logs in, but
    not at the place of another character."""
    s = new()
    s["_Profiles"]["T"]["Thumbnail Positions"] = {
        "Elin Marsh": dict(x=700, y=300, width=250, height=140)
    }
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    h = w.client("EVE")
    w.clients.pop("EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    time.sleep(0.2)
    c = w.center("")
    e2e.drag(w, c, (c[0] + 60, 600))
    r = rect(w.thumbs()[""])
    assert r[1] > 400, r
    u.PostMessageW(w.clients.pop(NAMES[1]), 0x10, 0, 0)
    until(lambda: NAMES[1] not in w.thumbs(), "a gap in the row")
    rename(h, "EVE - Finn Tarrow")
    until(lambda: "Finn Tarrow" in w.thumbs(), "logged in")
    time.sleep(0.2)
    assert rect(w.thumbs()["Finn Tarrow"]) == r, (rect(w.thumbs()["Finn Tarrow"]), r)
    h = w.client("EVE")
    w.clients.pop("EVE")
    until(lambda: "" in w.thumbs(), "second login screen")
    time.sleep(0.2)
    e2e.drag(w, w.center(""), (800, 400))
    assert rect(w.thumbs()[""])[1] > 250
    rename(h, "EVE - Gwen Holt")
    until(lambda: "Gwen Holt" in w.thumbs(), "logged in")
    time.sleep(0.2)
    assert rect(w.thumbs()["Gwen Holt"])[1] < 200, rect(w.thumbs()["Gwen Holt"])


def t_start_position_outside(w):
    """The start position is on a monitor that is gone, and login screens are not placed: the
    character comes to the screen when it logs in."""
    s = new(Thumbnails_Behavior=dict(ShiftThumbsForLoginScreen=0))
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    s["global_Settings"]["ThumbnailStartLocation"] = dict(
        x=-900, y=100, width=250, height=140
    )
    w.start(s, wait=False)
    h = w.client("EVE")
    w.clients.pop("EVE")
    until(lambda: w.app and w.main() and "" in w.thumbs(), "login screen", 5)
    time.sleep(0.2)
    rename(h, "EVE - Finn Tarrow")
    until(lambda: "Finn Tarrow" in w.thumbs(), "logged in")
    until(
        lambda: rect(w.thumbs()["Finn Tarrow"])[0] >= 0,
        lambda: f"on the screen, not {rect(w.thumbs()['Finn Tarrow'])}",
    )


def t_only_the_new_one_needs_room(w):
    """A thumbnail without a saved place covers a bit of a saved one. It stays when a third
    character comes that stands elsewhere, and goes when one comes to its place."""
    s = new()
    p = s["_Profiles"]["T"]["Thumbnail Positions"] = {
        n: dict(x=x, y=y, width=250, height=140)
        for n, x, y in (
            (NAMES[0], 20, 600),
            (NAMES[1], 320, 600),
            ("Finn Tarrow", 900, 600),
            ("Elin Marsh", 620, 240),
        )
    }
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[2])
    e2e.drag(w, c, (320 + 230 + 125, 600 - 260 + 70))
    c = w.center(NAMES[3])
    e2e.drag(w, c, (320 + 60 + 125, 600 - 100 + 70))
    at = {n: rect(w.thumbs()[n]) for n in NAMES[2:]}
    assert at[NAMES[3]][1] > 460, at
    w.client("EVE - Finn Tarrow")
    until(lambda: "Finn Tarrow" in w.thumbs(), "elsewhere")
    time.sleep(0.2)
    assert {n: rect(w.thumbs()[n]) for n in NAMES[2:]} == at
    w.client("EVE - Elin Marsh")
    until(lambda: "Elin Marsh" in w.thumbs(), "on its place")
    time.sleep(0.2)
    assert (
        rect(w.thumbs()[NAMES[2]]) != at[NAMES[2]]
        and rect(w.thumbs()[NAMES[3]]) == at[NAMES[3]]
    )


def t_place_taken_meanwhile(w):
    """Login screens have no thumbnail. Somebody else got the place of the character that logs in
    again."""
    s = new(
        Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=1),
        Thumbnail_Visibility={"": 1},
    )
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    h = w.clients[NAMES[1]]
    old = rect(w.thumbs()[NAMES[1]])
    rename(h, "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    w.client("EVE - Finn Tarrow")
    until(
        lambda: "Finn Tarrow" in w.thumbs() and rect(w.thumbs()["Finn Tarrow"]) == old,
        "the free place is taken",
    )
    rename(h, "EVE - " + NAMES[1])
    until(lambda: NAMES[1] in w.thumbs(), "logged in")
    time.sleep(0.2)
    all_ = [rect(t) for t in w.thumbs().values()]
    assert len(set(all_)) == 5, all_


def t_close_protection(w):
    a = w.client("EVE")
    w.clients.pop("EVE")
    w.start(
        new(
            Client_Settings=dict(
                DontCloseClients=[NAMES[2]],
                DontCloseOnLoginScreen=1,
                dontCloseActiveClient=1,
            )
        ),
        wait=False,
    )
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    w.focus(w.clients[NAMES[0]])
    w.menu("Close all EVE Clients")
    until(
        lambda: (
            not u.IsWindow(w.clients[NAMES[1]]) and not u.IsWindow(w.clients[NAMES[3]])
        ),
        "closed",
    )
    time.sleep(0.2)
    assert all(map(u.IsWindow, (a, w.clients[NAMES[0]], w.clients[NAMES[2]])))


def t_hung_client(w):
    """Windows puts its own window over a client that does not answer. The client still counts as the one in front.
    Keys and clicks from a test do not get through while that window is there."""
    s = base()
    ts(s)["HideThumbnailsOnLostFocus"] = 1
    w.start(s)
    h = w.clients[NAMES[1]]
    w.focus(h)
    u.PostMessageW(h, 0x8001, 12000, 0)
    time.sleep(0.2)
    x, y, a, b = rect(h)
    move(x + a // 2, y + b // 2)

    def ghost():
        mouse(2)
        mouse(4)
        time.sleep(0.2)
        c = C.create_unicode_buffer(20)
        u.GetClassNameW(fg(), c, 20)
        return c.value == "Ghost"

    until(ghost, "the window of Windows", 10)
    time.sleep(1.5)
    assert w.border(NAMES[1]) and all(map(visible, w.thumbs().values())), (
        "nothing changes"
    )
    until(lambda: fg() == h, "it answers again", 12)
    time.sleep(0.3)
    mouse(4)  # Windows can think that the button is still down
    assert w.border(NAMES[1]) and len(w.thumbs()) == 4
    w.tap("ctrl", "f13")
    w.active(NAMES[2])


def t_neighbours_stay(w):
    """A character that comes back to its own place moves nobody, and its login screen goes only
    when it is covered."""
    s = new(Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=1))
    s["global_Settings"]["ThumbnailSnap"] = 0
    s["_Profiles"]["T"]["Thumbnail Positions"] = {
        n: dict(x=x, y=600, width=250, height=140)
        for n, x in (
            (NAMES[0], 20),
            (NAMES[1], 320),
            ("Finn Tarrow", 720),
            ("Elin Marsh", 560),
        )
    }
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[2])
    e2e.drag(w, c, (600 + 125, 500 + 70))
    c = w.center(NAMES[2])
    e2e.drag(w, c, (c[0] - 60, c[1]))
    at = {n: rect(w.thumbs()[n]) for n in NAMES}
    assert at[NAMES[2]][:2] == (540, 500), at
    h = w.clients[NAMES[1]]
    rename(h, "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    rename(h, "EVE - " + NAMES[1])
    until(lambda: NAMES[1] in w.thumbs(), "logged in")
    time.sleep(0.2)
    assert {n: rect(w.thumbs()[n]) for n in NAMES} == at
    h = w.clients[NAMES[2]]
    rename(h, "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    w.client("EVE - Finn Tarrow")
    until(lambda: "Finn Tarrow" in w.thumbs(), "covers a bit")
    time.sleep(0.2)
    assert rect(w.thumbs()[""]) == at[NAMES[2]]


def t_order_after_apply(w):
    """A new start size keeps the order of the thumbnails without a saved place, whatever client was
    used last."""
    s = new()
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    w.start(s)
    g = Gui(w)
    for n in (NAMES[2], NAMES[0], NAMES[3]):
        w.focus(w.clients[n])
    row = lambda: sorted(w.thumbs(), key=lambda n: rect(w.thumbs()[n])[0])
    old = row()
    w.focus(g.h)
    g.page("Layout")
    g.type('Edit(Path(["g", "ThumbnailStartLocation", "width"])', "180")
    g.apply()
    assert [rect(w.thumbs()[n]) for n in old] == [
        (20 + 180 * i, 20, 180, 140) for i in range(4)
    ], (old, row())
    u.PostMessageW(w.clients.pop(old[0]), 0x10, 0, 0)
    until(lambda: len(w.thumbs()) == 3, "closed")
    w.client("EVE - Finn Tarrow")
    until(lambda: "Finn Tarrow" in w.thumbs(), "a new one in the free place")
    time.sleep(0.2)
    old = row()
    assert old[0] == "Finn Tarrow"
    w.focus(g.h)
    g.page("Layout")
    g.type('Edit(Path(["g", "ThumbnailStartLocation", "width"])', "200")
    g.apply()
    assert [rect(w.thumbs()[n]) for n in old] == [
        (20 + 200 * i, 20, 200, 140) for i in range(4)
    ], (old, row())


def t_reset_sizes_unsaved(w):
    """The button "Reset sizes" also for a size that was changed with the mouse and never saved."""
    w.start(new())
    w.focus(w.clients[NAMES[0]])
    s = Gui(w)
    s.page("Layout")
    s.click("Do(ResetSizes)")
    s.apply()
    until(
        lambda: {rect(h)[2:] for h in w.thumbs().values()} == {(250, 140)}, "start size"
    )
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[1])
    e2e.drag(w, c, (c[0] + 60, c[1] + 40), both=True)
    at = {n: rect(h) for n, h in w.thumbs().items()}
    assert at[NAMES[1]][2] > 280, at
    w.focus(s.h)
    s.click("Do(ResetSizes)")
    s.click("Discard")
    time.sleep(0.2)
    assert rect(w.thumbs()[NAMES[1]]) == at[NAMES[1]]
    s.click("Do(ResetSizes)")
    s.apply()
    until(
        lambda: (
            {n: rect(h) for n, h in w.thumbs().items()}
            == {n: r[:2] + (250, 140) for n, r in at.items()}
        ),
        "start size again",
    )
    s.click("Do(ResetSizes)")
    s.type('Edit(Path(["g", "ThumbnailStartLocation", "width"])', "200")
    s.apply()
    saved = w.profile()["Thumbnail Positions"]
    assert all(
        rect(h)[2:] == (saved[n]["width"], saved[n]["height"])
        for n, h in w.thumbs().items()
    )
    w.stop()
    s = new()
    s["_Profiles"]["Two"] = json.loads(json.dumps(s["_Profiles"]["T"]))
    w.start(s)
    at = {n: rect(h) for n, h in w.thumbs().items()}
    s = Gui(w)
    s.page("Layout")
    s.pick("PickProfile", "Two")
    s.click("Do(ResetSizes)")
    s.pick("PickProfile", "T")
    s.apply()
    assert {n: rect(h) for n, h in w.thumbs().items()} == at and {
        p["width"]
        for p in w.saved()["_Profiles"]["Two"]["Thumbnail Positions"].values()
    } == {250}, "only the other profile"


def t_row_without_free_places(w):
    """Without the search for free places the next one goes one further, but a login screen in the
    row stays when somebody logs in there."""
    s = new(
        Thumbnails_Behavior=dict(
            ShiftThumbsCollisionCheck=0,
            ShiftThumbHorizontalStep=100,
            ShiftThumbsForLoginScreen=1,
        )
    )
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    w.start(s)
    h = w.client("EVE")
    w.clients["Finn Tarrow"] = w.clients.pop("EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    time.sleep(0.2)
    r = rect(w.thumbs()[""])
    assert r[0] == 420, r
    rename(h, "EVE - Finn Tarrow")
    until(lambda: "Finn Tarrow" in w.thumbs(), "logged in")
    time.sleep(0.2)
    assert rect(w.thumbs()["Finn Tarrow"]) == r
    rename(h, "EVE - Elin Marsh")
    until(lambda: "Elin Marsh" in w.thumbs(), "another one")
    time.sleep(0.2)
    assert rect(w.thumbs()["Elin Marsh"]) == r


def t_start_position_and_login_screens(w):
    """A new start position does not move a login screen that keeps the saved place of its
    character."""
    s = new(Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=1))
    w.start(s)
    r = rect(w.thumbs()[NAMES[1]])
    rename(w.clients[NAMES[1]], "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    assert rect(w.thumbs()[""]) == r
    s = Gui(w)
    s.page("Layout")
    s.type('Edit(Path(["g", "ThumbnailStartLocation", "x"])', "400")
    s.apply()
    assert rect(w.thumbs()[""]) == r


def t_login_screens_shown_again(w):
    """The login screen of a character with a saved place goes there, and nobody makes room for it
    somewhere else."""
    s = new(
        Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=1),
        Thumbnail_Visibility={"": 1},
    )
    s["_Profiles"]["T"]["Thumbnail Positions"] = {
        NAMES[3]: dict(x=800, y=300, width=250, height=140)
    }
    w.start(s)
    rename(w.clients[NAMES[3]], "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    at = {n: rect(w.thumbs()[n]) for n in NAMES[:3]}
    s = Gui(w)
    s.page("Visibility")
    s.click("Remove(Hidden, 0)")
    s.apply()
    until(lambda: visible(w.thumbs()[""]), "shown")
    assert (
        rect(w.thumbs()[""]) == (800, 300, 250, 140)
        and {n: rect(w.thumbs()[n]) for n in NAMES[:3]} == at
    )


def t_login_screen_pushed_aside(w):
    """A login screen that is not at the place of its character does not cover others, and the
    character keeps its saved place."""
    X, Y = NAMES[0], "Finn Tarrow"
    P = dict(x=20, y=20, width=260, height=150)
    s = new(Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=1))
    pos = s["_Profiles"]["T"]["Thumbnail Positions"] = {
        n: dict(P, x=20 + 300 * i) for i, n in enumerate(NAMES)
    }
    pos[Y] = P
    w.start(s)
    rename(w.clients[X], "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    assert rect(w.thumbs()[""]) == (20, 20, 260, 150)
    w.client("EVE - " + Y)
    until(lambda: Y in w.thumbs(), "comes to the same place")
    time.sleep(0.2)
    assert rect(w.thumbs()[""]) != rect(w.thumbs()[Y]) == (20, 20, 260, 150)
    w.menu("Save Thumbnail Positions")
    time.sleep(0.4)
    assert w.profile()["Thumbnail Positions"][X] == P
    w.menu("Reload")
    time.sleep(0.5)
    assert rect(w.thumbs()[""]) != rect(w.thumbs()[Y]) == (20, 20, 260, 150)
    w.stop()
    s["_Profiles"]["T"]["Thumbnails Behavior"].update(PreserveThumbPosOnLogout=0)
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    rename(w.clients[Y], "EVE")
    until(lambda: Y not in w.thumbs(), "logged out")
    s = Gui(w)
    s.page("Layout")
    [
        s.click(f'Toggle(Path(["p", "Thumbnails Behavior", "{k}"]))')
        for k in ("PreserveThumbPosOnLogout", "AutoSaveThumbnailPositions")
    ]
    s.apply()
    assert w.profile()["Thumbnail Positions"][Y] == P


def t_login_screen_of_a_replaced_client(w):
    """The character is logged in on another client: the old one goes back to the login screen and
    does not stay behind the new one."""
    s = new(Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=1))
    w.start(s)
    a, X = w.clients[NAMES[0]], NAMES[0]
    P = rect(w.thumbs()[X])
    w.client("EVE - " + X)
    until(lambda: len(wins("LpsThumb", w.app.pid)) == 5, "the second one")
    rename(a, "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    time.sleep(0.2)
    assert rect(w.thumbs()[X]) == P != rect(w.thumbs()[""]), "moved aside"
    u.PostMessageW(a, 0x10, 0, 0)
    w.stop()
    X = NAMES[1]
    s["_Profiles"]["T"]["Thumbnail Positions"][X] = dict(
        x=60, y=50, width=260, height=150
    )
    w.start(s)
    r = rect(w.thumbs()[X])
    assert r[:2] == (60, 50)
    rename(w.clients[X], "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    time.sleep(0.2)
    assert rect(w.thumbs()[""]) == r, "thumbnails laid over each other stay so"


def t_window_made_again(w):
    """A new window right after another one was closed takes its place, although the old thumbnail
    is still there for a moment."""
    w.start(new())
    a = w.client("EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    time.sleep(0.2)
    P = rect(w.thumbs()[""])
    b, E = w.client("EVE - Elin Marsh"), "Elin Marsh"
    until(lambda: E in w.thumbs(), "another one")
    time.sleep(0.2)
    assert rect(w.thumbs()[E]) != P
    u.ShowWindow(b, 0)
    until(lambda: E not in w.thumbs(), "hidden")
    u.PostMessageW(a, 0x10, 0, 0)
    until(lambda: not u.IsWindow(a), "closed")
    u.ShowWindow(b, 4)
    until(lambda: E in w.thumbs(), "back")
    time.sleep(0.8)
    assert rect(w.thumbs()[E]) == P, (rect(w.thumbs()[E]), P)


def t_places_of_programs(w):
    """Programs keep their turn in the row, and their place belongs to the line of the list that
    their title fits."""
    o = w.client("My notes", w.other)
    s = new()
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    s["_Profiles"]["T"]["Non-EVE Applications"] = dict(
        NonEVEHotkeys=dict(
            exe=["other.exe", "other.exe"], title=["My", ""], hotkey=["F17", "F18"]
        )
    )
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    w.client("EVE - Finn Tarrow")
    until(lambda: "Finn Tarrow" in w.thumbs(), "one more")
    time.sleep(0.2)
    row = lambda: sorted(w.thumbs(), key=lambda n: rect(w.thumbs()[n])[:2][::-1])
    old = row()
    assert old[4:] == ["My notes", "Finn Tarrow"], old
    w.menu("Reload")
    time.sleep(0.5)
    assert row() == old, (old, row())
    w.stop()
    s["_Profiles"]["T"]["Thumbnail Positions"] = {
        "My": dict(x=600, y=400, width=250, height=140),
        "other.exe": dict(x=600, y=600, width=250, height=140),
        "My notes": dict(x=900, y=600, width=250, height=140),
    }
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 6, "thumbnails", 5)
    until(lambda: rect(w.thumbs().get("My notes", 0))[:2] == (600, 400), "its place", 5)
    rename(o, "Something else")
    until(
        lambda: rect(w.thumbs().get("Something else", 0))[:2] == (600, 600),
        "the other line",
        5,
    )
    rename(o, "My notes")
    until(
        lambda: rect(w.thumbs().get("My notes", 0))[:2] == (600, 400),
        "the first line again",
        5,
    )


def t_login_screens_after_reload(w):
    """A login screen without a place makes room for one that has a place, and a place of somebody
    who is not running is not saved for another."""
    A, Z = NAMES[0], "Zed Quill"
    s = new(Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=1))
    s["_Profiles"]["T"]["Thumbnail Positions"] = {
        n: dict(x=20 + 270 * i, y=60, width=250, height=140)
        for i, n in enumerate(NAMES)
    }
    b = w.client("EVE")
    w.clients.pop("EVE")
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    a = w.clients[A]
    rename(a, "EVE")
    until(lambda: A not in w.thumbs(), "logged out")
    w.menu("Reload")
    time.sleep(0.5)
    rename(a, "EVE - " + Z)
    until(lambda: Z in w.thumbs(), "somebody else")
    w.menu("Reload")
    time.sleep(0.5)
    rename(b, "EVE - Yara Finch")
    until(lambda: "Yara Finch" in w.thumbs(), "on the other one")
    for h in (a, b):
        rename(h, "EVE")
    until(lambda: Z not in w.thumbs(), "logged out")
    w.menu("Reload")
    time.sleep(0.5)
    w.menu("Save Thumbnail Positions")
    until(lambda: Z in w.profile()["Thumbnail Positions"], "saved")
    p = w.profile()["Thumbnail Positions"]
    assert not any(place_of(p[Z], p[n]) for n in NAMES), p


def place_of(a, b):
    return abs(a["x"] - b["x"]) < 125 and abs(a["y"] - b["y"]) < 70


def t_login_screen_goes_back(w):
    """Reload with two login screens: the one with a saved place gets it, although the other one
    comes first."""
    s = new(Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=1))
    s["_Profiles"]["T"]["Thumbnail Positions"] = {
        n: dict(x=20 + 300 * i, y=60 + 200 * (i > 0), width=250, height=140)
        for i, n in enumerate(NAMES)
    }
    w.start(s)
    w.client("EVE")
    w.clients.pop("EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    time.sleep(0.2)
    rename(w.clients[NAMES[0]], "EVE")
    until(lambda: NAMES[0] not in w.thumbs(), "logged out")
    places = lambda: sorted(
        rect(h)[:2] for h in wins("LpsThumb", w.app.pid) if e2e.title(h) == ""
    )
    old = places()
    assert (20, 60) in old, old
    w.menu("Reload")
    time.sleep(0.5)
    assert (20, 60) in places(), (old, places())


def t_game_in_the_list_of_programs(w):
    """A line for the game itself in the list of programs changes nothing for the clients."""
    s = new()
    s["_Profiles"]["T"]["Non-EVE Applications"] = dict(
        NonEVEHotkeys=dict(exe=["testgame.exe"], title=[""], hotkey=["F17"])
    )
    w.start(s)
    time.sleep(1.5)
    assert len(w.thumbs()) == 4
    for a, b in ((0, 1), (0, 2), (0, 3), (1, 0)):
        w.focus(w.clients[NAMES[a]])
        e2e.drag(
            w, w.center(NAMES[b]), (w.center(NAMES[b])[0], w.center(NAMES[b])[1] + 200)
        )
        r = rect(w.thumbs()[NAMES[b]])
        time.sleep(1.2)
        assert rect(w.thumbs()[NAMES[b]]) == r, "it stays where it was dragged"
    for i, n in enumerate(NAMES):
        w.focus(w.clients[NAMES[i - 1]])
        w.tap(f"f{13 + i}")
        w.active(n)


def t_buttons_one_after_the_other(w):
    """Moving all thumbnails and then resizing one without letting go: both are saved."""
    s = new(Thumbnails_Behavior=dict(AutoSaveThumbnailPositions=1))
    s["global_Settings"]["ThumbnailSnap"] = 0
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    x, y = w.center(NAMES[1])
    move(x, y)
    e2e.key("lctrl", True)
    mouse(8)
    for i in range(1, 6):
        move(x + 10 * i, y + 40 * i)
    mouse(2)
    for i in range(1, 6):
        move(x + 50 + 6 * i, y + 200 + 4 * i)
    mouse(4)
    mouse(0x10)
    e2e.key("lctrl", False)
    time.sleep(0.4)
    at = {n: rect(h) for n, h in w.thumbs().items()}
    p = w.profile()["Thumbnail Positions"]
    assert {
        n: tuple(p[n][k] for k in ("x", "y", "width", "height")) for n in NAMES
    } == at and at[NAMES[2]][1] >= 200, (p, at)


def t_active_one_comes_back(w):
    """The hidden thumbnail of the active client comes back when EVE is left, also when somebody
    logs in at that moment."""
    s = new(Thumbnails_Behavior=dict(HideThumbForActiveWin=1))
    s["_Profiles"]["T"]["Thumbnail Settings"]["HideThumbnailsOnLostFocus"] = 0
    o = w.client("Other program", w.other)
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 4, "thumbnails", 5)
    w.focus(w.clients[NAMES[0]])
    until(lambda: not visible(w.thumbs()[NAMES[0]]), "hidden")
    w.focus(o)
    rename(w.clients[NAMES[1]], "EVE - Finn Tarrow")
    until(lambda: visible(w.thumbs()[NAMES[0]]), "shown again", 2)


def t_pile_of_login_screens(w):
    """Without the search for free places: login screens in a pile go to places of their own when
    somebody logs in there."""
    s = new(
        Thumbnails_Behavior=dict(
            ShiftThumbsCollisionCheck=0, ShiftThumbsForLoginScreen=0
        )
    )
    s["_Profiles"]["T"]["Thumbnail Positions"] = {}
    hs = [w.client("EVE") for _ in range(3)]
    w.clients.pop("EVE")
    more = ("Finn Tarrow", "Elin Marsh", "Gwen Holt")
    w.start(s, wait=False)
    until(
        lambda: w.app and w.main() and len(wins("LpsThumb", w.app.pid)) == 7,
        "thumbnails",
        5,
    )
    w.clients.update(zip(more, hs))
    g = Gui(w)
    g.page("Automatic placement")
    g.click('Toggle(Path(["p", "Thumbnails Behavior", "ShiftThumbsForLoginScreen"]))')
    g.apply()
    for h, n in zip(hs, more):
        rename(h, "EVE - " + n)
        until(lambda: n in w.thumbs(), "logged in")
    time.sleep(0.2)
    all_ = [rect(w.thumbs()[n])[:2] for n in more]
    assert len(set(all_)) == 3, all_


def t_recover_login_screen(w):
    """The button "Bring back" for a login screen counts for its character too. Only the thumbnail
    that was moved is saved after a drag."""
    s = new(
        Thumbnails_Behavior=dict(
            PreserveThumbPosOnLogout=1, AutoSaveThumbnailPositions=1
        )
    )
    s["_Profiles"]["T"]["Thumbnail Positions"][NAMES[1]]["x"] = 9000
    w.start(s)
    h = w.clients[NAMES[1]]
    rename(h, "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    w.menu("Recover Off-Screen Thumbnails")
    r = until(lambda: (r := rect(w.thumbs()[""]))[0] < 9000 and r, "back")
    rename(h, "EVE - " + NAMES[1])
    until(lambda: NAMES[1] in w.thumbs(), "logged in")
    time.sleep(0.2)
    assert rect(w.thumbs()[NAMES[1]]) == r
    old = w.profile()["Thumbnail Positions"][NAMES[2]]
    u.SetWindowPos(w.thumbs()[NAMES[2]], None, 700, 500, 0, 0, 0x15)
    w.focus(w.clients[NAMES[0]])
    c = w.center(NAMES[3])
    e2e.drag(w, c, (c[0] + 20, c[1] + 300))
    x, y, *_ = rect(w.thumbs()[NAMES[3]])
    until(
        lambda: (
            (p := w.profile()["Thumbnail Positions"])[NAMES[3]]["x"] == x
            and p[NAMES[3]]["y"] == y
        ),
        "saved",
    )
    assert w.profile()["Thumbnail Positions"][NAMES[2]] == old, (
        "Windows moved it, not the player"
    )


def t_test_thumbnail_minimized(w):
    """A setting changed in the tray menu while the settings window with the test thumbnail is
    minimized."""
    w.start(new())
    s = Gui(w)
    s.click("Test")
    assert "Test thumbnail" in w.thumbs()
    u.ShowWindow(s.h, 6)
    time.sleep(0.3)
    w.menu("Hide Thumbnails")
    w.settings()
    u.ShowWindow(s.h, 9)
    time.sleep(0.4)
    x, y, *_ = rect(w.thumbs()["Test thumbnail"])
    assert x > -300 and y > -200, (x, y)


def t_hidden_login_screens(w):
    """An empty name in the list of hidden characters stands for the login screens."""
    a = w.client("EVE")
    w.clients.pop("EVE")
    s = new(Thumbnail_Visibility={"": 1})
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    assert not visible(w.thumbs()[""])
    s = Gui(w)
    s.page("Visibility")
    assert s.has("(login screens)")
    s.click('Toggle(Path(["p", "Thumbnail Settings", "ShowThumbnailsAlwaysOnTop"]))')
    s.apply()
    assert list(w.profile()["Thumbnail Visibility"]) == [""] and not visible(
        w.thumbs()[""]
    )
    s.click("Remove(Hidden, 0)")
    s.apply()
    until(lambda: visible(w.thumbs()[""]), "shown")
    s.pick("Add(Hidden)", "(login screens)")
    s.apply()
    until(lambda: not visible(w.thumbs()[""]), "hidden")
    s.page("Character shortcuts")
    s.click("Add(Keys)", False)
    m = until(
        lambda: next(iter(h for h in wins("#32768", w.app.pid) if visible(h)), None),
        "menu",
    )
    hm = u.SendMessageW(m, 0x01E1, 0, 0)
    b = C.create_unicode_buffer(99)
    names = [
        u.GetMenuStringW(hm, i, b, 99, 0x400) and b.value
        for i in range(u.GetMenuItemCount(hm))
    ]
    u.PostMessageW(s.h, 0x1F, 0, 0)
    assert NAMES[0] in names and "(login screens)" not in names, names


def t_recover(w):
    """Thumbnails from a screen that is gone come back side by side, not behind each other."""
    s = base()
    for i, n in enumerate(NAMES):
        s["_Profiles"]["T"]["Thumbnail Positions"][n].update(
            x=9000 + 300 * (i % 2), y=100 + 160 * (i // 2)
        )
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    w.menu("Recover Off-Screen Thumbnails")
    r = until(
        lambda: (
            (r := [rect(h) for h in w.thumbs().values()])
            and all(q[0] < 9000 for q in r)
            and r
        ),
        "back",
    )
    assert not any(
        p[0] < q[0] + q[2]
        and q[0] < p[0] + p[2]
        and p[1] < q[1] + q[3]
        and q[1] < p[1] + p[3]
        for i, p in enumerate(r)
        for q in r[:i]
    ), r
    until(lambda: w.profile()["Thumbnail Positions"][NAMES[0]]["x"] < 9000, "saved")


def t_other_programs(w):
    o = w.client("My notes", w.other)
    p = w.client("Second notes", w.other)
    s = new()
    s["_Profiles"]["T"]["Non-EVE Applications"] = dict(
        NonEVEHotkeys=dict(exe=["other.exe"], title=["My"], hotkey=["F17"]),
        NonEVEGroups=dict(
            G=dict(
                exe=["other.exe", "other.exe"],
                title=["My", "Second"],
                fkey="F18",
                bkey="",
            )
        ),
    )
    w.start(s, wait=False)
    until(
        lambda: w.app and w.main() and {"My notes", "Second notes"} <= set(w.thumbs()),
        lambda: f"thumbnails of the programs {w.thumbs()}",
        5,
    )
    w.focus(w.clients[NAMES[0]])
    w.tap("f17")
    until(lambda: fg() == o, "program in front")
    w.tap("f18")
    until(lambda: fg() == p, "next")
    w.tap("f18")
    until(lambda: fg() == o, "and back")
    w.focus(w.clients[NAMES[0]])
    t = next(h for n, h in w.thumbs().items() if n == "My notes")
    x, y, a, b = rect(t)
    move(x + a // 2, y + b // 2)
    mouse(2)
    mouse(4)
    until(lambda: fg() == o, "by click")
    # a row for any window takes one that another row has already, when there is no other: it counts once
    w.stop()
    q = w.client("Third notes", w.other)
    s["_Profiles"]["T"]["Non-EVE Applications"] = dict(
        NonEVEGroups=dict(
            G=dict(
                exe=["other.exe"] * 3,
                title=["", "Second", "Third"],
                fkey="F18",
                bkey="F17",
            )
        )
    )
    w.start(s, wait=False)
    until(
        lambda: (
            w.app and w.main() and {"Second notes", "Third notes"} <= set(w.thumbs())
        ),
        "thumbnails",
        5,
    )
    u.PostMessageW(o, 0x10, 0, 0)
    w.clients.pop("My notes", None)
    until(
        lambda: len(w.thumbs()) == 6, lambda: f"the closed one is gone {w.thumbs()}", 3
    )
    time.sleep(1.2)
    for k in ("f18", "f17"):
        w.focus(p)
        w.tap(k)
        until(lambda: fg() == q, "the other one")
        w.tap(k)
        until(lambda: fg() == p, "and back")


def t_changed_application_group(w):
    """The place in a group is one in the list as it was: a changed list starts at its first program
    again."""
    h = [w.client(n, w.other) for n in ("My notes", "Second notes", "Third notes")]
    s = new(Hotkeys_Settings=dict(KeepGroupsPositions=1))
    s["_Profiles"]["T"]["Non-EVE Applications"] = dict(
        NonEVEGroups=dict(
            G=dict(
                exe=["other.exe"] * 3,
                title=["My", "Second", "Third"],
                fkey="F18",
                bkey="",
            )
        )
    )
    w.start(s, wait=False)
    until(
        lambda: w.app and w.main() and {"My notes", "Third notes"} <= set(w.thumbs()),
        "thumbnails",
        5,
    )
    w.focus(w.clients[NAMES[0]])
    for p in h:
        w.tap("f18")
        until(lambda: fg() == p, "one after the other")
    s = Gui(w)
    s.page("Application groups")
    s.click('Remove(AppGroup("G"), 0)')
    s.apply()
    w.focus(w.clients[NAMES[0]])
    w.tap("f18")
    until(lambda: fg() == h[1], "the first one of the new list")
    w.focus(w.clients[NAMES[0]])
    w.tap("f18")
    until(lambda: fg() == h[2], "and on from there")


# ---------------------------------------------------------------- alerts


def events(**on):
    return {k: dict(enabled=1, **v) for k, v in on.items()}


def t_late_log_folder(w):
    """EVE makes its log folders with the first log, which can be after the start of the program."""
    os.rmdir(os.path.join(w.logs, "Chatlogs"))
    w.start(new())
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    os.mkdir(os.path.join(w.logs, "Chatlogs"))
    l = Log(w, NAMES[1])
    with open(l.chat, "a", encoding="utf-16-le", newline="") as f:
        f.write(f"\ufeff[ {l.now()} ] EVE System > Channel changed to Local : Kino\r\n")
    until(lambda: white(w, NAMES[1], 2) > 5, "system name", 7)


def t_switched_on_alert(w):
    """The buttons above the list are for the alert that was just switched on."""
    w.start(new())
    s = Gui(w)
    s.page("Event alerts")
    assert s.find("EventSound(0)")
    s.click(
        'Toggle(Path(["p", "Game Logs Monitoring", "monitoredEvents", "warpDisrupted", "enabled"])'
    )
    assert s.find("EventSound(") and not s.find("EventSound(0)")
    s.click("Discard")


def t_log_folder(w):
    """The folder above the logs works too, and one that is not there or has no logs is told on the
    page. Taken out again, nothing is read from it."""
    auto = w.logs
    other = os.path.join(w.dir, "other", "logs")
    shutil.copytree(w.logs, other)
    w.logs = other
    path = 'Edit(Path(["p", "Game Logs Monitoring", "gameLogsDirectory"])'
    log = Log(w, NAMES[1])
    w.logs = auto
    w.start(
        new(
            Game_Logs_Monitoring=dict(
                monitoredEvents=events(
                    gateJumped=dict(color="2196F3"), warpDisrupted=dict(color="F2FF00")
                ),
                monitoringInterval=100,
            )
        )
    )
    s = Gui(w)
    s.page("Log sources")
    s.type(path, other + "x")
    assert s.has("This folder is not there")
    s.type(path, os.path.dirname(other))
    assert s.has("There are no logs of the game in this folder")
    s.type(path, other)
    assert not s.has("There are no logs") and not s.has("This folder is not there")
    s.apply()
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.8)
    log.write("(None) Jumping from Kino to Archee")
    until(lambda: edge(w, NAMES[1]) == "2196F3", "alert border")
    shutil.rmtree(auto)
    s.type(path, "")
    s.apply()
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.8)
    log.write(SCRAM)
    stays(lambda: edge(w, NAMES[1]) != "F2FF00", "alert from the old folder", 2.5)
    s.type(path, other)
    s.apply()
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.8)
    log.write(SCRAM)
    until(lambda: edge(w, NAMES[1]) == "F2FF00", "alert after the folder is back")


def t_log_folder_on_a_computer_that_is_off(w):
    """Windows gives up after 20 seconds; the settings window and the shortcuts do not wait for
    it."""
    w.start(new(Game_Logs_Monitoring=dict(gameLogsDirectory=r"\\192.0.2.1\logs")))
    s = Gui(w)
    start = time.time()
    s.page("Log sources")
    assert s.find(
        'Edit(Path(["p", "Game Logs Monitoring", "gameLogsDirectory"])'
    ) and not s.has("This folder is not there")
    w.focus(w.clients[NAMES[0]])
    w.tap("ctrl", "f13")
    w.active(NAMES[1])
    assert time.time() - start < 8, time.time() - start


def t_alerts(w):
    wav = os.path.join(w.dir, "a.wav")
    import wave

    with wave.open(wav, "wb") as f:
        f.setparams((1, 2, 22050, 0, "NONE", ""))
        f.writeframes(b"\0\0" * 11025)
    mp3 = os.path.join(w.dir, "b.mp3")
    with open(mp3, "wb") as f:
        f.write((b"\xff\xfb\x90\x00" + bytes(413)) * 40)  # one second of silence
    s = new(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(
                warpDisrupted=dict(color="F2FF00", sound=wav),
                gateJumped=dict(color="2196F3", sound=mp3),
            ),
            flashBorderInterval=60000,
            eventDisplayDuration=1500,
            monitoringInterval=100,
            showEventText=1,
            stopDisplayingOnSwitch=1,
        )
    )
    log = Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    log.write("(None) Jumping from Kino to Archee")
    until(lambda: edge(w, NAMES[1]) == "2196F3", "alert border")
    until(lambda: edge(w, NAMES[1]) != "2196F3", "it ends")
    assert edge(w, NAMES[2]) != "2196F3"
    log.write(
        "(combat) <color=0xffffffff><b>Warp scramble attempt</b> "
        "<color=0x77ffffff><font size=10>from</font> <b>Test Pilot</b> <font size=10>to <b>you!</b>"
    )
    until(lambda: edge(w, NAMES[1]) == "F2FF00", "second alert")
    w.tap("f14")
    w.active(NAMES[1])
    until(
        lambda: edge(w, NAMES[1]) == "E36A0D" and edge(w, NAMES[1], 5) != "F2FF00",
        "switching ends it",
    )
    time.sleep(0.6)
    assert not SOUND or not said(w)


def t_alert_on_a_busy_computer(w):
    """What the game writes while the program does not get to run for some seconds is still told."""
    log = Log(w, NAMES[1])
    w.start(
        looks(
            Game_Logs_Monitoring=dict(
                monitoredEvents=events(gateJumped=dict(color="2196F3")),
                flashBorderInterval=60000,
                monitoringInterval=100,
            )
        )
    )
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.8)
    with frozen(w.app.pid):
        time.sleep(2)
        log.write(JUMP)
        time.sleep(2.5)
    until(lambda: edge(w, NAMES[1]) == "2196F3", "alert")


def t_alerts_at_once(w):
    """Two alerts in one reading: both are heard, each kind once. A sound that is not there is told
    in the log."""
    s = new(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(
                warpDisrupted=dict(color="F2FF00", sound="no1.wav"),
                gateJumped=dict(color="2196F3", sound="no2.wav"),
            ),
            monitoringInterval=300,
        )
    )
    log = Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.8)
    scram = (
        "(combat) <b>Warp scramble attempt</b> from <b>Test Pilot</b> to <b>you!</b>"
    )
    log.write(
        "\r\n".join(
            [scram]
            + [
                f"[ {log.now()} ] {t}"
                for t in ("(None) Jumping from Kino to Archee", scram)
            ]
        )
    )
    time.sleep(1)
    said = open(os.path.join(w.dir, "EVE-X-diag.log")).read().count("sound could not")
    assert said == 2, said


def t_hidden_active_thumbnail(w):
    """It comes back while another program is active, so an alert is seen, and while the client is
    minimized."""
    s = new(
        Thumbnails_Behavior=dict(HideThumbForActiveWin=1),
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(gateJumped=dict(color="2196F3")),
            flashBorderInterval=60000,
            eventDisplayDuration=3000,
            monitoringInterval=100,
        ),
    )
    other = w.client("Other program", w.other)
    log = Log(w, NAMES[0])
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 4, "thumbnails")
    a = w.clients[NAMES[0]]
    w.focus(a)
    until(lambda: not visible(w.thumbs()[NAMES[0]]), "hidden")
    w.focus(other)
    until(lambda: visible(w.thumbs()[NAMES[0]]), "shown again")
    log.write("(None) Jumping from Kino to Archee")
    until(lambda: edge(w, NAMES[0]) == "2196F3", "alert border")
    w.focus(a)
    until(lambda: not visible(w.thumbs()[NAMES[0]]), "hidden again")
    w.click(NAMES[1])
    w.active(NAMES[1])
    until(
        lambda: visible(w.thumbs()[NAMES[0]]) and not visible(w.thumbs()[NAMES[1]]),
        "the other one",
    )


def t_alert_ends_on_return(w):
    """Also when the client was the one used last. An alert nobody saw does not hold back the next
    one."""
    s = new(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(
                gateJumped=dict(color="2196F3"), warpDisrupted=dict(color="F2FF00")
            ),
            flashBorderInterval=60000,
            eventDisplayDuration=20000,
            monitoringInterval=100,
            lastEventPriority=0,
            suppressFocusedEventSounds=0,
        )
    )
    other = w.client("Other program", w.other)
    log = Log(w, NAMES[0])
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 4, "thumbnails")
    a = w.clients[NAMES[0]]
    w.focus(a)
    time.sleep(0.5)
    w.focus(other)
    log.write("(None) Jumping from Kino to Archee")
    until(lambda: edge(w, NAMES[0]) == "2196F3", "alert border")
    w.focus(a)
    until(lambda: edge(w, NAMES[0]) == "E36A0D", "active")
    w.focus(other)
    time.sleep(1.5)
    assert edge(w, NAMES[0]) not in ("2196F3", "E36A0D"), "the alert has ended"
    w.focus(a)
    log.write("(None) Jumping from Kino to Archee")
    time.sleep(0.4)
    w.click(NAMES[1])
    w.active(NAMES[1])
    log.write(
        "(combat) <b>Warp scramble attempt</b> from <b>Test Pilot</b> to <b>you!</b>"
    )
    until(lambda: edge(w, NAMES[0]) == "F2FF00", "second alert")


def t_alert_of_two_windows(w):
    """A disconnected client and a new one of the same character: both show the alert."""
    w.client("EVE - " + NAMES[1])
    s = new(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(gateJumped=dict(color="2196F3")),
            flashBorderInterval=60000,
            eventDisplayDuration=3000,
            monitoringInterval=100,
        )
    )
    log = Log(w, NAMES[1])
    w.start(s, wait=False)
    mine = lambda: [
        h for h in wins("LpsBorder", w.app.pid) if title(u.GetWindow(h, 4)) == NAMES[1]
    ]
    until(lambda: w.app and len(mine()) == 2, "two windows")
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    there = lambda: [u.GetWindowRgnBox(h, W.RECT()) > 1 for h in mine()]
    assert there() == [False, False]
    log.write("(None) Jumping from Kino to Archee")
    until(lambda: there() == [True, True], "both")


def t_alert_and_active_border(w):
    s = new(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(gateJumped=dict(color="2196F3")),
            flashBorderInterval=60000,
            eventDisplayDuration=3000,
            monitoringInterval=100,
            supressForFocused=0,
        )
    )
    log = Log(w, NAMES[0])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    log.write("(None) Jumping from Kino to Archee")
    until(lambda: edge(w, NAMES[0], 5) == "2196F3", "inside")
    assert edge(w, NAMES[0]) == "E36A0D"


# ---------------------------------------------------------------- what is drawn on the thumbnails

u.WindowFromPoint.argtypes = [W.POINT]
for f in ("CreateCompatibleDC", "CreateCompatibleBitmap", "SelectObject"):
    getattr(g, f).restype = C.c_void_p
g.CreateCompatibleDC.argtypes = [W.HDC]
g.CreateCompatibleBitmap.argtypes = [W.HDC, C.c_int, C.c_int]
g.SelectObject.argtypes = [C.c_void_p, C.c_void_p]
g.DeleteObject.argtypes = g.DeleteDC.argtypes = [C.c_void_p]
g.BitBlt.argtypes = [C.c_void_p] + [C.c_int] * 4 + [W.HDC, C.c_int, C.c_int, W.DWORD]
g.GetDIBits.argtypes = [
    C.c_void_p,
    C.c_void_p,
    W.UINT,
    W.UINT,
    C.c_void_p,
    C.c_void_p,
    W.UINT,
]


def picture(h):
    """All pixels of a window as they are on the screen: {(x, y): color}."""
    x, y, a, b = rect(h)
    screen = u.GetDC(None)
    dc = g.CreateCompatibleDC(screen)
    bmp = g.CreateCompatibleBitmap(screen, a, b)
    old = g.SelectObject(dc, bmp)
    g.BitBlt(dc, 0, 0, a, b, screen, x, y, 0xCC0020)
    g.SelectObject(dc, old)
    head = (C.c_int32 * 10)(40, a, -b, 1 | 32 << 16)
    data = (C.c_uint32 * (a * b))()
    g.GetDIBits(dc, bmp, 0, b, data, head, 0)
    g.DeleteObject(bmp)
    g.DeleteDC(dc)
    u.ReleaseDC(None, screen)
    return {(i % a, i // a): f"{c & 0xFFFFFF:06X}" for i, c in enumerate(data)}


def ink(w, name, color, part=None):
    """Pixels of a color in a thumbnail without its border; part 0-2 = only the upper, middle or
    lower third."""
    h = w.thumbs()[name]
    _, _, a, b = rect(h)
    return {
        (x, y)
        for (x, y), c in picture(h).items()
        if c == color
        and 12 <= x < a - 12
        and 6 <= y < b - 6
        and part in (None, 3 * y // b)
    }


def rows(pixels):
    return max(y for _, y in pixels) - min(y for _, y in pixels) + 1


def columns(pixels):
    return max(x for x, _ in pixels) - min(x for x, _ in pixels) + 1


def looks(look=(), **sections):
    """Test settings with thumbnails that show nothing of what is behind them."""
    s = new(**sections)
    ts(s).update(ThumbnailOpacity=100, **dict(look))
    return s


SOUND = C.WinDLL("winmm").waveOutGetNumDevs() > 0  # the machines of GitHub have none


def said(w):
    return open(os.path.join(w.dir, "EVE-X-diag.log")).read().count("sound could not")


JUMP = "(None) Jumping from Kino to Archee"
SCRAM = "(combat) <b>Warp scramble attempt</b> from <b>Test Pilot</b> to <b>you!</b>"


def hit(damage, way, weapon="Gun"):
    return (
        f"(combat) <color=0xff00ffff><b>{damage}</b> <color=0x77ffffff><font size=10>{way}</font> "
        f"<b><color=0xffffffff>Test Target</b><font size=10><color=0x77ffffff> - {weapon} - Hits"
    )


def system(log, name):
    with open(log.chat, "a", encoding="utf-16-le", newline="") as f:
        f.write(
            f"\ufeff[ {log.now()} ] EVE System > Channel changed to Local : {name}\r\n"
        )


def t_alert_as_text(w):
    """The text of an alert, in both ways to write on a thumbnail. It has priority when there is
    little room."""
    for fit, color in ((1, "FFFFFF"), (0, "00FF80")):
        s = looks(
            dict(FitText=fit, ThumbnailTextColor=color, ThumbnailTextSize=16),
            Game_Logs_Monitoring=dict(
                monitoredEvents=events(gateJumped={}),
                eventDisplayDuration=1200,
                monitoringInterval=100,
                showEventText=1,
                flashBorderEnabled=0,
            ),
        )
        log = Log(w, NAMES[1])
        w.start(s)
        w.focus(w.clients[NAMES[0]])
        time.sleep(0.5)
        part = 1 if fit else 2
        assert ink(w, NAMES[1], color, 0) and not ink(w, NAMES[1], color, part), (
            "only the name"
        )
        b = edge(w, NAMES[1])
        log.write(JUMP)
        until(lambda: ink(w, NAMES[1], color, part), "the text")
        assert edge(w, NAMES[1]) == b, "no border when it is turned off"
        assert not ink(w, NAMES[2], color, part)
        until(lambda: not ink(w, NAMES[1], color, part), "it ends")
        w.stop()
        s["_Profiles"]["T"]["Game Logs Monitoring"]["showEventText"] = 0
        w.start(s)
        w.focus(w.clients[NAMES[0]])
        time.sleep(0.5)
        log.write(JUMP)
        stays(lambda: not ink(w, NAMES[1], color, part), "turned off", 0.7)
        w.stop()
    s["_Profiles"]["T"]["Game Logs Monitoring"].update(showEventText=1)
    s["_Profiles"]["T"]["Thumbnail Positions"][NAMES[1]]["height"] = 75
    system(log, "Kino")
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    until(lambda: ink(w, NAMES[1], color, 2), "system name")
    a = ink(w, NAMES[1], color)
    log.write(JUMP)
    until(
        lambda: (
            columns(ink(w, NAMES[1], color, 2))
            > 2 * columns(a & {p for p in a if p[1] > 40})
        ),
        "the alert instead of the system when there is room for one line",
    )


def t_own_text(w):
    """Size, color and margins of the text."""
    s = looks(
        dict(
            FitText=0,
            ThumbnailTextColor="00FF80",
            ThumbnailTextSize=10,
            ThumbnailTextMargins=dict(x=20, y=10),
        )
    )
    w.start(s)
    w.focus(w.clients[NAMES[1]])
    time.sleep(0.3)
    a = ink(w, NAMES[0], "00FF80")
    w.stop()
    ts(s).update(ThumbnailTextSize=20, ThumbnailTextMargins=dict(x=40, y=30))
    s["_Profiles"]["T"]["Custom Colors"] = dict(
        cColorActive=1,
        cColors=dict(
            CharNames=[NAMES[2]],
            TextColor=["FF20FF"],
            Bordercolor=["FFFFFF"],
            IABordercolor=["FFFFFF"],
        ),
    )
    w.start(s)
    w.focus(w.clients[NAMES[1]])
    time.sleep(0.3)
    b = ink(w, NAMES[0], "00FF80")
    assert rows(b) > 1.6 * rows(a), (rows(a), rows(b))
    left, top = (min(p[i] for p in b) - min(p[i] for p in a) for i in (0, 1))
    scale = u.GetDpiForSystem() / 96
    assert 17 * scale < left < 25 * scale and 18 * scale < top < 32 * scale, (left, top)
    assert ink(w, NAMES[2], "FF20FF") and not ink(w, NAMES[2], "00FF80"), (
        "own color of a character"
    )


def t_labels_and_other_names(w):
    """A label, a made-up name and the name kept on the login screen are what the thumbnail really
    shows."""
    look = lambda n: ink(w, n, "FFFFFF", 0)
    start = lambda **k: (
        w.start(looks(**k)),
        w.focus(w.clients[NAMES[3]]),
        time.sleep(0.3),
    )
    start()
    real = {n: look(n) for n in NAMES}
    assert len(set(map(frozenset, real.values()))) == 4
    w.stop()
    start(
        Thumbnails_Visuals=dict(
            CustomThumbnailNames=dict(Characters=NAMES[1], Names=NAMES[0])
        )
    )
    assert look(NAMES[1]) == real[NAMES[0]] and look(NAMES[2]) == real[NAMES[2]]
    w.stop()
    start(
        Thumbnails_Visuals=dict(
            AnonymizeThumbnails=1, AnonymousNames="\n".join(NAMES[:2])
        ),
        Tray_Menu_Settings=dict(TrayMenuShortcuts={"Anonymize Thumbnails": 1}),
    )
    made_up = lambda: all(
        look(n) != real[n] for n in NAMES[2:]
    )  # who gets which one is left to chance
    assert made_up() and {frozenset(look(n)) for n in NAMES} > {
        frozenset(real[n]) for n in NAMES[:2]
    }, "names from the list"
    assert w.menu("Anonymize Thumbnails")
    until(lambda: all(look(n) == real[n] for n in NAMES), "real names again")
    assert not w.menu("Anonymize Thumbnails")
    until(made_up, "made-up names")
    w.stop()
    for keep in (1, 0):
        start(Thumbnails_Behavior=dict(PreserveCharNameOnLogout=keep))
        h = w.clients[NAMES[1]]
        rename(h, "EVE")
        until(lambda: "" in w.thumbs(), "login screen")
        time.sleep(0.2)
        assert (look("") == real[NAMES[1]]) == bool(keep), keep
        rename(h, "EVE - " + NAMES[1])
        until(lambda: NAMES[1] in w.thumbs(), "back")
        w.stop()


def t_flashing_border(w):
    """The border changes at the chosen speed and is gone at the end."""
    s = looks(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(gateJumped=dict(color="2196F3")),
            flashBorderInterval=400,
            eventDisplayDuration=2600,
            monitoringInterval=100,
        )
    )
    log = Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    log.write(JUMP)
    until(lambda: edge(w, NAMES[1]) == "2196F3", "alert")
    seen, end = [True], time.perf_counter() + 2.4
    while time.perf_counter() < end:
        if (now := edge(w, NAMES[1]) == "2196F3") != seen[-1]:
            seen.append(now)
        time.sleep(0.01)
    assert 5 <= len(seen) <= 7, f"{len(seen)} changes in 2.4 s"
    time.sleep(0.5)
    stays(lambda: edge(w, NAMES[1]) != "2196F3", "it has ended", 0.6)
    seen, end = (
        [False],
        time.perf_counter() + 2.4,
    )  # the same alert again and again: it goes on flashing
    while time.perf_counter() < end:
        log.write(JUMP)
        for _ in range(8):
            if (now := edge(w, NAMES[1]) == "2196F3") != seen[-1]:
                seen.append(now)
            time.sleep(0.01)
    assert 5 <= len(seen) <= 8, f"{len(seen)} changes in 2.4 s with new alerts"
    w.stop()
    g = s["_Profiles"]["T"]["Game Logs Monitoring"]
    g.update(
        monitoredEvents=events(
            gateJumped=dict(color="2196F3"), decloaked=dict(color="2196F3")
        ),
        flashBorderInterval=300,
        monitoringInterval=250,
    )
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    seen, end = [False], time.perf_counter() + 2.4  # two kinds by turns
    while time.perf_counter() < end:
        log.write(JUMP)
        log.write("(notify) Your cloak deactivates")
        for _ in range(8):
            if (now := edge(w, NAMES[1]) == "2196F3") != seen[-1]:
                seen.append(now)
            time.sleep(0.01)
    assert len(seen) >= 5, f"{len(seen)} changes in 2.4 s with two kinds"


def t_two_alerts_in_a_row(w):
    """The newest alert or the first one until it ends. Both can be heard."""
    for latest, color in ((1, "F2FF00"), (0, "2196F3")):
        s = looks(
            Game_Logs_Monitoring=dict(
                monitoredEvents=events(
                    gateJumped=dict(color="2196F3", sound="no1.wav"),
                    warpDisrupted=dict(color="F2FF00", sound="no2.wav"),
                ),
                flashBorderInterval=60000,
                eventDisplayDuration=1500,
                monitoringInterval=100,
                lastEventPriority=latest,
            )
        )
        log = Log(w, NAMES[1])
        w.start(s)
        w.focus(w.clients[NAMES[0]])
        time.sleep(0.5)
        n = said(w)
        log.write(JUMP)
        until(lambda: edge(w, NAMES[1]) == "2196F3", "first")
        time.sleep(0.4)
        log.write(SCRAM)
        until(lambda: said(w) == n + 2, lambda: f"both sounds, not {said(w) - n}")
        time.sleep(0.2)
        assert edge(w, NAMES[1]) == color, latest
        until(lambda: edge(w, NAMES[1]) not in ("2196F3", "F2FF00"), "it ends")
        w.stop()


def t_alert_border_of_the_active_client(w):
    for mode, (outside, inside) in {
        2: ("2196F3", "E36A0D"),
        3: ("2196F3", None),
    }.items():
        s = looks(
            Thumbnails_Visuals=dict(EventActiveBorderMode=mode),
            Game_Logs_Monitoring=dict(
                monitoredEvents=events(gateJumped=dict(color="2196F3")),
                flashBorderInterval=60000,
                eventDisplayDuration=800,
                monitoringInterval=100,
                supressForFocused=0,
            ),
        )
        log = Log(w, NAMES[0])
        w.start(s)
        w.focus(w.clients[NAMES[0]])
        time.sleep(0.5)
        assert edge(w, NAMES[0]) == "E36A0D"
        log.write(JUMP)
        until(lambda: edge(w, NAMES[0]) == outside, "alert")
        assert (
            edge(w, NAMES[0], 5) == inside
            if inside
            else edge(w, NAMES[0], 5) not in ("2196F3", "E36A0D")
        ), mode
        until(
            lambda: edge(w, NAMES[0]) == "E36A0D" and edge(w, NAMES[0], 5) != "E36A0D",
            "as before",
        )
        w.stop()


def t_inactive_borders(w):
    s = looks(
        dict(
            ShowAllColoredBorders=1,
            InactiveClientBorderColor="10C020",
            InactiveClientBorderthickness=7,
            ClientHighligtBorderthickness=3,
        )
    )
    s["_Profiles"]["T"]["Custom Colors"] = dict(
        cColorActive=1,
        cColors=dict(
            CharNames=[NAMES[2]],
            TextColor=["FFFFFF"],
            Bordercolor=["FF20FF"],
            IABordercolor=["2020FF"],
        ),
    )
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.3)
    look = lambda n: [edge(w, n, i) for i in (0, 2, 3, 6, 7)]
    assert look(NAMES[1]) == ["10C020"] * 4 + ["2D1B33"], look(NAMES[1])
    assert look(NAMES[2]) == ["2020FF"] * 4 + ["13332B"], look(NAMES[2])
    assert look(NAMES[0]) == ["E36A0D"] * 2 + ["1B2A41"] * 3, look(NAMES[0])
    w.click(NAMES[2])
    w.active(NAMES[2])
    until(
        lambda: edge(w, NAMES[2]) == "FF20FF" and edge(w, NAMES[0]) == "10C020",
        "the other way round",
    )


def t_inactive_border_after_leaving(w):
    """Without a border around the active client its thumbnail is like the others as soon as another
    program is used."""
    s = looks(
        dict(
            ShowClientHighlightBorder=0,
            ShowAllColoredBorders=1,
            InactiveClientBorderColor="10C020",
            HideThumbnailsOnLostFocus=0,
        ),
        Thumbnails_Visuals=dict(UnfocusedBorderClearDelay=10000),
    )
    o = w.client("Other", w.other)
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    until(lambda: edge(w, NAMES[1]) == "10C020" != edge(w, NAMES[0]), "only the others")
    w.focus(o)
    until(lambda: edge(w, NAMES[0]) == "10C020", "like the others")


def t_dps_settings(w):
    """Incoming damage, the lowest values that are shown, and nothing for the client in use."""
    s = looks(
        DPS_Monitoring=dict(
            incomingDPSEnabled=1,
            incomingDPSThreshold=20,
            outgoingDPSEnabled=1,
            outgoingDPSThreshold=100,
            dpsAverageSeconds=10,
            hideDPSForFocused=1,
            showIncomingDPSResistances=0,
        ),
        Game_Logs_Monitoring=dict(monitoringInterval=100),
    )
    logs = [Log(w, n) for n in NAMES[:3]]
    w.start(s)
    w.focus(w.clients[NAMES[3]])
    time.sleep(0.5)
    look = lambda n: ink(w, n, "FFFFFF", 1)
    logs[0].write(hit(500, "from"))
    logs[1].write(hit(500, "to"))
    logs[2].write(hit(100, "from"))
    until(lambda: look(NAMES[0]), "incoming")
    time.sleep(0.4)
    assert not look(NAMES[1]) and not look(NAMES[2]), "below the lowest value"
    one = columns(look(NAMES[0]))
    logs[1].write(hit(900, "to"))
    logs[0].write(hit(5000, "to"))
    until(lambda: look(NAMES[1]), "outgoing")
    until(lambda: columns(look(NAMES[0])) > one, "both")
    w.focus(w.clients[NAMES[0]])
    until(lambda: not look(NAMES[0]), "hidden for the client in use")
    assert look(NAMES[1])
    w.focus(w.clients[NAMES[3]])
    until(lambda: look(NAMES[0]), "shown again")
    until(lambda: not look(NAMES[0]), "it ends", 12)


def t_system_colors(w):
    """The same color for the same system, another one for another system."""
    from collections import Counter

    s = looks(Game_Logs_Monitoring=dict(systemColorsEnabled=1))
    logs = [Log(w, n) for n in NAMES[:3]]
    [system(l, n) for l, n in zip(logs, ("Kino", "Archee", "Kino"))]
    w.start(s)
    w.focus(w.clients[NAMES[3]])
    back = ("1B2A41", "2D1B33", "13332B")

    def color(i):
        h = w.thumbs()[NAMES[i]]
        c = Counter(
            c
            for (x, y), c in picture(h).items()
            if 12 < x < 248 and 100 < y < 144 and c != back[i]
        )
        return c.most_common(1)[0][0] if c else None

    until(lambda: all(color(i) for i in range(3)), "system names")
    time.sleep(0.3)
    a, b, c = map(color, range(3))
    assert a == c != b and "FFFFFF" not in (a, b), (a, b, c)
    system(logs[1], "Kino")
    until(lambda: color(1) == a, "the color changes with the system")


def t_chosen_characters_only(w):
    s = looks(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(gateJumped=dict(color="2196F3", sound="no1.wav")),
            flashBorderInterval=60000,
            eventDisplayDuration=3000,
            monitoringInterval=100,
            monitorOnlySelectedChars=1,
            charsToMonitor=[NAMES[2].upper()],
        )
    )
    a, b = Log(w, NAMES[1]), Log(w, NAMES[2])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    a.write(JUMP)
    time.sleep(0.5)
    b.write(JUMP)
    until(lambda: edge(w, NAMES[2]) == "2196F3", "the chosen one")
    until(lambda: said(w), "sound")
    time.sleep(0.2)
    assert edge(w, NAMES[1]) != "2196F3" and said(w) == 1


def t_shooting_stopped(w):
    s = looks(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(stoppedShooting=dict(color="2196F3")),
            flashBorderInterval=60000,
            eventDisplayDuration=1000,
            monitoringInterval=100,
            shootingInterval=1500,
        )
    )
    log = Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    on = lambda: edge(w, NAMES[1]) == "2196F3"
    for _ in range(4):
        log.write(hit(50, "to"))
        stays(lambda: not on(), "still shooting", 0.7)
    t = time.perf_counter()
    until(on, "stopped", 2)
    assert time.perf_counter() - t > 0.4
    until(lambda: not on(), "it ends")
    stays(lambda: not on(), "told once", 2)


def t_sound_settings(w):
    """Which sounds are played: not again within the chosen time, none for the client in use, at
    most the chosen number at once."""
    logs = dict(
        monitoredEvents=events(gateJumped=dict(sound="no1.wav")),
        monitoringInterval=100,
        suppressFocusedEventSounds=1,
        supressForFocused=0,
        flashBorderInterval=60000,
        eventDisplayDuration=3000,
    )
    s = looks(Game_Logs_Monitoring=logs)
    s["global_Settings"]["SoundRepeatTimeout"] = 1500
    a, b = Log(w, NAMES[0]), Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    b.write(JUMP)
    until(lambda: said(w) == 1, "sound")
    time.sleep(0.3)
    b.write(JUMP)
    time.sleep(0.5)
    assert said(w) == 1, "not again so soon"
    time.sleep(1)
    b.write(JUMP)
    until(lambda: said(w) == 2, "again")
    time.sleep(1.6)
    a.write(JUMP)
    until(lambda: edge(w, NAMES[0], 5) != "1B2A41", "the client in use shows it")
    time.sleep(0.3)
    assert said(w) == 2, "without a sound"


def t_alert_details(w):
    """A double-click on an event opens its details. Color, sound and volume can be changed there
    and in the list."""
    c = looks(
        Game_Logs_Monitoring=dict(
            gameLogsMonitoringEnabled=1,
            monitoredEvents=events(
                gateJumped=dict(sound="no1.wav", color="2196F3", soundVolume=100)
            ),
        )
    )
    c["global_Settings"]["SoundLibrary"] = ["no1.wav", "no2.wav"]
    w.start(c)
    s = Gui(w)
    w.focus(s.h)
    s.page("Event alerts")
    n = [i[6] for i in s.items() if i[5].startswith("Switch(")].index(
        s.find(
            'Toggle(Path(["p", "Game Logs Monitoring", "monitoredEvents", "gateJumped"'
        )[6]
    )
    row = f"Event({n})"
    at = lambda: move(*on_page(s, row, 0.3))
    at()
    mouse(2)
    mouse(4)
    assert not s.find("Back")
    time.sleep(0.8)
    mouse(2)
    mouse(4)
    assert not s.find("Back"), "two slow clicks"
    time.sleep(0.8)
    for _ in range(2):
        mouse(2)
        mouse(4)
    assert s.find("Back") and s.has('Heading("Gate jump")')
    volume = '(Path(["p", "Game Logs Monitoring", "monitoredEvents", "gateJumped", "soundVolume"])'
    s.type("Edit" + volume, "120")
    s.pick(f"EventSound({n})", "no2.wav")
    s.click("PlayEvent(")
    assert s.has("The file no2.wav is not there.")
    s.click("Back")
    assert not s.find("Back") and s.has('Text("no2.wav")') and s.has('Text("120%")')
    s.click(row)
    s.click("EventColor", False)
    d = until(lambda: box(w), "colors")
    time.sleep(0.4)
    for i, v in ((706, "16"), (707, "32"), (708, "48")):
        b = C.create_unicode_buffer(v)
        u.SendMessageW(u.GetDlgItem(d, i), 0xC, 0, C.addressof(b))
    u.PostMessageW(d, 0x111, 1, 0)
    until(lambda: not box(w), "closed")
    time.sleep(0.2)
    s.apply()
    e = lambda: w.profile()["Game Logs Monitoring"]["monitoredEvents"]["gateJumped"]
    until(
        lambda: (
            (e()["color"], e()["sound"], int(e()["soundVolume"]))
            == ("102030", "no2.wav", 120)
        ),
        lambda: str(e()),
    )
    s.click("EditEvent")
    assert s.find("Back") and s.find("Slide" + volume)
    s.pick(f"EventSound({n})", "No sound")
    assert not s.find("PlayEvent(") and not s.find("Slide" + volume)
    s.page("Event alerts")
    assert not s.find("Back"), "the list again"
    s.page("Sounds")
    s.click('Toggle(Path(["p", "Game Logs Monitoring", "speakAlerts"])')
    s.page("Event alerts")
    s.click("EditEvent")
    assert s.find("Slide" + volume), "also the volume of the voice"
    s.page("Sounds")
    s.click("Play(1)")
    assert s.has("The file no2.wav is not there.")
    s.click("Remove(Library, 0)")
    s.click("Play(0)")
    assert s.has("The file no2.wav is not there.")
    s.apply()
    until(
        lambda: (
            w.saved()["global_Settings"]["SoundLibrary"] == ["no2.wav"]
            and e()["sound"] == ""
        ),
        lambda: str(e()),
    )


def t_first_alert_with_many_sounds(w):
    """Keep the first alert, no pause between sounds: many equal lines in one reading are one
    sound."""
    s = looks(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(
                gateJumped=dict(color="2196F3"), warpDisrupted=dict(sound="no.wav")
            ),
            monitoringInterval=300,
            lastEventPriority=0,
            eventDisplayDuration=5000,
        )
    )
    s["global_Settings"]["SoundRepeatTimeout"] = 0
    log = Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    log.write(JUMP)
    time.sleep(0.5)
    log.write("\r\n".join([SCRAM] + [f"[ {log.now()} ] {SCRAM}"] * 4))
    time.sleep(0.8)
    assert said(w) == 1, said(w)
    log.write(SCRAM)
    until(lambda: said(w) == 2, "the next reading")


def t_alert_stays_after_apply(w):
    s = looks(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(gateJumped=dict(color="2196F3")),
            flashBorderInterval=60000,
            eventDisplayDuration=3500,
            monitoringInterval=100,
            showEventText=1,
        )
    )
    log = Log(w, NAMES[1])
    w.start(s)
    g_ = Gui(w)
    u.SetWindowPos(g_.h, None, 100, 300, 0, 0, 0x15)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    log.write(JUMP)
    until(lambda: edge(w, NAMES[1]) == "2196F3", "alert")
    g_.type(
        'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])', "6"
    )
    g_.apply()
    until(
        lambda: edge(w, NAMES[1], 5) == "2196F3" and ink(w, NAMES[1], "FFFFFF", 1),
        "still there",
    )
    until(
        lambda: edge(w, NAMES[1]) != "2196F3" and not ink(w, NAMES[1], "FFFFFF", 1),
        "it ends in time",
        4,
    )


def t_logs_kept_open(w):
    """The game does not close its log files."""
    s = looks(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(gateJumped=dict(color="2196F3")),
            flashBorderInterval=60000,
            eventDisplayDuration=800,
            monitoringInterval=100,
        ),
        DPS_Monitoring=dict(outgoingDPSEnabled=1, outgoingDPSThreshold=0),
    )
    log = Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    with (
        open(log.game, "a", newline="") as a,
        open(log.chat, "a", encoding="utf-16-le", newline="") as b,
    ):
        say = lambda f, text: (f.write(text + "\r\n"), f.flush())
        say(b, f"\ufeff[ {log.now()} ] EVE System > Channel changed to Local : Kino")
        until(lambda: ink(w, NAMES[1], "FFFFFF", 2), "system", 4)
        for _ in range(2):
            say(a, f"[ {log.now()} ] {JUMP}")
            until(lambda: edge(w, NAMES[1]) == "2196F3", "alert", 1)
            until(lambda: edge(w, NAMES[1]) != "2196F3", "it ends")
        say(a, f"[ {log.now()} ] {hit(500, 'to')}")
        until(lambda: ink(w, NAMES[1], "FFFFFF", 1), "DPS", 1)


def t_kinds_of_sound_files(w):
    """8, 16 and 24 bits, float, and names with special characters."""
    import struct

    def wav(name, tag, channels, bits):
        size = channels * bits // 8
        data = (b"\x80" if bits == 8 else b"\0") * size * 4410
        head = struct.pack("<HHIIHH", tag, channels, 22050, 22050 * size, size, bits)
        f = os.path.join(w.dir, name)
        open(f, "wb").write(
            b"RIFF"
            + struct.pack("<I", 36 + len(data))
            + b"WAVEfmt "
            + struct.pack("<I", 16)
            + head
            + b"data"
            + struct.pack("<I", len(data))
            + data
        )
        return f

    files = [
        wav("8 bit.wav", 1, 1, 8),
        wav("a#b.wav", 1, 2, 16),
        wav("a%20b.wav", 1, 1, 24),
        wav("\u00fc\u0142.wav", 3, 2, 32),
        wav("48.wav", 1, 2, 16),
    ]
    kinds = {
        "gateJumped": JUMP,
        "warpDisrupted": SCRAM,
        "decloaked": "Your cloak deactivates",
        "fleetRegrouped": "Regrouping",
        "undockedFromNPCStation": "Undocking from Station",
        "conduited": "A Conduit Field activated by",
    }
    s = looks(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(
                **{
                    k: dict(sound=f, color=f"20{i}0FF")
                    for i, (k, f) in enumerate(zip(kinds, files + ["no.wav"]))
                }
            ),
            monitoringInterval=100,
            flashBorderInterval=60000,
        )
    )
    s["global_Settings"].update(MaxSimultaneousSounds=16, SoundRepeatTimeout=0)
    log = Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    for i, text in enumerate(kinds.values()):
        log.write(text)
        until(lambda: edge(w, NAMES[1]) == f"20{i}0FF", f"alert {i}")
        time.sleep(0.5)
        assert not SOUND or said(w) == (i == 5), files[i : i + 1]


def t_changes_behind_a_hidden_thumbnail(w):
    """Text and border are right at once when the thumbnails come back."""
    s = looks(
        dict(
            HideThumbnailsOnLostFocus=1,
            ShowAllColoredBorders=1,
            InactiveClientBorderColor="10C020",
        )
    )
    log = Log(w, NAMES[1])
    system(log, "Kino")
    other = w.client("Other program", w.other)
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 4, "thumbnails")
    w.focus(w.clients[NAMES[1]])
    until(lambda: ink(w, NAMES[1], "FFFFFF", 2), "system")
    a = ink(w, NAMES[1], "FFFFFF", 2)
    w.focus(other)
    until(lambda: not any(map(visible, w.thumbs().values())), "hidden")
    system(log, "Otela")
    time.sleep(1.5)
    w.focus(w.clients[NAMES[0]])
    until(lambda: visible(w.thumbs()[NAMES[1]]), "back")
    time.sleep(0.1)
    b = ink(w, NAMES[1], "FFFFFF", 2)
    assert (
        b and a != b and edge(w, NAMES[1]) == "10C020" and edge(w, NAMES[0]) == "E36A0D"
    )


def t_hidden_borders_of_login_screens(w):
    """While another program is in front login screens stay without a border, also the one used
    last."""
    s = looks(dict(HideThumbnailsOnLostFocus=1, ShowAllColoredBorders=1))
    a, b = w.client("EVE"), w.client("EVE")
    w.clients.pop("EVE")
    other = w.client("Other program", w.other)
    w.start(s, wait=False)
    until(
        lambda: w.app and w.main() and len(wins("LpsThumb", w.app.pid)) == 6,
        "thumbnails",
    )
    borders = lambda: sum(map(visible, wins("LpsBorder", w.app.pid)))
    w.focus(a)
    until(lambda: borders() == 6, "all borders")
    w.focus(other)
    until(lambda: borders() == 0, "hidden")
    stays(lambda: borders() == 0, "stay hidden", 1.2)
    assert sum(map(visible, wins("LpsThumb", w.app.pid))) == 2
    w.focus(b)
    until(lambda: borders() == 6, "back")


def t_every_kind_of_alert(w):
    """The lines of the game that stand for an alert, each with its own color."""
    lines = dict(
        underAttackByPlayer=hit(5, "from").replace(
            "Test Target", "Test Pilot[CORP](Rifter)"
        ),
        underAttackByNPC=hit(5, "from").replace(
            "Test Target", "'Screaming' Dewak Humfry"
        ),
        engagedWithFactionBSNPC=hit(5, "to").replace(
            "Test Target", "Domination Cherubim"
        ),
        engagedWithOfficerNPC=hit(5, "to").replace("Test Target", "Gotan Kreiss"),
        engagedWithCapitalNPC=hit(5, "to").replace("Test Target", "Domination Titan"),
        warpDisrupted=SCRAM,
        decloaked="(notify) Your cloak deactivates due to proximity to a nearby Stargate",
        gateJumped=JUMP,
        undockedFromNPCStation="(None) Undocking from Test Station to Kino solar system",
        conduited="(notify) A Conduit Field activated by Test Pilot",
        fleetInvited="(question) Test Pilot wants you to join their fleet",
        fleetWarped="(notify) Following Test Pilot in warp",
        fleetRegrouped="(notify) Regrouping to Test Pilot",
        convoRequest="(None) Test Pilot is inviting you to a conversation",
        crystalBroke="(notify) Laser deactivates due to the destruction of the crystal",
        miningStopped="(notify) Miner deactivates as it finds the asteroid a pale shadow of its former glory",
        miningBayIsFull="(notify) Ship has completed operations",
    )
    colors = {k: f"20{i:02X}F0" for i, k in enumerate(lines)}
    s = looks(
        Game_Logs_Monitoring=dict(
            monitoredEvents=events(**{k: dict(color=c) for k, c in colors.items()}),
            flashBorderInterval=60000,
            eventDisplayDuration=20000,
            monitoringInterval=100,
        )
    )
    log = Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.5)
    for k, line in lines.items():
        log.write(line)
        until(
            lambda: edge(w, NAMES[1]) == colors[k],
            lambda: f"{k}, it is {edge(w, NAMES[1])}",
            1.5,
        )


def t_switched_off(w):
    """Options in the other position than in the other tests."""
    logs = dict(
        monitoredEvents=events(gateJumped=dict(color="2196F3", sound="no.wav")),
        flashBorderInterval=60000,
        eventDisplayDuration=1800,
        monitoringInterval=100,
        supressForFocused=1,
    )
    s = looks(
        Game_Logs_Monitoring=dict(
            logs, stopDisplayingOnSwitch=0, systemTrackingEnabled=0
        ),
        Thumbnails_Behavior=dict(PreserveThumbPosOnLogout=0),
        Hotkeys_Settings=dict(PreserveHotkeysOnLogout=0),
    )
    s["global_Settings"].update(
        SoundRepeatTimeout=0,
        ThumbnailStartLocation=dict(x=300, y=500, width=240, height=130),
    )
    log, two = Log(w, NAMES[0]), Log(w, NAMES[1])
    system(two, "Kino")
    w.start(s)
    a = w.clients[NAMES[0]]
    w.focus(a)
    time.sleep(0.8)
    log.write(JUMP)
    stays(
        lambda: "2196F3" not in (edge(w, NAMES[0]), edge(w, NAMES[0], 5)),
        "none on the active client",
        0.6,
    )
    assert not ink(w, NAMES[1], "FFFFFF", 2), "no system"
    two.write(JUMP)
    until(lambda: edge(w, NAMES[1]) == "2196F3", "alert")
    w.focus(w.clients[NAMES[1]])
    w.focus(w.clients[NAMES[2]])
    time.sleep(0.2)
    assert edge(w, NAMES[1]) == "2196F3", "it does not end with a switch"
    until(lambda: edge(w, NAMES[1]) != "2196F3", "it ends in time")
    h = w.clients[NAMES[1]]
    rename(h, "EVE")
    until(
        lambda: "" in w.thumbs() and rect(w.thumbs()[""]) == (300, 500, 240, 130),
        "the start position",
    )
    w.tap("f14")
    stays(
        lambda: fg() == w.clients[NAMES[2]], "the shortcut is gone with the character"
    )
    w.stop()
    rename(h, "EVE - " + NAMES[1])
    s["_Profiles"]["T"]["Game Logs Monitoring"]["gameLogsMonitoringEnabled"] = 0
    n = said(w)
    w.start(s)
    w.focus(a)
    time.sleep(0.5)
    two.write(JUMP)
    stays(lambda: edge(w, NAMES[1]) != "2196F3", "the logs are not read", 0.7)
    assert said(w) == n


def t_opacity(w):
    s = looks(dict(ShowAllColoredBorders=1, InactiveClientBorderColor="10C020"))
    at = lambda: (lambda r: color_at(r[0] + 33, r[1] + 120))(rect(w.thumbs()[NAMES[1]]))
    seen = {}
    for n in (100, 50, 0):
        ts(s)["ThumbnailOpacity"] = n
        w.start(s)
        w.focus(w.clients[NAMES[0]])
        time.sleep(0.4)
        seen[n] = at()
        assert ink(w, NAMES[1], "FFFFFF", 0) and edge(w, NAMES[1]) == "10C020", (
            f"text and border at {n} %"
        )
        w.stop()
    time.sleep(0.2)
    assert (
        seen[100] == "2D1B33"
        and seen[50] not in (seen[100], seen[0])
        and seen[0] != seen[100]
    ), seen


def t_dps_order_and_types(w):
    """Which one comes first, the damage types and the time of the average."""
    look = {}
    for order, types, seconds in ((1, 0, 10), (2, 0, 10), (1, 1, 10), (1, 0, 1)):
        s = looks(
            DPS_Monitoring=dict(
                incomingDPSEnabled=1,
                incomingDPSThreshold=0,
                outgoingDPSEnabled=1,
                outgoingDPSThreshold=0,
                dpsDisplayOrder=order,
                showIncomingDPSResistances=types,
                dpsAverageSeconds=seconds,
            ),
            Game_Logs_Monitoring=dict(monitoringInterval=100),
        )
        log = Log(w, NAMES[1])
        w.start(s)
        w.focus(w.clients[NAMES[0]])
        time.sleep(0.5)
        log.write(
            "\r\n".join(
                [
                    hit(700, "from", "Scourge Heavy Missile"),
                    f"[ {log.now()} ] {hit(900, 'to')}",
                ]
            )
        )
        until(lambda: ink(w, NAMES[1], "FFFFFF", 1), "DPS", 1.5)
        time.sleep(0.15)
        look[order, types, seconds] = frozenset(ink(w, NAMES[1], "FFFFFF", 1))
        w.stop()
        time.sleep(1.1)
    assert len(set(look.values())) == 4 and columns(look[1, 0, 10]) == columns(
        look[2, 0, 10]
    ), {k: (len(v), columns(v)) for k, v in look.items()}


# ---------------------------------------------------------------- more options, the tray menu and bad timing


def t_always_on_top(w):
    for top in (1, 0):
        s = looks(
            dict(ShowThumbnailsAlwaysOnTop=top),
            Tray_Menu_Settings=dict(
                TrayMenuShortcuts={"Show Thumbnails Always on Top": 1}
            ),
        )
        x, y, *_ = rect(w.clients[NAMES[0]])
        s["_Profiles"]["T"]["Thumbnail Positions"][NAMES[1]].update(
            x=x + 100, y=y + 100
        )
        w.start(s)
        a = w.clients[NAMES[0]]
        t = lambda: w.thumbs()[NAMES[1]]
        on = lambda: at_point(*middle(t())) != a
        w.focus(w.clients[NAMES[2]])
        w.focus(a)
        time.sleep(0.4)
        assert on() == bool(top), top
        assert w.menu("Show Thumbnails Always on Top") == bool(top)
        w.focus(w.clients[NAMES[2]])
        w.focus(a)
        time.sleep(0.4)
        assert on() != bool(top), f"changed in the menu from {top}"
        w.stop()


def t_clients_that_stay_open(w):
    """Excluded clients and the ones of the Quick Group can be left out of closing all."""
    s = new(
        Hotkeys_Settings=dict(DontCloseDisabledClients=1, DontCloseQuickGroupClients=1)
    )
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    shift_click(w, NAMES[1])
    shift_click(w, NAMES[2], True)
    w.menu("Close all EVE Clients")
    until(lambda: not any(u.IsWindow(w.clients[NAMES[i]]) for i in (0, 3)), "closed")
    time.sleep(0.4)
    assert all(u.IsWindow(w.clients[NAMES[i]]) for i in (1, 2))
    w.stop()
    [w.clients.pop(NAMES[i]) for i in (0, 3)]
    s["_Profiles"]["T"]["Hotkeys Settings"].update(
        DontCloseDisabledClients=0, DontCloseQuickGroupClients=0
    )
    w.start(s)
    w.focus(w.clients[NAMES[1]])
    shift_click(w, NAMES[1])
    shift_click(w, NAMES[2], True)
    w.menu("Close all EVE Clients")
    until(lambda: not any(map(u.IsWindow, w.clients.values())), "all closed")
    w.clients = {}


def t_quick_group_options(w):
    keys = dict(
        QuickGroupHotkey="F17", QuickGroupColor="00ffff", dynamicGroupsColor="ff00ff"
    )
    start = lambda **k: (
        w.start(looks(Hotkeys_Settings=dict(keys, **k))),
        w.focus(w.clients[NAMES[3]]),
    )
    again = lambda n: (
        rename(w.clients[n], "EVE"),
        until(lambda: "" in w.thumbs(), "login screen"),
        time.sleep(0.2),
        rename(w.clients[n], "EVE - " + n),
        until(lambda: n in w.thumbs(), "back"),
        time.sleep(0.3),
    )
    start(
        QuickGroupSortOrder="Name",
        QuickGroupIgnoredInOtherGroups=0,
        PreserveQuickGroupOnLogout=1,
    )
    [shift_click(w, NAMES[i], True) for i in (2, 0, 1)]
    for n in (0, 1, 2, 0):
        w.tap("f17")
        w.active(NAMES[n])
        time.sleep(0.1)
    a = w.clients[NAMES[1]]
    rename(a, "EVE")
    until(lambda: "" in w.thumbs(), "login screen")
    w.tap("f17")
    until(lambda: fg() == a, "its turn also on the login screen")
    rename(a, "EVE - " + NAMES[1])
    until(lambda: NAMES[1] in w.thumbs(), "back")
    time.sleep(0.2)
    w.focus(w.clients[NAMES[0]])
    w.tap("ctrl", "f13")
    w.active(NAMES[1])
    again(NAMES[2])
    assert edge(w, NAMES[2]) == "00FFFF", "still in the Quick Group"
    w.stop()
    start(PreserveQuickGroupOnLogout=0, PreserveDisabledOnLogout=0)
    shift_click(w, NAMES[2], True)
    shift_click(w, NAMES[1])
    until(
        lambda: edge(w, NAMES[2]) == "00FFFF" and edge(w, NAMES[1]) == "FF00FF",
        "marked",
    )
    [again(NAMES[i]) for i in (1, 2)]
    assert edge(w, NAMES[2]) != "00FFFF" and edge(w, NAMES[1]) != "FF00FF", (
        "not after a logout"
    )


def t_order_of_login_screens(w):
    late = [w.client("EVE")]
    time.sleep(1.1)
    late.append(w.client("EVE"))
    time.sleep(1.1)
    late.append(w.client("EVE"))
    w.clients.pop("EVE")
    for oldest in (1, 0):
        w.start(
            new(
                Hotkeys_Settings=dict(
                    Login_Screen_Cycle_Hotkey="F19", LoginScreenCycleDirection=oldest
                )
            ),
            wait=False,
        )
        until(
            lambda: w.app and w.main() and len(wins("LpsThumb", w.app.pid)) == 7,
            "thumbnails",
            5,
        )
        w.focus(w.clients[NAMES[0]])
        for h in late if oldest else late[::-1]:
            w.tap("f19")
            until(lambda: fg() == h, f"{'oldest' if oldest else 'newest'} first")
            time.sleep(0.15)
        w.stop()


def t_commands_of_the_tray_menu(w):
    """The switches in the menu do what they say, also after the program is started again."""
    names = (
        "Lock Thumbnail Positions",
        "Minimize Inactive Clients",
        "Don't Close Active Client",
        "Auto Save Thumbnail Positions",
        "Suspend All Hotkeys",
        "Pause Live Previews",
        "Click Through Thumbnails",
    )
    s = looks(Tray_Menu_Settings=dict(TrayMenuShortcuts={n: 1 for n in names}))
    w.start(s)
    a = w.clients[NAMES[0]]
    w.focus(a)
    w.menu("Pause Live Previews")
    until(lambda: not any(map(visible, w.thumbs().values())), "paused")
    assert w.menu("Pause Live Previews")
    until(lambda: all(map(visible, w.thumbs().values())), "on again")
    time.sleep(0.2)
    x, y, *_ = rect(w.thumbs()[NAMES[2]])
    assert color_at(x + 130, y + 60) == "13332B", "with a picture"
    w.menu("Suspend All Hotkeys")
    w.focus(a)
    w.tap("f14")
    stays(lambda: fg() == a, "suspended")
    assert w.menu("Suspend All Hotkeys")
    w.focus(a)
    w.tap("f14")
    w.active(NAMES[1])
    w.focus(a)
    for n in names[:4]:
        assert not w.menu(n), n
    p = until(
        lambda: (
            (p := w.profile())
            and p["Thumbnails Behavior"].get("AutoSaveThumbnailPositions")
            and p
        ),
        "saved",
    )
    assert (
        p["Client Settings"]["MinimizeInactiveClients"]
        and p["Client Settings"]["dontCloseActiveClient"]
        and p["Thumbnails Behavior"]["LockThumbnailPositions"]
    )
    w.stop()
    w.start(keep=True)
    w.focus(a)
    r = rect(w.thumbs()[NAMES[1]])
    c = w.center(NAMES[1])
    e2e.drag(w, c, (c[0] + 50, c[1] + 200))
    assert rect(w.thumbs()[NAMES[1]]) == r, "locked"
    assert w.menu(names[0])
    w.focus(a)
    e2e.drag(w, c, (c[0] + 50, c[1] + 200))
    until(
        lambda: w.profile()["Thumbnail Positions"][NAMES[1]]["y"] == r[1] + 200,
        "saved by itself",
    )
    w.click(NAMES[2])
    w.active(NAMES[2])
    until(lambda: u.IsIconic(a), "the one before is minimized")
    w.menu("Close all EVE Clients")
    until(lambda: not u.IsWindow(a), "closed")
    time.sleep(0.4)
    assert u.IsWindow(w.clients[NAMES[2]]), "the active one stays"
    w.clients = {NAMES[2]: w.clients[NAMES[2]]}


def t_released_while_busy(w):
    """A moved thumbnail ends where the button was released."""
    w.start(looks())
    w.focus(w.clients[NAMES[0]])
    x, y, *_ = rect(w.thumbs()[NAMES[1]])
    c = w.center(NAMES[1])
    busy_drag(w, c, (c[0] + 100, c[1] + 200))
    now = lambda: rect(w.thumbs()[NAMES[1]])[:2]
    until(
        lambda: now() == (x + 100, y + 200),
        lambda: f"released at {(x + 100, y + 200)}, is at {now()}",
    )


def t_closed_while_held(w):
    """A client that closes while its thumbnail is held, or buttons that go away while one is held,
    stop no later click."""
    c = looks()
    c["global_Settings"]["Fleet"] = dict(InviteAllButton=1, ArrangeButton=1)
    s, game = fleet(w, saved={}, settings=c)
    u.PostMessageW(s.h, 0x10, 0, 0)
    until(lambda: not u.IsWindow(s.h), "closed")
    t = w.thumbs()[NAMES[1]]
    w.focus(w.clients[NAMES[0]])
    u.SendMessageW(t, 0x204, 2, 0)
    u.PostMessageW(w.clients.pop(NAMES[1]), 0x10, 0, 0)
    until(lambda: not u.IsWindow(t), "its thumbnail is gone")
    u.PostMessageW(w.thumbs()[NAMES[2]], 0x201, 1, 0)
    w.active(NAMES[2])
    for m in 0x201, 0x204:
        h = until(lambda: on_screen(w).get("Together"), "buttons")
        u.SendMessageW(h, m, 1 if m == 0x201 else 2, 5 << 16 | 5)
        w.menu("Reload")
        until(lambda: not u.IsWindow(h), "made again")
    h = until(lambda: on_screen(w).get("Together"), "buttons again")
    push(h, 0, (2, 1))
    until(lambda: pid(NAMES[3]) in game.invites, "a click works", 4)


def t_busy_taskbar(w):
    """The thumbnails do not wait for a taskbar that is busy, like right after the logon. The icon
    comes later."""
    if not os.environ.get("GITHUB_ACTIONS"):
        return  # not on a computer somebody works with

    class Icon(C.Structure):
        _fields_ = [
            ("size", W.DWORD),
            ("window", W.HWND),
            ("id", W.UINT),
            ("guid", C.c_byte * 16),
        ]

    icon = lambda: (
        C.WinDLL("shell32").Shell_NotifyIconGetRect(
            C.byref(Icon(C.sizeof(Icon), w.main(), 1)), C.byref(W.RECT())
        )
        >= 0
    )
    p = W.DWORD()
    u.GetWindowThreadProcessId(wins("Shell_TrayWnd")[0], p)
    s = looks()
    t = time.perf_counter()
    with frozen(p.value):
        w.start(s)
        t = time.perf_counter() - t
        assert not icon()
    assert t < 2, f"{t:.1f} s"
    until(icon, "icon", 9)


def t_pictures_one_after_another(w):
    """They come one by one at the start, but are not taken away for a changed setting."""
    s = looks(Other=dict(SlowThumbnailCreation=1))
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    back = {NAMES[1]: "2D1B33", NAMES[2]: "13332B", NAMES[3]: "3A2614"}

    def shown():
        return [
            n
            for n, c in back.items()
            if (r := rect(w.thumbs()[n])) and color_at(r[0] + 130, r[1] + 60) == c
        ]

    assert not shown(), "not at once"
    until(lambda: len(shown()) == 3, lambda: f"all, not {shown()}", 6)
    s = Gui(w)
    s.type(
        'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])', "9"
    )
    s.apply()
    time.sleep(0.2)
    assert len(shown()) == 3, f"after a changed setting: {shown()}"


def t_shared_colors(w):
    """Profiles that share a section have the same colors, also after a change in one of them.
    Another profile keeps its own."""
    s = looks()
    for i, n in enumerate(("Mining", "Own")):
        s["_Profiles"][n] = json.loads(json.dumps(s["_Profiles"]["T"]))
        s["_Profiles"][n]["ActivationHotkey"] = f"F{21 + i}"
    w.start(s)
    g_ = Gui(w)
    for n in ("T", "Mining"):
        g_.pick("PickProfile", n) if n != "T" else None
        g_.page("Shared sections")
        g_.click('Toggle(Share(false, "Thumbnail Settings"))')
    g_.page("Appearance")
    g_.type('Edit(Path(["p", "Thumbnail Settings", "ClientHighligtColor"])', "20FF20")
    g_.apply()
    g_.pick("PickProfile", "T")
    g_.apply()
    w.focus(w.clients[NAMES[0]])
    until(
        lambda: edge(w, NAMES[0]) == "20FF20",
        "the color that was changed in the other profile",
    )
    w.tap("f22")
    until(lambda: edge(w, NAMES[0]) == "E36A0D", "not shared")
    w.tap("f21")
    until(lambda: edge(w, NAMES[0]) == "20FF20", "shared")
    w.stop()
    w.start(keep=True)
    w.focus(w.clients[NAMES[0]])
    until(lambda: edge(w, NAMES[0]) == "20FF20", "also after a new start")


def t_titles_of_programs(w):
    """The title of another program in any spelling, and the hint to shorten the one of a second
    window."""
    o, p = w.client("My Notes", w.other), w.client("Second - 12:30", w.other)
    s = new()
    s["_Profiles"]["T"]["Non-EVE Applications"] = dict(
        NonEVEHotkeys=dict(exe=["OTHER.exe"], title=["my NOTES"], hotkey=["F17"])
    )
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and "My Notes" in w.thumbs(), "thumbnail", 5)
    w.focus(w.clients[NAMES[0]])
    w.tap("f17")
    until(lambda: fg() == o, "by shortcut")
    w.stop()
    s["_Profiles"]["T"]["Non-EVE Applications"]["NonEVEHotkeys"]["title"] = [""]
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    g_ = Gui(w)
    g_.page("Application shortcuts")
    g_.pick("Add(Programs)", "other.exe: Second - 12:30")
    assert g_.has("Shorten the window title")
    g_.type("Edit(Cell(Programs, 1, 1)", "second")
    g_.apply()
    until(lambda: "Second - 12:30" in w.thumbs(), "its thumbnail")
    rename(p, "Second - 12:31")
    time.sleep(1.3)
    assert "Second - 12:31" in w.thumbs(), w.thumbs()


def t_titles_that_overlap(w):
    """Two lines of the list fit the same window: it belongs to the line that fits fewer windows,
    whatever comes first or was open first."""

    def lines(*titles):
        s = new()
        s["_Profiles"]["T"]["Non-EVE Applications"] = dict(
            NonEVEHotkeys=dict(
                exe=["other.exe"] * 2, title=list(titles), hotkey=["F17", "F18"]
            )
        )
        return s

    def goes(key, h):
        w.focus(w.clients[NAMES[0]])
        w.tap(key)
        until(lambda: fg() == h, lambda: f'{key}, but it is "{title(fg() or 0)}"')

    a, b = w.client("Dotlan - Browser", w.other), w.client("zKill - Browser", w.other)
    w.start(lines("Browser", "zKill"), wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 6, "thumbnails", 5)
    goes("f17", a)
    goes("f18", b)
    w.stop()
    rename(a, "Notes")
    rename(b, "Notes old")
    w.start(lines("Notes", "Notes old"), wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 6, "thumbnails", 5)
    goes("f17", a)
    goes("f18", b)
    u.PostMessageW(a, 0x10, 0, 0)
    until(lambda: len(w.thumbs()) == 5, "closed")
    time.sleep(1.2)
    goes("f18", b)
    goes("f17", b)
    c = w.client("Notes", w.other)
    until(lambda: len(w.thumbs()) == 6, "open again", 3)
    goes("f17", c)
    goes("f18", b)
    # the general line has the longer text: the other one keeps its window and its place when they
    # fit only this one
    w.stop()
    rename(b, "Dotlan - Browser")
    rename(c, "Mail - Browser")
    s = lines("Browser", "Dot")
    s["_Profiles"]["T"]["Thumbnail Positions"] = {
        "Dot": dict(x=600, y=400, width=250, height=140),
        "Browser": dict(x=600, y=600, width=250, height=140),
    }
    w.start(s, wait=False)
    place = lambda n: rect(w.thumbs().get(n, 0))[:2]
    until(
        lambda: (
            place("Dotlan - Browser") == (600, 400)
            and place("Mail - Browser") == (600, 600)
        ),
        "both places",
        5,
    )
    u.PostMessageW(c, 0x10, 0, 0)
    until(lambda: len(w.thumbs()) == 5, "closed")
    time.sleep(2.3)
    assert place("Dotlan - Browser") == (600, 400), place("Dotlan - Browser")
    w.client("Mail - Browser", w.other)
    until(lambda: place("Mail - Browser") == (600, 600), "open again", 3)
    assert place("Dotlan - Browser") == (600, 400), place("Dotlan - Browser")


def t_who_is_next(w):
    """Next logged-in character leaves out the excluded one and the Quick Group. One key for
    several: Quick Group, character, group."""
    s = new(
        Hotkeys_Settings=dict(CycleEveryLoggedIn_Hotkey="F18", QuickGroupHotkey="F19")
    )
    p = s["_Profiles"]["T"]
    p["Hotkeys"] = [{NAMES[1]: "F19"}]
    p["Hotkey Groups"] = dict(
        Main=dict(
            Characters=[NAMES[2], NAMES[0]], ForwardsHotkey="F19", BackwardsHotkey=""
        )
    )
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    w.tap("f19")
    w.active(NAMES[1])
    time.sleep(0.2)
    shift_click(w, NAMES[1])
    shift_click(w, NAMES[2], True)
    w.focus(w.clients[NAMES[0]])
    w.tap("f19")
    w.active(NAMES[2])
    time.sleep(0.4)
    w.focus(w.clients[NAMES[0]])
    for n in (3, 0, 3):
        w.tap("f18")
        w.active(NAMES[n])
        time.sleep(0.15)
    shift_click(w, NAMES[2], True)
    shift_click(w, NAMES[1])
    rename(w.clients[NAMES[1]], "EVE")
    until(lambda: "" in w.thumbs(), "logged out")
    time.sleep(0.3)
    w.focus(w.clients[NAMES[3]])
    w.tap("f19")
    w.active(NAMES[2])
    time.sleep(0.2)
    w.tap("f19")
    w.active(NAMES[0])


def t_suspended_for_longer(w):
    """Suspended shortcuts stay so with another profile and after Reload. The one of another program
    works."""
    o = w.client("Notes", w.other)
    s = new(Non_EVE_Applications={})
    s["_Profiles"]["T"]["Non-EVE Applications"] = dict(
        NonEVEHotkeys=dict(exe=["other.exe"], title=[""], hotkey=["F17"])
    )
    s["_Profiles"]["B"] = json.loads(json.dumps(s["_Profiles"]["T"]))
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    a = w.clients[NAMES[0]]
    w.focus(a)
    w.tap("f20")
    time.sleep(0.2)

    def off(what):
        w.focus(a)
        w.tap("f14")
        stays(lambda: fg() == a, what)
        w.tap("f17")
        until(lambda: fg() == o, f"the other program, {what}")

    off("suspended")
    w.menu("Profiles", "B")
    off("other profile")
    w.menu("Reload")
    time.sleep(0.3)
    off("after Reload")
    w.focus(a)
    w.tap("f20")
    time.sleep(0.2)
    w.tap("f14")
    w.active(NAMES[1])


def t_minimize_and_maximize(w):
    """Clients on the login screen are not minimized, the others after the chosen time. Maximized
    also by shortcut."""
    h = w.client("EVE")
    w.clients.pop("EVE")
    s = base(MinimizeInactiveClients=1, AlwaysMaximize=1)
    s["global_Settings"]["Minimize_Delay"] = 1200
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    a, b = w.clients[NAMES[0]], w.clients[NAMES[1]]
    w.focus(a)
    w.tap("f14")
    w.active(NAMES[1])
    until(lambda: u.IsZoomed(b), "maximized")
    stays(lambda: not u.IsIconic(a), "not yet", 0.7)
    until(lambda: u.IsIconic(a), "minimized", 1.5)
    assert not u.IsIconic(h)


def entries(w):
    """The entries of the tray menu."""
    move(700, 450)
    u.PostMessageW(w.main(), e2e.APP_TRAY, 0, 0x205)
    m = until(
        lambda: next((h for h in wins("#32768", w.app.pid) if visible(h)), None), "menu"
    )
    hm = u.SendMessageW(m, 0x01E1, 0, 0)
    out = []
    for i in range(u.GetMenuItemCount(hm)):
        b = C.create_unicode_buffer(200)
        u.GetMenuStringW(hm, i, b, 200, 0x400)
        out.append(b.value)
    u.PostMessageW(w.main(), 0x1F, 0, 0)
    until(lambda: not any(map(visible, wins("#32768", w.app.pid))), "menu closed")
    time.sleep(0.1)
    return out


def t_entries_of_the_tray_menu(w):
    """A command that was left out comes back while it is on."""
    names = [
        "Suspend Hotkeys",
        "Suspend All Hotkeys",
        "Hide Thumbnails",
        "Click Through Thumbnails",
    ]
    w.start(
        new(
            Tray_Menu_Settings=dict(TrayMenuShortcuts={n: 0 for n in names}),
            Hotkeys_Settings=dict(
                HideThumbnailsHotkey="F17",
                ClickThroughHotkey="F18",
                Suspend_All_Hotkeys_Hotkey="F19",
                ToggleLivePreviewsHotkey="F21",
                Reload_Program_Hotkey="F22",
            ),
        )
    )
    a = w.clients[NAMES[0]]
    w.focus(a)
    assert not set(names) & set(entries(w)) and "Pause Live Previews" not in entries(w)
    for k, n in zip(
        ("f20", "f19", "f17", "f18", "f21"), names + ["Pause Live Previews"]
    ):
        w.focus(a)
        w.tap(k)
        time.sleep(0.2)
        assert n in entries(w), n
        w.focus(a)
        w.tap(k)
        time.sleep(0.2)
        assert n not in entries(w), f"{n} is off"
    old = set(w.thumbs().values())
    w.focus(a)
    w.tap("f22")
    until(
        lambda: len(w.thumbs()) == 4 and not old & set(w.thumbs().values()),
        "Reload by shortcut",
    )


def t_profile_with_default_settings(w):
    s = looks(dict(ClientHighligtColor="20FF20"))
    w.start(s)
    g_ = Gui(w)
    g_.page("Profile management")
    g_.pick("NewProfile", "With default settings")
    g_.type("", "Fresh")
    g_.apply()
    w.focus(w.clients[NAMES[0]])
    until(lambda: edge(w, NAMES[0]) == "E36A0D", "default color")
    g_.pick("PickProfile", "T")
    g_.apply()
    w.focus(w.clients[NAMES[0]])
    until(lambda: edge(w, NAMES[0]) == "20FF20", "the other one is as before")


def t_click_on_a_note(w):
    """A note next to the mouse does not take the clicks for the game."""
    w.start(
        new(
            Hotkeys_Settings=dict(
                HideThumbnailsHotkey="F18", Suspend_Hotkeys_Hotkey="F19"
            )
        )
    )
    a = w.clients[NAMES[0]]
    w.focus(a)
    x, y = middle(a)
    move(x - 100, y - 30)
    w.tap("f20")
    tip = until(
        lambda: next(
            (h for h in wins("tooltips_class32", w.app.pid) if visible(h)), None
        ),
        "note",
    )
    clicks = lambda: open(e2e.h_log[a]).read().count("mouse")
    n = clicks()
    p = middle(tip)
    u.SetCursorPos(*p)
    mouse(2)
    mouse(4)
    until(
        lambda: clicks() == n + 1,
        f"the click in the game, note {rect(tip)}, window there {at_point(*p) == a}",
        1,
    )
    w.tap("f20")


def real(w, h, *keys):
    """Real keys for a window of the program."""
    for k in keys:
        assert fg() == h, "the settings window is not in front"
        u.keybd_event(k, u.MapVirtualKeyW(k, 0), 0, 0)
        time.sleep(0.03)
        u.keybd_event(k, u.MapVirtualKeyW(k, 0), 2, 0)
        time.sleep(0.05)


def t_menu_by_keyboard(w):
    s = new()
    s["_Profiles"]["Other"] = json.loads(json.dumps(s["_Profiles"]["T"]))
    w.start(s)
    s = Gui(w)
    w.focus(s.h)
    menu = lambda: next((h for h in wins("#32768", w.app.pid) if visible(h)), None)
    for key_, arrow in ((0x0D, 0x28), (0x20, 0x26)):
        s.click("PickProfile", False)
        until(menu, "menu")
        time.sleep(0.2)
        u.keybd_event(0x1B, 1, 0, 0)
        u.keybd_event(0x1B, 1, 2, 0)
        until(lambda: not menu(), "closed")
        real(w, s.h, key_)
        until(menu, "menu by keyboard")
        stays(menu, "it stays open", 0.4)
        now = next(i[5] for i in s.items() if i[6].startswith("Some(PickProfile"))
        u.keybd_event(0x1B, 1, 0, 0)
        u.keybd_event(0x1B, 1, 2, 0)
        until(lambda: not menu(), "closed again")
        real(w, s.h, key_)
        until(menu, "menu")
        time.sleep(0.2)
        for k in (arrow, 0x0D):
            u.keybd_event(k, u.MapVirtualKeyW(k, 0), k == arrow, 0)
            u.keybd_event(k, u.MapVirtualKeyW(k, 0), 2 | (k == arrow), 0)
            time.sleep(0.1)
        until(lambda: not menu(), "chosen")
        time.sleep(0.2)
        assert (
            next(i[5] for i in s.items() if i[6].startswith("Some(PickProfile")) != now
        ), "another profile is shown"


def t_started_minimized(w):
    """A shortcut with "Run: Minimized" is not for the windows of the program."""
    for clients in (True, False):
        with open(w.json, "w", encoding="utf-8") as f:
            json.dump(new(), f)
        if not clients:
            [u.PostMessageW(h, 0x10, 0, 0) for h in w.clients.values()]
            w.clients = {}
            time.sleep(0.3)
        w.app = subprocess.Popen(
            [w.exe, "--diag"],
            env=dict(os.environ, LPS_TEST_LOGS=w.logs, APPDATA=w.dir),
            startupinfo=subprocess.STARTUPINFO(dwFlags=1, wShowWindow=7),
        )
        until(lambda: w.main() and len(w.thumbs()) == len(w.clients), "thumbnails", 5)
        time.sleep(0.4)
        assert all(visible(h) and not u.IsIconic(h) for h in w.thumbs().values())
        s = Gui(w)
        time.sleep(0.2)
        assert (
            not u.IsIconic(s.h) and rect(s.h)[2] > 300 and at_point(*middle(s.h)) == s.h
        ), (rect(s.h), title(at_point(*middle(s.h))), title(fg()))
        s.click("Edit(Search")
        f = until(s.field, "input field")
        assert visible(f) and rect(f)[2] > 50
        if clients:
            w.focus(w.clients[NAMES[0]])
            w.settings()
            until(
                lambda: at_point(*middle(s.h)) == s.h,
                lambda: f"opened again, {rect(s.h)}",
            )
        w.stop()


def t_switch_while_moving(w):
    """A shortcut while a thumbnail is moved with the mouse: the move goes on and is saved."""
    w.start(new(Thumbnails_Behavior=dict(AutoSaveThumbnailPositions=1)))
    w.focus(w.clients[NAMES[0]])
    r = rect(w.thumbs()[NAMES[3]])
    x, y = w.center(NAMES[3])
    move(x, y)
    mouse(8)
    move(x - 20, y + 100)
    w.tap("f15")
    w.active(NAMES[2])
    time.sleep(0.3)
    move(x - 40, y + 260)
    mouse(0x10)
    time.sleep(0.1)
    assert rect(w.thumbs()[NAMES[3]])[:2] == (r[0] - 40, r[1] + 260), rect(
        w.thumbs()[NAMES[3]]
    )
    until(
        lambda: w.profile()["Thumbnail Positions"][NAMES[3]]["y"] == r[1] + 260, "saved"
    )
    move(x, y + 400)
    assert rect(w.thumbs()[NAMES[3]])[1] == r[1] + 260, "released"


def t_drag_that_is_cut_off(w):
    """Windows takes the mouse away in the middle of a move, as with Ctrl+Alt+Del, or the thumbnail
    is hidden: its new place is saved."""
    w.start(
        new(
            Thumbnails_Behavior=dict(AutoSaveThumbnailPositions=1),
            Hotkeys_Settings=dict(HideThumbnailsHotkey="F18"),
        )
    )
    w.focus(w.clients[NAMES[0]])
    h = w.thumbs()[NAMES[1]]
    r = rect(h)
    x, y = w.center(NAMES[1])
    is_saved = lambda dx, dy: until(
        lambda: (
            (p := w.profile()["Thumbnail Positions"][NAMES[1]])
            and (p["x"], p["y"]) == (r[0] + dx, r[1] + dy) == rect(h)[:2]
        ),
        lambda: f"saved, {r} -> {rect(h)}",
    )
    move(x, y)
    mouse(8)
    move(x + 5, y + 60)
    move(x + 30, y + 160)
    u.SendMessageW(h, 0x1F, 0, 0)
    is_saved(30, 160)
    move(x, y + 200)
    mouse(0x10)
    time.sleep(0.2)
    is_saved(30, 160)
    move(x, y + 200)
    mouse(8)
    move(x + 5, y + 260)
    move(x + 10, y + 300)
    w.tap("f18")
    until(lambda: not visible(h), "hidden")
    mouse(0x10)
    is_saved(40, 260)


def t_button_held_while_the_profile_changes(w):
    """The first key of a combination is let go when no shortcut needs the mouse any more: it does
    not count as held later."""
    s = new()
    T = s["_Profiles"]["T"]
    s["_Profiles"]["Other"] = json.loads(json.dumps(T))
    s["_Profiles"]["Other"]["ActivationHotkey"] = "F21"
    T["ActivationHotkey"] = "F22"
    T["Hotkeys"] = [{NAMES[1]: "XButton1 & 1"}]
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    x, y, _, _ = rect(w.clients[NAMES[0]])
    move(x + 400, y + 200)
    now = lambda: w.saved()["global_Settings"]["LastUsedProfile"]
    mouse(0x80, 1)
    w.tap("f21")
    until(lambda: now() == "Other", "the other profile")
    time.sleep(0.2)
    mouse(0x100, 1)
    w.tap("f22")
    until(lambda: now() == "T", "and back")
    time.sleep(0.2)
    w.tap("1")
    stays(lambda: fg() == w.clients[NAMES[0]], "1 alone is a normal key")
    assert "down 31" in w.keys(w.clients[NAMES[0]]), w.keys(w.clients[NAMES[0]])
    mouse(0x80, 1)
    w.tap("1")
    mouse(0x100, 1)
    w.active(NAMES[1])


def t_out_of_the_quick_group(w):
    """A group goes on from the client in front, also when that one has just left the Quick
    Group."""
    s = new(Hotkeys_Settings=dict(QuickGroupHotkey="F17", QuickGroupResetsPosition=0))
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"]["Characters"] = NAMES
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    shift_click(w, NAMES[2], True)
    w.tap("f17")
    w.active(NAMES[2])
    time.sleep(0.2)
    w.tap("ctrl", "f13")
    w.active(NAMES[1])
    time.sleep(0.2)
    w.focus(w.clients[NAMES[0]])
    w.tap("f17")
    w.active(NAMES[2])
    time.sleep(0.2)
    shift_click(w, NAMES[2], True)
    w.tap("ctrl", "f13")
    w.active(NAMES[3])


def t_saved_when_windows_ends(w):
    """A change right before Windows is shut down is in the file."""
    w.start(
        new(Tray_Menu_Settings=dict(TrayMenuShortcuts={"Lock Thumbnail Positions": 1}))
    )
    w.menu("Lock Thumbnail Positions")
    assert u.SendMessageW(w.main(), 0x11, 0, 0) == 1
    u.SendMessageW(w.main(), 0x16, 1, 0)
    assert w.profile()["Thumbnails Behavior"].get("LockThumbnailPositions") == 1


def t_many_clients_at_once(w):
    """Clients that start and end while the thumbnails are made: each one gets its picture."""
    s = looks(dict(ShowThumbnailTextOverlay=0, ShowClientHighlightBorder=0))
    w.start(s)
    ps = [
        subprocess.Popen(
            [w.fake, f"EVE - Pilot {i}", str(i), os.path.join(w.dir, f"k{i}.txt")]
        )
        for i in range(10)
    ]
    w.procs += ps
    time.sleep(0.7)
    [p.kill() for p in ps[::3]]
    until(
        lambda: (
            len(w.thumbs()) == 10
            and all(f"Pilot {i}" in w.thumbs() for i in range(10) if i % 3)
        ),
        lambda: f"{len(w.thumbs())} thumbnails",
        6,
    )
    time.sleep(0.5)
    colors = ("1B2A41", "2D1B33", "13332B", "3A2614")
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.2)
    for n, h in w.thumbs().items():
        x, y, a, b = rect(h)
        c = color_at(x + a // 8, y + b // 8)
        assert c in colors, (n, c, rect(h))


def t_end_behind_a_dialog(w):
    """A second start while a dialog of Windows is open."""
    s = new(Game_Logs_Monitoring=dict(monitoredEvents=events(gateJumped={})))
    for page, act in (
        ("Appearance", 'Pick(Path(["p", "Thumbnail Settings", "ClientHighligtColor"])'),
        ("Appearance", "Font("),
        ("Log sources", "Folder("),
        ("Event alerts", "EventSound("),
    ):
        w.start(s)
        g_ = Gui(w)
        g_.page(page)
        g_.pick(act, "Choose a file\u2026") if page == "Event alerts" else g_.click(
            act, False
        )
        until(lambda: box(w), f"dialog of {act}", 5)
        time.sleep(0.5)
        old = w.app
        w.start(keep=True, wait=False)
        until(lambda: old.poll() is not None, f"the old one ends, {act}", 5)
        assert old.returncode == 0, (act, old.returncode)
        until(lambda: w.main() and len(w.thumbs()) == 4, "the new one runs", 5)
        w.stop()


# ---------------------------------------------------------------- the fleet


def protect(text):
    """Encrypted by Windows for this account, as in the file of the fleet."""

    class Blob(C.Structure):
        _fields_ = [("n", W.DWORD), ("p", C.c_void_p)]

    b = C.create_string_buffer(text.encode(), len(text))
    o = Blob()
    assert C.windll.crypt32.CryptProtectData(
        C.byref(Blob(len(text), C.addressof(b))), None, None, None, None, 1, C.byref(o)
    )
    return base64.b64encode(C.string_at(o.p, o.n)).decode()


def fleet(w, inside=PILOTS[:3] + PILOTS[4:10], saved=None, settings=None):
    """Starts with a made-up game server; `saved` = more for the file of the fleet, with a login of
    the boss."""
    w.game = FleetServer(inside)
    w.env["LPS_TEST_SERVER"] = w.game.url
    w.fleet = os.path.join(w.dir, "EVE-X-Preview-Fleet.json")
    if saved is not None:
        with open(w.fleet, "w", encoding="utf-8") as f:
            json.dump(
                dict(
                    chars={
                        str(FIRST): dict(
                            name=PILOTS[0], refresh=protect(f"token {FIRST}")
                        )
                    },
                    **saved,
                ),
                f,
            )
    w.start(settings or new())
    s = Gui(w)
    if saved is not None:
        until(lambda: members_shown(s), "fleet", 5)
    return s, w.game


def members_shown(s):
    return s.has('"In the fleet"') and not s.has(
        "The members of your fleet are shown here"
    )


def names_of(s):
    return [i[5][9:-2] for i in s.items() if i[5].startswith('Heading("')]


def drag_to(s, act, place, dx=30, dy=10):
    """Carries something with the real mouse."""

    def point(a, x, y):
        i = s.scroll_to(a)
        p = W.POINT(int(i[0]) + x, int(i[1]) + y)
        u.ClientToScreen(W.HWND(s.h), C.byref(p))
        return p.x, p.y

    (x, y), (a, b) = point(act, 20, 10), point(place, dx, dy)
    move(x, y)
    mouse(2)
    for i in range(1, 7):
        move(x + (a - x) * i // 6, y + (b - y) * i // 6)
    mouse(4)
    time.sleep(0.05)


def t_fleet_login(w):
    s, game = fleet(w)
    s.page("Members")
    assert s.has("Log in a character")
    time.sleep(0.4)
    assert not game.calls, "nothing is sent before a login"
    w.focus(w.clients[NAMES[0]])
    w.tap("ctrl", "alt", "f10")
    assert "down 79" in w.keys(w.clients[NAMES[0]]) or "alt-down 79" in w.keys(
        w.clients[NAMES[0]]
    ), "no shortcuts before a login"
    s.click("Fleet(Login)")
    until(lambda: members_shown(s) and not s.has("Working"), "fleet", 8)
    until(lambda: "is logged in" in game.said, "text in the browser")
    assert set(PILOTS[:10]) <= set(names_of(s)), names_of(s)
    assert (
        s.has("Boss: Aria Voss")
        and s.has("9 in the fleet")
        and s.has("1 outside")
        and s.has("4 clients running")
    )
    text = open(w.fleet, encoding="utf-8").read()
    assert "token" not in text and "x." not in text, "the login is saved encrypted"
    s.page("Characters and shortcuts")
    s.click(f"Fleet(Forget({FIRST}))", False)
    assert PILOTS[0] in w.answer(1)
    until(lambda: s.has("Log in a character"), "no login")
    assert load(w.fleet)["chars"] == {}


def t_fleet_kick_and_invite(w):
    s, game = fleet(w, saved={})
    s.click(f"Fleet(Mark({pid('Elin Marsh')}))")
    s.click(f"Fleet(Mark({pid('Finn Tarrow')}))")
    assert s.has("2 selected")
    s.click("Fleet(NewGroup)")
    s.type("", "Out")
    until(lambda: s.has('Input("Out")'), "group")
    s.type('Edit(Fleet(GroupName("Out"))', "Payout", 0)
    s.click("Fleet(KickGroup(")
    until(
        lambda: (
            "Elin Marsh" not in game.inside()
            and "Finn Tarrow" not in game.inside()
            and len(game.inside()) == 7
        ),
        "kicked by a click right after the new name",
    )
    until(lambda: load(w.fleet)["groups"] == {"Payout": [1004, 1005]}, "saved")
    s.page("Members")
    until(lambda: s.has("2 pilots"), "invite back")
    s.click("Fleet(Command(InviteBack))")
    until(lambda: set(game.invites) == {1004, 1005}, "invited")
    until(
        lambda: "Elin Marsh" in names_of(s) and s.has("Waiting for Accept"), "waiting"
    )
    time.sleep(1.1)
    game.accept("Elin Marsh")
    until(lambda: s.has("Elin Marsh is in the fleet"), "accepted", 9)
    s.click(f"Fleet(Kick({pid('Gwen Holt')}))")
    until(lambda: "Gwen Holt" not in game.inside(), "kicked")
    s.type("Edit(Fleet(Invite)", "pike danner")
    until(
        lambda: pid("Pike Danner") in game.invites and "Pike Danner" in names_of(s),
        "invited by name",
    )
    s.type("Edit(Fleet(Invite)", "Nobody Here")
    until(lambda: s.has("no character named Nobody Here"), "unknown name")
    s.page("Groups")
    s.click('Fleet(DeleteGroup("Payout"))', False)
    w.answer(2)
    assert s.has('Input("Payout")')
    s.click('Fleet(DeleteGroup("Payout"))', False)
    w.answer(1)
    until(lambda: s.has("No groups yet"), "deleted")
    s.page("History")
    assert "Gwen Holt" in names_of(s) and not s.find("Fleet(Invite(1000))")
    s.type("Edit(Fleet(History)", "gwen", 0)
    assert names_of(s)[-1:] == ["Gwen Holt"] and "Aria Voss" not in names_of(s)


def t_fleet_shortcuts(w):
    s, game = fleet(
        w,
        saved=dict(
            groups={"Out": [1004, 1005], "One": [1006]},
            settings=dict(hotkey_group="One", layout=""),
        ),
    )

    def press(*keys):
        until(lambda: fg() == s.h, "settings window in front")
        for k in keys:
            key(k, True)
            time.sleep(0.015)
        for k in keys[::-1]:
            key(k, False)

    press("ctrl", "alt", "f8")
    until(lambda: len(game.inside()) == 8, "also with the settings window in front", 5)
    time.sleep(1.1)
    game.join(1006, {})
    until(lambda: "Gwen Holt" in names_of(s), "back", 9)
    s.click("Edit(Fleet(Invite)")
    until(s.field, "input field")
    press("ctrl", "alt", "f8")
    stays(lambda: len(game.inside()) == 9, "not while typing", 0.6)
    u.PostMessageW(s.field(), 0x100, 0x1B, 1)
    until(lambda: not s.field(), "input ended")
    s.page("Groups")
    s.click('Fleet(UseGroup("Out"))')
    until(lambda: load(w.fleet)["settings"]["hotkey_group"] == "Out", "saved")
    u.PostMessageW(s.h, 0x10, 0, 0)
    until(lambda: not u.IsWindow(s.h), "closed")
    w.focus(w.clients[NAMES[0]])
    w.tap("ctrl", "alt", "f8")
    until(lambda: len(game.inside()) == 7, "group kicked", 5)
    w.tap("ctrl", "alt", "f9")
    until(lambda: set(game.invites) == {1004, 1005}, "invited back", 5)
    w.tap("ctrl", "alt", "f10")
    until(lambda: pid(NAMES[3]) in game.invites, "running clients invited", 5)
    assert game.seat(NAMES[0])[0] == "wing_commander", "the boss makes room"
    assert not [
        k for k in w.keys(w.clients[NAMES[0]]) if k.split()[1] in ("77", "78", "79")
    ], "the game does not see the shortcuts"


def wins_below(h):
    while h := u.GetWindow(h, 2):
        yield h


def wins_above(h):
    while h := u.GetWindow(h, 3):
        yield h


def on_screen(w):
    return {title(h): h for h in wins("LpsPanel", w.app.pid)}


def push(h, n, of, out=False):
    """Clicks button n of a window with `of` columns and rows; `out` = the mouse leaves it before
    the release."""
    _, _, a, b = rect(h)
    x, y = (
        a * (2 * (n % of[0]) + 1) // (2 * of[0]),
        b * (2 * (n // of[0]) + 1) // (2 * of[1]),
    )
    u.SendMessageW(h, 0x201, 1, y << 16 | x)
    u.SendMessageW(h, 0x202, 0, 1 if out else y << 16 | x)


SWITCHES = [
    f'Toggle(Path(["g", "Fleet", "{k}Button"]))'
    for k in ("KickGroup", "InviteBack", "InviteAll", "Arrange")
]
LOOK = 'Choose(Path(["g", "Fleet", "ButtonLayout"])'


def t_fleet_buttons(w):
    """The shortcuts as buttons on the screen: off at first, kicking takes two clicks, four ways to
    arrange them."""
    s, game = fleet(
        w,
        saved=dict(
            groups={"Out": [1004, 1005]}, settings=dict(hotkey_group="Out", layout="")
        ),
    )
    s.page("Characters and shortcuts")
    time.sleep(0.2)
    assert not on_screen(w)
    for b in SWITCHES:
        s.click(b)
    time.sleep(0.2)
    assert not on_screen(w), "only after Apply"
    s.apply()
    h = until(lambda: on_screen(w).get("Together"), "buttons")
    x, y, a, b = rect(h)
    assert visible(h) and a > 7 * b, "a row"
    assert u.GetWindowLongW(h, -20) & 0x8000088 == 0x8000088, (
        "on top, without the focus"
    )
    row = (4, 1)
    stays(lambda: s.h in wins_below(h), "in front of the settings window")
    push(h, 0, row)
    push(h, 0, row)
    stays(lambda: len(game.inside()) == 9, "a double-click does not kick", 0.6)
    push(h, 0, row)
    until(
        lambda: (
            len(game.inside()) == 7 and 1004 not in game.rows and 1005 not in game.rows
        ),
        "kicked by the second click",
        5,
    )
    push(h, 1, row, True)
    stays(lambda: not game.invites, "the mouse has left the button", 0.5)
    until(lambda: push(h, 1, row) or game.invites, "invited back", 5)
    assert set(game.invites) == {1004, 1005}
    time.sleep(0.5)
    until(lambda: push(h, 2, row) or pid(NAMES[3]) in game.invites, "invited all", 5)
    time.sleep(0.5)
    push(h, 0, row)
    time.sleep(3.3)
    n = len(game.inside())
    push(h, 0, row)
    stays(lambda: len(game.inside()) == n, "asks again after a while", 0.6)
    for name, shape in (
        ("In a column", (1, 4)),
        ("Two by two", (2, 2)),
        ("In a row", (4, 1)),
    ):
        s.pick(LOOK, name)
        s.apply()
        until(
            lambda: (
                "Together" in on_screen(w)
                and (r := rect(on_screen(w)["Together"]))
                and abs(r[2] / shape[0] / (a / 4) - 1) < 0.1
                and abs(r[3] / shape[1] / b - 1) < 0.2
            ),
            lambda: f"{name}: {[rect(i) for i in on_screen(w).values()]}",
        )
    s.pick(LOOK, "Separate, each at its own place")
    s.apply()
    until(
        lambda: (
            set(on_screen(w)) == {"KickGroup", "InviteBack", "InviteAll", "Arrange"}
        ),
        "four windows",
    )
    places = [rect(i) for i in on_screen(w).values()]
    assert (
        len(set(places)) == 4
        and len({i[1] for i in places}) == 1
        and all(j[0] - i[0] >= i[2] for i, j in zip(sorted(places), sorted(places)[1:]))
    ), places
    s.click(SWITCHES[0])
    s.apply()
    until(
        lambda: set(on_screen(w)) == {"InviteBack", "InviteAll", "Arrange"}, "one less"
    )
    f = w.saved()["global_Settings"]["Fleet"]
    assert (f["KickGroupButton"], f["ArrangeButton"], f["ButtonLayout"]) == (
        0,
        1,
        "separate",
    ), "for all profiles"
    s.click(f"Fleet(Forget({FIRST}))", False)
    w.answer(1)
    until(lambda: not on_screen(w), "gone without a login")


def t_fleet_buttons_in_front(w):
    """A button over a thumbnail stays in front of it, also when its client becomes the active one
    or another one starts, but not in front of a note."""
    c = looks()
    c["global_Settings"]["Fleet"] = dict(
        InviteAllButton=1, ButtonPlaces=dict(Together=dict(x=660, y=60))
    )
    c["_Profiles"]["T"]["Thumbnail Positions"]["Extra"] = dict(
        x=640, y=40, width=250, height=140
    )
    c["_Profiles"]["T"]["Tray Menu Settings"] = dict(
        TrayMenuShortcuts={"Pause Live Previews": 1}
    )
    s, game = fleet(w, saved={}, settings=c)
    u.PostMessageW(s.h, 0x10, 0, 0)
    until(lambda: not u.IsWindow(s.h), "closed")
    front = lambda: at_point(700, 80) == on_screen(w).get("Together")
    for n in NAMES[0], NAMES[2]:
        w.focus(w.clients[n])
        until(front, n)
        stays(front, f"{n} is active", 0.6)
    w.client("EVE - Extra")
    until(
        lambda: (h := w.thumbs().get("Extra")) and visible(h) and rect(h)[0] == 640,
        "another one",
    )
    until(front, "in front of a new one")
    stays(front, "in front of a new one")
    for _ in range(2):
        w.menu("Pause Live Previews")
        stays(front, "pictures off and on")
    w.stop()
    c["global_Settings"]["Fleet"].update(
        ArrangeButton=1,
        ButtonLayout="column",
        ButtonPlaces=dict(Together=dict(x=900, y=600)),
    )
    w.start(c)
    h = until(lambda: on_screen(w).get("Together"), "buttons")
    w.focus(w.clients[NAMES[0]])
    move(910, 615)

    def click():
        mouse(2)
        mouse(4)
        time.sleep(0.2)
        return next(
            (n for n in wins("tooltips_class32", w.app.pid) if visible(n)), None
        )  # it is grey while the fleet is read

    note = until(click, "note", 6)
    _, y, _, b = rect(note)
    over = lambda: h in wins_below(note)
    assert over() and y + b // 2 < 600 + rect(h)[3], "over the buttons"
    w.focus(w.clients[NAMES[2]])
    w.focus(w.clients[NAMES[0]])
    stays(over, "the note is still in front", 0.6)


def t_apply_in_the_moment_of_a_login(w):
    """A character that logs in just before Apply or a command of the tray menu gets its saved
    place, not that of the login screen."""
    s = new(Thumbnails_Behavior=dict(ThumbnailPollingInterval=1000))
    s["_Profiles"]["T"]["Thumbnail Positions"]["Extra"] = dict(
        x=700, y=500, width=260, height=150
    )
    h = w.client("EVE")
    w.clients.pop("EVE")
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and "" in w.thumbs(), "login screen", 5)
    g = Gui(w)
    w.focus(g.h)
    at = lambda: (h := w.thumbs().get("Extra")) and rect(h)[:2]
    for _ in range(3):
        g.click(
            'Toggle(Path(["p", "Thumbnail Settings", "ShowClientHighlightBorder"]))'
        )
        time.sleep(0.2)
        rename(h, "EVE - Extra")
        g.click("Apply")
        until(lambda: at() == (700, 500), lambda: f"Apply: {at()}", 2)
        stays(lambda: at() == (700, 500), "stays there")
        rename(h, "EVE")
        until(lambda: "" in w.thumbs(), "logged out")


def t_commands_right_after_a_login(w):
    """A command that comes before the program has looked at the windows again (here once a second)
    knows who has just logged in."""
    s = looks(
        Thumbnails_Behavior=dict(ThumbnailPollingInterval=1000),
        Client_Settings=dict(DontCloseClients=["Extra"]),
        Hotkeys_Settings=dict(
            Close_All_EVE_Win_Hotkey="F18",
            Reload_Program_Hotkey="F19",
            QuickGroupColor="00ffff",
            PreserveQuickGroupOnLogout=1,
        ),
    )
    p = s["_Profiles"]["T"]
    p["Client Settings"]["TrackClientPossitions"] = 1
    p["Client Possitions"] = dict(
        Extra=dict(x=333, y=222, width=700, height=400, IsMaximized=0)
    )
    h = w.clients[NAMES[2]]
    w.start(s)
    w.focus(w.clients[NAMES[0]])

    def login(name):
        rename(h, "EVE")
        until(lambda: "" in w.thumbs(), "login screen", 3)
        rename(h, "EVE - " + name)

    shift_click(w, NAMES[2], True)
    until(lambda: edge(w, NAMES[2]) == "00FFFF", "in the Quick Group")
    login("Zed Quill")
    w.tap("f19")
    until(lambda: "Zed Quill" in w.thumbs(), "reloaded", 4)
    time.sleep(0.5)
    assert edge(w, "Zed Quill") != "00FFFF", "somebody else"
    g = Gui(w)
    g.page("Activation and placement")
    login("Yara Finch")
    g.click("Do(SaveClients)")
    until(
        lambda: "Yara Finch" in w.profile()["Client Possitions"],
        "place of the client saved",
        3,
    )
    login("Extra")
    busy(h, 3000)
    time.sleep(1.5)
    g.click("Do(SaveClients)")
    until(
        lambda: rect(h) == (333, 222, 700, 400),
        lambda: f"to its saved place, {rect(h)}",
        5,
    )
    time.sleep(0.5)
    assert w.profile()["Client Possitions"]["Extra"]["x"] == 333, (
        "the saved place stays"
    )
    login("Extra")
    time.sleep(1.5)
    u.ShowWindow(h, 3)
    time.sleep(0.3)
    g.click("Do(SaveClients)")
    until(
        lambda: w.profile()["Client Possitions"]["Extra"]["IsMaximized"] == 1,
        "maximized right after the login",
        3,
    )
    u.ShowWindow(h, 9)
    g.page("Layout")
    login("Finn Tarrow")
    g.click("Do(SaveThumbs)")
    until(
        lambda: "Finn Tarrow" in w.profile()["Thumbnail Positions"],
        "place of the thumbnail saved",
        3,
    )
    w.focus(w.clients[NAMES[0]])
    login("Extra")
    w.tap("f18")
    until(
        lambda: not any(u.IsWindow(w.clients[NAMES[i]]) for i in (0, 1, 3)), "closed", 4
    )
    time.sleep(0.4)
    assert u.IsWindow(h), "this one is protected"
    w.clients = {"Extra": h}


def t_settings_in_front(w):
    """The settings window is in front of the thumbnails while it is used, behind the next client
    afterwards, and in front of the desktop."""
    s = new()
    s["_Profiles"]["T"]["Thumbnail Positions"]["Extra"] = dict(
        x=700, y=300, width=260, height=150
    )
    ts(s)["HideThumbnailsOnLostFocus"] = 0
    w.start(s)
    g = Gui(w)
    u.SetWindowPos(g.h, None, 200, 50, 1000, 650, 0x14)
    topmost = lambda: bool(u.GetWindowLongW(g.h, -20) & 8)
    parts = lambda: {
        h
        for c in ("LpsThumb", "LpsText", "LpsBorder")
        for h in wins(c, w.app.pid)
        if visible(h)
        and title(h) != "Test thumbnail"
        and title(u.GetWindow(h, 4)) != "Test thumbnail"
    }
    front = lambda: len(p := parts()) >= 12 and p <= set(wins_below(g.h))
    behind = lambda: not parts() & set(wins_below(g.h)) and not topmost()
    until(front, "in front")
    w.client("EVE - Extra")
    until(lambda: visible(w.thumbs().get("Extra")), "another one")
    until(front, "in front of a new one")
    stays(front, "in front of a new one")
    g.click("Test")
    time.sleep(0.2)
    test = w.thumbs()["Test thumbnail"]
    stays(
        lambda: front() and g.h in wins_below(test),
        "the test thumbnail is in front of both",
    )
    g.click("Test")
    g.click('Toggle(Path(["p", "Thumbnail Settings", "ShowClientHighlightBorder"]))')
    u.PostMessageW(g.h, 0x10, 0, 0)
    q = until(
        lambda: next((h for h in wins("#32770", w.app.pid) if visible(h)), None),
        "question",
    )
    stays(lambda: front() and g.h in wins_below(q), "the question is in front of both")
    w.answer(2)
    g.apply()
    until(front, "in front after Apply")
    w.focus(w.clients[NAMES[1]])
    until(behind, "behind the thumbnails")
    assert g.h in wins_below(w.clients[NAMES[1]]), "and behind the client"
    w.settings()
    until(lambda: fg() == g.h, "used again")
    until(front, "in front again")
    d = u.GetShellWindow()
    u.keybd_event(0xE7, 0, 0, 0)
    u.keybd_event(0xE7, 0, 2, 0)
    u.SetForegroundWindow(d)
    until(lambda: fg() == d, "the desktop is used")
    until(behind, "behind the thumbnails")
    assert d in wins_below(g.h) and not set(w.clients.values()) & set(
        wins_above(g.h)
    ), "still in front of the clients"
    o, d = w.client("Main window", w.other), w.client("Dialog", w.other)
    u.SetWindowLongPtrW(d, -8, C.c_void_p(o))
    assert u.GetWindow(d, 4) == o
    w.settings()
    until(lambda: fg() == g.h, "used again")
    until(front, "in front again")
    w.focus(d)
    until(behind, "behind the thumbnails")
    assert g.h in wins_below(o), "and behind the window of the dialog"
    u.SetWindowLongPtrW(d, -8, C.c_void_p(u.GetShellWindow()))
    w.settings()
    until(lambda: fg() == g.h, "used again")
    until(front, "in front again")
    w.focus(d)
    until(behind, "behind the thumbnails")
    assert g.h in wins_below(d), "and behind a dialog of the desktop"


def t_fleet_buttons_moved(w):
    """The buttons are moved like thumbnails, snap to each other, keep their place in all profiles
    and hide together with the thumbnails."""
    c = new()
    c["global_Settings"]["Fleet"] = dict(
        KickGroupButton=1, ArrangeButton=1, ButtonLayout="separate"
    )
    ts(c)["HideThumbnailsOnLostFocus"] = 1
    s, game = fleet(w, saved={}, settings=c)
    u.PostMessageW(s.h, 0x10, 0, 0)
    until(lambda: not u.IsWindow(s.h), "closed")
    w.focus(w.clients[NAMES[0]])
    until(lambda: len(on_screen(w)) == 2, "shown with a client in front")
    place = lambda n: rect(on_screen(w)[n])
    x, y, a, b = place("KickGroup")
    busy_drag(w, (x + 20, y + 10), (420, 510))
    until(
        lambda: place("KickGroup") == (400, 500, a, b),
        lambda: f"moved, {place('KickGroup')}",
    )
    assert fg() == w.clients[NAMES[0]], "the game keeps the focus"
    x, y, _, _ = place("Arrange")
    drag(w, (x + 20, y + 10), (400 + a + 20 + 6, 510 + 5))
    until(
        lambda: place("Arrange") == (400 + a, 500, a, b),
        lambda: f"snapped, {place('Arrange')}",
    )
    until(
        lambda: (
            w.saved()["global_Settings"]["Fleet"].get("ButtonPlaces", {}).get("Arrange")
            == dict(x=400 + a, y=500)
        ),
        "saved",
    )
    w.menu("Profiles", "Default")
    w.focus(w.clients[NAMES[1]])
    until(
        lambda: len(on_screen(w)) == 2 and place("KickGroup")[:2] == (400, 500),
        "the same place in another profile",
    )
    w.menu("Profiles", "T")
    o = w.client("Other", w.other)
    w.focus(o)
    until(lambda: not on_screen(w), "hidden with the thumbnails")
    w.focus(w.clients[NAMES[1]])
    until(lambda: len(on_screen(w)) == 2, "back")
    for n in NAMES:
        u.PostMessageW(w.clients[n], 0x10, 0, 0)
    until(lambda: not on_screen(w), "gone without a client", 5)


# ---------------------------------------------------------------- figures, client list, alert history, zoom and what is read aloud

QUICK = dict(monitoringInterval=100)
BOUNTY = "(bounty) <font size=12><b><color=0xff00aa00>{} ISK</b><color=0x77ffffff> added to next bounty payout"
MINED = (
    "(mining) You mined <color=0xff8dc169>150</color> units of <color=0xffffffff>Veldspar</color> "
    "with a lost residue of <color=0xffff454b>50</color> units"
)


def in_use(path):
    """Whether another program has this file open."""
    k = C.WinDLL("kernel32", use_last_error=True)
    k.CreateFileW.restype = C.c_void_p
    k.CreateFileW.argtypes = [
        W.LPCWSTR,
        W.DWORD,
        W.DWORD,
        C.c_void_p,
        W.DWORD,
        W.DWORD,
        W.HANDLE,
    ]
    k.CloseHandle.argtypes = [W.HANDLE]
    h = k.CreateFileW(path, 0x80000000, 0, None, 3, 0, None)
    if h == C.c_void_p(-1).value:
        assert C.get_last_error() == 32, C.get_last_error()
        return True
    k.CloseHandle(h)
    return False


def ever(cond, sec):
    end = time.perf_counter() + sec
    while time.perf_counter() < end:
        if cond():
            return True
        time.sleep(0.002)


def line_at(h, i):
    x, y, a, _ = rect(h)
    return x + a // 4, y + 30 + 26 * i + 13


def click_line(h, i):
    move(*line_at(h, i))
    mouse(2)
    mouse(4)


def strip(w, name):
    return ink(w, name, "0C0E12", 2)


def t_options_that_are_off(w):
    """They cost nothing: no window, and nobody opens the logs of the game. Each option that needs
    them does."""
    log = Log(w, NAMES[1])
    settings = lambda **k: new(
        Game_Logs_Monitoring=QUICK, DPS_Monitoring=dict(outgoingDPSEnabled=0), **k
    )
    w.start(settings())
    w.focus(w.clients[NAMES[0]])
    assert not ever(lambda: in_use(log.game), 3), "the log is read for nothing"
    assert not on_screen(w) and "" not in w.thumbs()
    for figure, needed in (
        ("memoryEnabled", False),
        ("bountyEnabled", True),
        ("miningEnabled", True),
    ):
        w.stop()
        w.start(settings(Thumbnail_Figures={figure: 1}))
        assert bool(ever(lambda: in_use(log.game), 3)) == needed, figure
    w.stop()
    s = settings()
    s["_Profiles"]["T"]["Game Logs Monitoring"]["monitoredEvents"] = events(
        gateJumped=dict(color="2196F3")
    )
    w.start(s)
    assert ever(lambda: in_use(log.game), 3), "an alert needs it"
    w.stop()
    s["_Profiles"]["T"]["Game Logs Monitoring"]["gameLogsMonitoringEnabled"] = 0
    w.start(s)
    assert not ever(lambda: in_use(log.game), 2), "the logs are turned off"


def t_figures(w):
    """ISK, ore, session time, CPU and memory: on a strip or as lines, and not on the active client
    if that is wanted."""
    every = dict.fromkeys(
        (
            "bountyEnabled",
            "miningEnabled",
            "sessionTimeEnabled",
            "cpuEnabled",
            "memoryEnabled",
        ),
        1,
    )
    logs = [Log(w, n) for n in NAMES[:2]]
    w.start(looks(Thumbnail_Figures=every, Game_Logs_Monitoring=QUICK))
    w.focus(w.clients[NAMES[0]])
    small = until(lambda: strip(w, NAMES[1]), "strip")
    white = lambda n: ink(w, n, "FFFFFF", 2)
    assert strip(w, NAMES[2]) and strip(w, NAMES[0]), "CPU and memory of the others"
    time.sleep(2.5)
    height = lambda n: len({y for _, y in strip(w, n)})
    low = height(NAMES[1])
    logs[1].write(BOUNTY.format("1 200 000"))
    logs[1].write(MINED)
    until(
        lambda: height(NAMES[1]) > low + 15,
        lambda: f"two lines more, {low}, {height(NAMES[1])}",
    )
    assert height(NAMES[0]) == low, "only this client"
    s = Gui(w)
    s.click("Test")
    whole_strip = lambda n: rows(ink(w, n, "0C0E12"))
    until(
        lambda: (
            "Test thumbnail" in w.thumbs()
            and strip(w, "Test thumbnail")
            and abs(whole_strip("Test thumbnail") - whole_strip(NAMES[1])) < 8
        ),
        "the test thumbnail, a little smaller, has as many lines",
    )
    w.stop()
    w.start(
        looks(
            Thumbnail_Figures=dict(every, hideForFocused=1), Game_Logs_Monitoring=QUICK
        )
    )
    w.focus(w.clients[NAMES[0]])
    until(
        lambda: strip(w, NAMES[1]) and not strip(w, NAMES[0]), "not on the active one"
    )
    w.focus(w.clients[NAMES[1]])
    until(lambda: strip(w, NAMES[0]) and not strip(w, NAMES[1]), "the other way round")
    w.stop()
    w.start(
        looks(
            Thumbnail_Figures=every,
            Game_Logs_Monitoring=QUICK,
            Hotkeys_Settings=dict(PreserveHotkeysOnLogout=1),
        )
    )
    w.focus(w.clients[NAMES[0]])
    until(
        lambda: strip(w, NAMES[1]) and height(NAMES[1]) > low + 15, "the whole session"
    )
    time.sleep(1.1)
    h = w.clients[NAMES[1]]
    rename(h, "EVE")
    until(lambda: NAMES[1] not in w.thumbs(), "logged out")
    os.remove(logs[1].chat)
    logs[1] = Log(w, NAMES[1])
    rename(h, "EVE - " + NAMES[1])
    until(lambda: NAMES[1] in w.thumbs(), "back")
    until(
        lambda: height(NAMES[1]) == low,
        lambda: f"nothing earned after the new login, {low}, {height(NAMES[1])}",
        2,
    )
    w.stop()
    w.start(
        looks(
            Thumbnail_Figures=dict(memoryEnabled=1, place="lines"),
            Game_Logs_Monitoring=dict(QUICK, systemTrackingEnabled=0),
        )
    )
    w.focus(w.clients[NAMES[0]])
    until(lambda: ink(w, NAMES[1], "FFFFFF", 1), "in the middle")
    assert not strip(w, NAMES[1])
    w.stop()
    w.start(
        looks(
            Thumbnail_Figures=dict(memoryEnabled=1),
            Game_Logs_Monitoring=dict(QUICK, gameLogsMonitoringEnabled=0),
        )
    )
    until(lambda: strip(w, NAMES[1]), "memory does not need the logs")


def t_client_list(w):
    """A line for each client. A click switches, the thumbnails can be hidden meanwhile, and the
    place is kept."""
    s = new(
        Client_List=dict(ShowClientList=1, HideThumbnails=1),
        Game_Logs_Monitoring=dict(
            QUICK,
            monitoredEvents=events(gateJumped=dict(color="2196F3")),
            eventDisplayDuration=60000,
        ),
    )
    log = Log(w, NAMES[2])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    h = until(lambda: on_screen(w).get("Clients"), "list")
    assert rect(h)[3] == 30 + 4 * 26 + 6, rect(h)
    until(lambda: not any(map(visible, w.thumbs().values())), "no thumbnails")
    marked = lambda i: color_at(rect(h)[0] + 5, line_at(h, i)[1]) == "E36A0D"
    until(lambda: marked(0) and not marked(1), "mark")
    click_line(h, 3)
    w.active(NAMES[3])
    until(lambda: marked(3) and not marked(0), "mark")
    click_line(h, 1)
    w.active(NAMES[1])
    before = picture(h)
    log.write(JUMP)
    until(
        lambda: any(
            c != before[p] for p, c in picture(h).items() if 30 + 52 < p[1] < 30 + 78
        ),
        "alert in its line",
    )
    assert all(c == before[p] for p, c in picture(h).items() if p[1] < 30 + 50), (
        "the other lines are the same"
    )
    x, y, a, b = rect(h)
    busy_drag(w, (x + 200, y + 10), (900, 510))
    until(lambda: rect(h) == (700, 500, a, b), lambda: f"moved, {rect(h)}")
    assert fg() == w.clients[NAMES[1]]
    until(
        lambda: (
            w.saved()["global_Settings"].get("PanelPlaces")
            == dict(Clients=dict(x=700, y=500))
        ),
        "saved",
    )
    w.client("EVE - Extra")
    until(lambda: rect(h)[3] == b + 26, "one more")
    u.PostMessageW(w.clients.pop("Extra"), 0x10, 0, 0)
    until(lambda: rect(h)[3] == b, "one less", 5)
    w.stop()
    w.start(keep=True)
    w.focus(w.clients[NAMES[0]])
    assert rect(until(lambda: on_screen(w).get("Clients"), "list"))[:2] == (700, 500), (
        "the same place again"
    )
    w.menu("Hide Thumbnails")
    stays(lambda: on_screen(w), "no thumbnail, stays")
    s = w.saved()
    ts(s)["HideThumbnailsOnLostFocus"] = 1
    w.stop()
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    until(lambda: on_screen(w), "list")
    w.focus(w.client("Other", w.other))
    until(lambda: not on_screen(w), "hidden while another program is used")
    w.focus(w.clients[NAMES[0]])
    until(lambda: on_screen(w), "back")


def t_alert_history(w):
    """The latest alerts, the newest one first. The same one again within a minute takes no second
    line. A click switches to the client."""
    s = new(
        Alert_History=dict(ShowAlertHistory=1, Lines=3),
        Game_Logs_Monitoring=dict(
            QUICK,
            monitoredEvents=events(
                gateJumped=dict(color="2196F3"), warpDisrupted=dict(color="F2FF00")
            ),
        ),
    )
    logs = [Log(w, n) for n in NAMES[:3]]
    w.start(s)
    w.focus(w.clients[NAMES[3]])
    h = until(lambda: on_screen(w).get("Alerts"), "history")
    assert rect(h)[3] == 30 + 3 * 26 + 6
    time.sleep(0.5)
    dots = lambda: [color_at(rect(h)[0] + 234, line_at(h, i)[1]) for i in range(3)]
    logs[1].write(JUMP)
    until(lambda: dots()[0] == "2196F3", "first")
    logs[2].write(SCRAM)
    until(lambda: dots()[:2] == ["F2FF00", "2196F3"], "second")
    logs[1].write(JUMP)
    until(lambda: dots()[:2] == ["2196F3", "F2FF00"], "the same one again")
    assert dots()[2] not in ("2196F3", "F2FF00"), dots()
    click_line(h, 1)
    w.active(NAMES[2])
    click_line(h, 0)
    w.active(NAMES[1])
    click_line(h, 2)
    time.sleep(0.3)
    assert fg() == w.clients[NAMES[1]], "nothing in this line"
    u.PostMessageW(w.clients.pop(NAMES[2]), 0x10, 0, 0)
    until(lambda: len(w.thumbs()) == 3, "closed", 5)
    click_line(h, 1)
    time.sleep(0.3)
    assert fg() == w.clients[NAMES[1]] and dots()[1] == "F2FF00", (
        "the line of a closed client stays"
    )
    b = w.clients[NAMES[3]]
    w.focus(b)
    rename(b, "EVE - " + NAMES[1])
    until(lambda: NAMES[3] not in w.thumbs(), "a second window of the same character")
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.3)
    click_line(h, 0)
    until(lambda: fg() == b, "the window used last")


def t_alerts_of_one_reading(w):
    """Alerts of several clients that are read together are in the order in which they came."""
    s = new(
        Alert_History=dict(ShowAlertHistory=1, Lines=3),
        Game_Logs_Monitoring=dict(
            monitoringInterval=1000,
            monitoredEvents=events(
                gateJumped=dict(color="2196F3"), warpDisrupted=dict(color="F2FF00")
            ),
        ),
    )
    logs = [Log(w, n) for n in NAMES[:3]]
    w.start(s)
    w.focus(w.clients[NAMES[3]])
    h = until(lambda: on_screen(w).get("Alerts"), "history")
    time.sleep(1.5)
    dots = lambda: [color_at(rect(h)[0] + 234, line_at(h, i)[1]) for i in range(2)]
    for early, late in (logs[0], logs[1]), (logs[1], logs[0]):
        for log, text, ago in (late, JUMP, 1), (early, SCRAM, 4):
            with open(log.game, "a", newline="") as f:
                f.write(
                    f"[ {time.strftime('%Y.%m.%d %H:%M:%S', time.gmtime(time.time() - ago))} ] {text}\r\n"
                )
        until(lambda: "F2FF00" in dots(), "read", 5)
        time.sleep(0.3)
        assert dots() == ["2196F3", "F2FF00"], dots()
        w.stop()
        w.start(s)
        w.focus(w.clients[NAMES[3]])
        h = until(lambda: on_screen(w).get("Alerts"), "history")
        time.sleep(1.5)


def t_lists_and_settings_window(w):
    """The settings window is in front of the lists while it is used, or they could hide its
    buttons. More figures make the list wider."""
    s = new(
        Client_List=dict(ShowClientList=1),
        Thumbnail_Figures=dict.fromkeys(
            (
                "bountyEnabled",
                "miningEnabled",
                "sessionTimeEnabled",
                "cpuEnabled",
                "memoryEnabled",
            ),
            1,
        ),
    )
    s["global_Settings"]["PanelPlaces"] = dict(Clients=dict(x=700, y=100))
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    h = until(lambda: on_screen(w).get("Clients"), "list")
    assert rect(h) == (700, 100, 690, 140), rect(h)
    g = Gui(w)
    u.SetWindowPos(g.h, None, 200, 50, 1000, 650, 0x14)
    w.focus(g.h)
    until(lambda: at_point(800, 150) == g.h, "settings in front")
    stays(lambda: at_point(800, 150) == g.h and visible(h), "and stay there", 1.5)
    w.focus(w.clients[NAMES[1]])
    until(lambda: at_point(800, 150) == h, "the list is in front of the game")


def t_list_without_clients(w):
    """Thumbnails that are hidden because of the client list come back when no client is left, and
    the list with it."""
    s = new(Client_List=dict(ShowClientList=1, HideThumbnails=1))
    s["_Profiles"]["T"]["Non-EVE Applications"] = dict(
        NonEVEHotkeys=dict(exe=["other.exe"], title=[""], hotkey=["F17"])
    )
    w.client("My notes", w.other)
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 5, "thumbnails", 5)
    until(
        lambda: on_screen(w) and not any(map(visible, w.thumbs().values())),
        "only the list",
    )
    for n in NAMES:
        u.PostMessageW(w.clients.pop(n), 0x10, 0, 0)
    until(
        lambda: not on_screen(w) and visible(w.thumbs().get("My notes", 0)),
        "only the program",
        6,
    )
    w.client("EVE - Finn Tarrow")
    until(
        lambda: on_screen(w) and not any(map(visible, w.thumbs().values())),
        "only the list again",
        5,
    )
    w.stop()
    ts(s)["HideThumbnailsOnLostFocus"] = 1
    s["_Profiles"]["T"]["Non-EVE Applications"]["NonEVEHotkeys"]["title"] = ["My"]
    o = w.client("Something else", w.other)
    w.start(s, wait=False)
    until(lambda: w.app and w.main() and len(w.thumbs()) == 2, "thumbnails", 5)
    w.focus(o)
    time.sleep(0.8)
    u.PostMessageW(w.clients.pop("Finn Tarrow"), 0x10, 0, 0)
    until(lambda: len(w.thumbs()) == 1, "closed", 5)
    stays(
        lambda: not visible(w.thumbs()["My notes"]),
        "hidden while another program is used",
        1.5,
    )


def t_fleet_buttons_and_lists(w):
    """The buttons of the fleet are in front of a list that lies at the same place."""
    c = new(Client_List=dict(ShowClientList=1), Alert_History=dict(ShowAlertHistory=1))
    c["global_Settings"].update(
        Fleet=dict(
            KickGroupButton=1,
            ArrangeButton=1,
            ButtonLayout="separate",
            ButtonPlaces=dict(
                KickGroup=dict(x=800, y=320), Arrange=dict(x=1300, y=640)
            ),
        ),
        PanelPlaces=dict(Clients=dict(x=700, y=300), Alerts=dict(x=1200, y=600)),
    )
    s, game = fleet(w, saved={}, settings=c)
    u.PostMessageW(s.h, 0x10, 0, 0)
    until(lambda: not u.IsWindow(s.h), "closed")
    w.focus(w.clients[NAMES[0]])
    until(lambda: len(on_screen(w)) == 4, "buttons and lists")
    front_ = lambda: (
        (at_point(850, 340), at_point(1350, 660))
        == (on_screen(w)["KickGroup"], on_screen(w)["Arrange"])
    )
    until(front_, "in front")
    w.focus(w.clients[NAMES[1]])
    stays(front_, "also after a switch", 0.6)
    assert at_point(720, 400) == on_screen(w)["Clients"]


def whole(h):
    """The enlarged thumbnail has its text and its white border in front of the picture."""
    a = {p: c for p, c in picture(h).items()}
    _, _, x, y = rect(h)
    return (
        a[1, y // 2] == a[x // 2, 1] == a[x - 2, y // 2] == "FFFFFF"
        and sum(
            c == "FFFFFF" for (i, j), c in a.items() if 4 < i < x - 4 and 4 < j < y // 3
        )
        > 200
    )


def t_zoom(w):
    """The thumbnail under the mouse is shown larger until a click or until the mouse leaves it."""
    s = looks(Thumbnails_Behavior=dict(ZoomOnHover=1, ZoomPercent=200))
    s["_Profiles"]["T"]["Thumbnail Positions"][NAMES[1]] = dict(
        x=600, y=400, width=260, height=150
    )
    w.start(s)
    move(10, 900)
    w.focus(w.clients[NAMES[0]])
    large = lambda: next(
        (
            h
            for h in wins("LpsThumb", w.app.pid)
            if title(h) == "Enlarged" and visible(h)
        ),
        None,
    )
    assert not large()
    x, y = w.center(NAMES[1])
    move(x, y)
    h = until(large, "enlarged")
    assert rect(h) == (470, 325, 520, 300), rect(h)
    until(lambda: whole(h), "with text and border")
    stays(large, "as long as the mouse is there", 0.6)
    move(x + 40, y + 20)
    stays(lambda: large() == h, "the same one")
    assert u.WindowFromPoint(W.POINT(x, y)) == w.thumbs()[NAMES[1]], (
        "the mouse still reaches the thumbnail"
    )
    move(480, 330)
    until(lambda: not large(), "left")
    move(x, y)
    until(large, "again")
    mouse(2)
    mouse(4)
    w.active(NAMES[1])
    assert not large(), "gone with the click"
    move(x + 10, y)
    stays(lambda: not large(), "not again on the same thumbnail")
    a, b = w.center(NAMES[2])
    move(a, b)
    until(large, "another one")
    assert rect(large())[1] == 0, "not outside of the screen"
    move(x, y)
    until(lambda: large() and rect(large())[0] == 470, "back")
    u.mouse_event(8, 0, 0, 0, 0)
    time.sleep(0.05)
    assert not large(), "gone for a move"
    move(x + 100, y + 100)
    mouse(0x10)
    until(lambda: rect(w.thumbs()[NAMES[1]])[:2] == (700, 500), "moved")
    u.PostMessageW(w.clients.pop(NAMES[1]), 0x10, 0, 0)
    until(
        lambda: len(w.thumbs()) == 3,
        lambda: f"closed with its picture, {w.thumbs()}",
        5,
    )
    x, y = w.center(NAMES[2])
    move(x, y)
    h = until(large, "enlarged")
    for k, n in (("f15", NAMES[2]), ("f16", NAMES[3]), ("f13", NAMES[0])):
        w.tap(k)
        w.active(n)
        time.sleep(0.2)
        assert large() == h and all(t in wins_below(h) for t in w.thumbs().values()), (
            "in front of the small ones after a switch"
        )
        until(lambda: whole(h), "still with text and border")
    middle = lambda: (
        len(
            {
                c
                for (i, j), c in picture(h).items()
                if abs(i - rect(h)[2] // 2) < 15 and abs(j - rect(h)[3] // 2) < 6
            }
        )
        > 1
    )
    until(middle, "title in the middle of the client")
    u.SetWindowPos(w.clients[NAMES[2]], None, 0, 0, 1500, 900, 0x16)
    time.sleep(1)
    assert large() == h and middle(), "the whole client after its size has changed"


def t_zoom_not_on_top(w):
    """With thumbnails that can lie behind the game, only the enlarged one comes to the front."""
    s = looks(
        dict(ShowThumbnailsAlwaysOnTop=0),
        Thumbnails_Behavior=dict(ZoomOnHover=1, ZoomPercent=200),
    )
    s["_Profiles"]["T"]["Thumbnail Positions"][NAMES[2]] = dict(
        x=500, y=500, width=260, height=150
    )
    w.start(s)
    a = w.clients[NAMES[0]]
    w.focus(w.clients[NAMES[3]])
    w.focus(a)
    behind = lambda: a in wins_above(w.thumbs()[NAMES[2]])
    until(behind, "behind the game")
    u.SetWindowPos(w.thumbs()[NAMES[1]], None, 0, 0, 0, 0, 0x13)
    move(*w.center(NAMES[1]))
    h = until(
        lambda: next(
            (
                h
                for h in wins("LpsThumb", w.app.pid)
                if title(h) == "Enlarged" and visible(h)
            ),
            None,
        ),
        "enlarged",
    )
    assert a in wins_below(h)
    until(lambda: whole(h), "with text and border")
    stays(behind, "the others stay behind the game", 0.6)


def t_newest_alert_and_minimize(w):
    """Shortcuts: to the client with the newest alert, all clients down, one group down."""
    s = new(
        Hotkeys_Settings=dict(Newest_Alert_Hotkey="F18", Minimize_All_Hotkey="F19"),
        Client_Settings=dict(Dont_Minimize_Clients=[NAMES[3]]),
        Game_Logs_Monitoring=dict(
            QUICK,
            monitoredEvents=events(
                gateJumped=dict(color="2196F3"), warpDisrupted=dict(color="F2FF00")
            ),
        ),
    )
    s["_Profiles"]["T"]["Hotkey Groups"]["Main"].update(
        Characters=NAMES[1:3], MinimizeHotkey="F21"
    )
    logs = [Log(w, n) for n in NAMES[:3]]
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.8)
    w.tap("f18")
    time.sleep(0.3)
    assert fg() == w.clients[NAMES[0]], "no alert yet"
    logs[1].write(JUMP)
    time.sleep(0.5)
    logs[2].write(SCRAM)
    time.sleep(0.5)
    w.tap("f18")
    w.active(NAMES[2])
    w.tap("f18")
    w.active(NAMES[1])
    w.tap("f18")
    w.active(NAMES[2])
    low = lambda: [bool(u.IsIconic(w.clients[n])) for n in NAMES]
    w.tap("f21")
    until(lambda: low() == [False, True, True, False], low)
    w.click(NAMES[1])
    w.active(NAMES[1])
    w.click(NAMES[0])
    w.active(NAMES[0])
    w.tap("f19")
    until(lambda: low() == [True, True, True, False], low)
    stays(lambda: low() == [True, True, True, False], "they stay down", 0.8)
    w.click(NAMES[2])
    w.active(NAMES[2])
    w.stop()
    s["_Profiles"]["T"]["Hotkeys Settings"]["PreserveHotkeysOnLogout"] = 1
    w.start(s)
    [(w.click(n), w.active(n)) for n in (NAMES[1], NAMES[0])]
    rename(w.clients[NAMES[1]], "EVE")
    until(lambda: NAMES[1] not in w.thumbs(), "logged out")
    w.tap("f21")
    until(lambda: low() == [False, True, True, False], low)


def t_read_aloud(w):
    """The voice of Windows is only loaded when an alert is read aloud. A computer without sound
    tells it in the log."""
    told = lambda: (
        "could not be read aloud" in open(os.path.join(w.dir, "EVE-X-diag.log")).read()
    )
    voice = lambda: (
        "sapi.dll"
        in subprocess.run(
            ["tasklist", "/fi", f"PID eq {w.app.pid}", "/m", "/fo", "list"],
            capture_output=True,
            text=True,
        ).stdout.lower()
    )
    s = new(
        Game_Logs_Monitoring=dict(
            QUICK, monitoredEvents=events(gateJumped=dict(color="2196F3"))
        )
    )
    log = Log(w, NAMES[1])
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.8)
    log.write(JUMP)
    time.sleep(1.5)
    assert not voice() and not told(), "off"
    w.stop()
    s["_Profiles"]["T"]["Game Logs Monitoring"]["speakAlerts"] = 1
    w.start(s)
    w.focus(w.clients[NAMES[0]])
    time.sleep(0.8)
    assert not voice(), "nothing to say yet"
    log.write(JUMP)
    until(lambda: voice() or told(), "spoken", 5)
    assert w.app.poll() is None and (SOUND or until(told, "told", 5))


def t_pages_of_the_new_options(w):
    """All of them are off at first and count after Apply."""
    w.start(new())
    s = Gui(w)
    s.page("Client list and alert history")
    find = lambda *p: "Toggle(Path([" + ", ".join(f'"{i}"' for i in ("p", *p)) + "]))"
    off = lambda *p: (
        next(i for i in s.items() if i[6] == f"Some({find(*p)})")[5] == "Switch(false)"
    )
    all_ = [
        ("Client List", "ShowClientList"),
        ("Alert History", "ShowAlertHistory"),
        ("Thumbnails Behavior", "ZoomOnHover"),
    ]
    assert all(off(*p) for p in all_) and not on_screen(w)
    for p in all_:
        s.click(find(*p))
    assert not on_screen(w), "only after Apply"
    s.apply()
    until(lambda: set(on_screen(w)) == {"Clients", "Alerts"}, "both")
    s.page("Figures on the thumbnails")
    figures = [
        ("Thumbnail Figures", k)
        for k in (
            "bountyEnabled",
            "miningEnabled",
            "sessionTimeEnabled",
            "cpuEnabled",
            "memoryEnabled",
        )
    ]
    assert all(off(*p) for p in figures)
    for p in figures:
        s.click(find(*p))
    s.pick('Choose(Path(["p", "Thumbnail Figures", "place"])', "Lines in the picture")
    s.page("Appearance")
    text = 'Toggle(Path(["p", "Thumbnail Settings", "ShowThumbnailTextOverlay"]))'
    s.click(text)
    s.page("Figures on the thumbnails")
    assert s.has("The text on the thumbnails is turned off")
    s.page("Appearance")
    s.click(text)
    s.page("Figures on the thumbnails")
    assert not s.has("The text on the thumbnails is turned off")
    s.apply()
    until(lambda: w.profile()["Thumbnail Figures"]["place"] == "lines", "saved")
    s.page("Sounds")
    assert off("Game Logs Monitoring", "speakAlerts")
    p = w.profile()
    assert p["Client List"]["ShowClientList"] and all(p[a][b] for a, b in figures)
    s.page("Client list and alert history")
    for p in all_:
        s.click(find(*p))
    s.apply()
    until(lambda: not on_screen(w), "off again")


def t_fleet_layout(w):
    s, game = fleet(w, saved={})
    s.page("Layouts")
    s.click('Fleet(Design(""))')
    s.type("Edit(Fleet(Design)", "Site")
    s.click("Fleet(AddWing)")
    s.click("Fleet(AddSquad(1))")
    assert s.has("Wing 2") and s.has("Squad 2")
    for _ in range(3):
        s.click("Fleet(AddSquad(0))")
    for _ in range(2):
        s.click("Fleet(RemoveSquad(0, 0))")
    assert s.find("Fleet(RemoveSquad(0, 2))") and not s.find(
        "Fleet(RemoveSquad(0, 3))"
    ), "a double click removes one"
    for n in (1, 0):
        time.sleep(0.6)
        s.click("Fleet(RemoveSquad(0, 0))")
        assert bool(s.find("Fleet(RemoveSquad(0, 1))")) == bool(n)
    P = lambda n, free=True: f"Fleet(Carry(Pilot({pid(n)}, {str(free).lower()})"
    drag_to(s, P(PILOTS[0]), "Fleet(Spot(Fleet))")
    drag_to(s, P(PILOTS[1]), "Fleet(Spot(Wing(1)))")
    drag_to(s, P(PILOTS[2]), "Fleet(Spot(Squad(1, 1)))")
    drag_to(s, P(PILOTS[4]), "Fleet(Spot(Members(1, 1)))", 40, 75)
    assert all(s.find(P(PILOTS[i], False)) for i in (0, 1, 2, 4)), "seats"
    s.click("Fleet(Spot(Members(0, 0)))")
    s.click(P(PILOTS[5]))
    drag_to(s, P(PILOTS[4], False), "Fleet(Spot(List))", 60, 300)
    assert s.find(P(PILOTS[4])), "back in the list"
    s.type("Edit(Fleet(Folder)", "Pack")
    until(lambda: s.has('Heading("Pack")'), "folder")
    drag_to(s, P(PILOTS[6]), 'Fleet(Spot(Folder("Pack")))', 20, 12)
    drag_to(s, P(PILOTS[7]), 'Fleet(Spot(Folder("Pack")))', 20, 12)
    until(lambda: load(w.fleet)["folders"] == {"Pack": [1006, 1007]}, "folder saved")
    drag_to(s, 'Fleet(Carry(Folder("Pack")', "Fleet(Spot(Members(1, 0)))", 40, 60)
    assert s.has("Pack: 2 pilots added") and s.has("6 of 256 pilots")
    s.pick('Fleet(EditFolder("Pack"))', "Rename")
    s.type("", "Pack 2")
    until(lambda: s.has('Heading("Pack 2")'), "renamed")
    s.click('Fleet(Carry(Folder("Pack 2")')
    until(lambda: s.has("Caret(false)") or not s.has("Caret(true)"), "shut")
    i = next(i for i in s.items() if i[5].startswith('MenuPage("Groups"'))
    s.click(i[6][5:-1], False)
    assert "without saving" in w.answer(2)
    assert s.has('Title("Layout")'), "stays"
    s.click("Fleet(Save)")
    until(lambda: s.has('Heading("Site")'), "saved")
    l = load(w.fleet)["layouts"]["Site"]
    assert l["squads"] == [1, 2] and len(l["pilots"]) == 6, l
    s.click('Fleet(Arrange("Site"))')
    until(
        lambda: (
            "Working" not in str(s.items())
            and s.has("Used for invites")
            or game.seat(PILOTS[2]) == ("squad_commander", 1, 1)
        ),
        "arranged",
        8,
    )
    until(
        lambda: (
            (
                game.seat(PILOTS[0])[0],
                game.seat(PILOTS[1]),
                game.seat(PILOTS[2]),
                game.seat(PILOTS[6]),
                game.seat(PILOTS[5]),
            )
            == (
                "fleet_commander",
                ("wing_commander", 1, -1),
                ("squad_commander", 1, 1),
                ("squad_member", 1, 0),
                ("squad_member", 0, 0),
            )
        ),
        lambda: f"{[game.seat(p) for p in game.inside()]}",
        8,
    )
    s.click('Fleet(Design("Site"))')
    s.type("Edit(Fleet(Find)", "Nobody Here")
    until(lambda: s.has("no character named Nobody Here"), "typo")
    s.type("Edit(Fleet(Find)", "pike danner")
    until(
        lambda: (
            s.has("Pike Danner is in the list")
            and s.find(f"Fleet(Carry(Pilot({pid('Pike Danner')}")
        ),
        "added",
    )
    s.click("Fleet(RemoveWing(1))")
    s.click("Fleet(Cancel)", False)
    w.answer(1)
    until(lambda: s.has('Heading("Site")'), "left")
    assert len(load(w.fleet)["layouts"]["Site"]["pilots"]) == 6, "not saved"


def t_fleet_take_over(w):
    """Logins, groups and settings of PochvenFleetMaker; its own file stays as it is."""
    old = os.path.join(w.dir, "PochvenFleetMaker", "data.json")
    os.makedirs(os.path.dirname(old))
    with open(old, "w", encoding="utf-8") as f:
        json.dump(
            dict(
                chars={
                    str(FIRST): dict(name=PILOTS[0], refresh=protect(f"token {FIRST}"))
                },
                groups={"Out": [1004]},
                settings=dict(
                    boss_position="squad",
                    hotkeys=dict(kick_group="Ctrl+Alt+K", invite_back="Ctrl+Shift+F9"),
                ),
            ),
            f,
        )
    before = open(old, "rb").read()
    s, game = fleet(w)
    s.page("Members")
    s.click("Fleet(TakeOver)")
    until(lambda: members_shown(s), "fleet", 8)
    f = until(
        lambda: (
            (f := w.saved()["global_Settings"].get("Fleet"))
            and f.get("BossPosition") == "squad"
            and f
        ),
        "settings saved",
    )
    assert (f["InviteBackHotkey"], f.get("KickGroupHotkey", "^!F8")) == (
        "^+F9",
        "^!F8",
    ), f
    s.page("Groups")
    assert s.has('Input("Out")') and open(old, "rb").read() == before
    s.page("Characters and shortcuts")
    assert (
        s.has('Input("Ctrl + Shift + F9")')
        and not s.find("Apply")
        and s.find("Fleet(TakeOver)")
    ), "also after a login"


def t_fleet_no_answer(w):
    s, game = fleet(w, saved={})
    game.broken = 503
    until(lambda: s.has("do not answer"), "message", 9)
    assert {*PILOTS[:3], *PILOTS[4:10]} <= set(names_of(s)), "the list stays"
    s.click("Fleet(Kick(1004))")
    until(
        lambda: (
            s.has('Warn("That did not work')
            or s.has("Elin Marsh could not")
            or s.has("not kicked")
        ),
        lambda: str([i[5] for i in s.items() if "Warn" in i[5]]),
        3,
    )
    game.broken = 0
    game.rows.pop(1005)
    s.click("Fleet(Refresh)")
    until(lambda: "Finn Tarrow" not in names_of(s), "up to date again", 5)


def t_fleet_marks_and_messages(w):
    """Each list keeps its own marks. What went wrong is told, also while a setting waits for
    Apply."""
    s, game = fleet(w, saved=dict(groups={"Out": [1005]}))
    x, y, *_ = rect(s.h)
    told = lambda: any('Muted("Kicked' in i[5] and i[4] == "Fixed" for i in s.items())
    s.click("Fleet(Mark(1004))")
    s.click("Fleet(Mark(1003))")
    s.click("Fleet(KickMarked)")
    until(
        lambda: 1004 not in game.rows and "Elin Marsh" not in names_of(s), "kicked", 5
    )
    assert not told()
    u.SetWindowPos(s.h, None, x, y, 880, 640, 4)
    until(told, "news below a narrow page")
    u.SetWindowPos(s.h, None, x, y, 1180, 700, 4)
    assert s.has('"Invite 1"')
    s.click("Fleet(InviteMarked)")
    until(lambda: 1003 in game.invites, "invited", 5)
    assert not s.has('"Invite 1"')
    s.page("Characters and shortcuts")
    s.pick('Choose(Path(["g", "Fleet", "BossPosition"])', "Stays where it is")
    assert s.find("Apply")
    s.page("Groups")
    game.broken = 503
    s.click('Fleet(KickGroup("Out"))')
    until(
        lambda: any('Warn("' in i[5] and "Finn Tarrow" in i[5] for i in s.items()),
        "the problem is told",
        5,
    )
    game.broken = 0
    s.click("Discard")


def t_fleet_lists(w):
    """Groups, folders, layouts and the history: select, invite, replace, delete, and names that
    exist already."""
    seat = lambda n, squad: dict(id=pid(n), role="squad_member", wing=0, squad=squad)
    s, game = fleet(
        w,
        saved=dict(
            groups={"Out": [1004, 1005], "Two": [1006]},
            folders={"Pack": [1006, 1007]},
            layouts={"Site": dict(squads=[1], pilots=[seat("Elin Marsh", 0)])},
        ),
    )
    s.click('Fleet(MarkGroup("Out"))')
    assert s.has("2 selected")
    s.click("Fleet(Unmark)")
    assert not s.has(" selected")
    s.click("Fleet(MarkAll)")
    assert s.has("8 selected")
    s.click(f"Fleet(Invite({pid(NAMES[3])}))")
    until(
        lambda: pid(NAMES[3]) in game.invites and s.has("Waiting for Accept"),
        "invited",
        5,
    )
    s.click("Fleet(NewGroup)")
    s.type("", "Out", 0)
    s.click("Fleet(SaveGroup)", False)
    assert "Out exists already" in w.answer(2)
    assert load(w.fleet)["groups"]["Out"] == [1004, 1005]
    s.click("Fleet(SaveGroup)", False)
    w.answer(1)
    until(lambda: len(load(w.fleet)["groups"]["Out"]) == 8, "replaced")
    s.type('Edit(Fleet(GroupName("Two"))', "Out")
    assert s.has("There is a group with the name Out already.") and set(
        load(w.fleet)["groups"]
    ) == {"Out", "Two"}
    game.boss = 1001
    s.page("Members")
    s.click("Fleet(Refresh)")
    until(lambda: s.has("is not the boss"), "another boss", 6)
    game.boss = FIRST
    me = game.rows.pop(FIRST)
    s.click("Fleet(Refresh)")
    until(
        lambda: s.has("None of your logged-in characters is in a fleet"), "no fleet", 6
    )
    game.rows[FIRST] = me
    s.click("Fleet(Refresh)")
    until(lambda: members_shown(s), "back", 6)
    s.page("Layouts")
    s.click('Fleet(UseLayout("Site"))')
    assert s.has("Used for invites")
    s.click('Fleet(Design("Site"))')
    s.click('Fleet(AddFolder("Pack"))')
    assert s.has("Pack: 2 pilots added") and s.has("3 of 256 pilots")
    s.click(f"Fleet(Take({pid('Gwen Holt')}))")
    assert s.has("2 of 256 pilots")
    s.type("Edit(Fleet(Folder)", "Pack")
    assert s.has("There is a folder with the name Pack already.")
    s.type("Edit(Fleet(Folder)", "Next")
    until(lambda: s.has('Heading("Next")'), "folder")
    s.pick('Fleet(EditFolder("Next"))', "Rename")
    s.type("", "Pack")
    assert s.has("There is a folder with the name Pack already.") and s.has(
        'Heading("Next")'
    )
    s.pick('Fleet(EditFolder("Pack"))', "Delete the folder")
    assert "Its pilots stay" in w.answer(1)
    until(lambda: list(load(w.fleet)["folders"]) == ["Next"], "folder deleted")
    assert s.has("No folder") and s.find(f"Fleet(Carry(Pilot({pid('Gwen Holt')}, true)")
    s.click("Fleet(Save)")
    until(lambda: len(load(w.fleet)["layouts"]["Site"]["pilots"]) == 2, "layout saved")
    s.click('Fleet(DeleteLayout("Site"))', False)
    w.answer(1)
    until(lambda: s.has("No layouts yet"), "deleted")
    s.page("Members")
    s.click("Fleet(Kick(1004))")
    until(lambda: 1004 not in game.rows, "kicked", 5)
    s.page("History")
    until(lambda: s.find("Fleet(Invite(1004))"), "left", 5)
    s.click("Fleet(Invite(1004))")
    until(
        lambda: 1004 in game.invites and s.has("Waiting for Accept"),
        "invited from the history",
        5,
    )
    s.click("Fleet(ClearHistory)", False)
    w.answer(1)
    until(
        lambda: "Elin Marsh" not in names_of(s) and "Bram Kestrel" in names_of(s),
        "only who is in the fleet",
    )
    assert load(w.fleet)["layouts"] == {} and load(w.fleet)["settings"]["layout"] == ""


def t_fleet_exit_while_waiting(w):
    """What was saved last is on the disk, also when the servers let the program wait."""
    s, game = fleet(w, saved={})
    s.page("Layouts")
    s.click('Fleet(Design(""))')
    s.type("Edit(Fleet(Design)", "Late")
    drag_to(s, f"Fleet(Carry(Pilot({pid(PILOTS[4])}, true)", "Fleet(Spot(Squad(0, 0)))")
    n = len(game.calls)
    game.broken = "slow"
    until(lambda: len(game.calls) > n, "request that hangs", 9)
    s.type("Edit(Fleet(Folder)", "Pack")
    assert s.has('Heading("Pack")'), "folder shown at once"
    open_ = str(s.items()).count("Caret(true)")
    s.click('Fleet(Carry(Folder("Pack")')
    assert str(s.items()).count("Caret(true)") != open_, "shut at once"
    s.click("Fleet(Save)")
    s.click('Fleet(UseLayout("Late"))')
    assert (
        s.has('Heading("Late")')
        and s.has("Stop using it")
        and "Late" not in load(w.fleet).get("layouts", {})
    ), "shown, not saved yet"
    w.stop()
    f = load(w.fleet)
    assert (
        "Late" in f["layouts"]
        and f["folders"] == {"Pack": []}
        and f["settings"]["layout"] == "Late"
    ), f


def t_fleet_full(w):
    """256 pilots, also in the smallest window."""
    s, game = fleet(
        w, PILOTS, saved=dict(groups={"All": [FIRST + i for i in range(1, 256)]})
    )
    assert s.has("256 in the fleet")
    u.SetWindowPos(s.h, None, 0, 0, 500, 300, 6)
    s.click("Fleet(MarkAll)")
    assert s.has("255 selected")
    for p in ("Groups", "Layouts", "History", "Characters and shortcuts", "Members"):
        s.page(p)
        u.SendMessageW(s.h, 0x100, 0x23, 0)
        u.SendMessageW(s.h, 0xF, 0, 0)
    news = lambda: [
        i[5]
        for i in s.items()
        if i[4] == "Fixed"
        and i[5].startswith(('Muted("', 'Warn("'))
        and len(i[5]) > 9
        and int(i[1]) > 800
    ]
    u.SetWindowPos(s.h, None, 0, 0, 1200, 900, 6)
    s.page("Groups")
    assert news()
    s.page("Members")
    assert not news(), news()
    [
        u.SendMessageW(s.h, 0x20A, (-120 & 0xFFFF) << 16, s.at(400, 300, True))
        for _ in range(30)
    ]
    assert news(), "the list of messages is out of sight"
    u.SetWindowPos(s.h, None, 0, 0, 500, 300, 6)
    s.page("Layouts")
    s.type("Edit(Fleet(Layout)", "Full")
    until(lambda: s.has('Heading("Full")'), "saved", 5)
    s.click('Fleet(Design("Full"))')
    assert s.has("256 of 256 pilots")
    t = time.perf_counter()
    for _ in range(10):
        u.SendMessageW(s.h, 0x20A, (-120 & 0xFFFF) << 16, s.at(400, 300, True))
        u.UpdateWindow(s.h)
    assert time.perf_counter() - t < 1.5, f"slow: {time.perf_counter() - t:.2f} s"
    s.click("Fleet(AddSquad(0))")
    s.click("Fleet(Cancel)", False)
    w.answer(1)


def t_fleet_logins_and_old_connections(w):
    """A browser keeps a connection to the login address open; the game server closes one that is
    not used."""
    import socket

    s, game = fleet(w)
    s.page("Members")
    game.broken = 0
    idle = []
    old = game.RequestHandlerClass.timeout
    try:
        game.RequestHandlerClass.timeout = 2
        authorize = game.RequestHandlerClass.authorize

        def slow(self, q):
            c = socket.create_connection(("127.0.0.1", 8766))
            idle.append(c)
            authorize(self, q)

        game.RequestHandlerClass.authorize = slow
        s.click("Fleet(Login)")
        until(lambda: members_shown(s) and not s.has("Working"), "fleet", 14)
        assert len(idle) == 1
        game.login = pid("Bram Kestrel")
        s.page("Characters and shortcuts")
        s.click("Fleet(Login)")
        until(
            lambda: len(load(w.fleet)["chars"]) == 2,
            lambda: (
                f"second login, {[i[5] for i in s.items() if 'needs port' in i[5]]}"
            ),
            14,
        )
        assert not s.has("needs port")
        s.page("Groups")
        u.PostMessageW(s.h, 0x10, 0, 0)
        until(lambda: not u.IsWindow(s.h), "closed")
        time.sleep(4)
        w.focus(w.clients[NAMES[0]])
        n = len(game.invites)
        w.tap("ctrl", "alt", "f10")
        until(lambda: pid(NAMES[3]) in game.invites, "invited after a pause", 6)
    finally:
        game.RequestHandlerClass.timeout = old
        game.RequestHandlerClass.authorize = authorize
        [c.close() for c in idle]


def t_fleet_layout_by_shortcut(w):
    """Invite all and arrange the fleet by shortcut: straight into the seats of the layout, with a
    note about it."""
    seat = lambda n, role, wing, squad: dict(
        id=pid(n), role=role, wing=wing, squad=squad
    )
    lay = dict(
        squads=[1, 2],
        pilots=[
            seat(NAMES[0], "fleet_commander", 0, 0),
            seat(NAMES[1], "wing_commander", 1, 0),
            seat(NAMES[2], "squad_member", 0, 0),
            seat(NAMES[3], "squad_commander", 1, 1),
            seat("Elin Marsh", "squad_member", 1, 0),
        ],
    )
    s, game = fleet(w, saved=dict(layouts={"Site": lay}, settings=dict(layout="Site")))
    u.PostMessageW(s.h, 0x10, 0, 0)
    until(lambda: not u.IsWindow(s.h), "closed")
    w.focus(w.clients[NAMES[0]])
    note = lambda: next(
        (h for h in wins("tooltips_class32", w.app.pid) if visible(h)), None
    )
    w.tap("ctrl", "alt", "f10")
    until(lambda: pid(NAMES[3]) in game.invites, "invited", 6)
    i = game.invites[pid(NAMES[3])]
    assert (
        i["role"] == "squad_commander"
        and list(game.wings).index(i["wing_id"]) == 1
        and game.wings[i["wing_id"]].index(i["squad_id"]) == 1
    ), i
    until(note, "note")
    w.tap("ctrl", "alt", "f11")
    until(
        lambda: (
            [game.seat(n) for n in (*NAMES[:3], "Elin Marsh")]
            == [
                ("fleet_commander", -1, -1),
                ("wing_commander", 1, -1),
                ("squad_member", 0, 0),
                ("squad_member", 1, 0),
            ]
        ),
        lambda: f"seats {[game.seat(n) for n in (*NAMES[:3], 'Elin Marsh')]}",
        8,
    )
    assert set(game.inside()) >= set(PILOTS[4:10]), (
        "the ones without a seat stay in the fleet"
    )


def t_random_options(w):
    """Random switches of the settings and random use of the clients: thumbnails, borders, order and
    places must be what the settings say."""
    import random

    seed = int(os.environ.get("SEED") or time.time())
    r = random.Random(seed)
    print(f"      seed {seed}", flush=True)
    done = []
    end = time.time() + e2e.RANDOM
    extra = 0
    last = []
    spot = [None]
    on = lambda v: str(v) not in ("", "0", "False", "false", "None")
    s = base()
    d = json.load(open(os.path.join(ROOT, "src", "extra.json"), encoding="utf-8"))[
        "_Profiles"
    ]["Default"]
    t = s["_Profiles"]["T"]
    for k, v in d.items():
        t[k] = {**t.get(k, {}), **v} if isinstance(v, dict) else v
    t["Hotkeys Settings"]["SwitchToPreviousWindow_Hotkey"] = "^F15"
    leave = ("HideThumbnails", "SuspendHotkeys", "cColorActive")
    for part in (
        "Thumbnail Settings",
        "Client Settings",
        "Thumbnails Behavior",
        "Thumbnails Visuals",
        "Hotkeys Settings",
        "Other",
        "DPS Monitoring",
        "Game Logs Monitoring",
    ):
        for k, v in t[part].items():
            if v in (0, 1) and k not in leave and r.random() < 0.3:
                t[part][k] = int(not v)
    t["Thumbnail Settings"]["ShowThumbnailsAlwaysOnTop"] = 1
    t["Thumbnails Behavior"]["ThumbnailPollingInterval"] = r.choice([50, 200])
    t["Thumbnails Behavior"]["ShiftThumbsDirection"] = r.randint(1, 8)
    if r.random() < 0.3:
        t["Thumbnail Visibility"] = {r.choice(NAMES): 1}
    s["_Profiles"]["Default"] = json.loads(json.dumps(t))
    w.start(s, wait=False)
    until(lambda: w.main() and len(w.thumbs()) == 4, "thumbnails", 5)
    w.focus(w.clients[NAMES[0]])
    o = w.client("Other program", w.other)

    def opt(part, key):
        p = w.saved()["_Profiles"]
        own = p["T"]
        return (
            p["Default" if part in own.get("SharedSections", []) else "T"]
            .get(part, {})
            .get(key)
        )

    flag = lambda part, key: on(opt(part, key))
    B, T, K = "Thumbnails Behavior", "Thumbnail Settings", "Hotkeys Settings"

    def hidden():
        p = w.saved()["_Profiles"]
        return set(
            p[
                "Default"
                if "Thumbnail Visibility" in p["T"].get("SharedSections", [])
                else "T"
            ].get("Thumbnail Visibility", {})
        )

    def wrong():
        """What does not agree with the settings while a client is active; '' = all is well."""
        if set(w.thumbs()) != set(w.clients):
            return f"thumbnails {sorted(w.thumbs())}, clients {sorted(w.clients)}"
        act = fg()
        if act not in w.clients.values():
            return ""
        gone, names, all_, one = (
            hidden(),
            w.thumbs(),
            flag(T, "ShowAllColoredBorders"),
            flag(T, "ShowClientHighlightBorder"),
        )
        for n, h in w.clients.items():
            show = (
                n not in gone
                and not flag(B, "HideThumbnails")
                and not (
                    flag("Client List", "ShowClientList")
                    and flag("Client List", "HideThumbnails")
                )
                and not (flag(B, "HideThumbForActiveWin") and h == act)
            )
            border, text = w.owned("LpsBorder", n), w.owned("LpsText", n)
            if visible(names[n]) != show:
                return f"{n} visible {not show}"
            if visible(border) != show or visible(text) != (
                show and flag(T, "ShowThumbnailTextOverlay")
            ):
                return f"{n}: border {visible(border)}, text {visible(text)}"
            if w.border(n) != (one if h == act else all_):
                return f"{n}: has a border {w.border(n)}"
            if not rect(names[n]) == rect(border) == rect(text):
                return f"{n}: windows apart"
        return ""

    def rects():
        return {n: rect(h) for n, h in w.thumbs().items()}

    def switched(n, before, places):
        w.active(n, 1.5)
        h = w.clients[n]
        last[:] = [n] + [x for x in last if x != n]
        until(lambda: not u.IsIconic(h), f"{n} not minimized")
        if flag("Client Settings", "AlwaysMaximize") and before != n:
            until(lambda: u.IsZoomed(h), f"{n} maximized")
        if (
            flag("Client Settings", "MinimizeInactiveClients")
            and before
            and before != n
            and fg() == h
        ):
            until(
                lambda: u.IsIconic(w.clients[before]) or fg() != h,
                f"{before} minimized after the switch to {n}",
            )
        until(
            lambda: rects() == places,
            lambda: f"a switch moved thumbnails: {places} -> {rects()}",
            1,
        )

    def step():
        nonlocal extra
        a = r.choice(
            [
                "key",
                "key",
                "group",
                "group",
                "click",
                "previous",
                "drag",
                "login",
                "new",
                "close",
                "other",
                "options",
                "options",
                "reload",
                "minimize",
            ]
        )
        done.append(a)
        n = r.choice(list(w.clients))
        h = w.clients[n]
        if fg() not in w.clients.values():
            w.focus(w.clients[NAMES[0]])
        until(lambda: not wrong(), wrong, 2)
        now = next((x for x, y in w.clients.items() if y == fg()), None)
        places = rects()
        if now:
            last[:] = [now] + [x for x in last if x != now]
        if a == "key":
            i = r.randrange(4)
            done[-1] += f" {i}"
            w.tap(f"f{13 + i}")
            switched(NAMES[i], now, places)
        elif a == "group" and now in NAMES[:3]:
            steps = [r.choice([1, -1]) for _ in range(r.randint(1, 6))]
            done[-1] += f" {steps}"
            for x in steps:
                w.tap("ctrl", "f13" if x > 0 else "f14")
                time.sleep(r.random() / 10)
            goal = (NAMES.index(now) + sum(steps)) % 3
            if flag(
                K, "KeepGroupsPositions"
            ):  # the group goes on from its own place; the client in front would be a press for nothing
                goal = spot[0]
                for k, x in enumerate(steps):
                    goal = (goal + x) % 3 if goal is not None else 0 if x > 0 else 2
                    if not k and NAMES[goal] == now:
                        goal = (goal + x) % 3
            spot[0] = goal
            w.active(NAMES[goal], 1.5)
            last.clear()
            assert rects() == places, "a group switch moved thumbnails"
        elif a == "previous" and len(last) > 1 and last[1] in w.clients:
            done[-1] += f" {last[1]}"
            w.tap("ctrl", "f15")
            switched(last[1], now, places)
        elif (
            a == "click"
            and visible(w.thumbs()[n])
            and not flag(B, "ClickThroughActive")
        ):
            done[-1] += f" {n}"
            u.PostMessageW(w.thumbs()[n], 0x201, 1, 0)
            switched(n, now, places)
        elif (
            a == "drag" and visible(w.thumbs()[n]) and not flag(B, "ClickThroughActive")
        ):
            c = w.center(n)
            drag(
                w,
                c,
                (
                    min(1800, max(60, c[0] + r.randint(-90, 90))),
                    min(900, max(60, c[1] + r.randint(-15, 90))),
                ),
                ctrl=r.random() < 0.3,
                both=r.random() < 0.3,
            )
            if flag(B, "LockThumbnailPositions"):
                assert {x: y[:2] for x, y in rects().items()} == {
                    x: y[:2] for x, y in places.items()
                }, "locked, but moved"
        elif a == "login":
            for x in ("EVE", "EVE - " + n):
                rename(h, x)
                time.sleep(r.random() / 5)
            last.clear()
        elif a == "new" and len(w.clients) < 8:
            extra += 1
            n = f"Extra {extra}"
            w.client("EVE - " + n)
            until(lambda: n in w.thumbs(), "new thumbnail", 4)
            last.clear()
            until(lambda: not wrong(), wrong, 2)  # it gets its place before it is shown
            if (
                flag(B, "ShiftThumbsCollisionCheck")
                and flag(B, "ShiftThumbsForLoggedInCharacters")
                and not opt("Thumbnail Positions", n)
            ):
                over = lambda a: [
                    m
                    for m, b in a.items()
                    if m != n
                    and m not in hidden()
                    and a[n][0] < b[0] + b[2]
                    and b[0] < a[n][0] + a[n][2]
                    and a[n][1] < b[1] + b[3]
                    and b[1] < a[n][1] + a[n][3]
                ]
                until(
                    lambda: not over(rects()),
                    lambda: f"{n} on {over(rects())}: {rects()}",
                    2,
                )
            with contextlib.suppress(AssertionError):
                until(lambda: fg() == w.clients[n], "in front")
        elif a == "close" and n not in NAMES:
            u.PostMessageW(h, 0x10, 0, 0)
            del w.clients[n]
            last.clear()
        elif a == "other":
            w.focus(o)
            time.sleep(r.random() * 1.6)
            if flag(T, "HideThumbnailsOnLostFocus") and r.random() < 0.5:
                until(
                    lambda: not any(map(visible, w.thumbs().values())),
                    "hidden while another program is active",
                )
            w.focus(w.clients[NAMES[1]])
            last.clear()
        elif a == "options":
            g_ = Gui(w)
            pages = [
                i[5][10:].split('"')[0]
                for i in g_.items()
                if i[5].startswith('MenuPage("')
            ]
            g_.page(r.choice([p for p in pages if p not in ("Profiles",)]))
            for _ in range(r.randint(1, 4)):
                x = [
                    i
                    for i in g_.items()
                    if i[5].startswith("Switch(")
                    and i[6].startswith(
                        ('Some(Toggle(Path(["p"', "Some(Toggle(Share(false")
                    )
                    and "ShowThumbnailsAlwaysOnTop" not in i[6]
                    and "Tray Menu" not in i[6]
                ]
                if x:
                    i = r.choice(x)
                    done.append(i[6][12:-2])
                    g_.click(i[6][5:-1])
            if g_.find("Apply"):
                g_.click("Apply")
                until(lambda: not g_.find("Apply"), "applied")
            seen = lambda a: {n: x for n, x in a.items() if n not in hidden()}
            until(
                lambda: seen(rects()) == seen(places),
                lambda: f"Apply moved thumbnails: {places} -> {rects()}",
                1,
            )
            u.PostMessageW(g_.h, 0x10, 0, 0)
            until(lambda: not u.IsWindow(g_.h), "closed")
            w.focus(w.clients[NAMES[2]])
            last.clear()
        elif a == "reload":
            spot[0] = None
            w.menu("Reload")
            until(lambda: set(w.thumbs()) == set(w.clients), "thumbnails after Reload")
            last.clear()
        elif a == "minimize":
            u.ShowWindow(h, 6)
            time.sleep(0.1)
            last.clear()

    while time.time() < end:
        try:
            step()
            assert w.app.poll() is None, "crashed"
            assert u.SendMessageTimeoutW(
                w.main(), 0, 0, 0, 2, 2500, C.byref(C.c_size_t())
            ), "hangs"
            until(lambda: not wrong(), wrong, 2)
        except Exception as e:
            p = w.saved()["_Profiles"]
            odd = {
                f"{a}/{k}": opt(a, k)
                for a in d
                if isinstance(d[a], dict)
                for k, v in d[a].items()
                if not isinstance(v, (dict, list)) and str(opt(a, k)) != str(v)
            }
            raise AssertionError(
                f"{e!r} after {done[-16:]} (seed {seed})\n      options {odd}\n"
                f"      {p['T'].get('SharedSections')} {opt(T, 'ShowAllColoredBorders')} "
                f"{p['T'][T]} {p['T']['Client Settings']}\n"
                f"      rects {rects()}, front {title(fg() or 0)!r}"
            ) from e
    seen = [
        k
        for h in w.clients.values()
        for k in w.keys(h)
        if k.split()[1] in ("7C", "7D", "7E", "7F", "E8") or "hotkey" in k
    ]
    assert not seen, f"keys of shortcuts reached a client: {seen}"
    assert len(done) > 20


def t_random_settings(w):
    """Random use of the settings window with a fleet for a while: no crash, and the program always
    answers."""
    import random

    seed = int(os.environ.get("SEED") or time.time())
    r = random.Random(seed)
    print(f"      seed {seed}", flush=True)
    done = []
    end = time.time() + e2e.RANDOM
    skip = (
        "Pick(",
        "Font(",
        "Folder(",
        "EventColor",
        "EventSound",
        "Add(Library",
        "Record(",
    )
    words = [
        "",
        "Out",
        "Site 12",
        "Aria Voss",
        "kara lind",
        "x" * 60,
        '\u0105\u0119 & "q"',
        "12",
        "-5",
        "^!F5",
        "FF00AA",
        "Nobody",
        "a\tb",
    ]
    old = dict(
        squads=[2, 1],
        pilots=[
            dict(id=1000, role="fleet_commander", wing=0, squad=0),
            dict(id=1004, role="squad_member", wing=1, squad=0),
        ],
    )
    s, game = fleet(
        w,
        PILOTS[:12],
        saved=dict(
            groups={"Out": [1004, 1005], "Logi": [1001]},
            folders={"P": [1003, 1012]},
            layouts={"Old": old},
            ids={p.lower(): FIRST + i for i, p in enumerate(PILOTS[:16])},
        ),
    )
    post = lambda m, a, b: u.PostMessageW(s.h, m, a, b)
    some = lambda i, k: r.randrange(max(1, int(i[k])))

    def in_game():
        with game.lock:
            a = r.randrange(6)
            done.append(f"game {a}")
            if a == 0 and game.invites:
                i = r.choice(list(game.invites))
                seat = game.invites.pop(i)
                known = any(seat.get("squad_id") in q for q in game.wings.values())
                game.join(
                    i,
                    dict(
                        seat,
                        wing_id=seat.get("wing_id", 10),
                        squad_id=seat["squad_id"] if known else 100,
                    ),
                )
            elif a == 1 and len(game.rows) > 2:
                game.rows.pop(r.choice([i for i in game.rows if i != FIRST]))
            elif a == 2:
                game.broken = r.choice([500, 429, 404, 401])
            elif a == 3:
                game.broken = 0
            elif a == 4:
                game.join(r.randrange(FIRST + 1, FIRST + 16), {})
            elif a == 5:
                game.boss = r.choice([FIRST, FIRST, FIRST, FIRST + 1])

    def step():
        nonlocal s
        if box := [h for h in wins("#32770", w.app.pid) if visible(h)]:
            i = r.choice([i for i in (1, 2, 6, 7) if u.GetDlgItem(box[0], i)])
            done.append(f"box {i}")
            u.PostMessageW(u.GetDlgItem(box[0], i), 0xF5, 0, 0)
            return time.sleep(0.05)
        if any(map(visible, wins("#32768", w.app.pid))):
            n = r.randrange(5)
            done.append(f"menu {n}")
            [post(0x100, 0x28, 1) for _ in range(n)]
            post(0x100, 0x0D if n else 0x1B, 1)
            return time.sleep(0.05)
        if not u.IsWindow(s.h):
            done.append("open")
            s = Gui(w)
            return
        items = [
            i for i in s.items() if i[6] != "None" and not any(k in i[6] for k in skip)
        ]
        x = r.random()
        field = s.field()
        if field and x < 0.5:
            t = r.choice(words)
            done.append(f"type {t[:9]}")
            b = C.create_unicode_buffer(t)
            u.SendMessageW(field, 0xB1, 0, -1)
            u.SendMessageW(field, 0xC2, 1, C.addressof(b))
            if r.random() < 0.7:
                u.PostMessageW(field, 0x100, r.choice([0x0D, 0x1B, 0x09, 0x26]), 1)
        elif x < 0.74 and items:
            i = r.choice(items)
            done.append(i[6][5:60])
            p = s.at(int(i[0]) + some(i, 2), int(i[1]) + some(i, 3))
            post(0x201, 1, p)
            post(0x202, 0, p)
        elif x < 0.86 and items:
            i = r.choice([i for i in items if "Carry" in i[6]] or items)
            a, b = r.randrange(230, 1180), r.randrange(50, 900)
            done.append(f"drag {i[6][5:40]} to {a}, {b}")
            post(0x201, 1, s.at(int(i[0]) + 15, int(i[1]) + 8))
            post(0x200, 1, s.at(a - 20, b))
            post(0x200, 1, s.at(a, b))
            post(*(0x202, 0, s.at(a, b)) if r.random() < 0.9 else (0x215, 0, 0))
        elif x < 0.9:
            done.append("wheel")
            post(
                0x20A,
                (r.choice([120, -120, -600]) & 0xFFFF) << 16,
                s.at(r.choice([100, 500, 1100]), 400, True),
            )
        elif x < 0.95:
            n = r.choice([9, 9, 0x20, 0x0D, 0x1B, *range(0x21, 0x29)])
            done.append(f"key {n:x}")
            post(0x100, n, 1)
        elif x < 0.96:
            a, b = r.randrange(400, 1500), r.randrange(200, 1000)
            done.append(f"size {a}, {b}")
            u.SetWindowPos(s.h, None, 0, 0, a, b, 6)
        elif x < 0.965:
            done.append("minimize")
            u.ShowWindow(s.h, 6)
            time.sleep(0.05)
            u.ShowWindow(s.h, 9)
        elif x < 0.975:
            done.append("close")
            post(0x10, 0, 0)
        else:
            in_game()

    while time.time() < end:
        try:
            step()
            assert w.app.poll() is None, f"crashed: {w.app.returncode}"
            assert u.SendMessageTimeoutW(
                w.main(), 0, 0, 0, 2, 2500, C.byref(C.c_size_t())
            ), "hangs"
        except Exception as e:
            raise AssertionError(
                f"{e!r} after {len(done)} steps, {done[-14:]} (seed {seed})"
            ) from e
    assert len(done) > 100, len(done)
    w.app.kill()
    w.app = None  # a box can still be open


def main():
    here = {
        n: f for n, f in globals().items() if getattr(f, "__module__", "") == __name__
    }
    e2e.main(here | {n: f for n, f in vars(e2e).items() if n not in here})


if __name__ == "__main__":
    main()
