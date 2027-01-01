//! The pages of the fleet and the designer for its layouts. Buttons here act at once, without "Apply".
use super::*;
use crate::fleet::{Command, Data, Layout, MAX_PILOTS, MAX_SQUADS, MAX_WINGS, Member, Role, SHORTCUTS, Seat, State, Status, clean_name};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// Width of the pilot list next to the layout.
pub const POOL: i32 = 220;
const ROW: i32 = 33;

/// What a click on the pages of the fleet does.
#[derive(Clone, PartialEq, Debug)]
pub enum Do {
    Refresh,
    Login,
    Forget(u64),
    TakeOver,
    Command(Command),
    Mark(u64),
    MarkGroup(String),
    MarkAll,
    Unmark,
    Kick(u64),
    KickMarked,
    Invite(u64),
    InviteMarked,
    InviteName,
    NewGroup,
    SaveGroup,
    KickGroup(String),
    InviteGroup(String),
    UseGroup(String),
    DeleteGroup(String),
    SaveFleet,
    Design(String),
    Arrange(String),
    UseLayout(String), // "" = none
    DeleteLayout(String),
    ClearHistory,
    // designer
    AddWing,
    RemoveWing(usize),
    AddSquad(usize),
    RemoveSquad(usize, usize),
    Take(u64),
    Spot(Place),
    Carry(Load),
    AddFolder(String),
    NewFolder,
    EditFolder(String),
    Find,
    Cancel,
    Save,
}
/// Where a pilot can be let go.
#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    Fleet,
    Wing(usize),
    Squad(usize, usize),
    Members(usize, usize),
    Folder(String), // "" = in no folder
    List,
}
/// What can be carried with the mouse. Pilots: true = from the list, not from a seat.
#[derive(Clone, PartialEq, Debug)]
pub enum Load {
    Pilot(u64, bool),
    Folder(String),
}

#[derive(Clone, PartialEq, Default, Debug)]
struct Squad {
    boss: Option<u64>,
    members: Vec<u64>,
}
#[derive(Clone, PartialEq, Debug)]
struct Wing {
    boss: Option<u64>,
    squads: Vec<Squad>,
}
impl Wing {
    fn new(squads: usize) -> Self {
        Wing { boss: None, squads: vec![Squad::default(); squads] }
    }
}
/// A layout that is being drawn.
#[derive(Clone, PartialEq, Debug)]
pub struct Design {
    /// Its saved name, "" for a new one.
    old: String,
    name: String,
    boss: Option<u64>,
    wings: Vec<Wing>,
    /// The squad a click on a pilot adds to.
    target: (usize, usize),
    /// How it was at the start.
    start: (String, Layout),
}
impl Design {
    fn new(name: &str, layout: Option<&Layout>) -> Self {
        let empty = Layout::new(vec![], vec![]);
        let l = layout.unwrap_or(&empty);
        let mut d = Design { old: name.into(), name: name.into(), boss: None, wings: l.squads.iter().map(|n| Wing::new(*n)).collect(), target: (0, 0), start: (name.into(), empty.clone()) };
        for p in &l.pilots {
            d.put(p.id, &match p.role {
                Role::Fleet => Place::Fleet,
                Role::Wing => Place::Wing(p.wing),
                Role::Squad => Place::Squad(p.wing, p.squad),
                Role::Member => Place::Members(p.wing, p.squad),
            });
        }
        d.start.1 = d.layout();
        d
    }
    fn changed(&self) -> bool {
        self.start != (self.name.clone(), self.layout())
    }
    fn layout(&self) -> Layout {
        let mut pilots = vec![];
        let mut add = |id: Option<u64>, role, wing, squad| pilots.extend(id.map(|id| Seat { id, role, wing, squad }));
        add(self.boss, Role::Fleet, 0, 0);
        for (w, wing) in self.wings.iter().enumerate() {
            add(wing.boss, Role::Wing, w, 0);
            for (s, squad) in wing.squads.iter().enumerate() {
                add(squad.boss, Role::Squad, w, s);
                squad.members.iter().for_each(|id| add(Some(*id), Role::Member, w, s));
            }
        }
        Layout::new(self.wings.iter().map(|w| w.squads.len()).collect(), pilots)
    }
    fn placed(&self) -> BTreeSet<u64> {
        let squads = self.wings.iter().flat_map(|w| &w.squads);
        let bosses = self.wings.iter().map(|w| w.boss).chain(squads.clone().map(|s| s.boss)).chain([self.boss]).flatten();
        bosses.chain(squads.flat_map(|s| s.members.iter().copied())).collect()
    }
    fn take(&mut self, id: u64) {
        let clear = |seat: &mut Option<u64>| *seat = seat.filter(|i| *i != id);
        clear(&mut self.boss);
        for w in &mut self.wings {
            clear(&mut w.boss);
            for s in &mut w.squads {
                clear(&mut s.boss);
                s.members.retain(|i| *i != id);
            }
        }
    }
    /// Gives a pilot a seat. False = the fleet is full.
    fn put(&mut self, id: u64, to: &Place) -> bool {
        self.take(id);
        if matches!(to, Place::Folder(_) | Place::List) {
            return true;
        }
        if self.placed().len() >= MAX_PILOTS {
            return false;
        }
        let squad = match to {
            Place::Squad(w, s) | Place::Members(w, s) => self.wings.get_mut(*w).and_then(|w| w.squads.get_mut(*s)),
            _ => None,
        };
        match (to, squad) {
            (Place::Fleet, _) => self.boss = Some(id),
            (Place::Wing(w), _) => {
                if let Some(w) = self.wings.get_mut(*w) {
                    w.boss = Some(id);
                }
            }
            (Place::Squad(..), Some(s)) => {
                // the commander until now stays in the squad
                let before = s.boss.replace(id);
                s.members.extend(before);
            }
            (_, Some(s)) => s.members.push(id),
            _ => {}
        }
        true
    }
    fn remove(&mut self, wing: usize, squad: Option<usize>) {
        if let Some(w) = self.wings.get_mut(wing) {
            // the target stays the same squad
            match squad {
                Some(s) if w.squads.len() > 1 && s < w.squads.len() => {
                    w.squads.remove(s);
                    self.target.1 -= (self.target.0 == wing && self.target.1 > s) as usize;
                }
                None if self.wings.len() > 1 => {
                    self.wings.remove(wing);
                    self.target.0 -= (self.target.0 > wing) as usize;
                }
                _ => {}
            }
        }
        let w = self.target.0.min(self.wings.len() - 1);
        self.target = (w, self.target.1.min(self.wings[w].squads.len() - 1));
    }
}

