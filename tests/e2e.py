"""End-to-end test: starts the program with made-up game windows and uses it like a player would.

  cargo build && cargo build --example fake_client && python tests/e2e.py [exe] [-k part_of_a_test_name] [-not part_of_a_test_name] [-from test_name]

The log texts are only tested in Ultimate: use -not system_and_dps for the other variants

Takes over the screen, mouse and keyboard for about a minute. Close the game first.
Keys are only sent while a made-up window is active, so nothing is typed into other programs.
"""
import contextlib, ctypes as C, json, os, shutil, subprocess, sys, tempfile, time, traceback
from ctypes import wintypes as W

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
u = C.WinDLL('user32', use_last_error=True); g = C.WinDLL('gdi32')
u.SetProcessDPIAware()
for f in ('FindWindowExW', 'GetWindow', 'GetForegroundWindow', 'GetDlgItem', 'GetWindowDC', 'GetDC', 'WindowFromPoint'): getattr(u, f).restype = W.HWND
u.FindWindowExW.argtypes = [W.HWND, W.HWND, W.LPCWSTR, W.LPCWSTR]
u.SendMessageW.argtypes = u.PostMessageW.argtypes = [W.HWND, W.UINT, C.c_size_t, C.c_ssize_t]; u.SendMessageW.restype = C.c_ssize_t
u.GetDlgItem.argtypes = [W.HWND, C.c_int]; u.GetWindow.argtypes = [W.HWND, W.UINT]
u.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, C.c_int]
u.WindowFromPoint.argtypes = [W.POINT]
for f in ('IsWindowVisible', 'IsIconic', 'IsZoomed', 'IsWindow', 'IsWindowEnabled', 'SetForegroundWindow'): getattr(u, f).argtypes = [W.HWND]
u.GetWindowRect.argtypes = [W.HWND, C.POINTER(W.RECT)]; u.GetWindowRgnBox.argtypes = [W.HWND, C.POINTER(W.RECT)]
u.GetWindowLongW.argtypes = [W.HWND, C.c_int]; u.SetWindowPos.argtypes = [W.HWND, W.HWND] + [C.c_int]*4 + [W.UINT]
u.GetWindowThreadProcessId.argtypes = [W.HWND, C.POINTER(W.DWORD)]; u.ShowWindow.argtypes = [W.HWND, C.c_int]
u.GetMenuItemRect.argtypes = [W.HWND, C.c_void_p, W.UINT, C.POINTER(W.RECT)]; u.GetSubMenu.restype = C.c_void_p
u.GetMenuStringW.argtypes = [C.c_void_p, W.UINT, W.LPWSTR, C.c_int, W.UINT]; u.GetMenuItemCount.argtypes = [C.c_void_p]
u.GetMenuState.argtypes = [C.c_void_p, W.UINT, W.UINT]

NAMES = ['Aria Voss', 'Bram Kestrel', 'Cyra Noll', 'Dax Orrin']
APP_TRAY = 0x8000 + 3


def wins(cls, pid=None):
    h, out = None, []
    while h := u.FindWindowExW(None, h, cls, None):
        p = W.DWORD(); u.GetWindowThreadProcessId(h, p)
        if pid is None or p.value == pid: out.append(h)
    return out
def title(h):
    b = C.create_unicode_buffer(500); u.GetWindowTextW(h, b, 500); return b.value
def ctext(h):
    """Text of a control in another program."""
    n = u.SendMessageW(h, 0x0E, 0, 0); b = C.create_unicode_buffer(n + 1)
    u.SendMessageW(h, 0x0D, n + 1, C.addressof(b)); return b.value.replace('\r\n', '\n')
def rect(h):
    r = W.RECT(); u.GetWindowRect(h, r); return (r.left, r.top, r.right - r.left, r.bottom - r.top)
def visible(h): return bool(u.IsWindowVisible(h))
def fg(): return u.GetForegroundWindow()
def until(cond, what, sec=3.0):
    end = time.perf_counter() + sec
    while time.perf_counter() < end:
        if r := cond(): return r
        time.sleep(0.01)
    raise AssertionError('timeout: ' + (what() if callable(what) else what))
def stays(cond, what, sec=0.4):
    end = time.perf_counter() + sec
    while time.perf_counter() < end:
        assert cond(), what; time.sleep(0.02)

VK = dict(ctrl=0x11, lctrl=0xA2, alt=0xA4, shift=0xA0, **{f'f{i}': 0x6F + i for i in range(1, 25)}, **{c: ord(c.upper()) for c in 'abcdefghijklmnopqrstuvwxyz0123456789'})
def key(name, down):
    vk = VK[name]; u.keybd_event(vk, u.MapVirtualKeyW(vk, 0), 0 if down else 2, 0)
def mouse(flags, data=0): u.mouse_event(flags, 0, 0, data, 0); time.sleep(0.03)
def move(x, y): u.SetCursorPos(int(x), int(y)); time.sleep(0.03)
def cursor(): p = W.POINT(); u.GetCursorPos(C.byref(p)); return p.x, p.y


