"""End-to-end test of the functions only the variant New has, and of its settings window.

  cargo build --features new --target-dir target/new && cargo build --example fake_client && python tests/e2e_new.py [exe] [-k ...] [-not ...] [-from ...]

Runs the tests of e2e.py as well, except the ones for the other settings window.
"""
import e2e
from e2e import *

LAYOUT = 0x8000 + 77
g.GetPixel.argtypes = [W.HDC, C.c_int, C.c_int]; u.ReleaseDC.argtypes = [W.HWND, W.HDC]
def color_at(x, y):
    dc = u.GetDC(None); c = g.GetPixel(dc, x, y); u.ReleaseDC(None, dc); return f'{c & 255:02X}{c >> 8 & 255:02X}{c >> 16 & 255:02X}'
def edge(w, name, inset=1): x, y, _, h = rect(w.thumbs()[name]); return color_at(x + inset, y + h // 2)
def new(**sections):
    """Test settings; sections like Hotkeys_Settings={'key': value} go into the profile."""
    s = base(); 
    for k, v in sections.items(): s['_Profiles']['T'].setdefault(k.replace('_', ' '), {}).update(v)
    return s
def gesture(lmb=0, rmb=0, shift=0, ctrl=0): return dict(lmb=lmb, rmb=rmb, shift=shift, ctrl=ctrl)
def shift_click(w, name, right=False):
    move(*w.center(name)); key('shift', True); mouse(8 if right else 2); mouse(0x10 if right else 4); key('shift', False); time.sleep(0.08)
def rename(h, text): b = C.create_unicode_buffer(text); u.SendMessageW(h, 0xC, 0, C.addressof(b)); time.sleep(0.1)
class Log:
    """Log files of one character."""
    def __init__(self, w, name):
        self.now = lambda: time.strftime('%Y.%m.%d %H:%M:%S', time.gmtime()); stamp = time.strftime('%Y%m%d_%H%M%S', time.gmtime()); i = NAMES.index(name)
        self.chat = os.path.join(w.logs, 'Chatlogs', f'Local_{stamp}_{i}.txt'); self.game = os.path.join(w.logs, 'Gamelogs', f'{stamp}_{i}.txt')
        with open(self.chat, 'w', encoding='utf-16', newline='') as f: f.write(f'\r\n  Channel Name:    Local\r\n  Listener:        {name}\r\n\r\n')
        with open(self.game, 'w', newline='') as f: f.write(f'---\r\n  Gamelog\r\n  Listener: {name}\r\n  Session Started: {self.now()}\r\n---\r\n')
    def write(self, text):
        with open(self.game, 'a', newline='') as f: f.write(f'[ {self.now()} ] {text}\r\n')

class Gui:
    """The settings window. Everything on it is found by the list a debug build writes."""
    def __init__(self, w): self.w = w; self.h = w.settings()
    def items(self):
        u.SendMessageW(self.h, LAYOUT, 0, 0)
        return [l.split('\t') for l in open(os.path.join(self.w.dir, 'layout.txt'), encoding='utf-8').read().split('\n') if l]
    def find(self, act):
        """The first item whose action starts with this text."""
        return next((i for i in self.items() if i[6].startswith('Some(' + act)), None)
    def has(self, text): return any(text in i[5] for i in self.items())
    def scroll_to(self, act):
        for _ in range(60):
            i = self.find(act); assert i, f'{act} is not on the page'
            _, _, _, height = rect(self.h); y = int(i[1])
            if i[4] != 'Page' or 60 < y and y + int(i[3]) < height - 90: return i
            u.SendMessageW(self.h, 0x20A, ((120 if y <= 60 else -120) & 0xFFFF) << 16, self.at(400, 300, True))
        raise AssertionError(f'{act} cannot be reached')
    def at(self, x, y, screen=False):
        if screen: a = rect(self.h); x += a[0]; y += a[1]
        return (y & 0xFFFF) << 16 | x & 0xFFFF
    def click(self, act, wait=True):
        x, y, a, b, *_ = self.scroll_to(act); p = self.at(int(x) + int(a) // 2, int(y) + int(b) // 2)
        (u.SendMessageW if wait else u.PostMessageW)(self.h, 0x201, 1, p); (u.SendMessageW if wait else u.PostMessageW)(self.h, 0x202, 0, p); time.sleep(0.03)
    def page(self, name):
        i = next(i for i in self.items() if i[5].startswith(f'MenuPage("{name}"')); self.click(i[6][5:-1])
    def field(self): return next(iter([h for h in self.children('EDIT')]), None)
    def children(self, cls):
        h, out = None, []
        while h := u.FindWindowExW(self.h, h, cls, None): out.append(h)
        return out
    def type(self, act, text, end=0x0D):
        """Types into a field; `end` = the key that ends it."""
        if act: self.click(act)
        e = until(self.field, 'input field'); b = C.create_unicode_buffer(text.replace('\n', '\r\n')); u.SendMessageW(e, 0xB1, 0, -1); u.SendMessageW(e, 0xC2, 1, C.addressof(b))
        if end: u.PostMessageW(e, 0x100, end, 1); until(lambda: self.field() != e, 'input ended')
    def pick(self, act, entry):
        """Chooses an entry of the menu of a button or list."""
        if act: self.click(act, False)
        m = until(lambda: next(iter(h for h in wins('#32768', self.w.app.pid) if visible(h)), None), 'menu'); hm = u.SendMessageW(m, 0x01E1, 0, 0); names = []
        for i in range(u.GetMenuItemCount(hm)): b = C.create_unicode_buffer(200); u.GetMenuStringW(hm, i, b, 200, 0x400); names.append(b.value)
        assert entry in names, f'{entry} not in {names}'; r = W.RECT(); u.GetMenuItemRect(None, hm, names.index(entry), r)
        time.sleep(0.05); move((r.left + r.right) // 2, (r.top + r.bottom) // 2); mouse(2); mouse(4); until(lambda: not any(map(visible, wins('#32768', self.w.app.pid))), 'menu closed'); time.sleep(0.1)
    def apply(self): self.click('Apply'); time.sleep(0.3)

# ---------------------------------------------------------------- the settings window

def t_apply_and_discard(w):
    w.start(new()); s = Gui(w); on = 'Toggle(Path(["p", "Thumbnail Settings", "ShowClientHighlightBorder"]))'
    assert not s.find('Apply'); s.click(on); assert s.has('Changes not applied yet'); time.sleep(0.3); assert ts(w.saved())['ShowClientHighlightBorder'] is True, 'only a draft'
    s.click('Discard'); assert not s.find('Apply')
    s.type('Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])', '9'); s.type('Edit(Path(["p", "Thumbnail Settings", "ClientHighligtColor"])', '#12aB34'); s.click(on)
    s.apply(); until(lambda: ts(w.saved())['ShowClientHighlightBorder'] == 0, 'saved'); t = ts(w.saved()); assert (t['ClientHighligtBorderthickness'], t['ClientHighligtColor']) == (9, '12AB34'), t
    assert not s.find('Apply') and not s.has('Changes not')

def t_wrong_input(w):
    w.start(new()); s = Gui(w); size = 'Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])'
    s.type(size, '1000'); assert s.has('is not a whole number from 1 to 100') and not s.find('Apply')
    s.type(size, '7', 0x1B); assert not s.find('Apply'), 'Esc leaves the old value'
    s.type(size, '7', 0); s.click('Toggle(Path(["p", "Thumbnail Settings", "ShowThumbnailTextOverlay"]))'); assert s.has('Input("7")'), 'a click elsewhere keeps the text'
    s.type('Edit(Path(["p", "Thumbnail Settings", "ClientHighligtColor"])', 'pinkish'); assert s.has('is not a color')
    s.page('Keyboard shortcuts'); s.type('Edit(Path(["p", "Hotkeys Settings", "SwitchToPreviousWindow_Hotkey"])', '^nokey'); assert s.has('is not a shortcut')
    s.type('Edit(Path(["p", "Hotkeys Settings", "SwitchToPreviousWindow_Hotkey"])', '^!F7'); assert s.has('Input("Ctrl + Alt + F7")'); s.click('Discard')

def t_draft_and_program(w):
    """The tray menu changes settings while the window has a draft: both count."""
    w.start(new()); s = Gui(w); s.type('Edit(Path(["p", "Thumbnail Settings", "ClientHighligtBorderthickness"])', '9')
    w.menu('Hide Thumbnails'); until(lambda: not any(map(visible, w.thumbs().values())), 'hidden'); s.page('Visibility'); assert any('HideThumbnails"' in i[6] and i[5] == 'Switch(true)' for i in s.items()), 'the window follows the program'
    s.apply(); p = until(lambda: (p := w.profile()) and p['Thumbnail Settings']['ClientHighligtBorderthickness'] == 9 and p, 'saved'); assert p['Thumbnails Behavior']['HideThumbnails'] == 1

def t_rows_that_move(w):
    """The click that ends the input must hit the row it was meant for, also when rows move or go away."""
    s = new(Thumbnail_Visibility={'Bob Hill': 1, 'Cid Lane': 1}); s['_Profiles']['T']['Hotkey Groups']['Main']['Characters'] = ['Ann', 'Bob', 'Cid']; w.start(s); s = Gui(w); s.page('Visibility')
    names = lambda t: [i[5][7:-2] for i in s.items() if i[6].startswith(f'Some(Edit(Cell({t}, ')]
    s.pick('Add(Hidden)', 'Other name, spelled as in EVE\u2026'); assert names('Hidden') == ['', 'Bob Hill', 'Cid Lane']; s.click('Remove(Hidden, 0)'); assert names('Hidden') == ['Bob Hill', 'Cid Lane']
    s.pick('Add(Hidden)', 'Other name, spelled as in EVE\u2026'); s.click('Remove(Hidden, 1)'); assert names('Hidden') == ['Cid Lane'], names('Hidden')
    s.pick('Add(Hidden)', 'Other name, spelled as in EVE\u2026'); s.type('', NAMES[2].lower()); assert NAMES[2] in names('Hidden'), 'spelled as in EVE'
    s.page('Character groups'); s.type('Edit(Cell(Group("Main"), 0', '', 0); s.click('Remove(Group("Main"), 0)'); assert names('Group("Main")') == ['Bob', 'Cid']
    s.click('NewGroup(false)'); s.type('', 'Third', 0); s.pick('Add(Group("New group"))', NAMES[1]); assert names('Group("Third")') == [NAMES[1]], 'the click after a new name counts'
    s.type('Edit(Path(["p", "Hotkey Groups", "Third", "ForwardsHotkey"])', 'nokey', 0); s.click('Apply'); assert s.has('is not a shortcut') and s.find('Apply'), 'the message stays'
    u.PostMessageW(s.h, 0x10, 0, 0); w.answer(7); until(lambda: not u.IsWindow(s.h), 'closed')

def t_rename_profile(w):
    w.start(new()); w.focus(w.clients[NAMES[0]]); c = w.center(NAMES[1]); e2e.drag(w, c, (c[0] + 50, c[1] + 200)); r = rect(w.thumbs()[NAMES[1]]); s = Gui(w); s.page('Profile management'); s.type('Edit(Profile', 'Renamed')
    s.page('Layout'); s.click('Do(SaveThumbs)'); assert s.has('Click Apply first'); w.menu('Save Thumbnail Positions')
    s.apply(); until(lambda: list(w.saved()['_Profiles']) == ['Default', 'Renamed'], 'renamed'); assert rect(w.thumbs()[NAMES[1]]) == r; p = w.profile()['Thumbnail Positions'][NAMES[1]]; assert (p['x'], p['y']) == r[:2], 'positions saved meanwhile stay'

def t_number_colors(w):
    s = new(Custom_Colors=dict(cColorActive=1, cColors=dict(CharNames=[NAMES[0]], Bordercolor=[5722190], IABordercolor=[0], TextColor=[0]))); w.start(s); s = Gui(w); s.page('Character colors'); assert s.has('Input("57504E")') and s.has('Input("000000")')
    s.type('Edit(Cell(Colors, 0, 3)', ''); s.apply(); c = w.profile()['Custom Colors']['cColors']; assert (c['Bordercolor'], c['IABordercolor'], c['TextColor']) == (['57504e'], ['000000'], ['']), c; w.focus(w.clients[NAMES[0]]); until(lambda: edge(w, NAMES[0]) == '57504E', 'border')

def t_close_with_changes(w):
    w.start(new()); s = Gui(w); t = 'Toggle(Path(["p", "Thumbnail Settings", "ShowThumbnailTextOverlay"]))'; s.click(t)
    u.PostMessageW(s.h, 0x10, 0, 0); assert 'apply the changes' in w.answer(2); assert u.IsWindow(s.h), 'Cancel'
    u.PostMessageW(s.h, 0x10, 0, 0); w.answer(6); until(lambda: not u.IsWindow(s.h), 'closed'); until(lambda: ts(w.saved())['ShowThumbnailTextOverlay'] == 0, 'saved')
    s = Gui(w); s.click(t); u.PostMessageW(s.h, 0x10, 0, 0); w.answer(7); until(lambda: not u.IsWindow(s.h), 'closed'); time.sleep(0.3); assert ts(w.saved())['ShowThumbnailTextOverlay'] == 0
    s = Gui(w); u.PostMessageW(s.h, 0x10, 0, 0); until(lambda: not u.IsWindow(s.h), 'closed without a question')

def t_record(w):
    w.start(new()); s = Gui(w); s.page('Keyboard shortcuts'); w.focus(s.h); path = '(Path(["p", "Hotkeys Settings", "SwitchToPreviousWindow_Hotkey"]))'
    for keys, stored in ((('f14',), 'F14'), (('ctrl', 'shift', 'f13'), '^+F13'), (('alt', 'f2'), '!F2'), (('alt',), 'LAlt'), (('lctrl',), 'LCtrl'), (('a',), 'a')):
        s.click('Record' + path); assert s.has('Main("Press'); assert fg() == s.h
        for k in keys: key(k, True); time.sleep(0.02)
        for k in reversed(keys): key(k, False); time.sleep(0.02)
        time.sleep(0.05); assert not s.has('Main("Press') and fg() == s.h, keys; s.apply(); until(lambda: w.profile()['Hotkeys Settings']['SwitchToPreviousWindow_Hotkey'] == stored, lambda: f'{keys}: {w.profile()["Hotkeys Settings"]["SwitchToPreviousWindow_Hotkey"]}'); w.focus(s.h)
    s.click('Record' + path); u.SendMessageW(s.h, 0x207, 0, 0); s.apply(); until(lambda: w.profile()['Hotkeys Settings']['SwitchToPreviousWindow_Hotkey'] == 'MButton', 'middle button')
    s.click('Clear' + path); s.apply(); until(lambda: w.profile()['Hotkeys Settings']['SwitchToPreviousWindow_Hotkey'] == '', 'cleared')

def t_groups(w):
    w.start(new()); s = Gui(w); s.page('Character groups'); s.click('NewGroup(false)'); s.type('', 'Main'); assert s.has('There is already one'); s.type('Edit(Group("New group")', 'Scouts')
    s.type('Edit(Path(["p", "Hotkey Groups", "Scouts", "ForwardsHotkey"])', 'F18'); s.pick('Add(Group("Scouts"))', NAMES[3]); s.pick('Add(Group("Scouts"))', NAMES[1])
    s.pick('Add(Group("Scouts"))', 'Other name, spelled as in EVE\u2026'); s.type('', 'Finn Tarrow'); s.click('Move(Group("Scouts"), 1, -1)')
    s.pick('Add(Group("Scouts"))', 'Other name, spelled as in EVE\u2026'); s.type('', ''); s.apply()
    p = until(lambda: w.profile()['Hotkey Groups'].get('Scouts'), 'saved'); assert (p['Characters'], p['ForwardsHotkey']) == ([NAMES[1], NAMES[3], 'Finn Tarrow'], 'F18'), p
    w.focus(w.clients[NAMES[0]]); w.tap('f18'); w.active(NAMES[1]); w.tap('f18'); w.active(NAMES[3]); w.focus(s.h)
    s.click('Remove(Group("Scouts"), 0)'); s.pick('PickGroup(false)', 'Main'); s.click('DeleteGroup(false)'); s.apply(); until(lambda: list(w.profile()['Hotkey Groups']) == ['Scouts'], 'deleted'); assert w.profile()['Hotkey Groups']['Scouts']['Characters'] == [NAMES[3], 'Finn Tarrow']

def t_character_tables(w):
    w.start(new()); s = Gui(w); s.page('Character shortcuts'); s.type('Edit(Cell(Keys, 1, 1)', 'F13'); assert s.has('Also used for: ' + NAMES[1]) and s.has('Also used for: ' + NAMES[0])
    s.type('Edit(Cell(Keys, 1, 1)', 'F17'); assert not s.has('Also used'); s.page('Character colors'); s.click('Toggle(Path(["p", "Custom Colors", "cColorActive"]))'); s.pick('Add(Colors)', NAMES[0]); s.type('Edit(Cell(Colors, 1, 1)', '00ff00')
    s.page('Labels'); s.pick('Add(Labels)', NAMES[2]); s.type('Edit(Cell(Labels, 0, 1)', 'Boss'); s.page('Visibility'); s.pick('Add(Hidden)', NAMES[3])
    s.apply(); w.focus(w.clients[NAMES[1]]); w.tap('f17'); until(lambda: not visible(w.thumbs()[NAMES[3]]), 'hidden'); w.focus(w.clients[NAMES[0]]); until(lambda: edge(w, NAMES[0]) == '00FF00', 'own border color')
    p = w.profile(); assert p['Hotkeys'][1] == {NAMES[1]: 'F17'} and p['Thumbnails Visuals']['CustomThumbnailNames'] == dict(Characters=NAMES[2], Names='Boss') and p['Thumbnail Visibility'] == {NAMES[3]: 1}, p

def t_profiles(w):
    w.start(new()); s = Gui(w); s.page('Profile management'); s.pick('NewProfile', 'Copy of this profile'); s.type('', 'Mining'); s.type('Edit(Path(["p", "ActivationHotkey"])', 'F21'); s.page('Shared sections'); s.click('Toggle(Share(false, "Thumbnail Settings"))')
    s.page('Appearance'); assert s.has('shared with the profile Default'); s.apply(); until(lambda: w.saved()['global_Settings']['LastUsedProfile'] == 'Mining', 'active')
    s.pick('PickProfile', 'T'); s.page('Profile management'); s.type('Edit(Path(["p", "ActivationHotkey"])', 'F22'); s.apply(); w.focus(w.clients[NAMES[0]]); w.tap('f21'); until(lambda: w.saved()['global_Settings']['LastUsedProfile'] == 'Mining', 'by shortcut'); assert s.has('List("Mining")')
    w.focus(w.clients[NAMES[0]]); w.tap('f22'); until(lambda: w.saved()['global_Settings']['LastUsedProfile'] == 'T', 'by shortcut'); w.focus(s.h); s.pick('PickProfile', 'Mining'); s.click('DeleteProfile'); assert s.has('List("Default")'); s.apply(); until(lambda: 'Mining' not in w.saved()['_Profiles'], 'deleted')

def t_search_and_keyboard(w):
    w.start(new()); s = Gui(w); w.focus(s.h); s.type('Edit(Search', 'snap dist', 0); assert s.has('Heading("Thumbnails: Layout")') and s.find('Edit(Path(["g", "ThumbnailSnap_Distance"])') and not s.has('Heading("Switching')
    s.type('', 'zzz', 0); assert s.has('Nothing found'); s.type('', 'smartbomb', 0x1B); assert s.has('Title("Appearance")'), 'Esc ends the search'
    s.click('Page(0)'); e = None
    for k, n in ((0x09, 60),):
        for _ in range(n): u.PostMessageW(s.field() or s.h, 0x100, k, 1); time.sleep(0.01)
    time.sleep(0.2); assert w.app.poll() is None and not s.find('Apply'), 'Tab changes nothing'

def t_every_page(w):
    w.start(new()); s = Gui(w); pages = [i[6][5:-1] for i in s.items() if i[5].startswith('MenuPage')]; assert len(pages) == 26, len(pages)
    for p in pages:
        s.click(p); acts = {i[6] for i in s.items() if 'Toggle(' in i[6]}
        for a in sorted(acts): s.click(a[5:-1]); s.click(a[5:-1])
    s.click('Test'); t = until(lambda: next(iter(h for h in wins('LpsThumb', w.app.pid) if title(h) == 'Test thumbnail'), None), 'test thumbnail'); assert visible(t)
    s.page('Appearance'); s.click('Slide('); s.click('Test'); until(lambda: 'Test thumbnail' not in w.thumbs(), 'closed'); s.click('Discard'); u.SetWindowPos(s.h, None, 0, 0, 500, 300, 6); time.sleep(0.1); assert rect(s.h)[2] >= 780

# ---------------------------------------------------------------- thumbnails and switching

def t_quick_group(w):
    w.start(new(Hotkeys_Settings=dict(QuickGroupHotkey='F17', QuickGroupColor='00ffff', dynamicGroupsColor='ff00ff'))); w.focus(w.clients[NAMES[3]])
    shift_click(w, NAMES[2], True); shift_click(w, NAMES[0], True); until(lambda: edge(w, NAMES[2]) == '00FFFF', 'colored'); assert fg() == w.clients[NAMES[3]]
    for n in (2, 0, 2): w.tap('f17'); w.active(NAMES[n])
    w.focus(w.clients[NAMES[3]]); w.tap('ctrl', 'f13'); w.active(NAMES[1]); w.tap('ctrl', 'f13'); stays(lambda: fg() == w.clients[NAMES[1]], 'members are skipped in other groups')
    shift_click(w, NAMES[2], True); shift_click(w, NAMES[0], True); shift_click(w, NAMES[2]); until(lambda: edge(w, NAMES[2]) == 'FF00FF', 'excluded'); w.tap('ctrl', 'f13'); w.active(NAMES[0]); w.tap('ctrl', 'f13'); w.active(NAMES[1])
    w.tap('f15'); w.active(NAMES[2])

def t_more_switching(w):
    s = new(Hotkeys_Settings=dict(SwitchToPreviousWindow_Hotkey='F17', CycleEveryLoggedIn_Hotkey='F18', Login_Screen_Cycle_Hotkey='F19', Close_Active_EVE_Win_Hotkey='F21')); s['_Profiles']['T']['Hotkey Groups']['Main']['FirstCharHotkey'] = 'F22'
    w.start(s); w.focus(w.clients[NAMES[0]]); w.tap('f15'); w.active(NAMES[2]); w.tap('f17'); w.active(NAMES[0]); w.tap('f17'); w.active(NAMES[2]); w.tap('f22'); w.active(NAMES[0])
    seen = set()
    for _ in NAMES: w.tap('f18'); time.sleep(0.25); seen.add(fg())
    assert seen == set(w.clients.values()); w.focus(w.clients[NAMES[0]]); n = len(w.keys(w.clients[NAMES[0]])); w.tap('f19'); assert len(w.keys(w.clients[NAMES[0]])) == n + 2, 'free without a login screen'
    a, b = w.client('EVE'), None; until(lambda: '' in w.thumbs(), 'login'); w.clients.pop('EVE'); w.focus(w.clients[NAMES[0]]); w.tap('f19'); until(lambda: fg() == a, 'login screen')
    time.sleep(0.5) # the program checks for a moment that its last switch holds
    w.focus(w.clients[NAMES[1]]); w.tap('f20'); time.sleep(0.1); w.tap('f21'); until(lambda: not u.IsWindow(w.clients[NAMES[1]]), 'closed, also while switching is suspended'); w.clients.pop(NAMES[1]); u.PostMessageW(a, 0x10, 0, 0)

def t_shortest_time(w):
    w.start(new(Hotkeys_Settings=dict(GroupsHoldDelay=600))); w.focus(w.clients[NAMES[0]]); w.tap('ctrl', 'f13', up=False); w.active(NAMES[1])
    for _ in range(6): key('f13', True); time.sleep(0.04)
    assert fg() == w.clients[NAMES[1]], 'a held key waits'; time.sleep(0.4); key('f13', True); w.active(NAMES[2]); w.release('ctrl', 'f13')
    for n in (0, 1, 2): w.tap('ctrl', 'f13'); w.active(NAMES[n])
    w.stop(); w.start(new(Hotkeys_Settings=dict(HideThumbnailsHotkey='F18'))); w.focus(w.clients[NAMES[0]]); t = w.thumbs()[NAMES[1]]
    for _ in range(4): key('f18', True); time.sleep(0.04)
    key('f18', False); until(lambda: not visible(t), 'a held switch counts once')

def t_other_keys_held(w):
    w.start(new(Hotkeys_Settings=dict(AutoWildcardWindowHotkeys=1))); w.focus(w.clients[NAMES[0]]); w.tap('shift', 'f14'); w.active(NAMES[1]); w.stop(); w.start(new()); w.focus(w.clients[NAMES[0]]); w.tap('shift', 'f14'); stays(lambda: fg() == w.clients[NAMES[0]], 'off')

def t_switches_by_hotkey(w):
    w.start(new(Hotkeys_Settings=dict(Suspend_All_Hotkeys_Hotkey='F17', HideThumbnailsHotkey='F18', ClickThroughHotkey='F19', ToggleLivePreviewsHotkey='F21'))); w.focus(w.clients[NAMES[0]]); T = lambda: w.thumbs()[NAMES[1]]
    w.tap('f18'); until(lambda: not visible(T()), 'hidden'); w.tap('f18'); until(lambda: visible(T()), 'shown'); w.tap('f21'); until(lambda: not visible(T()), 'paused'); w.tap('f21'); until(lambda: visible(T()), 'on')
    w.tap('f19'); until(lambda: u.GetWindowLongW(T(), -20) & 0x20, 'click-through'); w.tap('f19'); until(lambda: not u.GetWindowLongW(T(), -20) & 0x20, 'normal')
    w.tap('f17'); time.sleep(0.1); w.tap('f14'); w.tap('f18'); stays(lambda: fg() == w.clients[NAMES[0]] and visible(T()), 'all suspended'); w.tap('f17'); time.sleep(0.1); w.tap('f14'); w.active(NAMES[1])

def t_mouse_actions(w):
    w.start(new(Thumbnails_Interactions=dict(ActivateThumbnail=gesture(lmb=1, ctrl=1), HideThumbnail=gesture(lmb=1), MinimizeClient=gesture(), CloseClient=gesture(lmb=1, ctrl=1, shift=1)))); w.focus(w.clients[NAMES[0]]); move(*w.center(NAMES[1])); key('lctrl', True); mouse(2); mouse(4); key('lctrl', False); w.active(NAMES[1])
    t = w.thumbs()[NAMES[2]]; w.click(NAMES[2]); until(lambda: not visible(t), 'hidden'); assert fg() == w.clients[NAMES[1]]; w.menu('Hide Thumbnails'); w.menu('Hide Thumbnails'); until(lambda: visible(t), 'back')
    move(*w.center(NAMES[3])); key('lctrl', True); key('shift', True); mouse(2); mouse(4); key('shift', False); key('lctrl', False); until(lambda: not u.IsWindow(w.clients[NAMES[3]]), 'closed'); w.clients.pop(NAMES[3])

def t_lock_and_auto_save(w):
    w.start(new(Thumbnails_Behavior=dict(LockThumbnailPositions=1))); w.focus(w.clients[NAMES[0]]); r = rect(w.thumbs()[NAMES[1]]); c = w.center(NAMES[1]); e2e.drag(w, c, (c[0] + 50, c[1] + 200)); assert rect(w.thumbs()[NAMES[1]]) == r; w.stop()
    w.start(new(Thumbnails_Behavior=dict(AutoSaveThumbnailPositions=1))); w.focus(w.clients[NAMES[0]]); e2e.drag(w, c, (c[0] + 50, c[1] + 200)); r = rect(w.thumbs()[NAMES[1]]); until(lambda: (p := w.profile()['Thumbnail Positions'][NAMES[1]]) and (p['x'], p['y']) == r[:2], 'saved')

def t_automatic_placement(w):
    s = new(); s['_Profiles']['T']['Thumbnail Positions'] = {}; s['global_Settings']['ThumbnailStartLocation'] = dict(x=30, y=40, width=200, height=100); w.start(s)
    assert sorted(rect(h) for h in w.thumbs().values()) == [(30 + 200 * i, 40, 200, 100) for i in range(4)]; w.stop()
    s['_Profiles']['T']['Thumbnails Behavior'] = dict(ShiftThumbsDirection=5, ShiftThumbVerticalStep=130); w.start(s); assert sorted(rect(h) for h in w.thumbs().values()) == [(30, 40 + 130 * i, 200, 100) for i in range(4)]

def t_apply_keeps_places(w):
    w.start(new()); w.focus(w.clients[NAMES[0]]); c = w.center(NAMES[1]); e2e.drag(w, c, (c[0] + 50, c[1] + 200)); r = rect(w.thumbs()[NAMES[1]]); s = Gui(w); s.click('Toggle(Path(["p", "Thumbnail Settings", "ShowAllColoredBorders"]))'); s.apply(); assert rect(w.thumbs()[NAMES[1]]) == r
    s.page('Layout'); s.click('Do(ResetSizes)'); s.apply(); until(lambda: {rect(h)[2:] for h in w.thumbs().values()} == {(250, 140)}, 'start size')

def t_logout(w):
    w.start(new(Thumbnails_Behavior=dict(PreserveCharNameOnLogout=1), Hotkeys_Settings=dict(PreserveHotkeysOnLogout=1))); h = w.clients[NAMES[1]]; r = rect(w.thumbs()[NAMES[1]]); w.focus(w.clients[NAMES[0]]); rename(h, 'EVE'); until(lambda: '' in w.thumbs(), 'login screen'); assert rect(w.thumbs()['']) == r, 'the place stays'
    w.tap('f14'); until(lambda: fg() == h, 'the shortcut still finds it'); rename(h, 'EVE - ' + NAMES[1])

def t_close_protection(w):
    a = w.client('EVE'); w.clients.pop('EVE'); w.start(new(Client_Settings=dict(DontCloseClients=[NAMES[2]], DontCloseOnLoginScreen=1, dontCloseActiveClient=1)), wait=False); until(lambda: w.app and w.main() and len(w.thumbs()) == 5, 'thumbnails', 5); w.focus(w.clients[NAMES[0]])
    w.menu('Close all EVE Clients'); until(lambda: not u.IsWindow(w.clients[NAMES[1]]) and not u.IsWindow(w.clients[NAMES[3]]), 'closed'); time.sleep(0.2); assert all(map(u.IsWindow, (a, w.clients[NAMES[0]], w.clients[NAMES[2]])))

def t_other_programs(w):
    o = w.client('My notes', w.other); p = w.client('Second notes', w.other); s = new(); s['_Profiles']['T']['Non-EVE Applications'] = dict(NonEVEHotkeys=dict(exe=['other.exe'], title=['My'], hotkey=['F17']), NonEVEGroups=dict(G=dict(exe=['other.exe', 'other.exe'], title=['My', 'Second'], fkey='F18', bkey='')))
    w.start(s, wait=False); until(lambda: w.app and w.main() and {'My notes', 'Second notes'} <= set(w.thumbs()), lambda: f'thumbnails of the programs {w.thumbs()}', 5); w.focus(w.clients[NAMES[0]]); w.tap('f17'); until(lambda: fg() == o, 'program in front'); w.tap('f18'); until(lambda: fg() == p, 'next'); w.tap('f18'); until(lambda: fg() == o, 'and back')
    w.focus(w.clients[NAMES[0]]); t = next(h for n, h in w.thumbs().items() if n == 'My notes'); x, y, a, b = rect(t); move(x + a // 2, y + b // 2); mouse(2); mouse(4); until(lambda: fg() == o, 'by click')

# ---------------------------------------------------------------- alerts

def events(**on): return {k: dict(enabled=1, **v) for k, v in on.items()}
def t_alerts(w):
    wav = os.path.join(w.dir, 'a.wav')
    import wave
    with wave.open(wav, 'wb') as f: f.setparams((1, 2, 22050, 0, 'NONE', '')); f.writeframes(b'\0\0' * 11025)
    s = new(Game_Logs_Monitoring=dict(monitoredEvents=events(warpDisrupted=dict(color='F2FF00', sound=wav), gateJumped=dict(color='2196F3')), flashBorderInterval=60000, eventDisplayDuration=1500, monitoringInterval=100, showEventText=1, stopDisplayingOnSwitch=1))
    log = Log(w, NAMES[1]); w.start(s); w.focus(w.clients[NAMES[0]]); time.sleep(0.5)
    log.write('(None) Jumping from Kino to Archee'); until(lambda: edge(w, NAMES[1]) == '2196F3', 'alert border'); until(lambda: edge(w, NAMES[1]) != '2196F3', 'it ends'); assert edge(w, NAMES[2]) != '2196F3'
    log.write('(combat) <color=0xffffffff><b>Warp scramble attempt</b> <color=0x77ffffff><font size=10>from</font> <b>Test Pilot</b> <font size=10>to <b>you!</b>'); until(lambda: edge(w, NAMES[1]) == 'F2FF00', 'second alert')
    w.tap('f14'); w.active(NAMES[1]); until(lambda: edge(w, NAMES[1]) == 'E36A0D' and edge(w, NAMES[1], 5) != 'F2FF00', 'switching ends it'); time.sleep(0.6); assert 'sound could not' not in open(os.path.join(w.dir, 'EVE-X-diag.log')).read()

def t_alert_and_active_border(w):
    s = new(Game_Logs_Monitoring=dict(monitoredEvents=events(gateJumped=dict(color='2196F3')), flashBorderInterval=60000, eventDisplayDuration=3000, monitoringInterval=100, supressForFocused=0)); log = Log(w, NAMES[0]); w.start(s); w.focus(w.clients[NAMES[0]]); time.sleep(0.5)
    log.write('(None) Jumping from Kino to Archee'); until(lambda: edge(w, NAMES[0], 5) == '2196F3', 'inside'); assert edge(w, NAMES[0]) == 'E36A0D'

def main():
    old = {n: f for n, f in vars(e2e).items() if 'gui' not in n and n != 't_warnings_of_the_shown_profile'} # for the other settings window
    e2e.main({n: f for n, f in globals().items() if getattr(f, '__module__', '') == __name__} | old, 'new/debug')
if __name__ == '__main__': main()