/// What the window remembers for these pages.
#[derive(Default)]
pub struct View {
    pub state: Arc<State>,
    marked: BTreeSet<u64>,
    texts: Vec<(Entry, String)>,
    pub design: Option<Design>,
    /// Scroll position and height of the pilot list.
    pub pool: (i32, i32),
    /// Folder with an open name field.
    renaming: Option<String>,
    /// PochvenFleetMaker has data on this PC.
    has_fleet_maker: bool,
}
impl View {
    pub fn new() -> Self {
        View { state: fleet::state(), has_fleet_maker: fleet::fleet_maker_data().is_some(), ..View::default() }
    }
    pub fn text(&self, e: &Entry) -> String {
        match e {
            Entry::GroupName(n) | Entry::FolderName(n) => n.clone(),
            Entry::Design => self.design.as_ref().map(|d| d.name.clone()).unwrap_or_default(),
            e => self.texts.iter().find(|t| t.0 == *e).map(|t| t.1.clone()).unwrap_or_default(),
        }
    }
    fn set(&mut self, e: Entry, text: &str) {
        self.texts.retain(|t| t.0 != e);
        if !text.is_empty() {
            self.texts.push((e, text.into()));
        }
    }
    /// The fleet has changed. A mark goes when its pilot leaves the list. The boss has none, also not one from "All"
    /// that would show when another pilot becomes the boss.
    pub fn update(&mut self, new: Arc<State>) {
        let old = std::mem::replace(&mut self.state, new);
        self.marked.retain(|id| self.state.listed(*id) && self.state.inside(*id) == old.inside(*id) && ![old.boss, self.state.boss].contains(&Some(*id)));
    }
    /// The marked pilots who are in the fleet, or who are not.
    fn marked(&self, inside: bool) -> Vec<u64> {
        let s = &self.state;
        let all: Vec<u64> = if inside { s.members.iter().map(|m| m.id).collect() } else { s.outside.iter().map(|o| o.0).collect() };
        all.into_iter().filter(|id| self.marked.contains(id) && Some(*id) != s.boss).collect()
    }
}
fn sorted(s: &State, ids: impl IntoIterator<Item = u64>) -> Vec<(u64, String)> {
    let mut list: Vec<_> = ids.into_iter().map(|id| (id, s.name(id))).collect();
    list.sort_by_cached_key(|p| p.1.to_lowercase());
    list
}
fn width(text: &str, font: usize) -> i32 {
    // long lists are measured again and again
    thread_local!(static KNOWN: RefCell<HashMap<(usize, String), i32>> = RefCell::default());
    KNOWN.with_borrow_mut(|known| {
        if known.len() > 20_000 {
            known.clear();
        }
        *known.entry((font, text.into())).or_insert_with(|| measure(text, fonts(font), 10_000).0)
    })
}
fn initials(name: &str) -> String {
    name.split(' ').filter_map(|w| w.chars().next()).filter(|c| c.is_alphanumeric()).take(2).flat_map(char::to_uppercase).collect()
}
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

// --- the pages ---