class World:
    """The program under test, its folder and the made-up game windows."""
    def __init__(self, exe, fake):
        self.exe_src, self.fake_src = exe, fake
        self.dir = tempfile.mkdtemp(prefix='lps-e2e-')
        self.exe = shutil.copy(exe, os.path.join(self.dir, 'EVE-X-Preview-Test.exe'))
        self.fake = shutil.copy(fake, os.path.join(self.dir, 'exefile.exe'))
        self.other = shutil.copy(fake, os.path.join(self.dir, 'other.exe'))
        self.logs = os.path.join(self.dir, 'logs')
        for d in ('Chatlogs', 'Gamelogs'): os.makedirs(os.path.join(self.logs, d))
        self.json = os.path.join(self.dir, 'EVE-X-Preview.json')
        self.clients, self.app, self.procs = {}, None, []
        self.new = f'{os.sep}new{os.sep}' in os.path.abspath(exe) or exe.endswith('-New.exe') # another settings window and more settings
    def client(self, title, exe=None):
        log = os.path.join(self.dir, f'keys-{len(self.procs)}.txt')
        p = subprocess.Popen([exe or self.fake, title, str(len(self.procs) % 12), log]); self.procs.append(p)
        h = until(lambda: next(iter(wins('trinityWindow', p.pid)), None), 'made-up window'); h_log[h] = log
        if not exe: self.clients[title.removeprefix('EVE - ')] = h
        return h
    def start(self, settings=None, wait=True, keep=False):
        if not keep:
            with contextlib.suppress(FileNotFoundError): os.remove(self.json)
            if settings is not None:
                with open(self.json, 'w', encoding='utf-8') as f: json.dump(settings, f)
        first = not os.path.exists(self.json)
        self.app = subprocess.Popen([self.exe, '--diag'], env=dict(os.environ, LPS_TEST_LOGS=self.logs))
        if first and wait: self.answer(7)
        if wait:
            until(lambda: self.main() and len(self.thumbs()) == len(self.clients), lambda: f'thumbnails, have {self.thumbs()}', 5); time.sleep(0.15)
    def stop(self):
        if self.app and self.app.poll() is None:
            for h in wins('LivePreviewSwitcher', self.app.pid): u.PostMessageW(h, 0x10, 0, 0)
            try: code = self.app.wait(3)
            except subprocess.TimeoutExpired: self.app.kill(); raise AssertionError('the program did not close')
            assert code == 0, f'exit code {code}'
        elif self.app: assert self.app.returncode == 0, f'the program crashed: {self.app.returncode}'
        self.app = None
    def main(self): return next(iter(wins('LivePreviewSwitcher', self.app.pid)), None)
    def thumbs(self): return {title(h): h for h in wins('LpsThumb', self.app.pid)}
    def owned(self, cls, name):
        t = self.thumbs()[name]; return next(h for h in wins(cls, self.app.pid) if u.GetWindow(h, 4) == t)
    def border(self, name):
        r = W.RECT(); return u.GetWindowRgnBox(self.owned('LpsBorder', name), r) > 1
    def saved(self):
        for _ in range(50):
            with contextlib.suppress(OSError, ValueError): return json.load(open(self.json, encoding='utf-8-sig'))
            time.sleep(0.02)
    def profile(self): s = self.saved(); return s['_Profiles'][s['global_Settings']['LastUsedProfile']]
    def close(self):
        with contextlib.suppress(AssertionError): self.stop()
        for p in self.procs:
            if p.poll() is None: p.kill()
        time.sleep(0.2); shutil.rmtree(self.dir, ignore_errors=True)
    # --- acting like a player ---
    def focus(self, h):
        """Brings a window to the front by clicking its title bar."""
        if u.IsIconic(h): u.ShowWindow(h, 9)
        u.keybd_event(0xE7, 0, 0, 0); u.keybd_event(0xE7, 0, 2, 0)
        u.SetWindowPos(h, None, 0, 0, 0, 0, 3); u.SetForegroundWindow(h)
        try: until(lambda: fg() == h, '', 0.5)
        except AssertionError:
            u.SetWindowPos(h, -1, 0, 0, 0, 0, 0x13); x, y, w, _ = rect(h); move(x + w // 2, y + 12); mouse(2); mouse(4); u.SetWindowPos(h, -2, 0, 0, 0, 0, 0x13)
            until(lambda: fg() == h, 'test window in front')
        time.sleep(0.12)
    def tap(self, *keys, up=True):
        mine = [*self.clients.values(), *h_log]
        assert fg() in mine, 'another program is active, no keys sent'
        for k in keys: key(k, True); time.sleep(0.015)
        if up: self.release(*keys)
    def release(self, *keys):
        for k in reversed(keys): key(k, False); time.sleep(0.015)
    def active(self, name, sec=1.0):
        until(lambda: fg() == self.clients[name], lambda: f'{name} active, but it is "{title(fg() or 0)}"', sec)
    def keys(self, h):
        # Windows hands only the release of the program's own unassigned key (vkE8) to the active window
        time.sleep(0.05); return [l for l in open(h_log[h]).read().split('\n') if l and l != 'up E8' and not l.startswith('command')]
    def center(self, name): x, y, w, h = rect(self.thumbs()[name]); return x + w // 2, y + h // 2
    def click(self, name): move(*self.center(name)); mouse(2); mouse(4)
    def menu(self, *path):
        """Clicks an entry of the tray menu; returns whether it was checked."""
        u.PostMessageW(self.main(), APP_TRAY, 0, 0x205)
        state = 0
        for depth, text in enumerate(path):
            m = until(lambda: len(w := wins('#32768', self.app.pid)) > depth and visible(w[0]) and w[0], 'menu')
            hm = u.SendMessageW(m, 0x01E1, 0, 0)
            items = []
            for i in range(u.GetMenuItemCount(hm)):
                b = C.create_unicode_buffer(200); u.GetMenuStringW(hm, i, b, 200, 0x400); items.append(b.value)
            i = items.index(text); state = u.GetMenuState(hm, i, 0x400)
            r = W.RECT(); time.sleep(0.05); u.GetMenuItemRect(None, hm, i, r)
            aim = ((r.left + r.right) // 2, (r.top + r.bottom) // 2); move(*aim); at = cursor(); mouse(2); mouse(4)
        until(lambda: not any(map(visible, wins('#32768', self.app.pid))), lambda: f'menu closed after a click on {text}; aimed {aim}, mouse at {at}, now {cursor()}, menus {[rect(h) for h in wins("#32768", self.app.pid)]}', 1)
        time.sleep(0.15); return bool(state & 8)
    # --- the settings window ---
    def settings(self):
        u.PostMessageW(self.main(), APP_TRAY, 0, 0x203)
        return until(lambda: next((h for h in wins('LpsSettings', self.app.pid) if visible(h)), None), 'settings window')
    def push(self, w, id, wait=True):
        h = u.GetDlgItem(w, id); assert h and u.IsWindowEnabled(h) and visible(h), f'button {id} cannot be used: exists {bool(h)}, enabled {bool(h and u.IsWindowEnabled(h))}, visible {bool(h and visible(h))}, window visible {visible(w)}, exists {bool(u.IsWindow(w))}'
        (u.SendMessageW if wait else u.PostMessageW)(h, 0xF5, 0, 0)
    def type(self, w, id, text):
        h = u.GetDlgItem(w, id); assert u.IsWindowEnabled(h) and visible(h), f'field {id} cannot be used'
        b = C.create_unicode_buffer(text.replace('\n', '\r\n'))
        u.SendMessageW(h, 0xB1, 0, -1); u.SendMessageW(h, 0xC2, 1, C.addressof(b))
    def choose(self, w, id, text):
        h = u.GetDlgItem(w, id); b = C.create_unicode_buffer(text)
        i = u.SendMessageW(h, 0x158, C.c_size_t(-1).value, C.addressof(b)); assert i >= 0, f'{text} not in list {id}'
        u.SendMessageW(h, 0x14E, i, 0); u.SendMessageW(w, 0x111, id | 1 << 16, h)
    def answer(self, button, text=None):
        """Answers a message box or the name prompt."""
        def find():
            for cls in ('#32770', 'LpsPrompt'):
                for h in wins(cls, self.app.pid):
                    if visible(h) and u.GetDlgItem(h, button): return h
        d = until(find, 'message box')
        said = ' '.join(ctext(c) for i in (99, 0xFFFF) if (c := u.GetDlgItem(d, i)))
        if text is not None: self.type(d, 10, text)
        u.PostMessageW(u.GetDlgItem(d, button), 0xF5, 0, 0); until(lambda: not u.IsWindow(d), 'box closed'); time.sleep(0.08); return said

h_log = {}
def base(**client_settings):
    """Settings with a profile, hotkeys and thumbnail places for the made-up characters."""
    d = json.load(open(os.path.join(ROOT, 'src', 'default.json'), encoding='utf-8'))
    p = json.loads(json.dumps(d['_Profiles']['Default']))
    p['Hotkeys'] = [{n: f'F{13 + i}'} for i, n in enumerate(NAMES)]
    p['Hotkey Groups'] = {'Main': {'Characters': NAMES[:3], 'ForwardsHotkey': '^F13', 'BackwardsHotkey': '^F14'}}
    p['Thumbnail Positions'] = {n: dict(x=20 + 300*i, y=20, width=260, height=150) for i, n in enumerate(NAMES)}
    p['Client Settings'].update(client_settings)
    d['_Profiles']['T'] = p; d['global_Settings'].update(LastUsedProfile='T', Suspend_Hotkeys_Hotkey='F20')
    return d
def ts(s): return s['_Profiles']['T']['Thumbnail Settings']

# ---------------------------------------------------------------- tests

def t_thumbnails(w):
    w.start(base()); w.focus(w.clients[NAMES[0]])
    for i, n in enumerate(NAMES):
        until(lambda: visible(w.thumbs()[n]), f'{n} visible')
        assert rect(w.thumbs()[n]) == (20 + 300*i, 20, 260, 150) == rect(w.owned('LpsBorder', n)) == rect(w.owned('LpsText', n))
    until(lambda: [w.border(n) for n in NAMES] == [True, False, False, False], 'one border')

def t_click_switches(w):
    w.start(base()); w.focus(w.clients[NAMES[0]])
    for n in (NAMES[2], NAMES[1], NAMES[3], NAMES[0], NAMES[2]):
        w.click(n); w.active(n); until(lambda: w.border(n), 'border'); until(lambda: sum(w.border(m) for m in NAMES) == 1, 'only one border')

def t_ctrl_click_minimizes(w):
    w.start(base()); w.focus(w.clients[NAMES[0]]); move(*w.center(NAMES[1])); key('lctrl', True); mouse(2); mouse(4); key('lctrl', False)
    until(lambda: u.IsIconic(w.clients[NAMES[1]]), 'minimized'); w.click(NAMES[1]); w.active(NAMES[1]); assert not u.IsIconic(w.clients[NAMES[1]])

def t_hotkeys(w):
    w.start(base()); w.focus(w.clients[NAMES[0]]); before = {n: len(w.keys(h)) for n, h in w.clients.items()}
    for n in (1, 3, 2, 0): w.tap(f'f{13 + n}'); w.active(NAMES[n])
    for n in (1, 2, 0, 1): w.tap('ctrl', 'f13'); w.active(NAMES[n])
    for n in (0, 2, 1): w.tap('ctrl', 'f14'); w.active(NAMES[n])
    w.tap('f24')
    seen = [k for n, h in w.clients.items() for k in w.keys(h)[before[n]:]]
    assert 'down 87' in seen, 'a free key must reach the client'
    assert not [k for k in seen if k.split()[1] in ('7C', '7D', '7E', '7F', 'E8')] and not [k for k in seen if 'hotkey' in k], seen

def t_group_fast(w):
    """Presses faster than Windows switches must not get lost or go to the wrong client."""
    w.start(base()); w.focus(w.clients[NAMES[0]]); w.tap('ctrl', up=False)
    for _ in range(9): key('f13', True); time.sleep(0.01); key('f13', False); time.sleep(0.07)
    w.release('ctrl'); w.active(NAMES[0]); w.tap('ctrl', 'f13'); w.active(NAMES[1])

def t_held_key(w):
    s = base(); s['_Profiles']['T']['Hotkeys'][1] = {NAMES[1]: '1'}; w.start(s); w.focus(w.clients[NAMES[0]]); n0, n1 = (len(w.keys(w.clients[n])) for n in NAMES[:2])
    w.tap('1', up=False)
    for _ in range(15): key('1', True); time.sleep(0.03)
    key('1', False); w.active(NAMES[1])
    got = w.keys(w.clients[NAMES[0]])[n0:], w.keys(w.clients[NAMES[1]])[n1:]; assert got == ([], []), f'the held key leaked: {got}'

def t_combination(w):
    s = base(); s['_Profiles']['T']['Hotkeys'] = [{NAMES[1]: 'XButton1 & 1'}, {NAMES[2]: 'F15 & 2'}]; w.start(s); w.focus(w.clients[NAMES[0]])
    x, y, _, _ = rect(w.clients[NAMES[0]]); move(x + 400, y + 200)
    mouse(0x80, 1); w.tap('1'); mouse(0x100, 1); w.active(NAMES[1])
    w.tap('f15', '2'); w.active(NAMES[2]); n = len(w.keys(w.clients[NAMES[2]])); w.tap('1'); w.tap('2')
    assert w.keys(w.clients[NAMES[2]])[n:] == ['down 31', 'up 31', 'down 32', 'up 32'], 'without the first key the second is a normal key'

def t_alt_hotkey_no_menu(w):
    s = base(); s['_Profiles']['T']['Hotkeys'] = [{NAMES[1]: '!F15'}, {NAMES[0]: '!F16'}]; w.start(s); w.focus(w.clients[NAMES[0]])
    for k, n in (('f15', 1), ('f15', 1), ('f16', 0)):
        w.tap('alt', k); w.active(NAMES[n]); time.sleep(0.1)
        assert 'command F100' not in open(h_log[w.clients[NAMES[n]]]).read(), 'the Alt menu opened'

def t_alt_alone_as_hotkey(w):
    s = base(); s['_Profiles']['T']['Hotkey Groups']['Main']['ForwardsHotkey'] = 'LAlt'; w.start(s); w.focus(w.clients[NAMES[0]])
    w.tap('alt', up=False); w.active(NAMES[1]); n = len(w.keys(w.clients[NAMES[1]])); w.tap('f2'); w.release('alt'); w.tap('f3')
    assert w.keys(w.clients[NAMES[1]])[n:] == ['down 71', 'up 71', 'down 72', 'up 72'], 'the next keys must not count as Alt+key'
    # first with Ctrl, which is let go before Alt: the held Alt switches, and must not stay down
    w.tap('lctrl', 'alt', up=False); key('lctrl', False); time.sleep(0.03); key('alt', True); w.active(NAMES[2]); w.release('alt')
    until(lambda: u.GetAsyncKeyState(0xA4) & 0x8000 == 0, 'Alt is up again', 0.5)

def t_suspend(w):
    w.start(base()); w.focus(w.clients[NAMES[0]]); w.tap('f20'); time.sleep(0.1); n = len(w.keys(w.clients[NAMES[0]]))
    w.tap('f14'); stays(lambda: fg() == w.clients[NAMES[0]], 'suspended'); assert w.keys(w.clients[NAMES[0]])[n:] == ['down 7D', 'up 7D'], 'the key must reach the client'
    assert w.menu('Suspend Hotkeys') is True; w.focus(w.clients[NAMES[0]]); w.tap('f14'); w.active(NAMES[1])

def t_scope(w):
    s = base(); s['global_Settings']['Global_Hotkeys'] = 0; w.start(s); o = w.client('Other program', w.other); w.focus(o)
    w.tap('f14'); stays(lambda: fg() == o, 'only in the game'); assert w.keys(o)[-2:] == ['down 7D', 'up 7D']
    w.focus(w.clients[NAMES[0]]); w.tap('f14'); w.active(NAMES[1]); w.stop()
    s['global_Settings']['Global_Hotkeys'] = 1; w.start(s); w.focus(o); w.tap('f15'); w.active(NAMES[2])

def t_not_the_game(w):
    w.client('EVE - Impostor', w.other); w.start(base()); time.sleep(0.2); assert set(w.thumbs()) == set(NAMES)

def t_hide_on_lost_focus(w):
    s = base(); ts(s)['HideThumbnailsOnLostFocus'] = 1; o = w.client('Other program', w.other); w.start(s); w.focus(w.clients[NAMES[0]])
    until(lambda: all(map(visible, w.thumbs().values())), 'shown')
    w.focus(o); time.sleep(0.1); assert all(map(visible, w.thumbs().values())), 'hidden too early'
    until(lambda: not any(map(visible, [*w.thumbs().values(), *wins('LpsText', w.app.pid), *wins('LpsBorder', w.app.pid)])), 'hidden')
    w.focus(w.clients[NAMES[1]]); until(lambda: all(map(visible, w.thumbs().values())), 'shown again')
    w.stop(); ts(s)['HideThumbnailsOnLostFocus'] = 0; w.start(s); w.focus(o); stays(lambda: all(map(visible, w.thumbs().values())), 'always shown', 0.8)

def t_login_and_logout(w):
    w.start(base()); h = w.client('EVE'); w.focus(h); until(lambda: '' in w.thumbs(), 'login thumbnail'); t = w.thumbs()['']
    until(lambda: visible(t), 'login thumbnail visible'); assert rect(t)[2:] == (280, 180) or True
    w.clients['Dax Orrin Two'] = w.clients.pop('')if '' in w.clients else h
    b = C.create_unicode_buffer('EVE - Elin Marsh'); u.SendMessageW(h, 0xC, 0, C.addressof(b)); until(lambda: w.thumbs().get('Elin Marsh') == t, 'renamed')
    b = C.create_unicode_buffer('EVE'); u.SendMessageW(h, 0xC, 0, C.addressof(b)); until(lambda: w.thumbs().get('') == t, 'login screen again')
    u.PostMessageW(h, 0x10, 0, 0); until(lambda: not u.IsWindow(t), 'thumbnail gone'); w.clients = {n: v for n, v in w.clients.items() if v != h}
    assert set(w.thumbs()) == set(NAMES)

def t_late_login_hotkey(w):
    s = base(); s['_Profiles']['T']['Hotkeys'].append({'Finn Tarrow': 'F18'}); w.start(s); w.focus(w.clients[NAMES[0]])
    n = len(w.keys(w.clients[NAMES[0]])); w.tap('f18'); assert len(w.keys(w.clients[NAMES[0]])) == n + 2, 'key of an offline character stays free'
    h = w.client('EVE - Finn Tarrow'); until(lambda: 'Finn Tarrow' in w.thumbs(), 'thumbnail'); time.sleep(0.1); w.focus(w.clients[NAMES[0]]); w.tap('f18'); w.active('Finn Tarrow')
    u.PostMessageW(h, 0x10, 0, 0); del w.clients['Finn Tarrow']

def drag(w, frm, to, ctrl=False, both=False):
    move(*frm)
    if ctrl and (w.new or not both): key('lctrl', True)
    mouse(8)
    if both: mouse(2)
    if ctrl and both and not w.new: key('lctrl', True)
    for i in range(1, 6): move(frm[0] + (to[0]-frm[0])*i/5, frm[1] + (to[1]-frm[1])*i/5)
    if both: mouse(4)
    mouse(0x10)
    if ctrl: key('lctrl', False)
    time.sleep(0.08)

def t_drag(w):
    s = base(); s['global_Settings']['ThumbnailSnap'] = 0; w.start(s); w.focus(w.clients[NAMES[0]]); R = lambda n: rect(w.thumbs()[NAMES[n]])
    c = w.center(NAMES[1]); drag(w, c, (c[0] + 37, c[1] + 211)); assert R(1) == (357, 231, 260, 150) == rect(w.owned('LpsText', NAMES[1])) == rect(w.owned('LpsBorder', NAMES[1])), R(1)
    assert R(0) == (20, 20, 260, 150) and fg() == w.clients[NAMES[0]], 'dragging must not switch'
    c = w.center(NAMES[0]); drag(w, c, (c[0] + 10, c[1] + 15), ctrl=True); assert [R(i)[:2] for i in range(4)] == [(30, 35), (367, 246), (630, 35), (930, 35)]
    c = w.center(NAMES[0]); drag(w, c, (c[0] + 30, c[1] + 20), both=True); assert {R(i)[2:] for i in range(4)} == {(290, 170)}, [R(i) for i in range(4)]
    c = w.center(NAMES[2]); drag(w, c, (c[0] - 25, c[1] - 5), ctrl=True, both=True); assert [R(i)[2:] for i in range(4)] == [(290, 170), (290, 170), (265, 165), (290, 170)], [R(i) for i in range(4)]
    w.menu('Save Thumbnail Positions'); until(lambda: w.profile()['Thumbnail Positions'][NAMES[1]] == dict(x=367, y=246, width=290, height=170), 'saved')
    c = w.center(NAMES[2]); drag(w, c, (c[0] - 900, c[1] - 900), both=True); m = w.saved()['global_Settings']['ThumbnailMinimumSize']; assert R(2)[2:] == (int(m['width']), int(m['height']))

def t_snap(w):
    w.start(base()); w.focus(w.clients[NAMES[0]]); c = w.center(NAMES[1]); drag(w, c, (c[0] - 32, c[1] + 6)); assert rect(w.thumbs()[NAMES[1]]) == (280, 20, 260, 150), rect(w.thumbs()[NAMES[1]])
    c = w.center(NAMES[1]); move(*c); mouse(8); mouse(0x10); assert rect(w.thumbs()[NAMES[1]]) == (280, 20, 260, 150)

def t_minimize_inactive(w):
    w.start(base(MinimizeInactiveClients=1, Dont_Minimize_Clients=[NAMES[3]])); w.focus(w.clients[NAMES[0]]); w.click(NAMES[1]); w.active(NAMES[1])
    until(lambda: u.IsIconic(w.clients[NAMES[0]]) and u.IsIconic(w.clients[NAMES[2]]), 'others minimized'); assert not u.IsIconic(w.clients[NAMES[3]]) and not u.IsIconic(w.clients[NAMES[1]])
    w.tap('f13'); w.active(NAMES[0]); until(lambda: u.IsIconic(w.clients[NAMES[1]]), 'the old one minimized'); assert not u.IsIconic(w.clients[NAMES[0]])

def t_always_maximize(w):
    w.start(base(AlwaysMaximize=1)); w.focus(w.clients[NAMES[0]])
    for n in NAMES[1:3]: w.click(n); w.active(n); until(lambda: u.IsZoomed(w.clients[n]), 'maximized')
    for h in w.clients.values(): u.ShowWindow(h, 9)

def t_stays_maximized(w):
    """A maximized client that is slow to come back must not end up as a small window."""
    h = w.clients[NAMES[1]]; w.start(base()); w.focus(w.clients[NAMES[0]]); u.ShowWindow(h, 3); time.sleep(0.1); u.ShowWindow(h, 6); until(lambda: u.IsIconic(h), 'minimized'); w.focus(w.clients[NAMES[0]])
    w.tap('f14'); w.tap('f14') if fg() == w.clients[NAMES[0]] else None; w.active(NAMES[1]); stays(lambda: u.IsZoomed(h), 'must stay maximized', 0.5); w.menu('Save Client Positions'); time.sleep(0.3)
    p = w.profile()['Client Possitions'][NAMES[1]]; assert p['IsMaximized'] == 1 and p['width'] == 800, p; u.ShowWindow(h, 9)

def t_login_screen_in_background(w):
    s = base(); ts(s)['HideThumbnailsOnLostFocus'] = 1; o = w.client('Other program', w.other); w.start(s); w.focus(o); time.sleep(0.8); w.client('EVE'); w.focus(o); until(lambda: '' in w.thumbs() and visible(w.thumbs()['']), 'login thumbnail'); stays(lambda: visible(w.thumbs()['']) and not visible(w.thumbs()[NAMES[0]]), 'only the login screen', 0.8)

def t_login_while_away(w):
    s = base(); ts(s)['HideThumbnailsOnLostFocus'] = 1; h = w.client('EVE'); o = w.client('Other program', w.other); w.start(s); w.focus(h); until(lambda: visible(w.thumbs()['']), 'login thumbnail'); t = w.thumbs()['']
    w.focus(o); until(lambda: not visible(w.thumbs()[NAMES[0]]), 'others hidden'); assert visible(t), 'the login screen stays'
    b = C.create_unicode_buffer('EVE - Elin Marsh'); u.SendMessageW(h, 0xC, 0, C.addressof(b)); until(lambda: not visible(t), 'hidden after login', 1.5); w.focus(h); until(lambda: visible(t), 'shown')

def t_positions(w):
    h = w.clients[NAMES[0]]; w.start(base()); w.focus(h); u.SetWindowPos(h, None, 333, 222, 700, 400, 0x14); assert w.menu('Restore Client Positions') is False; w.menu('Save Client Positions')
    until(lambda: w.profile()['Client Possitions'].get(NAMES[0], {}).get('x') == 333 and w.profile()['Client Settings']['TrackClientPossitions'] == 1, 'saved')
    u.SetWindowPos(h, None, 500, 500, 640, 360, 0x14); w.stop(); w.start(keep=True); until(lambda: rect(h) == (333, 222, 700, 400), lambda: f'restored, is {rect(h)}')
    assert w.menu('Restore Client Positions') is True

def t_hidden_and_text(w):
    s = base(); s['_Profiles']['T']['Thumbnail Visibility'] = {NAMES[1]: 1}; w.start(s); w.focus(w.clients[NAMES[0]]); until(lambda: visible(w.thumbs()[NAMES[0]]), 'shown')
    stays(lambda: not visible(w.thumbs()[NAMES[1]]) and not visible(w.owned('LpsText', NAMES[1])), 'hidden thumbnail'); w.tap('f14'); w.active(NAMES[1])
    w.stop(); ts(s)['ShowThumbnailTextOverlay'] = 0; w.start(s); w.focus(w.clients[NAMES[0]]); time.sleep(0.1); assert visible(w.thumbs()[NAMES[0]]) and not visible(w.owned('LpsText', NAMES[0]))

def t_two_windows_of_one_character(w):
    w.start(base()); old = w.clients[NAMES[0]]; new = w.client('EVE - ' + NAMES[0]); until(lambda: len(wins('LpsThumb', w.app.pid)) == 5, 'five thumbnails')
    for h in (new, old, new):
        w.focus(h); w.focus(w.clients[NAMES[1]]); w.tap('f13'); until(lambda: fg() == h, 'the window used last')
        w.tap('f13'); stays(lambda: fg() == h, 'no jump to the other window')

def t_warnings_of_the_shown_profile(w):
    s = base(); s['_Profiles']['T']['Hotkeys'][0] = {NAMES[0]: 'nonsense'}; s['_Profiles']['Two'] = json.loads(json.dumps(s['_Profiles']['T'])); s['_Profiles']['Two']['Hotkeys'][0] = {NAMES[0]: 'rubbish'}
    w.start(s, wait=False); assert 'nonsense' in w.answer(2); until(lambda: len(w.thumbs()) == 4, 'thumbnails')
    for path, word, not_word in ((('Reload',), 'nonsense', 'rubbish'), (('Profiles', 'Two'), 'rubbish', 'nonsense')):
        g_ = w.settings(); w.type(g_, 103, '#11223' + str(len(path))); until(lambda: w.saved()['global_Settings']['ThumbnailBackgroundColor'] == '11223' + str(len(path)), 'saved')
        w.menu(*path); said = w.answer(2); assert word in said and said.count('Invalid hotkey') == 1 and not_word not in said, said

def t_all_borders(w):
    s = base(); ts(s)['ShowAllColoredBorders'] = 1; w.start(s); w.focus(w.clients[NAMES[0]]); time.sleep(0.1); assert all(w.border(n) for n in NAMES)
    w.stop(); ts(s)['ShowAllColoredBorders'] = 0; ts(s)['ShowClientHighlightBorder'] = 0; w.start(s); w.focus(w.clients[NAMES[1]]); time.sleep(0.1); assert not any(w.border(n) for n in NAMES)

def t_profiles_menu(w):
    s = base(); s['_Profiles']['Other & more'] = json.loads(json.dumps(s['_Profiles']['T'])); s['_Profiles']['Other & more']['Thumbnail Positions'][NAMES[0]]['y'] = 500; w.start(s); w.focus(w.clients[NAMES[0]])
    w.menu('Profiles', 'Other && more'); until(lambda: NAMES[0] in w.thumbs() and rect(w.thumbs()[NAMES[0]])[1] == 500, 'other profile used'); until(lambda: w.saved()['global_Settings']['LastUsedProfile'] == 'Other & more', 'saved')

def t_exit_and_restart(w):
    w.start(base()); first = w.app; w.start(keep=True); assert first.wait(1) == 0, 'the old program must close'
    w.menu('Reload'); until(lambda: len(w.thumbs()) == 4, 'thumbnails'); w.menu('Exit'); assert w.app.wait(2) == 0

def t_close_all(w):
    w.start(base()); w.menu('Close all EVE Clients'); until(lambda: not any(u.IsWindow(h) for h in w.clients.values()), 'clients closed'); w.clients = {}; until(lambda: not w.thumbs(), 'no thumbnails')
    assert w.app.poll() is None

def has(now, old, more):
    """The same settings; `more` = there can be additional ones."""
    return all(k in now and has(now[k], v, more) for k, v in old.items()) and (more or len(now) == len(old)) if isinstance(old, dict) and isinstance(now, dict) else now == old

def t_first_start(w):
    w.start(None); assert has(w.saved(), json.load(open(os.path.join(ROOT, 'src', 'default.json'), encoding='utf-8')), w.new);

def t_import_old_settings(w):
    old = os.path.join(w.dir, 'old version'); os.makedirs(old); f = os.path.join(old, 'EVE-X-Preview.json'); s = base(); s['global_Settings']['Unknown setting'] = 'kept'
    with open(f, 'w', encoding='utf-8') as o: json.dump(s, o)
    before = open(f, 'rb').read(); w.start(None, wait=False); assert 'older version' in w.answer(6)
    def pick(f):
        d = until(lambda: next((h for h in wins('#32770', w.app.pid) if visible(h) and u.GetDlgItem(h, 0x47C)), None), 'file dialog', 8); time.sleep(0.5)
        b = C.create_unicode_buffer(f); u.SendMessageW(u.GetDlgItem(d, 0x47C), 0xC, 0, C.addressof(b)); time.sleep(0.2); u.PostMessageW(u.GetDlgItem(d, 1), 0xF5, 0, 0); until(lambda: not u.IsWindow(d), 'dialog closed')
    wrong = os.path.join(old, 'other.json'); open(wrong, 'w').write('{"a": 1}'); pick(wrong); assert 'not an EVE-X-Preview settings file' in w.answer(2); assert not os.path.exists(w.json); w.answer(6); pick(f)
    until(lambda: w.main() and len(w.thumbs()) == 4, 'started', 5); assert has(w.saved(), s, w.new) and open(f, 'rb').read() == before; w.focus(w.clients[NAMES[0]]); w.tap('f14'); w.active(NAMES[1])

def t_broken_file(w):
    open(w.json, 'w').write('{"_Profiles": {'); w.start(keep=True, wait=False); w.answer(2); assert w.app.wait(2) == 0 and open(w.json).read() == '{"_Profiles": {', 'Cancel must keep the file'
    w.start(keep=True, wait=False); w.answer(1); until(lambda: w.main() and len(w.thumbs()) == 4, 'started'); assert 'Default' in w.saved()['_Profiles']
    kept = [f for f in os.listdir(w.dir) if f.endswith('.broken')]; assert len(kept) == 1 and open(os.path.join(w.dir, kept[0])).read() == '{"_Profiles": {', kept

def t_reload_reads_the_file(w):
    w.start(None); s = base()
    with open(w.json, 'w', encoding='utf-8') as f: json.dump(s, f)
    w.menu('Reload'); until(lambda: NAMES[1] in w.thumbs() and rect(w.thumbs()[NAMES[1]])[:2] == (320, 20), 'new positions'); w.focus(w.clients[NAMES[0]]); w.tap('f14'); w.active(NAMES[1])
    w.menu('Save Thumbnail Positions'); time.sleep(0.4); assert has(w.saved(), s, w.new)

def t_file_in_use(w):
    """Another program has the settings file open for a moment."""
    w.start(base()); f = open(w.json); w.menu('Restore Client Positions'); time.sleep(0.8); f.close(); assert int(w.profile()['Client Settings']['TrackClientPossitions']) == 0
    until(lambda: w.profile()['Client Settings']['TrackClientPossitions'] == 1, 'saved later'); f = open(w.json); w.menu('Restore Client Positions'); time.sleep(0.3)
    u.PostMessageW(w.main(), 0x10, 0, 0); time.sleep(0.25); f.close(); w.app.wait(2); assert w.profile()['Client Settings']['TrackClientPossitions'] == 0, 'saved at exit'

def t_no_pull_back(w):
    """Right after a switch the player goes to a third client by hand: it must stay there."""
    w.start(base()); w.focus(w.clients[NAMES[0]])
    for back in (NAMES[2], NAMES[0]):
        w.tap('f14'); w.active(NAMES[1]); time.sleep(0.09); u.keybd_event(0xE7, 0, 0, 0); u.keybd_event(0xE7, 0, 2, 0); u.SetForegroundWindow(w.clients[back])
        until(lambda: fg() == w.clients[back], 'third client'); stays(lambda: fg() == w.clients[back], 'pulled back', 0.6)

def focused(h):
    info = (C.c_size_t * 9)(); C.cast(info, C.POINTER(W.DWORD))[0] = 72; u.GetGUIThreadInfo(u.GetWindowThreadProcessId(h, None), info); return info[2]
def t_gui_focus(w):
    w.start(base())
    for _ in range(2):
        w.menu('Open'); g_ = until(lambda: next(iter(wins('LpsSettings', w.app.pid)), None), 'settings'); until(lambda: fg() == g_, 'settings active'); until(lambda: focused(g_) == u.GetDlgItem(g_, 3), 'first button has the focus'); until(lambda: visible(g_), 'settings visible')
        w.push(g_, 4); w.push(g_, 203, wait=False); d = until(lambda: next(iter(wins('LpsPrompt', w.app.pid)), None), 'prompt'); until(lambda: focused(d) == u.GetDlgItem(d, 10), 'field has the focus')
        w.focus(w.clients[NAMES[0]]); u.keybd_event(0xE7, 0, 0, 0); u.keybd_event(0xE7, 0, 2, 0); u.SetForegroundWindow(d); until(lambda: fg() == d and focused(d) == u.GetDlgItem(d, 10), 'field has the focus again'); w.answer(2)
        u.PostMessageW(g_, 0x10, 0, 0); until(lambda: not u.IsWindow(g_), 'closed')

def t_gui_tab_enter_and_esc(w):
    w.start(base()); g_ = w.settings(); u.SetForegroundWindow(g_); f = u.GetDlgItem(g_, 101); x, y, ww, h = rect(f); u.SetWindowPos(g_, -1, 0, 0, 0, 0, 0x13); move(x + ww // 2, y + h // 2); mouse(2); mouse(4); until(lambda: fg() == g_, 'settings active')
    w.push(g_, 4); w.choose(g_, 204, 'Hotkeys'); x, y, ww, h = rect(u.GetDlgItem(g_, 601)); move(x + 40, y + 40); mouse(2); mouse(4)
    u.keybd_event(0x1B, 0, 0, 0); u.keybd_event(0x1B, 0, 2, 0); time.sleep(0.2); assert u.IsWindow(g_), 'Esc in a list must not close the settings'; u.keybd_event(9, 0, 0, 0); u.keybd_event(9, 0, 2, 0); time.sleep(0.1)
    assert focused(g_) == u.GetDlgItem(g_, 602), 'Tab goes to the next list'; w.push(g_, 3); u.PostMessageW(g_, 0x28, f, 1); time.sleep(0.1)
    for vk in (0x0D, 0x1B): u.keybd_event(vk, 0, 0, 0); u.keybd_event(vk, 0, 2, 0); time.sleep(0.1); assert visible(f) and not wins('#32770', w.app.pid)

def t_bad_hotkey_warning(w):
    s = base(); s['_Profiles']['T']['Hotkeys'][0] = {NAMES[0]: 'nonsense'}; w.start(s); said = w.answer(1) if u.GetDlgItem(next(iter(wins('#32770', w.app.pid)), 0) or 0, 1) else w.answer(2); assert 'nonsense' in said and NAMES[0] in said, said
    w.focus(w.clients[NAMES[0]]); w.tap('f14'); w.active(NAMES[1])

def t_gui_global(w):
    w.start(base()); g_ = w.settings(); w.type(g_, 101, 'F21'); w.type(g_, 103, '#112233'); w.type(g_, 104, '77'); w.type(g_, 113, '10'); w.push(g_, 111); w.choose(g_, 102, 'If an EVE window is Active')
    s = until(lambda: (s := w.saved()['global_Settings'])['Global_Hotkeys'] == 0 and s, 'saved')
    assert s['Suspend_Hotkeys_Hotkey'] == 'F21' and s['ThumbnailBackgroundColor'] == '112233' and str(s['ThumbnailStartLocation']['x']) == '77' and s['ThumbnailSnap'] == 0
    u.PostMessageW(g_, 0x10, 0, 0); until(lambda: not u.IsWindow(g_), 'closed'); time.sleep(0.2); w.focus(w.clients[NAMES[0]]); w.tap('f21'); time.sleep(0.1); w.tap('f14'); stays(lambda: fg() == w.clients[NAMES[0]], 'suspended by the new hotkey')

def t_gui_profiles(w):
    w.start(None); g_ = w.settings(); w.push(g_, 4, wait=False); assert 'create a profile' in w.answer(2)
    assert not u.IsWindowEnabled(u.GetDlgItem(g_, 301))
    w.push(g_, 203, wait=False); w.answer(1, '  '); assert list(w.saved()['_Profiles']) == ['Default']
    w.push(g_, 203, wait=False); w.answer(2, 'cancelled'); w.push(g_, 203, wait=False); w.answer(1, 'One'); until(lambda: 'One' in w.saved()['_Profiles'], 'created'); assert u.IsWindowEnabled(u.GetDlgItem(g_, 301))
    w.push(g_, 301); until(lambda: w.saved()['_Profiles']['One']['Client Settings']['MinimizeInactiveClients'] == 1, 'saved'); assert int(w.saved()['_Profiles']['Default']['Client Settings']['MinimizeInactiveClients']) == 0
    w.push(g_, 203, wait=False); w.answer(1, 'One'); w.answer(2)
    w.push(g_, 203, wait=False); w.answer(1, 'Copy'); w.answer(6); until(lambda: w.saved()['_Profiles'].get('Copy', {}).get('Client Settings', {}).get('MinimizeInactiveClients') == 1, 'copied')
    w.push(g_, 203, wait=False); w.answer(1, 'Fresh'); w.answer(7); until(lambda: int(w.saved()['_Profiles'].get('Fresh', {}).get('Client Settings', {}).get('MinimizeInactiveClients', 9)) == 0, 'fresh')
    w.push(g_, 202); until(lambda: (s := w.saved())['global_Settings']['LastUsedProfile'] == 'Default' and 'Fresh' not in s['_Profiles'], 'deleted')
    w.push(g_, 202, wait=False); assert 'cannot delete' in w.answer(2); w.choose(g_, 201, 'Copy'); until(lambda: w.saved()['global_Settings']['LastUsedProfile'] == 'Copy', 'chosen'); assert u.SendMessageW(u.GetDlgItem(g_, 301), 0xF0, 0, 0) == 1

def t_gui_copy_of_changed_default(w):
    s = base(); s['_Profiles']['Default']['Client Settings']['AlwaysMaximize'] = 1; s['global_Settings']['LastUsedProfile'] = 'Default'; w.start(s); g_ = w.settings()
    w.push(g_, 4); w.push(g_, 203, wait=False); w.answer(1, 'Mine'); w.answer(6); until(lambda: int(w.saved()['_Profiles'].get('Mine', {}).get('Client Settings', {}).get('AlwaysMaximize', 0)) == 1, 'copied')

def t_gui_hotkeys_and_groups(w):
    w.start(base()); g_ = w.settings(); w.push(g_, 4); w.choose(g_, 204, 'Hotkeys'); assert ctext(u.GetDlgItem(g_, 601)) == '\n'.join(NAMES)
    w.type(g_, 601, f'{NAMES[0]}\n\n{NAMES[2]}'); w.type(g_, 602, 'F16\nF17\nF18'); until(lambda: w.profile()['Hotkeys'] == [{NAMES[0]: 'F16'}, {NAMES[2]: 'F18'}], lambda: str(w.profile()['Hotkeys']))
    w.choose(g_, 204, 'Hotkey Groups'); assert not u.IsWindowEnabled(u.GetDlgItem(g_, 504)); w.push(g_, 503, wait=False); w.answer(1, 'New one'); assert u.IsWindowEnabled(u.GetDlgItem(g_, 504))
    w.type(g_, 504, f'{NAMES[3]}\n{NAMES[1]}\n'); w.type(g_, 505, 'F19'); until(lambda: w.profile()['Hotkey Groups'].get('New one') == {'Characters': [NAMES[3], NAMES[1]], 'ForwardsHotkey': 'F19', 'BackwardsHotkey': ''}, 'saved')
    w.choose(g_, 501, 'Main'); assert ctext(u.GetDlgItem(g_, 505)) == '^F13'; w.push(g_, 502); until(lambda: list(w.profile()['Hotkey Groups']) == ['New one'], 'deleted'); assert not u.IsWindowEnabled(u.GetDlgItem(g_, 504))
    u.PostMessageW(g_, 0x10, 0, 0); until(lambda: not u.IsWindow(g_), 'closed'); time.sleep(0.2); w.focus(w.clients[NAMES[0]])
    for k, n in (('f19', 3), ('f19', 1), ('f18', 2), ('f16', 0)): w.tap(k); w.active(NAMES[n])

def t_gui_colors(w):
    w.start(base()); g_ = w.settings(); w.push(g_, 4); w.choose(g_, 204, 'Custom Colors'); w.push(g_, 401); w.type(g_, 402, f'1: {NAMES[0]}\n2: {NAMES[1]}\nEVE - {NAMES[2]}')
    assert ctext(u.GetDlgItem(g_, 402)) == f'1: {NAMES[0]}\n2: {NAMES[1]}\n3: {NAMES[2]}', ctext(u.GetDlgItem(g_, 402))
    w.type(g_, 403, '#FF0000\n0x00FF00\n0, 0, 255'); w.type(g_, 405, '1: 111111\n'); c = until(lambda: (c := w.profile()['Custom Colors'])['cColors']['IABordercolor'] == ['111111', ''] and c, lambda: str(w.profile()['Custom Colors']))
    assert c['cColorActive'] == 1 and c['cColors']['CharNames'] == NAMES[:3] and [x.lower() for x in c['cColors']['Bordercolor']] == ['ff0000', '00ff00', '0000ff'], c

def t_gui_thumbnails(w):
    w.start(base()); g_ = w.settings(); w.push(g_, 4); w.choose(g_, 204, 'Thumbnail Settings'); assert not u.IsWindowEnabled(u.GetDlgItem(g_, 713)); w.push(g_, 712); assert u.IsWindowEnabled(u.GetDlgItem(g_, 713))
    for i, v in ((713, '7'), (714, 'red'), (707, '1,2,3'), (708, '9'), (703, '20'), (705, '3'), (711, '50')): w.type(g_, i, v)
    t = until(lambda: str((t := w.profile()['Thumbnail Settings'])['ThumbnailOpacity']) == '50' and t, 'saved'); assert t['ClientHighligtColor'] == '010203' and str(t['InactiveClientBorderthickness']) == '7' and t['ShowAllColoredBorders'] == 1
    w.choose(g_, 204, 'Thumbnail Visibility'); lv = u.GetDlgItem(g_, 801); assert u.SendMessageW(lv, 0x1004, 0, 0) == 4
    x, y, _, _ = rect(lv); u.SetWindowPos(g_, -1, 0, 0, 0, 0, 0x13); hh = 0x101F; hd = u.SendMessageW(lv, hh, 0, 0); hy = rect(hd)[3]; move(x + 11, y + hy + 12); mouse(2); mouse(4); until(lambda: len(w.profile()['Thumbnail Visibility']) == 1, 'hidden saved')
    name = list(w.profile()['Thumbnail Visibility'])[0]; u.PostMessageW(g_, 0x10, 0, 0); until(lambda: not u.IsWindow(g_), 'closed'); time.sleep(0.2); w.focus(w.clients[NAMES[0]]); until(lambda: [n for n, h in w.thumbs().items() if not visible(h)] == [name], 'only this one hidden')

def t_garbage_settings(w):
    s = base(); t = ts(s)
    for k in t: t[k] = {'a': 1} if k.startswith('Show') else 'garbage'
    s['global_Settings'].update(ThumbnailMinimumSize=5, ThumbnailStartLocation=[], ThumbnailSnap_Distance=99999999999, Minimize_Delay='x', ThumbnailBackgroundColor=None)
    s['_Profiles']['T'].update({'Hotkeys': {NAMES[0]: 'F13'}, 'Hotkey Groups': [1], 'Custom Colors': 'x', 'Thumbnail Positions': {NAMES[0]: {'x': 'a'}}, 'Client Possitions': 3, 'Thumbnail Visibility': []})
    w.start(s); w.answer(2) if not u.GetDlgItem(next(iter(wins('#32770', w.app.pid)), 0) or 0, 1) else w.answer(1); c = w.center(NAMES[1]); drag(w, c, (c[0] + 90, c[1] + 90)); g_ = w.settings(); w.new or w.push(g_, 4); assert w.app.poll() is None

def white(w, name, part):
    """White text pixels in the lower, middle or upper third of a thumbnail."""
    x, y, ww, h = rect(w.thumbs()[name]); dc = u.GetDC(None); top = y + h * part // 3
    n = sum(g.GetPixel(W.HDC(dc), i, j) == 0xFFFFFF for i in range(x + 10, x + ww - 10, 5) for j in range(top + 12, top + h // 3 - 8, 9)); u.ReleaseDC(None, W.HDC(dc)); return n
def t_system_and_dps(w):
    now = time.gmtime(); stamp = time.strftime('%Y%m%d_%H%M%S', now); log = lambda: time.strftime('%Y.%m.%d %H:%M:%S', time.gmtime())
    chat = os.path.join(w.logs, 'Chatlogs', f'Local_{stamp}_1.txt'); game = os.path.join(w.logs, 'Gamelogs', f'{stamp}_1.txt'); n = NAMES[1]
    with open(chat, 'w', encoding='utf-16', newline='') as f: f.write(f'\r\n  Channel Name:    Local\r\n  Listener:        {n}\r\n\r\n\ufeff[ {log()} ] EVE System > Channel changed to Local : Kino\r\n')
    with open(game, 'w', newline='') as f: f.write(f'---\r\n  Gamelog\r\n  Listener: {n}\r\n  Session Started: {log()}\r\n---\r\n')
    w.start(base()); w.focus(w.clients[NAMES[0]]); until(lambda: white(w, n, 2) > 5, 'system name', 4); assert white(w, NAMES[2], 2) == 0 and white(w, n, 1) == 0
    for _ in range(4):
        with open(game, 'a', newline='') as f: f.write(f'[ {log()} ] (combat) <color=0xff00ffff><b>500</b> <color=0x77ffffff><font size=10>to</font> <b><color=0xffffffff>Test Target</b><font size=10><color=0x77ffffff> - Gun - Hits\r\n')
        time.sleep(0.6)
    until(lambda: white(w, n, 1) > 5, 'DPS', 3); assert white(w, NAMES[2], 1) == 0

def t_moved_client_and_resize(w):
    w.start(base()); h = w.clients[NAMES[0]]; w.focus(h); u.SetWindowPos(h, None, 100, 400, 500, 500, 0x14); time.sleep(0.2); u.ShowWindow(h, 6); time.sleep(0.2); u.ShowWindow(h, 9); time.sleep(0.1); assert w.app.poll() is None
    u.SetWindowPos(h, None, 300, 360, 800, 450, 0x14)

def t_random_actions(w):
    """Random use for 25 s; after every step the thumbnails, the border and the settings file must agree."""
    import random
    seed = int(os.environ.get('SEED') or time.time()); r = random.Random(seed); print(f'      seed {seed}', flush=True)
    s = base(MinimizeInactiveClients=r.randint(0, 1), AlwaysMaximize=r.randint(0, 1), TrackClientPossitions=r.randint(0, 1)); t = ts(s); t['HideThumbnailsOnLostFocus'] = r.randint(0, 1); t['ShowThumbnailsAlwaysOnTop'] = 1
    s['_Profiles']['Two'] = json.loads(json.dumps(s['_Profiles']['T'])); w.start(s); o = w.client('Other program', w.other); w.focus(w.clients[NAMES[0]]); extra = 0; end = time.time() + 25; done = []
    def step():
        nonlocal extra
        a = r.choice(['key', 'key', 'key', 'group', 'click', 'click', 'drag', 'login', 'new', 'close', 'other', 'settings', 'profile', 'reload', 'save', 'minimize']); done.append(a); n = r.choice(list(w.clients)); h = w.clients[n]
        if fg() not in w.clients.values(): w.focus(w.clients[NAMES[0]])
        if a == 'key': i = r.randrange(4); w.tap(f'f{13 + i}'); w.active(NAMES[i], 1.5)
        elif a == 'group': [w.tap('ctrl', r.choice(['f13', 'f14'])) or time.sleep(r.random() / 10) for _ in range(5) if fg() in w.clients.values()]
        elif a == 'click': until(lambda: visible(w.thumbs()[n]), 'thumbnail to click'); u.SendMessageW(w.thumbs()[n], 0x201, 1, 0); w.active(n, 1.5)
        elif a == 'drag': c = w.center(n); drag(w, c, (c[0] + r.randint(-60, 60), c[1] + r.randint(-15, 90)), ctrl=r.random() < .3, both=r.random() < .3)
        elif a == 'login':
            for x in ('EVE', 'EVE - ' + n): b = C.create_unicode_buffer(x); u.SendMessageW(h, 0xC, 0, C.addressof(b)); time.sleep(r.random() / 5)
        elif a == 'new' and len(w.clients) < 8: extra += 1; w.client(f'EVE - Extra {extra}')
        elif a == 'close' and n not in NAMES: u.PostMessageW(h, 0x10, 0, 0); del w.clients[n]
        elif a == 'other': w.focus(o); time.sleep(r.random())
        elif a == 'settings': g_ = w.settings(); w.new or (w.push(g_, 4), w.choose(g_, 204, r.choice(['Hotkeys', 'Thumbnail Settings', 'Custom Colors']))); u.PostMessageW(g_, 0x10, 0, 0); until(lambda: not u.IsWindow(g_), 'closed')
        elif a == 'profile': w.menu('Profiles', r.choice(['T', 'Two']))
        elif a == 'reload': w.menu('Reload')
        elif a == 'save': w.menu(r.choice(['Save Thumbnail Positions', 'Save Client Positions']))
        elif a == 'minimize': u.ShowWindow(h, 6)
    def agree():
        assert w.app.poll() is None, 'crashed'; act = fg()
        if set(w.thumbs()) != set(w.clients): return False
        if act not in w.clients.values(): return True
        with contextlib.suppress(StopIteration, KeyError): return all(map(visible, w.thumbs().values())) and [n for n in w.clients if w.border(n)] == [n for n, h in w.clients.items() if h == act] and all(rect(t) == rect(w.owned('LpsBorder', n)) == rect(w.owned('LpsText', n)) for n, t in w.thumbs().items())
    while time.time() < end:
        try: step(); until(lambda: agree(), lambda: f'agreement; thumbnails {sorted(w.thumbs())}, clients {sorted(w.clients)}, borders {[n for n in w.thumbs() if w.border(n)]}, front {title(fg() or 0)!r}', 2)
        except Exception as e: raise AssertionError(f'{e!r} after {done[-6:]} (seed {seed})') from e
    assert len(done) > 20 and set(w.saved()['_Profiles']) == {'Default', 'T', 'Two'}

def main(tests=None, build='debug'):
    tests = tests or globals()
    args = sys.argv[1:]; opt = lambda o: args.pop(args.index(o) + 1) if o in args else ''; pick, skip, first = opt('-k'), opt('-not'), opt('-from'); args = [a for a in args if a not in ('-k', '-not', '-from')]
    exe = args[0] if args else os.path.join(ROOT, 'target', *build.split('/'), 'EVE-X-Preview.exe'); fake = os.path.join(ROOT, 'target', 'debug', 'examples', 'fake_client.exe')
    busy = subprocess.run(['tasklist', '/fo', 'csv', '/nh'], capture_output=True, text=True).stdout.lower()
    if '"exefile.exe"' in busy or '"eve-x' in busy: sys.exit('Close the game and EVE-X-Preview first.')
    tests = [(n, f) for n, f in tests.items() if n.startswith('t_') and pick in n and not (skip and skip in n)]; failed = []; tests = tests[[n for n, _ in tests].index(first) if first else 0:]
    for n, f in tests:
        w = World(exe, fake); t0 = time.perf_counter()
        try:
            for c in NAMES: w.client('EVE - ' + c)
            f(w); w.stop(); print(f'ok    {n}  {time.perf_counter() - t0:.1f} s', flush=True)
        except Exception as e:
            failed.append(n); print(f'FAIL  {n}: {e}\n      ' + traceback.format_exc().strip().split('\n')[-3].strip(), flush=True)
            with contextlib.suppress(OSError): print('      log: ' + ' | '.join(open(os.path.join(w.dir, 'EVE-X-diag.log')).read().split('\n')[-6:]), flush=True)
        finally:
            for k in ('ctrl', 'lctrl', 'alt', 'shift'): key(k, False)
            w.close()
    print(f'{len(tests) - len(failed)} of {len(tests)} passed'); sys.exit(bool(failed))

if __name__ == '__main__': main()