impl PageView<'_> {
    pub fn fleet(&mut self, tab: Tab) {
        match tab {
            Tab::Members => self.members(),
            Tab::Groups => self.fleet_groups(),
            Tab::Layouts if self.ui.fleet.design.is_some() => self.designer(),
            Tab::Layouts => self.layouts(),
            Tab::History => self.history(),
            Tab::Logins => self.logins(),
        }
    }
    fn act(&mut self, r: Box4, look: Look, act: Do, off: bool) {
        self.put(r, look, Some(Act::Fleet(act)), off);
    }
    /// A button that ends at `right`, which moves to its left side.
    fn before(&mut self, right: &mut i32, y: i32, look: fn(String) -> Look, text: &str, act: Do, off: bool) {
        let w = width(text, NORMAL) + d(22);
        self.act((*right - w, y, w, d(LINE)), look(text.into()), act, off);
        *right -= w + d(8);
    }
    /// Text in a round box. Returns the right end.
    fn pill(&mut self, x: i32, y: i32, text: &str, strong: bool) -> i32 {
        let w = width(text, SMALL) + d(16);
        self.put((x, y, w, d(19)), Look::Pill(text.into(), strong), None, false);
        x + w
    }
    fn entry(&mut self, r: Box4, e: Entry, hint: &'static str) {
        let text = self.ui.fleet.text(&e);
        self.put(r, if text.is_empty() { Look::Hint(hint) } else { Look::Input(text) }, Some(Act::Edit(Slot::Fleet(e), Kind::Text)), false);
    }
    /// A card with a name field and a button.
    fn entry_card(&mut self, label: &str, help: &str, e: Entry, hint: &'static str, (button, act, off): (&str, Do, bool)) {
        let (mut right, top) = self.card(label, help, "", 200 + 8 + 130, false);
        self.act((right - d(130), top, d(130), d(LINE)), Look::Button(button.into()), act, off);
        right -= d(138);
        self.entry((right - d(200), top, d(200), d(LINE)), e, hint);
    }
    /// A pilot in a round box. Returns the width. `take`: with a cross that takes the pilot out of the layout.
    fn chip(&mut self, x: i32, y: i32, id: u64, room: i32, act: Option<Do>, take: bool) -> i32 {
        let name = self.ui.fleet.state.name(id);
        let cross = if take { d(16) } else { 0 };
        let w = chip_width(&name, take).min(room);
        self.put((x, y, w, d(23)), Look::Chip, act.map(Act::Fleet), false);
        self.put((x + d(2), y + d(2), d(19), d(19)), Look::Face(initials(&name)), None, false);
        self.put((x + d(26), y, w - d(33) - cross, d(23)), Look::Line(name), None, false);
        if take {
            self.act((x + w - d(21), y, d(18), d(23)), Look::Sign("\u{2715}"), Do::Take(id), false);
        }
        w
    }
    /// Chips next to each other in as many lines as needed, from `self.y` on.
    fn chips(&mut self, x: i32, w: i32, ids: &[u64], load: Option<bool>) {
        let (mut at, mut y) = (x, self.y);
        for id in ids {
            let need = chip_width(&self.ui.fleet.state.name(*id), load == Some(false)).min(w);
            if at > x && at + need > x + w {
                (at, y) = (x, y + d(27));
            }
            at += self.chip(at, y, *id, w, load.map(|list| Do::Carry(Load::Pilot(*id, list))), load == Some(false)) + d(5);
        }
        if !ids.is_empty() {
            self.y = y + d(27);
        }
    }
    /// Runs `f` in a part of the page and returns the end of it.
    fn column(&mut self, x: i32, w: i32, f: impl FnOnce(&mut Self)) -> i32 {
        let before = (self.x, self.y, self.w);
        (self.x, self.w) = (x, w);
        f(self);
        let end = self.y;
        (self.x, self.y, self.w) = before;
        end
    }
    /// A card around everything `f` puts below each other.
    fn frame(&mut self, look: Look, pad: i32, f: impl FnOnce(&mut Self)) {
        let first = self.items.len();
        let (x, y, w) = (self.x, self.y, self.w);
        self.put((x, y, w, 0), look, None, false);
        self.y += pad;
        self.y = self.column(x + pad, w - 2 * pad, f) + pad;
        self.items[first].r.3 = self.y - y;
    }
    /// A muted note, with a little space above it.
    fn hint(&mut self, text: &str) {
        self.y += d(4);
        self.note(text, Look::Muted);
    }

    // --- members ---

    fn members(&mut self) {
        let s = self.ui.fleet.state.clone();
        let ok = s.status == Status::Ok;
        // next to the title
        let (zone, mut right) = (std::mem::replace(&mut self.zone, Zone::Fixed), self.x + self.w);
        self.before(&mut right, d(17), Look::Button, if fleet::busy() { "Working\u{2026}" } else { "Refresh" }, Do::Refresh, s.data.logins.is_empty());
        let x = self.x + width(PAGES[self.ui.page].name, LARGE) + d(12);
        let mut parts = vec![];
        if let Some(boss) = s.boss.filter(|_| ok) {
            parts = vec![format!("Boss: {}", s.name(boss)), format!("{} in the fleet", s.members.len()), format!("{} outside", s.outside.len())];
        }
        if !s.data.logins.is_empty() {
            parts.push(format!("{} running", count(s.clients, "client")));
        }
        self.put((x, d(16), right - x, d(32)), Look::Muted(parts.join("  \u{B7}  ")), None, false);
        self.zone = zone;

        let all_ended = s.expired.len() == s.data.logins.len();
        let ended = s.expired.first().filter(|_| !matches!(s.status, Status::NoLogin | Status::Ok));
        if let Some(id) = ended {
            self.buttons(&format!("The login of {} has ended", s.name(*id)), "Log this character in again.", &[("Log in\u{2026}", 90, Act::Fleet(Do::Login), false)]);
        }
        match s.status {
            Status::NoLogin => {
                self.login_card();
                for rule in [
                    "1. Log in the character that leads your fleet. The other ones need no login.",
                    "2. Form a fleet in the game with it. The program finds it by itself.",
                    "3. Invite, kick and arrange from here or with shortcuts. Every invited pilot has to press Accept in the game.",
                    "A character with a CSPA charge cannot be invited from here. Set the charge to 0 on your alts.",
                    "The program talks only to the official servers of EVE. It never reads or changes the game client.",
                ] {
                    self.hint(rule);
                }
                return;
            }
            Status::Looking => self.message("Looking for your fleet\u{2026}", ""),
            Status::NoFleet if all_ended => {}
            Status::NoFleet => self.message("None of your logged-in characters is in a fleet", "Form a fleet in the game, then press Refresh. EVE reports a new one up to a minute late."),
            Status::NotBoss => self.message("Your logged-in character is in a fleet, but is not the boss", "Log in the boss on the page Characters and shortcuts, or become the boss in the game. EVE reports that up to a minute late."),
            Status::Offline => self.message("The EVE servers do not answer", "Press Refresh in a moment."),
            Status::Ok => {}
        }
        self.tiles(&s, ok);
        let (x, w, gap) = (self.x, self.w, d(11));
        if w >= d(TWO_COLUMNS) {
            let left = (w - gap) * 59 / 100;
            let a = self.column(x, left, |p| p.inside(&s));
            let b = self.column(x + left + gap, w - left - gap, |p| {
                p.outside(&s, ok);
                p.activity(&s);
            });
            self.y = a.max(b);
        } else {
            self.inside(&s);
            self.outside(&s, ok);
            self.activity(&s);
        }
    }
    fn message(&mut self, label: &str, help: &str) {
        self.card(label, help, "", 0, false);
    }
    fn login_card(&mut self) {
        let mut buttons = vec![("Log in\u{2026}", 90, Act::Fleet(Do::Login), false)];
        if self.ui.fleet.has_fleet_maker {
            buttons.insert(0, ("Take over from PochvenFleetMaker", 240, Act::Fleet(Do::TakeOver), false));
        }
        self.buttons("Log in a character", "The EVE website opens in your browser.", &buttons);
    }
    /// The four things the shortcuts do too.
    fn tiles(&mut self, s: &State, ok: bool) {
        let group = s.data.groups.get(&s.data.group);
        let (there, free) = (s.to_kick(), s.to_invite());
        let layout = &s.data.layout;
        let first = if s.data.groups.is_empty() { "Save a group first".into() } else { "Choose a group on the page Groups".into() };
        let tiles = [
            ("Kick group", group.map_or(first, |_| format!("{}: {there} in the fleet", s.data.group)), there == 0),
            ("Invite back", if s.back == 0 { "Nobody to invite".into() } else { count(s.back, "pilot") }, s.back == 0),
            ("Invite all", if free == 0 && s.waiting() > 0 { format!("{} waiting for Accept", s.waiting()) } else { format!("{} outside", count(free, "client")) }, free == 0),
            ("Arrange fleet", if layout.is_empty() { "Choose a layout on the page Layouts".into() } else { format!("Layout: {layout}") }, layout.is_empty()),
        ];
        let n = if self.w >= d(760) { 4 } else { 2 };
        let (gap, h) = (d(10), d(56));
        let w = (self.w - gap * (n - 1)) / n;
        for (i, (title, text, off)) in tiles.into_iter().enumerate() {
            let i = i as i32;
            let (x, y, off) = (self.x + i % n * (w + gap), self.y + i / n * (h + gap), off || !ok);
            self.act((x, y, w, h), Look::Tile, Do::Command(SHORTCUTS[i as usize].0), off);
            let key = readable(&Slot::path(&["g", "Fleet", SHORTCUTS[i as usize].1]).read(&self.ui.base)).replace(" + ", "+");
            let kw = if key.is_empty() { 0 } else { width(&key, SMALL) + d(16) };
            self.put((x + d(12), y + d(8), w - kw - d(28), d(20)), Look::Heading(title.into()), None, off);
            self.put((x + d(12), y + d(30), w - d(24), d(18)), Look::Small(text), None, off);
            if kw > 0 {
                self.pill(x + w - kw - d(11), y + d(9), &key, false);
            }
        }
        self.y += (4 / n) * (h + gap) + d(1);
    }
    /// Heading of a card with a number.
    fn card_title(&mut self, text: &str, n: Option<usize>) -> i32 {
        let w = width(text, BOLD);
        self.put((self.x, self.y, w, d(22)), Look::Heading(text.into()), None, false);
        n.map_or(self.x + w, |n| self.pill(self.x + w + d(9), self.y + d(2), &n.to_string(), false))
    }
    fn inside(&mut self, s: &State) {
        self.frame(Look::Card, d(12), |p| {
            let title = p.card_title("In the fleet", Some(s.members.len()));
            // the groups, next to the title when there is room
            let mut choices: Vec<(String, Do)> = s.data.groups.keys().map(|g| (g.clone(), Do::MarkGroup(g.clone()))).collect();
            choices.push(("All".into(), Do::MarkAll));
            let label = width("Select:", SMALL) + d(8);
            let all = label + choices.iter().map(|c| width(&c.0, NORMAL) + d(28)).sum::<i32>() - d(6);
            let start = if title + d(12) + all <= p.x + p.w {
                p.x + p.w - all
            } else {
                p.y += d(28);
                p.x
            };
            p.put((start, p.y + d(3), label, d(18)), Look::Small("Select:".into()), None, false);
            let mut x = start + label;
            for (name, act) in choices {
                let w = (width(&name, NORMAL) + d(22)).min(p.w);
                if x + w > p.x + p.w {
                    (x, p.y) = (p.x, p.y + d(27));
                }
                p.act((x, p.y - d(1), w, d(24)), Look::Button(name), act, s.members.is_empty());
                x += w + d(6);
            }
            p.y += d(30);
            let marked = p.ui.fleet.marked(true).len();
            if marked > 0 {
                p.put((p.x, p.y, d(120), d(LINE)), Look::Heading(format!("{marked} selected")), None, false);
                let (mut right, y) = (p.x + p.w, p.y);
                p.before(&mut right, y, Look::Button, "Clear", Do::Unmark, false);
                p.before(&mut right, y, Look::Button, "Save as group\u{2026}", Do::NewGroup, false);
                p.before(&mut right, y, Look::Danger, "Kick", Do::KickMarked, false);
                p.y += d(LINE + 7);
            } else if s.members.len() > 1 {
                p.hint("Click pilots to select them, then kick them or save them as a group.");
            } else if s.members.is_empty() {
                p.hint("The members of your fleet are shown here.");
            }
            let mut list = sorted(s, s.members.iter().map(|m| m.id));
            list.sort_by_key(|m| Some(m.0) != s.boss);
            for (id, name) in list {
                if let Some(m) = s.members.iter().find(|m| m.id == id) {
                    p.member(s, m, name);
                }
            }
        });
        self.y += d(11);
    }
    /// Check box, face and name of a row. Returns where the free part begins.
    fn row(&mut self, id: u64, name: String, check: bool, room: i32) -> i32 {
        let marked = self.ui.fleet.marked.contains(&id) && check;
        if check {
            self.act((self.x, self.y, self.w, d(ROW)), Look::Pick(marked), Do::Mark(id), false);
            self.put((self.x + d(8), self.y + d(9), d(15), d(15)), Look::Check(marked), None, false);
        }
        self.put((self.x + d(32), self.y + d(5), d(23), d(23)), Look::Face(initials(&name)), None, false);
        let w = (width(&name, BOLD) + d(1)).min(room - d(64));
        self.put((self.x + d(64), self.y, w, d(ROW)), Look::Heading(name), None, false);
        self.x + d(64) + w + d(9)
    }
    fn member(&mut self, s: &State, m: &Member, name: String) {
        let boss = Some(m.id) == s.boss;
        let mut right = self.x + self.w - d(8);
        let y = self.y;
        let button = width("Kick", NORMAL) + d(30);
        let mut x = self.row(m.id, name, !boss, self.w - button);
        if boss {
            x = self.pill(x, y + d(7), "Boss", true) + d(7);
        } else {
            self.before(&mut right, y + d(3), Look::Button, "Kick", Do::Kick(m.id), false);
        }
        let role = m.role.name();
        if !role.is_empty() && x + width(role, SMALL) + d(16) < right {
            x = self.pill(x, y + d(7), role, false) + d(7);
        }
        if right - x > d(50) {
            self.put((x, y, right - x, d(ROW)), Look::Side(format!("{} \u{B7} {}", s.name(m.ship), s.name(m.system))), None, false);
        }
        self.y += d(ROW);
    }
    fn outside(&mut self, s: &State, ok: bool) {
        self.frame(Look::Card, d(12), |p| {
            p.card_title("Running, not in the fleet", Some(s.outside.len()));
            let marked = p.ui.fleet.marked(false).into_iter().filter(|id| !s.outside.contains(&(*id, true))).count();
            let mut right = p.x + p.w;
            if marked > 0 {
                p.before(&mut right, p.y - d(3), Look::Button, &format!("Invite {marked}"), Do::InviteMarked, !ok);
            }
            p.y += d(28);
            for (id, name) in sorted(s, s.outside.iter().map(|o| o.0)) {
                let waits = s.outside.contains(&(id, true));
                let (mut right, y) = (p.x + p.w - d(8), p.y);
                let end = if waits { "Waiting for Accept" } else { "Invite" };
                let w = if waits { width(end, SMALL) + d(16) } else { width(end, NORMAL) + d(22) };
                p.row(id, name, true, p.w - w - d(16));
                if waits {
                    p.pill(right - w, y + d(7), end, false);
                } else {
                    p.before(&mut right, y + d(3), Look::Button, end, Do::Invite(id), !ok);
                }
                p.y += d(ROW);
            }
            if s.outside.is_empty() {
                p.hint(if ok { "Every running client is in the fleet." } else { "Running clients that are not in the fleet are listed here." });
            }
            p.y += d(6);
            let (mut right, y) = (p.x + p.w, p.y);
            p.before(&mut right, y, Look::Button, "Invite", Do::InviteName, !ok);
            p.entry((p.x, y, right - p.x, d(LINE)), Entry::Invite, "Invite by name");
            p.y += d(LINE);
        });
        self.y += d(11);
    }
    fn activity(&mut self, s: &State) {
        self.frame(Look::Card, d(12), |p| {
            p.card_title(LOG, None);
            p.y += d(26);
            for e in s.log.iter().take(30) {
                let time = net::local_time(e.time).split_off(11);
                let w = width("00:00", SMALL) + d(10);
                let h = measure(&e.text, fonts(SMALL), p.w - w).1;
                p.put((p.x, p.y, w, h), Look::Muted(time), None, false);
                p.put((p.x + w, p.y, p.w - w, h), if e.bad { Look::Warn(e.text.clone()) } else { Look::Note(e.text.clone()) }, None, false);
                p.y += h + d(5);
            }
            if s.log.is_empty() {
                p.hint("Nothing yet.");
            }
        });
    }

    // --- groups, layouts, history, logins ---

    fn fleet_groups(&mut self) {
        let s = self.ui.fleet.state.clone();
        let ok = s.status == Status::Ok;
        let n = self.ui.fleet.marked(true).len() + self.ui.fleet.marked(false).len();
        self.entry_card("New group", "Select pilots on the page Members, then save them here.", Entry::Group, "Name of the group", (&format!("Save {}", count(n, "pilot")), Do::SaveGroup, n == 0));
        for (g, ids) in &s.data.groups {
            self.frame(Look::Card, d(12), |p| {
                let (mut right, y) = (p.x + p.w, p.y);
                p.act((right - d(LINE), y, d(LINE), d(LINE)), Look::Button("\u{2715}".into()), Do::DeleteGroup(g.clone()), false);
                right -= d(LINE + 8);
                p.before(&mut right, y, Look::Button, "Invite", Do::InviteGroup(g.clone()), !ok);
                p.before(&mut right, y, Look::Danger, "Kick", Do::KickGroup(g.clone()), !ok);
                if s.data.group == *g {
                    let w = width("Used by the shortcuts", SMALL) + d(16);
                    p.pill(right - w, y + d(4), "Used by the shortcuts", true);
                    right -= w + d(8);
                } else {
                    p.before(&mut right, y, Look::Button, "Use for the shortcuts", Do::UseGroup(g.clone()), false);
                }
                let number = width(&ids.len().to_string(), SMALL) + d(16);
                let w = (right - p.x - number - d(8)).min(d(200));
                p.entry((p.x, y, w, d(LINE)), Entry::GroupName(g.clone()), "");
                p.pill(p.x + w + d(8), y + d(4), &ids.len().to_string(), false);
                p.y += d(LINE + 9);
                let ids: Vec<u64> = sorted(&s, ids.iter().copied()).into_iter().map(|i| i.0).collect();
                p.chips(p.x, p.w, &ids, None);
                p.y -= d(4);
            });
            self.y += d(8);
        }
        if s.data.groups.is_empty() {
            self.hint("No groups yet.");
        }
    }
    fn layouts(&mut self) {
        let s = self.ui.fleet.state.clone();
        let ok = s.status == Status::Ok;
        self.buttons("New layout", "Drag pilots into wings and squads, also before the fleet exists.", &[("Design\u{2026}", 130, Act::Fleet(Do::Design(String::new())), false)]);
        self.entry_card("Save the fleet as it is", "Arrange it once in the game and use it again later.", Entry::Layout, "Name of the layout", ("Save the fleet", Do::SaveFleet, !ok));
        for (name, l) in &s.data.layouts {
            let used = s.data.layout == *name;
            self.frame(Look::Card, d(12), |p| {
                let info = format!("{}  \u{B7}  {}  \u{B7}  {}", count(l.pilots.len(), "pilot"), count(l.squads.len(), "wing"), count(l.squads.iter().sum(), "squad"));
                let info_w = width(&info, SMALL) + d(4);
                let w = width(name, BOLD).min(p.w - info_w - d(150));
                p.put((p.x, p.y, w, d(22)), Look::Heading(name.clone()), None, false);
                p.put((p.x + w + d(12), p.y, info_w, d(22)), Look::Small(info), None, false);
                if used {
                    let w = width("Used for invites", SMALL) + d(16);
                    p.pill(p.x + p.w - w, p.y + d(1), "Used for invites", true);
                }
                p.y += d(28);
                let ids: Vec<u64> = l.pilots.iter().map(|p| p.id).take(40).collect();
                p.chips(p.x, p.w, &ids, None);
                p.y += d(6);
                let mut x = p.x;
                for (text, act, off) in [
                    ("Invite and arrange", Do::Arrange(name.clone()), !ok),
                    ("Edit", Do::Design(name.clone()), false),
                    (if used { "Stop using it for invites" } else { "Use for every invite" }, Do::UseLayout(if used { String::new() } else { name.clone() }), false),
                    ("Delete", Do::DeleteLayout(name.clone()), false),
                ] {
                    let w = width(text, NORMAL) + d(22);
                    p.act((x, p.y, w, d(LINE)), Look::Button(text.into()), act, off);
                    x += w + d(8);
                }
                p.y += d(LINE);
            });
            self.y += d(8);
        }
        if s.data.layouts.is_empty() {
            self.hint("No layouts yet.");
        }
    }
    fn history(&mut self) {
        let s = self.ui.fleet.state.clone();
        let (mut right, y) = (self.x + self.w, self.y);
        self.before(&mut right, y, Look::Button, "Clear the history", Do::ClearHistory, s.data.history.is_empty());
        self.entry((self.x, y, (right - self.x).min(d(260)), d(LINE)), Entry::History, "Search pilots");
        self.y += d(LINE + 10);
        let wanted = self.ui.fleet.text(&Entry::History).to_lowercase();
        let mut list: Vec<_> = s.data.history.iter().filter(|h| h.1.name.to_lowercase().contains(&wanted)).collect();
        list.sort_by_key(|h| (!s.inside(*h.0), std::cmp::Reverse(h.1.last)));
        for (id, h) in &list {
            let (mut right, y) = (self.x + self.w - d(8), self.y);
            self.put((self.x, y, self.w, d(ROW)), Look::Row(false), None, false);
            self.put((self.x + d(8), y + d(5), d(23), d(23)), Look::Face(initials(&h.name)), None, false);
            if s.inside(**id) {
                let w = width("In the fleet", SMALL) + d(16);
                self.pill(right - w, y + d(7), "In the fleet", false);
                right -= w + d(8);
            } else if s.outside.contains(&(**id, true)) {
                let w = width("Waiting for Accept", SMALL) + d(16);
                self.pill(right - w, y + d(7), "Waiting for Accept", false);
                right -= w + d(8);
            } else {
                self.before(&mut right, y + d(3), Look::Button, "Invite", Do::Invite(**id), s.status != Status::Ok);
            }
            let last = if s.inside(**id) { String::new() } else { format!("  \u{B7}  last seen {}", net::local_time(h.last)) };
            let info = format!("{} in a fleet{last}", count(h.times as usize, "time"));
            let w = width(&info, SMALL) + d(4);
            self.put((right - w, y, w, d(ROW)), Look::Side(info), None, false);
            self.put((self.x + d(40), y, right - w - self.x - d(48), d(ROW)), Look::Heading(h.name.clone()), None, false);
            self.y += d(ROW);
        }
        if list.is_empty() {
            self.hint(if s.data.history.is_empty() { "No history yet." } else { "Nobody found." });
        }
    }
    fn logins(&mut self) {
        let s = self.ui.fleet.state.clone();
        for (id, l) in &s.data.logins {
            let help = if s.boss == Some(*id) { "The boss of the fleet now." } else { "" };
            let warn = if s.expired.contains(id) { "The login has ended. Log this character in again." } else { "" };
            let (right, top) = self.card(&l.name, help, warn, 80, false);
            self.act((right - d(80), top, d(80), d(LINE)), Look::Button("Remove".into()), Do::Forget(*id), false);
        }
        if s.data.logins.is_empty() {
            self.login_card();
        } else {
            self.buttons("Log in another character", "", &[("Log in\u{2026}", 90, Act::Fleet(Do::Login), false)]);
            if self.ui.fleet.has_fleet_maker {
                self.buttons("Take over from PochvenFleetMaker", "Logins, groups, layouts and settings. What is here already stays.", &[("Take over", 90, Act::Fleet(Do::TakeOver), false)]);
            }
        }
        self.heading("Shortcuts and invites");
        self.note("The shortcuts work everywhere as soon as a character is logged in. Changes below count after Apply.", Look::Muted);
        self.fields(&PAGES[self.ui.page]);
    }

    // --- designer ---

    fn designer(&mut self) {
        let Some(design) = &self.ui.fleet.design else { return };
        let s = self.ui.fleet.state.clone();
        let placed = design.placed();
        // next to the title
        let (x, w) = (self.x, self.w);
        self.zone = Zone::Fixed;
        let mut right = x + w;
        self.before(&mut right, d(17), Look::Main, "Save", Do::Save, false);
        self.before(&mut right, d(17), Look::Button, "Cancel", Do::Cancel, false);
        self.before(&mut right, d(17), Look::Button, "+ Wing", Do::AddWing, design.wings.len() >= MAX_WINGS);
        let title = x + width("Layout", LARGE) + d(12);
        let name_w = (right - title - d(108)).clamp(d(90), d(180));
        self.entry((title, d(17), name_w, d(LINE)), Entry::Design, "Name of the layout");
        self.put((title + name_w + d(9), d(17), right - title - name_w - d(9), d(LINE)), Look::Muted(format!("{} of {MAX_PILOTS} pilots", placed.len())), None, false);
        self.pool(&s, &placed);
        // wings
        self.zone = Zone::Page;
        self.w = w - d(POOL + 11);
        self.note("Drag pilots into seats and squads. Or click a squad and then the pilots. A folder can be dropped on a squad too.", Look::Muted);
        self.seat("Fleet commander", design.boss, Place::Fleet);
        self.y += d(6);
        let gap = d(10);
        let n = ((self.w + gap) / d(205)).max(1);
        let each = (self.w - gap * (n - 1)) / n;
        for (line, wings) in design.wings.chunks(n as usize).enumerate() {
            let mut end = self.y;
            for (i, wing) in wings.iter().enumerate() {
                let place = line * n as usize + i;
                end = end.max(self.column(x + i as i32 * (each + gap), each, |p| p.wing(design, wing, place)));
            }
            self.y = end + gap;
        }
    }
    /// Name of a seat and who sits there.
    fn seat(&mut self, label: &str, id: Option<u64>, place: Place) {
        self.put((self.x - d(5), self.y, self.w + d(10), d(25)), Look::Spot, Some(Act::Fleet(Do::Spot(place))), false);
        let w = width(label, SMALL) + d(9);
        self.put((self.x, self.y, w, d(25)), Look::Small(label.into()), None, false);
        match id {
            Some(id) => _ = self.chip(self.x + w, self.y + d(1), id, self.w - w, Some(Do::Carry(Load::Pilot(id, false))), true),
            None => _ = self.pill(self.x + w, self.y + d(3), "drop a pilot", false),
        }
        self.y += d(28);
    }
    fn wing(&mut self, design: &Design, wing: &Wing, w: usize) {
        self.frame(Look::Card, d(10), |p| {
            p.card_title(&format!("Wing {}", w + 1), None);
            if design.wings.len() > 1 {
                p.act((p.x + p.w - d(20), p.y, d(22), d(22)), Look::Sign("\u{2715}"), Do::RemoveWing(w), false);
            }
            p.y += d(24);
            p.seat("Commander", wing.boss, Place::Wing(w));
            for (s, squad) in wing.squads.iter().enumerate() {
                let target = design.target == (w, s);
                let first = p.items.len();
                p.frame(Look::Frame(target), d(8), |p| {
                    let n = squad.members.len() + squad.boss.is_some() as usize;
                    let end = p.card_title(&format!("Squad {}", s + 1), Some(n));
                    if target && end + d(80) < p.x + p.w {
                        p.pill(end + d(7), p.y + d(2), "Target", true);
                    }
                    if wing.squads.len() > 1 {
                        p.act((p.x + p.w - d(20), p.y, d(22), d(22)), Look::Sign("\u{2715}"), Do::RemoveSquad(w, s), false);
                    }
                    p.y += d(24);
                    p.seat("Commander", squad.boss, Place::Squad(w, s));
                    p.chips(p.x, p.w, &squad.members, Some(false));
                    if squad.members.is_empty() {
                        p.pill(p.x, p.y + d(2), "drop pilots or a folder", false);
                        p.y += d(25);
                    }
                });
                // the whole box takes pilots
                p.items[first].act = Some(Act::Fleet(Do::Spot(Place::Members(w, s))));
                p.y += d(8);
            }
            p.act((p.x, p.y, p.w, d(LINE)), Look::Button("+ Squad".into()), Do::AddSquad(w), wing.squads.len() >= MAX_SQUADS);
            p.y += d(LINE);
        });
    }
    /// Everybody without a seat, in the folders.
    fn pool(&mut self, s: &State, placed: &BTreeSet<u64>) {
        self.zone = Zone::Pool;
        let area = self.ui.area(Zone::Pool);
        self.act(area, Look::Card, Do::Spot(Place::List), false);
        let wanted = self.ui.fleet.text(&Entry::Pilots).to_lowercase();
        let list: Vec<u64> = sorted(s, s.known().difference(placed).copied()).into_iter().filter(|p| p.1.to_lowercase().contains(&wanted)).map(|p| p.0).collect();
        let top = area.1 - self.ui.fleet.pool.0;
        let before = self.y;
        self.y = top + d(12);
        let end = self.column(area.0 + d(12), area.2 - d(24), |p| {
            p.card_title("Pilots", Some(list.len()));
            p.y += d(29);
            p.entry((p.x, p.y, p.w, d(LINE)), Entry::Pilots, "Search");
            for (e, hint, act) in [(Entry::Find, "Add by name", Do::Find), (Entry::Folder, "New folder", Do::NewFolder)] {
                p.y += d(LINE + 6);
                p.entry((p.x, p.y, p.w - d(LINE + 6), d(LINE)), e, hint);
                p.act((p.x + p.w - d(LINE), p.y, d(LINE), d(LINE)), Look::Button("+".into()), act, false);
            }
            p.y += d(LINE + 9);
            let mut rest = list.clone();
            for (name, ids) in &s.data.folders {
                let mine: Vec<u64> = list.iter().copied().filter(|id| ids.contains(id)).collect();
                rest.retain(|id| !ids.contains(id));
                p.folder(name, &mine, !s.data.shut.contains(name) || !wanted.is_empty() && !mine.is_empty());
            }
            p.folder("", &rest, true);
        });
        self.y = before;
        self.pool = end + d(4) - top;
    }
    fn folder(&mut self, name: &str, ids: &[u64], open: bool) {
        let first = self.items.len();
        let (y, own) = (self.y, !name.is_empty());
        self.put((self.x - d(6), y, self.w + d(12), 0), Look::Spot, Some(Act::Fleet(Do::Spot(Place::Folder(name.into())))), false);
        if self.ui.fleet.renaming.as_deref() == Some(name) {
            self.entry((self.x, y, self.w, d(LINE)), Entry::FolderName(name.into()), "");
        } else {
            let number = width(&ids.len().to_string(), SMALL) + d(16);
            let room = self.w - number - d(15 + 9) - if own { d(42) } else { 0 };
            let title = if own { name } else { "No folder" };
            let w = width(title, BOLD).min(room);
            if own {
                self.act((self.x, y, self.w - d(42), d(25)), Look::Spot, Do::Carry(Load::Folder(name.into())), false);
                self.put((self.x, y, d(12), d(25)), Look::Caret(open), None, false);
                self.act((self.x + self.w - d(40), y, d(20), d(25)), Look::Sign("\u{270E}"), Do::EditFolder(name.into()), false);
                self.act((self.x + self.w - d(18), y, d(20), d(25)), Look::Sign("+"), Do::AddFolder(name.into()), ids.is_empty());
            }
            self.put((self.x + d(15), y + d(1), w, d(22)), Look::Heading(title.into()), None, false);
            self.pill(self.x + d(15) + w + d(8), y + d(3), &ids.len().to_string(), false);
        }
        self.y += d(28);
        if open {
            self.chips(self.x, self.w, ids, Some(true));
        }
        self.y += d(3);
        self.items[first].r.3 = self.y - y;
    }
}
/// Title of the list of messages.
pub const LOG: &str = "What happened";
/// The page Members is this wide or wider when it has two columns.
const TWO_COLUMNS: i32 = 760;
fn chip_width(name: &str, take: bool) -> i32 {
    width(name, NORMAL) + d(if take { 35 + 16 } else { 35 })
}

// --- actions ---

fn sure(text: &str) -> bool {
    question(text, MB_OKCANCEL) == IDOK
}
fn tell(text: String) {
    ui(|u| u.note = text);
    update();
}
/// The user goes on to something else. False = stays, because of a layout that is not saved.
pub fn leave() -> bool {
    if ui(|u| u.fleet.design.as_ref().is_some_and(Design::changed)) == Some(true) && !sure("Leave without saving the layout?") {
        return false;
    }
    ui(|u| u.fleet.design = None);
    true
}
/// The text of an input field has been changed. False = it cannot be used.
pub fn typed(e: &Entry, text: &str) -> bool {
    let name = clean_name(text);
    let taken = |old: &str, list: Option<bool>| list == Some(true) && name.as_deref() != Some(old);
    match e {
        Entry::GroupName(old) => {
            let Some(new) = name.clone() else { return true };
            if taken(old, ui(|u| u.fleet.state.data.groups.contains_key(&new))) {
                tell(format!("There is a group with the name {new} already."));
                return false;
            }
            if new != *old {
                // what was clicked is still for this group
                ui(|u| {
                    for act in [&mut u.focus, &mut u.next].into_iter().flatten() {
                        if let Act::Fleet(Do::KickGroup(g) | Do::InviteGroup(g) | Do::UseGroup(g) | Do::DeleteGroup(g)) | Act::Edit(Slot::Fleet(Entry::GroupName(g)), _) = act
                            && g == old
                        {
                            g.clone_from(&new);
                        }
                    }
                });
                let old = old.clone();
                change(move |d| d.rename_group(&old, &new));
            }
        }
        Entry::FolderName(old) => {
            ui(|u| u.fleet.renaming = None);
            let Some(new) = name.clone() else { return true };
            if taken(old, ui(|u| u.fleet.state.data.folders.contains_key(&new))) {
                tell(format!("There is a folder with the name {new} already."));
                return false;
            }
            if new != *old {
                let old = old.clone();
                change(move |d| d.set_folder(&old, &new));
            }
        }
        Entry::Design => _ = ui(|u| u.fleet.design.as_mut().map(|d| d.name = name.unwrap_or_default())),
        Entry::History => _ = ui(|u| (u.scroll, _) = (0, u.fleet.set(e.clone(), text.trim()))),
        _ => _ = ui(|u| u.fleet.set(e.clone(), text.trim())),
    }
    true
}
/// Enter was pressed in an input field.
pub fn entered(e: &Entry) {
    let act = match e {
        Entry::Invite => Do::InviteName,
        Entry::Group => Do::SaveGroup,
        Entry::Layout => Do::SaveFleet,
        Entry::Find => Do::Find,
        Entry::Folder => Do::NewFolder,
        _ => return,
    };
    // only when its button could be clicked too
    if let Some(Some((r, _))) = ui(|u| u.rect_of(&Act::Fleet(act.clone()))) {
        run(Act::Fleet(act), r);
    }
}
/// The typed text, and empties the field.
fn take_text(e: Entry) -> Option<String> {
    ui(|u| {
        let text = u.fleet.text(&e);
        u.fleet.set(e, "");
        Some(text).filter(|t| !t.is_empty())
    })
    .flatten()
}
/// A name for something new. Asks before it replaces something with the same name.
fn new_name(e: Entry, exists: impl Fn(&State, &str) -> bool) -> Option<String> {
    let Some(name) = ui(|u| clean_name(&u.fleet.text(&e))).flatten() else {
        start_edit(Slot::Fleet(e), Kind::Text);
        return None;
    };
    if ui(|u| exists(&u.fleet.state, &name)) == Some(true) && !sure(&format!("{name} exists already. Replace it?")) {
        return None;
    }
    ui(|u| u.fleet.set(e, ""));
    Some(name)
}
fn design(f: impl FnOnce(&mut Design)) {
    ui(|u| u.fleet.design.as_mut().map(f));
}
/// Puts the pilots of a folder who have no seat yet into a squad. While searching: only the ones who are shown.
fn add_folder(name: &str, to: Option<(usize, usize)>) {
    let note = ui(|u| {
        let (state, wanted) = (u.fleet.state.clone(), u.fleet.text(&Entry::Pilots).to_lowercase());
        let ids = state.data.folders.get(name)?.iter().copied().filter(|id| state.name(*id).to_lowercase().contains(&wanted));
        let design = u.fleet.design.as_mut()?;
        let (w, s) = to.unwrap_or(design.target);
        let placed = design.placed();
        let free = ids.filter(|id| !placed.contains(id));
        let added = free.take_while(|id| design.put(*id, &Place::Members(w, s))).count();
        Some(format!("{name}: {} added.", count(added, "pilot")))
    });
    tell(note.flatten().unwrap_or_default());
}
/// A place that the keyboard leaves out: a click does nothing there, or the same as in the box around it.
pub fn only_for_drops(act: &Act) -> bool {
    matches!(act, Act::Fleet(Do::Spot(p)) if !matches!(p, Place::Members(..)))
}
/// Something was carried to a place.
pub fn drop_at(load: Load, to: Place) {
    match (load, to) {
        (Load::Pilot(id, _), Place::Folder(f)) => {
            design(|d| d.take(id));
            change(move |d| d.move_to_folder(id, &f));
        }
        (Load::Pilot(id, _), to) => {
            if ui(|u| u.fleet.design.as_mut().map(|d| d.put(id, &to))).flatten() == Some(false) {
                tell(format!("The fleet is full. The game allows {MAX_PILOTS} pilots."));
            }
        }
        (Load::Folder(f), Place::Members(w, s) | Place::Squad(w, s)) => add_folder(&f, Some((w, s))),
        (Load::Folder(f), Place::Wing(w)) => add_folder(&f, Some((w, 0))),
        (Load::Folder(f), Place::Fleet) => add_folder(&f, None),
        (Load::Folder(_), Place::Folder(_) | Place::List) => {}
    }
    update();
}
/// Where something would land.
pub fn spot(u: &Ui, load: &Load, p: (i32, i32)) -> Option<Place> {
    let spot = u.items.iter().rev().filter(|i| inside(i.r, p) && inside(u.area(i.zone), p)).find_map(|i| match &i.act {
        Some(Act::Fleet(Do::Spot(place))) => Some(place.clone()),
        _ => None,
    })?;
    (matches!(load, Load::Pilot(..)) || !matches!(spot, Place::Folder(_) | Place::List)).then_some(spot)
}
/// What stands next to the mouse while something is carried.
pub fn load_name(u: &Ui, load: &Load) -> String {
    match load {
        Load::Pilot(id, _) => u.fleet.state.name(*id),
        Load::Folder(f) => f.clone(),
    }
}

/// Changes the saved lists. The window shows it at once, because the thread of the fleet can be busy.
fn change(f: impl Fn(&mut Data) + Send + Sync + 'static) {
    fleet::change(f);
    ui(|u| u.fleet.update(fleet::state()));
}
pub fn run_fleet(act: Do, r: Box4) {
    let Some(state) = ui(|u| u.fleet.state.clone()) else { return };
    match act {
        Do::Refresh => fleet::run(true, |d| d.refresh()),
        Do::Login => fleet::run(true, |d| d.login()),
        Do::Forget(id) => {
            if sure(&format!("Remove the login of {}? You can log in again later.", state.name(id))) {
                fleet::run(true, move |d| d.forget_login(id));
            }
        }
        Do::TakeOver => take_over(),
        Do::Command(c) => fleet::run(true, move |d| d.command(c)),
        Do::Mark(id) => _ = ui(|u| if !u.fleet.marked.remove(&id) { u.fleet.marked.insert(id); }),
        Do::MarkGroup(g) => _ = ui(|u| u.fleet.marked.extend(state.data.groups.get(&g).into_iter().flatten().filter(|id| state.listed(**id)))),
        Do::MarkAll => _ = ui(|u| u.fleet.marked.extend(state.members.iter().map(|m| m.id))),
        Do::Unmark => _ = ui(|u| u.fleet.marked.clear()),
        Do::Kick(id) => fleet::run(true, move |d| d.kick(&[id])),
        Do::Invite(id) => fleet::run(true, move |d| d.invite_group(&[id])),
        Do::KickMarked | Do::InviteMarked => {
            let kick = act == Do::KickMarked;
            let ids = ui(|u| {
                let ids = u.fleet.marked(kick);
                // the marks of kicked pilots go when they have left
                u.fleet.marked.retain(|id| kick || !ids.contains(id));
                ids
            }).unwrap_or_default();
            fleet::run(true, move |d| if kick { d.kick(&ids) } else { d.invite_group(&ids) });
        }
        Do::InviteName => {
            let Some(name) = take_text(Entry::Invite) else { return start_edit(Slot::Fleet(Entry::Invite), Kind::Text) };
            fleet::run(true, move |d| d.invite_name(&name));
        }
        Do::NewGroup => {
            let page = PAGES.iter().position(|p| matches!(p.more, More::Fleet(Tab::Groups))).unwrap_or(0);
            ui(|u| (u.page, u.scroll) = (page, 0));
            update();
            return start_edit(Slot::Fleet(Entry::Group), Kind::Text);
        }
        Do::SaveGroup => {
            if let Some(name) = new_name(Entry::Group, |s, n| s.data.groups.contains_key(n)) {
                let ids = ui(|u| {
                    let ids = [u.fleet.marked(true), u.fleet.marked(false)].concat();
                    u.fleet.marked.clear();
                    ids
                }).unwrap_or_default();
                let first = state.data.group.is_empty();
                if !ids.is_empty() {
                    change(move |d| {
                        d.set_group(&name, ids.clone());
                        if first {
                            d.use_group(&name);
                        }
                    });
                }
            }
        }
        Do::KickGroup(g) | Do::InviteGroup(g) if !state.data.groups.contains_key(&g) => {}
        Do::KickGroup(g) => {
            let ids = state.data.groups[&g].clone();
            fleet::run(true, move |d| d.kick_group(&ids));
        }
        Do::InviteGroup(g) => {
            let ids = state.data.groups[&g].clone();
            fleet::run(true, move |d| d.invite_group(&ids));
        }
        Do::UseGroup(g) => change(move |d| d.use_group(&g)),
        Do::DeleteGroup(g) => {
            if sure(&format!("Delete the group {g}?")) {
                change(move |d| d.set_group(&g, vec![]));
            }
        }
        Do::SaveFleet => {
            if let Some(name) = new_name(Entry::Layout, |s, n| s.data.layouts.contains_key(n)) {
                fleet::run(true, move |d| d.save_layout(&name));
            }
        }
        Do::Design(name) => _ = ui(|u| {
            u.fleet.design = Some(Design::new(&name, state.data.layouts.get(&name)));
            (u.scroll, u.fleet.pool.0, u.fleet.renaming) = (0, 0, None);
        }),
        Do::Arrange(name) => fleet::run(true, move |d| d.arrange(&name)),
        Do::UseLayout(name) => change(move |d| d.use_layout(&name)),
        Do::DeleteLayout(name) => {
            if sure(&format!("Delete the layout {name}?")) {
                change(move |d| d.delete_layout(&name));
            }
        }
        Do::ClearHistory => {
            if sure("Clear the whole history?") {
                // somebody can have joined while the question was open
                let here = ui(|u| u.fleet.state.members.iter().map(|m| m.id).collect::<Vec<_>>()).unwrap_or_default();
                change(move |d| d.clear_history(&here));
            }
        }
        Do::AddWing => design(|d| if d.wings.len() < MAX_WINGS { d.wings.push(Wing::new(1)) }),
        Do::RemoveWing(w) => design(|d| d.remove(w, None)),
        Do::AddSquad(w) => design(|d| if let Some(w) = d.wings.get_mut(w).filter(|w| w.squads.len() < MAX_SQUADS) { w.squads.push(Squad::default()) }),
        Do::RemoveSquad(w, s) => design(|d| d.remove(w, Some(s))),
        Do::Take(id) => design(|d| d.take(id)),
        Do::Spot(Place::Members(w, s) | Place::Squad(w, s)) => design(|d| d.target = (w, s)),
        Do::Spot(_) | Do::Carry(Load::Pilot(_, false)) => {}
        Do::Carry(Load::Pilot(id, true)) => {
            let target = ui(|u| u.fleet.design.as_ref().map(|d| d.target)).flatten().unwrap_or_default();
            return drop_at(Load::Pilot(id, true), Place::Members(target.0, target.1));
        }
        // a search shows every folder that has a match
        Do::Carry(Load::Folder(_)) if ui(|u| u.fleet.text(&Entry::Pilots).is_empty()) != Some(true) => {}
        Do::Carry(Load::Folder(f)) => change(move |d| d.toggle_folder(&f)),
        Do::AddFolder(f) => return add_folder(&f, None),
        Do::NewFolder => {
            let name = ui(|u| clean_name(&u.fleet.text(&Entry::Folder))).flatten();
            match name {
                Some(n) if state.data.folders.contains_key(&n) => return tell(format!("There is a folder with the name {n} already.")),
                Some(n) => {
                    take_text(Entry::Folder);
                    change(move |d| d.set_folder("", &n));
                }
                None => return start_edit(Slot::Fleet(Entry::Folder), Kind::Text),
            }
        }
        Do::EditFolder(f) => match popup(r, &["Rename".into(), "Delete the folder".into()], None) {
            Some(0) => {
                ui(|u| u.fleet.renaming = Some(f.clone()));
                update();
                return start_edit(Slot::Fleet(Entry::FolderName(f)), Kind::Text);
            }
            Some(_) if sure(&format!("Delete the folder {f}? Its pilots stay in the list.")) => change(move |d| d.set_folder(&f, "")),
            _ => {}
        },
        Do::Find => match take_text(Entry::Find) {
            Some(name) => fleet::run(true, move |d| d.add_name(&name)),
            None => return start_edit(Slot::Fleet(Entry::Find), Kind::Text),
        },
        Do::Cancel => _ = leave(),
        Do::Save => save_design(&state),
    }
    update();
}
fn save_design(state: &State) {
    let Some(d) = ui(|u| u.fleet.design.clone()).flatten() else { return };
    if d.name.is_empty() {
        return start_edit(Slot::Fleet(Entry::Design), Kind::Text);
    }
    if d.name != d.old && state.data.layouts.contains_key(&d.name) && !sure(&format!("{} exists already. Replace it?", d.name)) {
        return;
    }
    ui(|u| u.fleet.design = None);
    let name = d.name.clone();
    change(move |f| f.set_layout(&d.old, &d.name, d.layout()));
    fleet::run(false, move |f| f.layout_saved(&name));
}
/// Logins, groups, layouts and the settings of PochvenFleetMaker.
fn take_over() {
    let Some(v) = fleet::fleet_maker_data() else { return };
    let s = &v["settings"];
    let text = |v: &serde_json::Value| v.as_str().map(|t| t.trim().to_string());
    let mut new: Vec<(&str, String)> = vec![];
    // the first versions had other defaults, which newer ones no longer use
    let old = [("kick_group", "Ctrl+Alt+K"), ("invite_back", "Ctrl+Alt+B"), ("invite_all", "Ctrl+Alt+I"), ("apply_layout", "Ctrl+Alt+L")];
    for ((key, default), (_, place)) in old.into_iter().zip(SHORTCUTS) {
        new.extend(text(&s["hotkeys"][key]).filter(|t| t != default).map(|t| (place, fleet::fleet_maker_shortcut(&t))));
    }
    new.extend(text(&s["boss_position"]).filter(|t| ["wing", "squad", "none"].contains(&t.as_str())).map(|t| ("BossPosition", t)));
    // the logins that are here already count only for the application they were made with
    new.extend(text(&s["client_id"]).filter(|_| fleet::state().data.logins.is_empty()).map(|t| ("ClientID", t)));
    app::with(|a| {
        for (k, t) in &new {
            let path = ["g", "Fleet", k];
            // what was changed here already stays
            if a.settings.get(&path) == a.settings.default_value(&path) {
                a.settings.set(&path, t.as_str().into());
            }
        }
        a.changed();
        a.update_hotkeys();
    });
    sync();
    fleet::run(true, move |d| d.take_over(&v));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_boss_is_never_marked() {
        let state = |boss| Arc::new(State { boss: Some(boss), outside: vec![(1, false), (2, false), (3, false)], ..State::default() });
        let mut v = View { state: state(1), marked: [1, 2, 3].into(), ..View::default() };
        assert_eq!(v.marked(false), [2, 3]);
        v.update(state(2));
        assert_eq!(v.marked(false), [3]);
    }
    #[test]
    fn draws_a_layout() {
        let seat = |id, role, wing, squad| Seat { id, role, wing, squad };
        let l = Layout::new(vec![2, 1], vec![seat(1, Role::Fleet, 0, 0), seat(2, Role::Wing, 1, 0), seat(3, Role::Squad, 0, 1), seat(4, Role::Member, 0, 1), seat(5, Role::Member, 1, 0)]);
        let mut d = Design::new("L", Some(&l));
        assert_eq!((d.layout().pilots.len(), d.changed(), d.placed()), (5, false, (1..6).collect()));
        assert_eq!(Design::new("L", Some(&d.layout())), d);
        // a new commander: the old one stays in the squad
        assert!(d.put(5, &Place::Squad(0, 1)));
        assert_eq!(d.wings[0].squads[1], Squad { boss: Some(5), members: vec![4, 3] });
        assert!(d.wings[1].squads[0].members.is_empty() && d.changed());
        // the one before in a single seat is free again
        d.put(6, &Place::Fleet);
        assert!(!d.placed().contains(&1));
        d.put(6, &Place::List);
        assert_eq!(d.boss, None);
        d.target = (1, 0);
        d.remove(1, None);
        assert_eq!((d.wings.len(), d.target, d.placed()), (1, (0, 0), BTreeSet::from([3, 4, 5])));
        d.target = (0, 1);
        d.wings.insert(0, Wing::new(1));
        d.target.0 = 1;
        d.remove(0, None); // one before the target
        assert_eq!(d.target, (0, 1));
        d.remove(0, Some(1));
        d.remove(0, Some(0)); // the last one stays
        d.remove(0, None);
        assert_eq!((d.wings.len(), d.wings[0].squads.len(), d.target, d.placed().len()), (1, 1, (0, 0), 0));
        // places that are gone
        assert!(d.put(9, &Place::Members(3, 3)) && d.put(9, &Place::Wing(3)) && d.placed().is_empty());
        for id in 0..MAX_PILOTS as u64 {
            assert!(d.put(id, &Place::Members(0, 0)));
        }
        assert!(!d.put(1000, &Place::Fleet) && d.put(0, &Place::Fleet));
    }
    #[test]
    fn new_layout() {
        let d = Design::new("", None);
        assert_eq!((d.wings.len(), d.wings[0].squads.len(), d.changed()), (1, 1, false));
        assert_eq!((initials("Ann Bee Cee"), initials("ann"), initials("x-'y z"), initials("")), ("AB".into(), "A".into(), "XZ".into(), String::new()));
        assert_eq!((count(1, "pilot"), count(0, "pilot")), ("1 pilot".into(), "0 pilots".into()));
    }
}
