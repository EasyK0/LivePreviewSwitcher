//! The fleet: finds the boss among the logged-in characters, reads the members, invites, kicks and
//! arranges them. Talks only to the official servers of EVE (login and ESI), and only after a login.
//! All of it runs on a thread of its own. The window gets a copy of the state after every change.
use crate::net::{self, Reply};
use crate::settings::replace_file;
use crate::shared::{APP_FLEET, CLIENTS, lock, post};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

pub const FILE: &str = "EVE-X-Preview-Fleet.json";
const SSO: &str = "https://login.eveonline.com/v2/oauth";
const ESI: &str = "https://esi.evetech.net";
const SCOPES: &str = "esi-fleets.read_fleet.v1 esi-fleets.write_fleet.v1";
/// The public ID of the PochvenFleetMaker application (login with PKCE, there is no secret).
const CLIENT_ID: &str = "a79b8f6bcb6941d7872e0ab857e0f117";
/// Where the browser goes after the login; it belongs to the application ID.
const PORT: u16 = 8766;
const CALLBACK: &str = "http://localhost:8766/callback";

/// Seconds an invite counts as waiting.
const PENDING: i64 = 120;
/// ESI keeps the member list for 5 s, so a kicked pilot can still be listed for a moment.
const KICKED: i64 = 10;
const LOG_SIZE: usize = 60;
/// Limits of the game. A squad can hold the whole fleet.
pub const MAX_PILOTS: usize = 256;
pub const MAX_WINGS: usize = 25;
pub const MAX_SQUADS: usize = 25;
pub const MAX_NAME: usize = 40;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Fleet,
    Wing,
    Squad,
    Member,
}
const ROLES: [(Role, &str, &str); 4] = [
    (Role::Fleet, "fleet_commander", "Fleet commander"),
    (Role::Wing, "wing_commander", "Wing commander"),
    (Role::Squad, "squad_commander", "Squad commander"),
    (Role::Member, "squad_member", ""),
];
impl Role {
    fn new(key: &Value) -> Option<Self> {
        ROLES.iter().find(|r| key == r.1).map(|r| r.0)
    }
    fn key(self) -> &'static str {
        ROLES[self as usize].1
    }
    /// "" for a plain member.
    pub fn name(self) -> &'static str {
        ROLES[self as usize].2
    }
}
/// A place in a layout: wing and squad by their order.
#[derive(Clone, PartialEq, Debug)]
pub struct Seat {
    pub id: u64,
    pub role: Role,
    pub wing: usize,
    pub squad: usize,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Layout {
    /// Squads of each wing.
    pub squads: Vec<usize>,
    pub pilots: Vec<Seat>,
}
impl Layout {
    /// Keeps the limits of the game. Seats that do not exist are dropped, of two seats of a pilot the last one counts.
    pub fn new(squads: Vec<usize>, pilots: Vec<Seat>) -> Self {
        let mut squads: Vec<usize> = squads.into_iter().take(MAX_WINGS).map(|n| n.clamp(1, MAX_SQUADS)).collect();
        if squads.is_empty() {
            squads.push(1);
        }
        let mut kept: Vec<Seat> = vec![];
        for p in pilots.into_iter().filter(|p| squads.get(p.wing).is_some_and(|n| p.squad < *n)) {
            match kept.iter().position(|k| k.id == p.id) {
                Some(i) => kept[i] = p,
                None if kept.len() < MAX_PILOTS => kept.push(p),
                None => {}
            }
        }
        Layout { squads, pilots: kept }
    }
}
/// A pilot who has been in a fleet.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Seen {
    pub name: String,
    pub last: i64,
    pub times: u64,
    fleet: u64,
}
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Login {
    pub name: String,
    /// Encrypted by Windows.
    refresh: String,
}
type Lists = BTreeMap<String, Vec<u64>>;
/// IDs of the wings, each with its squads.
type Wings = Vec<(i64, Vec<i64>)>;
/// What is saved. The same file format as the one of PochvenFleetMaker.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Data {
    pub logins: BTreeMap<u64, Login>,
    pub history: BTreeMap<u64, Seen>,
    /// For kicking and inviting.
    pub groups: Lists,
    /// For planning layouts.
    pub folders: Lists,
    /// Folders that are shut in the list.
    pub shut: BTreeSet<String>,
    pub layouts: BTreeMap<String, Layout>,
    /// Characters, ships and solar systems.
    names: BTreeMap<u64, String>,
    /// Characters by name. 0 = there is no such character.
    pub ids: BTreeMap<String, u64>,
    /// The layout for invites and the group for the shortcuts; "" = none.
    pub layout: String,
    pub group: String,
}
impl Data {
    fn read(v: &Value) -> Self {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let list = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
        fn all<K: Ord, V>(v: &Value, f: impl Fn(&str, &Value) -> Option<(K, V)>) -> BTreeMap<K, V> {
            v.as_object().into_iter().flatten().filter_map(|(k, v)| f(k, v)).collect()
        }
        let id = |k: &str| k.parse::<u64>().ok();
        let lists = |v: &Value| all(v, |k, v| Some((k.to_string(), list(v))));
        let seat = |p: &Value| {
            let place = |k: &str| p[k].as_u64().unwrap_or(0) as usize;
            Some(Seat { id: p["id"].as_u64()?, role: Role::new(&p["role"])?, wing: place("wing"), squad: place("squad") })
        };
        Data {
            logins: all(&v["chars"], |k, v| Some((id(k)?, Login { name: text(&v["name"]), refresh: text(&v["refresh"]) }))),
            history: all(&v["history"], |k, v| {
                let last = v["last"].as_f64().unwrap_or(0.0) as i64;
                Some((id(k)?, Seen { name: text(&v["name"]), last, times: v["times"].as_u64().unwrap_or(0), fleet: v["fleet"].as_u64().unwrap_or(0) }))
            }),
            groups: lists(&v["groups"]),
            folders: lists(&v["folders"]),
            shut: v["shut"].as_array().into_iter().flatten().map(text).collect(),
            layouts: all(&v["layouts"], |k, v| {
                let squads = v["squads"].as_array().into_iter().flatten().map(|n| n.as_u64().unwrap_or(1) as usize).collect();
                Some((k.to_string(), Layout::new(squads, v["pilots"].as_array().into_iter().flatten().filter_map(seat).collect())))
            }),
            names: all(&v["names"], |k, v| Some((id(k)?, v.as_str()?.to_string()))),
            ids: all(&v["ids"], |k, v| Some((k.to_string(), v.as_u64()?))),
            layout: text(&v["settings"]["layout"]),
            group: text(&v["settings"]["hotkey_group"]),
        }
    }
    fn write(&self) -> Value {
        fn all<K: ToString, V>(m: &BTreeMap<K, V>, f: impl Fn(&V) -> Value) -> Value {
            m.iter().map(|(k, v)| (k.to_string(), f(v))).collect::<Map<_, _>>().into()
        }
        let seat = |p: &Seat| json!({"id": p.id, "role": p.role.key(), "wing": p.wing, "squad": p.squad});
        json!({
            "chars": all(&self.logins, |l| json!({"name": l.name, "refresh": l.refresh})),
            "history": all(&self.history, |h| json!({"name": h.name, "last": h.last, "times": h.times, "fleet": h.fleet})),
            "groups": self.groups,
            "folders": self.folders,
            "shut": self.shut,
            "layouts": all(&self.layouts, |l| json!({"squads": l.squads, "pilots": l.pilots.iter().map(seat).collect::<Vec<_>>()})),
            "names": all(&self.names, |n| n.as_str().into()),
            "ids": self.ids,
            "settings": {"layout": self.layout, "hotkey_group": self.group},
        })
    }
}
/// A name as it is stored; None = nothing is left of it.
pub fn clean_name(name: &str) -> Option<String> {
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    Some(name.trim_end().to_string()).filter(|n| !n.is_empty())
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Status {
    #[default]
    NoLogin,
    /// Not looked yet since the start.
    Looking,
    NoFleet,
    NotBoss,
    Offline,
    Ok,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Member {
    pub id: u64,
    pub role: Role,
    wing: i64, // -1 = none
    squad: i64,
    pub ship: u64,
    pub system: u64,
    joined: Option<i64>,
}
impl Member {
    fn new(v: &Value) -> Option<Self> {
        let n = |k: &str| v[k].as_i64().unwrap_or(-1);
        let id = |k: &str| v[k].as_u64().unwrap_or(0);
        Some(Member {
            id: v["character_id"].as_u64()?,
            role: Role::new(&v["role"]).unwrap_or(Role::Member),
            wing: n("wing_id"),
            squad: n("squad_id"),
            ship: id("ship_type_id"),
            system: id("solar_system_id"),
            joined: v["join_time"].as_str().and_then(crate::logs::iso_time),
        })
    }
    fn is_at(&self, s: Spot) -> bool {
        (self.role, self.wing, self.squad) == (s.role, s.wing, s.squad)
    }
}
/// A place in the fleet as ESI wants it, -1 = none.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Spot {
    role: Role,
    wing: i64,
    squad: i64,
}
const PLAIN: Spot = Spot { role: Role::Member, wing: -1, squad: -1 };
impl Spot {
    fn json(self) -> Value {
        let mut v = json!({"role": self.role.key()});
        for (k, id) in [("wing_id", self.wing), ("squad_id", self.squad)] {
            if id >= 0 {
                v[k] = id.into();
            }
        }
        v
    }
}
/// What the shortcuts and the big buttons do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    KickGroup,
    InviteBack,
    InviteAll,
    Arrange,
}
/// With the name of the shortcut in the settings file.
pub const SHORTCUTS: [(Command, &str); 4] = [
    (Command::KickGroup, "KickGroupHotkey"),
    (Command::InviteBack, "InviteBackHotkey"),
    (Command::InviteAll, "InviteAllHotkey"),
    (Command::Arrange, "ArrangeHotkey"),
];
/// Settings that are in the settings file.
#[derive(Clone, PartialEq, Default)]
pub struct Options {
    /// Where the boss sits while inviting; None = stays.
    pub boss: Option<Role>,
    pub client_id: String,
}
impl Options {
    pub fn new(boss: &str, client_id: String) -> Self {
        let boss = match boss {
            "wing" => Some(Role::Wing),
            "squad" => Some(Role::Squad),
            _ => None,
        };
        Options { boss, client_id }
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub time: i64,
    pub text: String,
    pub bad: bool,
}
/// Copy for the window.
#[derive(Clone, PartialEq, Default)]
pub struct State {
    pub status: Status,
    pub boss: Option<u64>,
    pub members: Vec<Member>,
    /// Running clients and invited pilots who are not in the fleet; true = invited.
    pub outside: Vec<(u64, bool)>,
    pub clients: usize,
    /// Pilots "Invite back" would bring in.
    pub back: usize,
    /// The newest first.
    pub log: Vec<Entry>,
    pub data: Data,
    /// Characters that have to log in again.
    pub expired: BTreeSet<u64>,
}
impl State {
    pub fn name(&self, id: u64) -> String {
        self.data.name(id)
    }
    pub fn inside(&self, id: u64) -> bool {
        self.members.iter().any(|m| m.id == id)
    }
    /// Pilots "Kick the group" would kick.
    pub fn to_kick(&self) -> usize {
        self.data.groups.get(&self.data.group).into_iter().flatten().filter(|id| self.inside(**id) && Some(**id) != self.boss).count()
    }
    /// Pilots "Invite all" would invite.
    pub fn to_invite(&self) -> usize {
        self.outside.len() - self.waiting()
    }
    /// Invited, but not in the fleet yet.
    pub fn waiting(&self) -> usize {
        self.outside.iter().filter(|o| o.1).count()
    }
    /// In one of the two lists: in the fleet, or running or invited.
    pub fn listed(&self, id: u64) -> bool {
        self.inside(id) || self.outside.iter().any(|o| o.0 == id)
    }
    /// Every character that has been seen or looked up.
    pub fn known(&self) -> BTreeSet<u64> {
        let d = &self.data;
        let lists = d.groups.values().chain(d.folders.values()).flatten();
        let seats = d.layouts.values().flat_map(|l| &l.pilots).map(|p| &p.id);
        let here = self.members.iter().map(|m| &m.id).chain(self.outside.iter().map(|o| &o.0));
        d.ids.values().chain(d.logins.keys()).chain(d.history.keys()).chain(lists).chain(seats).chain(here).copied().filter(|id| *id != 0).collect()
    }
}
impl Data {
    fn name(&self, id: u64) -> String {
        self.names.get(&id).cloned().unwrap_or_else(|| format!("#{id}"))
    }
    /// Saves a group; no pilots = deletes it.
    pub fn set_group(&mut self, name: &str, ids: Vec<u64>) {
        if ids.is_empty() {
            self.groups.remove(name);
            if self.group == name {
                self.group.clear();
            }
        } else {
            self.groups.insert(name.into(), ids);
        }
    }
    pub fn rename_group(&mut self, old: &str, new: &str) {
        if let Some(ids) = self.groups.remove(old) {
            self.groups.insert(new.into(), ids);
            if self.group == old {
                self.group = new.into();
            }
        }
    }
    pub fn use_group(&mut self, name: &str) {
        self.group = name.into();
    }
    /// Saves an empty folder, renames one (`old`) or deletes it (`new` is empty).
    pub fn set_folder(&mut self, old: &str, new: &str) {
        if !old.is_empty() && !self.folders.contains_key(old) {
            return; // it has another name already
        }
        let ids = self.folders.remove(old).unwrap_or_default();
        let shut = self.shut.remove(old);
        if !new.is_empty() {
            self.folders.insert(new.into(), ids);
            if shut {
                self.shut.insert(new.into());
            }
        } else {
            ids.into_iter().for_each(|id| self.remember(id));
        }
    }
    /// A pilot who leaves a folder stays in the list of pilots, also when the history has been cleared.
    fn remember(&mut self, id: u64) {
        if let Some(name) = self.names.get(&id) {
            self.ids.entry(name.clone()).or_insert(id);
        }
    }
    pub fn toggle_folder(&mut self, name: &str) {
        if !self.shut.remove(name) {
            self.shut.insert(name.into());
        }
    }
    /// A pilot is in one folder at most; "" = in none.
    pub fn move_to_folder(&mut self, id: u64, to: &str) {
        if !to.is_empty() && !self.folders.contains_key(to) {
            return;
        }
        self.remember(id);
        for (name, ids) in &mut self.folders {
            if name != to {
                ids.retain(|i| *i != id);
            } else if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    /// Saves a layout. `old` = its name until now.
    pub fn set_layout(&mut self, old: &str, name: &str, layout: Layout) {
        if !old.is_empty() && old != name {
            self.layouts.remove(old);
            if self.layout == old {
                self.layout = name.into();
            }
        }
        self.layouts.insert(name.into(), layout);
    }
    pub fn delete_layout(&mut self, name: &str) {
        self.layouts.remove(name);
        if self.layout == name {
            self.layout.clear();
        }
    }
    pub fn use_layout(&mut self, name: &str) {
        self.layout = name.into();
    }
    /// Who is in the fleet now stays in the history, as in the first fleet.
    pub fn clear_history(&mut self, here: &[u64]) {
        self.history.retain(|id, h| {
            h.times = 1;
            here.contains(id)
        });
    }
}

/// Status 0 = no answer.
#[derive(Debug, Clone)]
struct Fail {
    status: u32,
    text: String,
}
impl Fail {
    /// No answer, too many requests or a fault of the server: nothing is wrong with the fleet, worth trying again later.
    fn temporary(&self) -> bool {
        matches!(self.status, 0 | 420 | 429 | 500..)
    }
    /// The next request would fail too.
    fn stops(&self) -> bool {
        matches!(self.status, 0 | 420 | 429)
    }
}
type Answer<T> = Result<T, Fail>;
type SendFn = Box<dyn FnMut(&str, &str, &str, &[u8]) -> Result<Reply, String> + Send>;

pub struct Desk {
    send: SendFn,
    clients: Box<dyn Fn() -> Vec<String> + Send>,
    now: Box<dyn Fn() -> i64 + Send>,
    path: PathBuf,
    pub options: Options,
    data: Data,
    /// The last member list: address, version and content, so an unchanged one is not sent again.
    cache: Option<(String, String, Value)>,
    /// Seconds one request costs when they are spread evenly, learned from the answers.
    cost: f64,
    /// Access tokens and when they end.
    tokens: BTreeMap<u64, (String, i64)>,
    expired: BTreeSet<u64>,
    boss: Option<u64>,
    fleet: u64,
    status: Status,
    members: Vec<Member>,
    running: Vec<u64>,
    pending: BTreeMap<u64, i64>,
    last_kicked: Vec<u64>,
    /// The fleet they were kicked from.
    kicked_from: u64,
    kicked: BTreeMap<u64, i64>,
    log: Vec<Entry>,
    /// Number of messages until now.
    told: u64,
    next_poll: i64,
    loaded: i64,
    /// Last look for a fleet.
    looked: i64,
    /// No reading before this time: ESI did not answer or wants fewer requests.
    quiet: i64,
    /// The same for names.
    names_quiet: i64,
    /// Wings and squads with their time. ESI sends an old list for some seconds, without the ones just made.
    wings: Option<(i64, Wings)>,
    /// The file is there but could not be read, so it must not be replaced.
    locked: bool,
    /// The last try to save failed.
    unsaved: bool,
    offline: bool,
    /// Answers in a row that ESI cannot reach the game. Each one can take many seconds.
    unreachable: u32,
}

impl Desk {
    fn new(dir: &Path, send: SendFn, clients: Box<dyn Fn() -> Vec<String> + Send>, now: Box<dyn Fn() -> i64 + Send>) -> Self {
        let mut d = Desk {
            send,
            clients,
            now,
            path: dir.join(FILE),
            options: Options::default(),
            data: Data::default(),
            cache: None,
            cost: 0.0,
            tokens: BTreeMap::new(),
            expired: BTreeSet::new(),
            boss: None,
            fleet: 0,
            status: Status::NoLogin,
            members: vec![],
            running: vec![],
            pending: BTreeMap::new(),
            last_kicked: vec![],
            kicked_from: 0,
            kicked: BTreeMap::new(),
            log: vec![],
            told: 0,
            next_poll: 0,
            loaded: 0,
            looked: 0,
            quiet: 0,
            names_quiet: 0,
            wings: None,
            locked: false,
            unsaved: false,
            offline: false,
            unreachable: 0,
        };
        let failed = |r: &std::io::Result<Vec<u8>>| r.as_ref().is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound);
        let bytes = crate::settings::patient(|| std::fs::read(&d.path));
        d.locked = failed(&bytes);
        if d.locked {
            d.fail(format!("The fleet file {FILE} cannot be read. Nothing is saved in it until the next start."));
        }
        if let Ok(bytes) = bytes {
            match serde_json::from_slice::<Value>(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).ok().filter(Value::is_object) {
                Some(v) => {
                    d.data = Data::read(&v);
                    // names that were unknown: the character can be new
                    d.data.ids.retain(|_, id| *id != 0);
                    if !d.data.logins.is_empty() {
                        d.status = Status::Looking;
                    }
                }
                None => {
                    let broken = d.path.with_extension(format!("json.{}.broken", (d.now)()));
                    // a copy when another program has it open
                    _ = std::fs::rename(&d.path, &broken).or_else(|_| std::fs::copy(&d.path, &broken).map(|_| ()));
                    d.fail(format!("The fleet file is damaged. It is kept as {}.", broken.file_name().unwrap_or_default().to_string_lossy()));
                }
            }
        }
        d
    }
    fn now(&self) -> i64 {
        (self.now)()
    }
    fn save(&mut self) {
        if self.locked {
            return;
        }
        let saved = replace_file(&self.path, self.data.write().to_string().as_bytes(), false);
        let before = std::mem::replace(&mut self.unsaved, saved.is_err());
        match saved {
            Err(e) if !before => self.fail(format!("The fleet file could not be saved, the program tries again: {e}")),
            Ok(()) if before => self.say("The fleet file is saved now".into()),
            _ => {}
        }
    }
    fn note(&mut self, text: String, bad: bool) {
        self.told += 1;
        self.log.insert(0, Entry { time: self.now(), text, bad });
        self.log.truncate(LOG_SIZE);
    }
    fn say(&mut self, text: String) {
        self.note(text, false);
    }
    fn fail(&mut self, text: String) {
        crate::diag::log(&text);
        self.note(text, true);
    }
    /// Tells how an action for several pilots ended: a problem when it did not work for all of them,
    /// with the last reason when it worked for nobody.
    fn done(&mut self, what: &str, ids: &[u64], after: &str, left: usize) {
        let mut text = if ids.is_empty() { vec![] } else { vec![format!("{what} {}{after}", self.who(ids))] };
        if left > 0 {
            text.push(format!("Not {}: {left}", what.to_lowercase()));
        }
        if left > 0 && ids.is_empty() {
            text.extend(self.log.first().filter(|e| e.bad).map(|e| e.text.clone()));
        }
        if !text.is_empty() {
            self.note(text.join(". "), left > 0);
        }
    }
    /// "Ann" or "4: Ann, Bob and 2 more".
    fn who(&self, ids: &[u64]) -> String {
        let name = |i: usize| self.data.name(ids[i]);
        match ids.len() {
            0 => String::new(),
            1 => name(0),
            2 => format!("2: {} and {}", name(0), name(1)),
            n => format!("{n}: {}, {} and {} more", name(0), name(1), n - 2),
        }
    }
    fn is_inside(&self, id: u64) -> bool {
        self.members.iter().any(|m| m.id == id)
    }

    // --- requests ---

    fn call(&mut self, method: &str, url: &str, token: &str, kind: &str, body: &[u8]) -> Answer<Value> {
        if ENDING.load(Relaxed) {
            return Err(Fail { status: 0, text: "the program ends".into() });
        }
        let list = method == "GET" && url.ends_with("/members");
        let known = self.cache.as_ref().filter(|c| list && c.0 == url);
        let mut headers = String::from("X-Compatibility-Date: 2026-11-19\r\n");
        for (name, value) in [("Content-Type", kind), ("Authorization", token), ("If-None-Match", known.map_or("", |c| &c.1))] {
            if !value.is_empty() {
                headers += &format!("{name}: {value}\r\n");
            }
        }
        let r = (self.send)(method, url, &headers, body).map_err(|text| Fail { status: 0, text })?;
        if let Some(limit) = r.header("X-Ratelimit-Limit").filter(|_| url.starts_with(&format!("{ESI}/fleets"))) {
            self.cost = seconds_each(limit);
        }
        if r.status == 304
            && let Some(c) = known
        {
            return Ok(c.2.clone());
        }
        let v = if r.body.is_empty() { Some(Value::Null) } else { serde_json::from_slice(&r.body).ok() };
        if !(200..300).contains(&r.status) {
            let v = v.unwrap_or_default();
            let text = v["error_description"].as_str().or(v["error"].as_str()).map(String::from);
            let text = text.unwrap_or_else(|| String::from_utf8_lossy(&r.body).trim().chars().take(200).collect());
            return Err(Fail { status: r.status, text: if text.is_empty() || text.starts_with('<') { format!("error {}", r.status) } else { text } });
        }
        let v = v.ok_or(Fail { status: 0, text: "the answer cannot be read".into() })?;
        if list && let Some(tag) = r.header("ETag") {
            self.cache = Some((url.into(), tag.into(), v.clone()));
        }
        Ok(v)
    }
    fn esi(&mut self, method: &str, path: &str, token: &str, body: Option<Value>) -> Answer<Value> {
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let r = self.call(method, &format!("{ESI}{path}"), &format!("Bearer {token}"), if body.is_empty() { "" } else { "application/json" }, body.as_bytes());
        if r.as_ref().is_err_and(|e| e.status == 401) {
            self.tokens.retain(|_, t| t.0 != token);
        }
        self.unreachable = if r.as_ref().is_err_and(|e| matches!(e.status, 502..=504)) { self.unreachable + 1 } else { 0 };
        r
    }
    /// Does it make no sense to go on with the other pilots? One of them alone can be the reason for an error.
    fn gives_up(&self, e: &Fail) -> bool {
        e.stops() || self.unreachable > 1
    }
    /// Public lists of ESI: names of IDs and IDs of names. Nothing is sent before a login on this PC.
    fn look_up(&mut self, path: &str, list: Value) -> Answer<Value> {
        if !self.data.logins.values().any(|l| net::unprotect(&l.refresh).is_some()) {
            return Err(Fail { status: 0, text: "no character is logged in".into() });
        }
        self.call("POST", &format!("{ESI}{path}"), "", "application/json", list.to_string().as_bytes())
    }
    fn login_server(&mut self, form: &[(&str, &str)]) -> Answer<Value> {
        let form: Vec<String> = form.iter().map(|(k, v)| format!("{k}={}", net::quote(v))).collect();
        self.call("POST", &format!("{SSO}/token"), "", "application/x-www-form-urlencoded", form.join("&").as_bytes())
    }
    fn client_id(&self) -> String {
        Some(self.options.client_id.trim()).filter(|c| !c.is_empty()).unwrap_or(CLIENT_ID).into()
    }
    pub fn set_options(&mut self, options: Options) {
        let before = self.client_id();
        self.options = options;
        // a login belongs to one application: ask with the new one, as after a start
        if self.client_id() != before {
            self.tokens.clear();
            self.expired.clear();
        }
    }

    // --- logins ---

    fn token(&mut self, id: u64) -> Answer<String> {
        if let Some((t, end)) = self.tokens.get(&id)
            && *end > self.now() + 30
        {
            return Ok(t.clone());
        }
        let again = |text: &str| Fail { status: 401, text: text.into() };
        let login = self.data.logins.get(&id).ok_or(again("this character is not logged in"))?;
        let Some(saved) = net::unprotect(&login.refresh) else {
            self.expired.insert(id);
            return Err(again("the saved login cannot be read on this PC, log in again"));
        };
        let client = self.client_id();
        let got = self.login_server(&[("grant_type", "refresh_token"), ("refresh_token", &saved), ("client_id", &client)]);
        if got.as_ref().is_err_and(|e| matches!(e.status, 400 | 401)) {
            self.expired.insert(id);
        }
        self.keep(id, None, &got?).ok_or(Fail { status: 0, text: "the answer of the EVE login cannot be read".into() })
    }
    /// Stores a login and returns the access token.
    fn keep(&mut self, id: u64, name: Option<String>, got: &Value) -> Option<String> {
        let access = got["access_token"].as_str()?.to_string();
        let refresh = net::protect(got["refresh_token"].as_str()?)?;
        let login = self.data.logins.entry(id).or_default();
        login.refresh = refresh;
        if let Some(name) = name {
            login.name.clone_from(&name);
            self.data.names.insert(id, name);
        }
        self.save();
        self.tokens.insert(id, (access.clone(), self.now() + got["expires_in"].as_i64().unwrap_or(1200)));
        self.expired.remove(&id);
        Some(access)
    }
    /// Second step of a login. Returns the text for the browser.
    fn finish_login(&mut self, code: &str, verifier: &str) -> String {
        let client = self.client_id();
        let form = [("grant_type", "authorization_code"), ("code", code), ("client_id", &client), ("code_verifier", verifier)];
        let error = match self.login_server(&form) {
            Ok(got) => match owner(&got).and_then(|(id, name)| self.keep(id, Some(name.clone()), &got).map(|_| name)) {
                Some(name) => {
                    self.say(format!("{name} is logged in"));
                    return format!("{name} is logged in. You can close this page.");
                }
                None => "the answer of the EVE login cannot be read".into(),
            },
            Err(e) => e.text,
        };
        self.fail(format!("The login failed: {error}"));
        format!("The login failed: {error}")
    }
    pub fn forget_login(&mut self, id: u64) {
        self.data.logins.remove(&id);
        self.tokens.remove(&id);
        self.expired.remove(&id);
        if self.boss == Some(id) {
            // its fleet cannot be read any more, even when the look below finds nothing
            self.no_fleet();
        }
        self.say(format!("The login of {} is removed", self.data.name(id)));
        self.save();
        self.refresh();
    }

    // --- names ---

    fn learn_names(&mut self, ids: impl IntoIterator<Item = u64>) {
        let missing: BTreeSet<u64> = ids.into_iter().filter(|id| *id != 0 && !self.data.names.contains_key(id)).collect();
        if missing.is_empty() || self.now() < self.names_quiet {
            return;
        }
        let Ok(found) = self.look_up("/universe/names", json!(missing)) else {
            self.names_quiet = self.now() + 15;
            return;
        };
        for r in found.as_array().into_iter().flatten() {
            if let (Some(id), Some(name)) = (r["id"].as_u64(), r["name"].as_str()) {
                self.data.names.insert(id, name.into());
                // joined while the name could not be read
                self.data.history.entry(id).and_modify(|h| h.name = name.into());
            }
        }
        self.save();
    }
    /// Characters by name. ESI takes any upper and lower case and answers with the real spelling.
    /// `fresh` asks again for names that were unknown before.
    fn resolve(&mut self, names: &[String], fresh: bool) -> Vec<u64> {
        let missing: BTreeSet<&String> = names.iter().filter(|n| self.data.ids.get(*n).is_none_or(|id| fresh && *id == 0)).collect();
        if !missing.is_empty() && (fresh || self.now() >= self.names_quiet) {
            let Ok(found) = self.look_up("/universe/ids", json!(missing)) else {
                self.names_quiet = self.now() + 15;
                if fresh {
                    self.data.ids.retain(|_, id| *id != 0); // unknown some time ago says nothing about now
                }
                return self.cached(names);
            };
            let found: Vec<(u64, &str)> = found["characters"].as_array().into_iter().flatten().filter_map(|c| Some((c["id"].as_u64()?, c["name"].as_str()?))).collect();
            for n in missing {
                let hit = found.iter().find(|f| f.1.to_lowercase() == n.to_lowercase());
                self.data.ids.insert(n.clone(), hit.map_or(0, |f| f.0));
                if let Some((id, name)) = hit {
                    self.data.names.insert(*id, name.to_string());
                }
            }
            self.save();
        }
        self.cached(names)
    }
    fn cached(&self, names: &[String]) -> Vec<u64> {
        let mut ids: Vec<u64> = vec![];
        for id in names.iter().filter_map(|n| self.data.ids.get(n)) {
            if *id != 0 && !ids.contains(id) {
                ids.push(*id);
            }
        }
        ids
    }
    fn look_at_clients(&mut self) {
        let names = (self.clients)();
        self.running = self.resolve(&names, false);
    }
    /// Looks up a name the user has typed.
    fn find(&mut self, name: &str) -> Option<u64> {
        if self.data.logins.is_empty() {
            self.fail("Log in a character first: the EVE servers are only asked after a login".into());
            return None;
        }
        let id = self.resolve(&[name.trim().to_string()], true).first().copied();
        if id.is_none() {
            let unknown = self.data.ids.contains_key(name.trim());
            self.fail(if unknown { format!("There is no character named {}", name.trim()) } else { format!("{} could not be looked up: the EVE servers do not answer", name.trim()) });
        }
        id
    }
    /// A pilot for the layouts, who is not in the fleet yet.
    pub fn add_name(&mut self, name: &str) {
        if let Some(id) = self.find(name) {
            self.say(format!("{} is in the list of pilots or has a seat", self.data.name(id)));
        }
    }

    // --- reading the fleet ---

    /// Everybody in the fleet has been there until now.
    fn seen(&mut self) {
        if !self.members.is_empty() {
            for m in &self.members {
                self.data.history.entry(m.id).and_modify(|h| h.last = self.loaded);
            }
            self.save();
        }
    }
    fn no_fleet(&mut self) {
        self.seen();
        self.wings = None;
        self.boss = None;
        self.fleet = 0;
        self.members.clear();
        self.pending.clear();
    }
    /// The fleet a character is in, and its boss.
    fn fleet_of(&mut self, id: u64) -> Answer<Option<(u64, u64)>> {
        let token = self.token(id)?;
        match self.esi("GET", &format!("/characters/{id}/fleet"), &token, None) {
            Ok(v) => Ok(v["fleet_id"].as_u64().map(|f| (f, v["fleet_boss_id"].as_u64().unwrap_or(id)))),
            Err(e) if e.status == 404 => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn read_members(&mut self, id: u64, fleet: u64) -> Answer<Vec<Member>> {
        let token = self.token(id)?;
        let v = self.esi("GET", &format!("/fleets/{fleet}/members"), &token, None)?;
        Ok(v.as_array().into_iter().flatten().filter_map(Member::new).collect())
    }
    /// The full look: running clients, which of the logged-in characters is the boss, and the members.
    pub fn refresh(&mut self) {
        self.search(true);
    }
    /// `all`: also with logins that have ended. Without it the program looks by itself.
    fn search(&mut self, all: bool) {
        self.looked = self.now();
        if self.data.logins.is_empty() {
            self.no_fleet();
            self.running.clear();
            self.status = Status::NoLogin;
            return;
        }
        if all {
            self.data.ids.retain(|_, id| *id != 0); // a new character can be known by now
        }
        self.look_at_clients();
        let mut status = Status::NoFleet;
        let mut offline = false;
        let (before, mut other) = (self.boss, false);
        let mut ids: Vec<u64> = self.data.logins.keys().copied().filter(|id| all || !self.expired.contains(id)).collect();
        ids.sort_by_key(|id| Some(*id) != self.boss);
        for id in ids {
            let read = match self.fleet_of(id) {
                Ok(found) if found.is_none_or(|f| f.1 != id) => {
                    if found.is_some() {
                        status = Status::NotBoss;
                    }
                    if self.boss == Some(id) {
                        other = found.is_some();
                        self.no_fleet();
                    }
                    continue;
                }
                Ok(found) => {
                    let fleet = found.unwrap_or_default().0;
                    self.read_members(id, fleet).map(|m| (fleet, m)) // only the boss may do this
                }
                Err(e) => Err(e),
            };
            match read {
                Ok((fleet, members)) => return self.loaded(id, fleet, members),
                Err(e) => {
                    offline |= e.temporary();
                    // only the boss may read the list; ESI tells the new one late
                    other |= self.boss == Some(id) && !e.temporary();
                    // the known fleet stays, also when another character has one
                    if e.stops() || e.temporary() && self.boss == Some(id) {
                        break;
                    }
                }
            }
        }
        if !offline {
            self.no_fleet();
            self.status = status;
            if std::mem::take(&mut self.offline) {
                self.say("The EVE servers answer again".into());
            }
            if let Some(id) = before.filter(|id| !self.expired.contains(id)) {
                self.say(format!("{} is not {} any more", self.data.name(id), if other { "the boss of the fleet" } else { "in a fleet" }));
            }
        } else if self.boss.is_none() {
            self.status = Status::Offline; // else the known fleet stays
        }
    }
    /// The small look in between: only the known boss is asked, and rarely while nobody is looking.
    fn poll(&mut self) {
        if self.data.logins.is_empty() {
            return;
        }
        let now = self.now();
        if self.loaded.max(self.looked) > now {
            // the clock of the PC was wrong until now
            (self.loaded, self.looked, self.next_poll, self.quiet, self.names_quiet) = (now, now, now, now, now);
            self.pending.values_mut().chain(self.kicked.values_mut()).for_each(|t| *t = now);
            self.wings = None;
        }
        self.look_at_clients();
        if self.boss.is_some() && now >= self.next_poll {
            self.fetch();
        } else if self.boss.is_none() && WATCHED.load(Relaxed) && now >= self.looked + 30 {
            self.search(false);
        }
    }
    /// The window shows the fleet again.
    fn look(&mut self) {
        let now = self.now();
        if self.boss.is_none() && !self.data.logins.is_empty() && now >= self.looked + 10 {
            self.search(false);
        } else if now >= self.quiet {
            self.next_poll = self.next_poll.min(self.loaded + 5);
            self.poll();
        }
    }
    /// When to read the fleet again: rarely, when nobody looks and nobody is invited.
    fn next(&self) -> i64 {
        let busy = WATCHED.load(Relaxed) || !self.pending.is_empty();
        self.now() + if busy { 5 } else { 30 }.max((self.cost * 3.0).ceil() as i64)
    }
    fn fetch(&mut self) {
        let Some(boss) = self.boss else { return };
        self.next_poll = self.next();
        match self.read_members(boss, self.fleet) {
            Ok(members) => self.loaded(boss, self.fleet, members),
            Err(e) if e.temporary() => {
                // the shortcuts wait for a request that hangs, so not again at once
                self.quiet = self.now() + if matches!(e.status, 420 | 429) { 60 } else { 15 };
                self.next_poll = self.next_poll.max(self.quiet);
                if !self.offline {
                    self.offline = true;
                    self.fail("The EVE servers do not answer. The list can be out of date, the program tries again".into());
                }
            }
            Err(_) => self.refresh(),
        }
    }
    fn loaded(&mut self, boss: u64, fleet: u64, mut members: Vec<Member>) {
        let now = self.now();
        let new = fleet != self.fleet;
        if !new {
            self.kicked.retain(|_, t| now - *t <= KICKED);
            // an old copy of the list: joined before the kick. Who accepted a new invite has a later time.
            members.retain(|m| self.kicked.get(&m.id).is_none_or(|t| m.joined.is_some_and(|j| j > *t)));
        } else {
            self.seen(); // the fleet before
        }
        let before: BTreeSet<u64> = if new { BTreeSet::new() } else { self.members.iter().map(|m| m.id).collect() };
        let ids: BTreeSet<u64> = members.iter().map(|m| m.id).collect();
        self.learn_names(members.iter().flat_map(|m| [m.id, m.ship, m.system]));
        (self.boss, self.fleet, self.members, self.status) = (Some(boss), fleet, members, Status::Ok);
        self.loaded = now;
        if std::mem::take(&mut self.offline) && !new {
            self.say("The EVE servers answer again".into());
        }
        if new {
            self.pending.clear(); // invites to another fleet
            if fleet != self.kicked_from {
                self.last_kicked.clear();
            }
            self.say(format!("Fleet found, boss: {}", self.data.name(boss)));
        }
        let (came, left): (Vec<u64>, Vec<u64>) = (ids.difference(&before).copied().collect(), before.difference(&ids).copied().collect());
        for id in &came {
            let name = self.data.name(*id);
            let seen = self.data.history.entry(*id).or_default();
            // finding the same fleet again after a start or an error is not a new visit
            if !new || seen.fleet != fleet {
                seen.times += 1;
            }
            (seen.name, seen.last, seen.fleet) = (name, now, fleet);
        }
        for id in &left {
            self.data.history.entry(*id).and_modify(|h| h.last = now);
        }
        // one line for all of them, or the reasons why others could not be invited would be pushed out of the list
        for (ids, one, more) in [(if new { vec![] } else { came }, "is in the fleet", "are in the fleet"), (left, "has left the fleet", "have left the fleet")] {
            if !ids.is_empty() {
                self.say(format!("{} {}", self.who(&ids), if ids.len() == 1 { one } else { more }));
            }
        }
        if ids != before {
            self.save();
        }
        self.pending.retain(|id, t| !ids.contains(id) && now - *t <= PENDING);
    }

    // --- actions ---

    /// Token of the boss for an action.
    fn act(&mut self) -> Option<String> {
        let Some(boss) = self.boss else {
            self.fail(self.no_boss());
            return None;
        };
        self.token(boss).map_err(|e| self.fail(format!("That did not work: {}", e.text))).ok()
    }
    /// Wings with their squads, in order.
    fn wings(&mut self, token: &str) -> Answer<Wings> {
        if let Some((time, wings)) = &self.wings
            && self.now() - time < 6
        {
            return Ok(wings.clone());
        }
        let v = self.esi("GET", &format!("/fleets/{}/wings", self.fleet), token, None)?;
        let mut wings: Wings = v.as_array().into_iter().flatten().filter_map(|w| {
            let mut squads: Vec<i64> = w["squads"].as_array().into_iter().flatten().filter_map(|s| s["id"].as_i64()).collect();
            squads.sort_unstable();
            Some((w["id"].as_i64()?, squads))
        }).collect();
        wings.sort_unstable();
        Ok(wings)
    }
    fn move_pilot(&mut self, token: &str, id: u64, to: Spot) -> Answer<()> {
        self.esi("PUT", &format!("/fleets/{}/members/{id}", self.fleet), token, Some(to.json()))?;
        if let Some(m) = self.members.iter_mut().find(|m| m.id == id) {
            (m.role, m.wing, m.squad) = (to.role, to.wing, to.squad);
        }
        Ok(())
    }
    /// Where invited pilots go: next to the boss, so one click in the game puts them all on the watch list.
    /// For that the boss becomes wing or squad commander, unless the layout has a seat for the boss.
    fn beside_boss(&mut self, token: &str, move_boss: bool) -> Spot {
        let (Some(want), Some(me)) = (self.options.boss, self.members.iter().find(|m| Some(m.id) == self.boss).cloned()) else { return PLAIN };
        let Ok(wings) = self.wings(token) else { return PLAIN };
        let Some((wing, squads)) = wings.iter().find(|w| w.0 == me.wing).or(wings.first()) else { return PLAIN };
        let Some(squad) = squads.iter().find(|s| **s == me.squad).or(squads.first()) else { return PLAIN };
        let to = Spot { role: want, wing: *wing, squad: if want == Role::Squad { *squad } else { -1 } };
        // a seat that somebody else has, or gets from the layout, is left alone
        let has = |m: &Member| m.id != me.id && (m.role, m.wing, m.squad) == (to.role, to.wing, to.squad);
        let gets = |s: &Seat| s.role == want && wings.get(s.wing).is_some_and(|w| w.0 == to.wing && (want == Role::Wing || w.1.get(s.squad) == Some(&to.squad)));
        let taken = self.members.iter().any(has) || self.data.layouts.get(&self.data.layout).is_some_and(|l| l.pilots.iter().any(gets));
        if move_boss && me.role != want && !taken {
            match self.move_pilot(token, me.id, to) {
                Ok(()) => self.say(format!("{} is now {}", self.data.name(me.id), want.name().to_lowercase())),
                Err(e) => self.fail(format!("The boss could not be moved: {}", e.text)),
            }
        }
        Spot { role: Role::Member, wing: *wing, squad: *squad }
    }
    fn make_wings(&mut self, squads: &[usize], wings: &mut Wings, token: &str) -> Answer<()> {
        let path = format!("/fleets/{}/wings", self.fleet);
        let new = |v: Value, key: &str| v[key].as_i64().ok_or(Fail { status: 0, text: "the answer cannot be read".into() });
        for (i, squads) in squads.iter().enumerate() {
            if i >= wings.len() {
                let v = self.esi("POST", &path, token, None)?;
                wings.push((new(v, "wing_id")?, vec![]));
            }
            while wings[i].1.len() < *squads {
                let v = self.esi("POST", &format!("{path}/{}/squads", wings[i].0), token, None)?;
                wings[i].1.push(new(v, "squad_id")?);
            }
        }
        Ok(())
    }
    /// The seats of a layout in this fleet. Makes the wings and squads that are missing.
    fn positions(&mut self, name: &str, token: &str) -> Answer<BTreeMap<u64, Spot>> {
        let Some(layout) = self.data.layouts.get(name).cloned() else { return Ok(BTreeMap::new()) };
        let before = self.wings(token)?;
        let mut wings = before.clone();
        let made = self.make_wings(&layout.squads, &mut wings, token);
        if wings != before {
            self.wings = Some((self.now(), wings.clone()));
        }
        made?;
        // `Layout::new` keeps only seats in the wings and squads that exist now
        Ok(layout.pilots.iter().map(|p| {
            let (wing, squads) = &wings[p.wing];
            let (wing, squad) = match p.role {
                Role::Fleet => (-1, -1),
                Role::Wing => (*wing, -1),
                _ => (*wing, squads[p.squad]),
            };
            (p.id, Spot { role: p.role, wing, squad })
        }).collect())
    }
    /// Moves the pilots in the fleet to their seats and invites the others straight into theirs.
    pub fn arrange(&mut self, name: &str) {
        if !self.data.layouts.contains_key(name) {
            return;
        }
        let before = self.told;
        let Some(token) = self.act() else { return };
        let positions = match self.positions(name, &token) {
            Ok(p) => p,
            Err(e) => return self.fail(format!("The layout could not be used: {}", e.text)),
        };
        let mut moves: Vec<(u64, Spot)> = positions.iter().filter(|(id, to)| self.members.iter().any(|m| m.id == **id && !m.is_at(**to))).map(|(id, to)| (*id, *to)).collect();
        // plain members first, so the seats of commanders are free before the new ones come
        moves.sort_by_key(|m| m.1.role != Role::Member);
        let mut moved = vec![];
        for (id, to) in &moves {
            let Some(token) = self.act() else { break };
            let holder = self.members.iter().find(|m| to.role != Role::Member && m.id != *id && m.is_at(*to) && moves.iter().any(|o| o.0 == m.id)).map(|m| m.id);
            let mut result = Ok(());
            if let Some(holder) = holder {
                // two commanders change places: one waits as a plain member until its own move
                result = self.wings(&token).and_then(|w| {
                    let wait = w.first().and_then(|(wing, squads)| Some(Spot { role: Role::Member, wing: *wing, squad: *squads.first()? }));
                    wait.map_or(Ok(()), |to| self.move_pilot(&token, holder, to))
                });
            }
            match result.and_then(|_| self.move_pilot(&token, *id, *to)) {
                Ok(()) => moved.push(*id),
                Err(e) => {
                    self.fail(format!("{} could not be moved: {}", self.data.name(*id), e.text));
                    if self.gives_up(&e) {
                        break;
                    }
                }
            }
        }
        let left = moves.len() - moved.len();
        if left == 0 {
            self.done("Moved", &moved, "", 0);
        }
        let rest: Vec<u64> = positions.keys().copied().filter(|id| !self.pending.contains_key(id)).collect();
        let told = self.told;
        self.invite_to(&rest, Some(positions));
        // the newest message is the one that is seen, so a problem comes last
        if left > 1 || left > 0 && (!moved.is_empty() || self.told != told) {
            self.done("Moved", &moved, "", left);
        }
        self.idle(before, "Everybody in the fleet has the right seat");
    }
    pub fn invite(&mut self, ids: &[u64]) {
        self.invite_to(ids, None);
    }
    fn invite_to(&mut self, ids: &[u64], positions: Option<BTreeMap<u64, Spot>>) {
        if self.boss.is_none() {
            return self.fail(self.no_boss());
        }
        let mut wanted: Vec<u64> = vec![];
        for id in ids {
            if !self.is_inside(*id) && !wanted.contains(id) {
                wanted.push(*id);
            }
        }
        if wanted.is_empty() {
            return;
        }
        self.learn_names(wanted.iter().copied());
        let Some(token) = self.act() else { return };
        let name = self.data.layout.clone();
        let seats: Vec<u64> = self.data.layouts.get(&name).into_iter().flat_map(|l| &l.pilots).map(|p| p.id).collect();
        // wings and squads of the layout in use are made only when somebody needs them
        let mut problem = None;
        let positions = match positions {
            Some(p) => p,
            None if wanted.iter().any(|id| seats.contains(id)) => self.positions(&name, &token).unwrap_or_else(|e| {
                problem = Some(format!("The layout could not be used: {}", e.text));
                BTreeMap::new()
            }),
            None => BTreeMap::new(),
        };
        let mut others = PLAIN;
        if wanted.iter().any(|id| !positions.contains_key(id)) {
            let move_boss = self.boss.is_some_and(|b| !seats.contains(&b));
            others = self.beside_boss(&token, move_boss);
        }
        let path = format!("/fleets/{}/members", self.fleet);
        let all = wanted.len();
        let mut sent = vec![];
        for id in wanted {
            let Some(token) = self.act() else { break };
            let to = positions.get(&id).copied().unwrap_or(others);
            let mut ask = |to: Spot| {
                let mut body = to.json();
                body["character_id"] = id.into();
                self.esi("POST", &path, &token, Some(body))
            };
            let mut result = ask(to);
            if result.as_ref().is_err_and(|e| !e.stops() && !matches!(e.status, 500..=504)) && to.role != Role::Member {
                // somebody else has this seat, not a fault of the server: invite as a plain member
                result = ask(if to.squad < 0 { PLAIN } else { Spot { role: Role::Member, ..to } });
            }
            match result {
                Ok(_) => {
                    self.pending.insert(id, self.now());
                    sent.push(id);
                }
                Err(e) => {
                    self.fail(format!("{} could not be invited: {}", self.data.name(id), e.text));
                    if self.gives_up(&e) {
                        break;
                    }
                }
            }
        }
        // who accepts is seen soon, also without a fleet page
        self.next_poll = self.next_poll.min(self.next()).max(self.quiet);
        if !sent.is_empty() || all > 1 {
            self.done("Invited", &sent, ", waiting for Accept", all - sent.len());
        }
        if let Some(p) = problem {
            self.fail(p);
        }
    }
    pub fn invite_name(&mut self, name: &str) {
        if let Some(id) = self.find(name) {
            if self.is_inside(id) {
                self.fail(format!("{} is in the fleet already", self.data.name(id)));
            }
            self.invite(&[id]);
        }
    }
    /// Never kicks the boss.
    pub fn kick(&mut self, ids: &[u64]) {
        if self.boss.is_none() {
            return self.fail(self.no_boss());
        }
        // the rest of a group, after some could not be kicked the first time: all of them come back together
        let mut out: Vec<u64> = self.last_kicked.iter().copied().filter(|id| ids.contains(id) && !self.is_inside(*id)).collect();
        let ids: BTreeSet<u64> = ids.iter().copied().filter(|id| Some(*id) != self.boss && self.is_inside(*id)).collect();
        if ids.is_empty() {
            return;
        }
        let all = ids.len();
        let (mut gone, mut unsure) = (vec![], vec![]);
        for id in ids {
            let Some(token) = self.act() else { break };
            match self.esi("DELETE", &format!("/fleets/{}/members/{id}", self.fleet), &token, None) {
                Ok(_) => {
                    gone.push(id);
                    self.kicked.insert(id, self.now());
                }
                Err(e) => {
                    if e.temporary() || e.status == 404 {
                        unsure.push(id); // it can have worked all the same, now or the time before
                    }
                    self.fail(format!("{} could not be kicked: {}", self.data.name(id), e.text));
                    if self.gives_up(&e) {
                        break;
                    }
                }
            }
        }
        if !gone.is_empty() {
            for id in &gone {
                let now = self.now();
                self.data.history.entry(*id).and_modify(|h| h.last = now);
            }
            self.save();
            self.members.retain(|m| !gone.contains(&m.id));
            self.done("Kicked", &gone, "", all - gone.len());
            out.append(&mut gone);
            self.last_kicked = out;
        } else if all > 1 {
            self.done("Kicked", &[], "", all);
        }
        self.last_kicked.retain(|id| !unsure.contains(id));
        self.last_kicked.append(&mut unsure);
        self.kicked_from = self.fleet;
    }
    fn outside(&self) -> Vec<(u64, bool)> {
        let rest = self.pending.keys().filter(|id| !self.running.contains(id));
        self.running.iter().chain(rest).filter(|id| !self.is_inside(**id)).map(|id| (*id, self.pending.contains_key(id))).collect()
    }
    fn hotkey_group(&self) -> &[u64] {
        self.data.groups.get(&self.data.group).map_or(&[], Vec::as_slice)
    }
    /// The pilots of the last kick who are still outside, or else the group of the shortcuts.
    fn back(&self) -> Vec<u64> {
        let out = |ids: &[u64]| ids.iter().copied().filter(|id| !self.is_inside(*id)).collect::<Vec<_>>();
        Some(out(&self.last_kicked)).filter(|l| !l.is_empty()).unwrap_or_else(|| out(self.hotkey_group()))
    }
    /// Why nothing can be done with the fleet now.
    fn no_boss(&self) -> String {
        let ended = self.expired.first().map(|id| format!("The login of {} has ended. Log this character in again", self.data.name(*id)));
        let reason = match self.status {
            Status::NotBoss => "Your logged-in character is not the boss of its fleet. EVE reports a new boss up to a minute late",
            Status::Offline => "The EVE servers do not answer",
            _ => "No fleet found. Form a fleet in the game first. EVE reports a new one up to a minute late",
        };
        match ended {
            Some(e) if self.expired.len() == self.data.logins.len() => e,
            Some(e) if self.status != Status::Offline => format!("{reason}. {e}"),
            _ => reason.into(),
        }
    }
    /// The shortcuts work with a fresh list, also when it is read only rarely.
    pub fn command(&mut self, command: Command) {
        if self.boss.is_none() {
            self.refresh();
        } else {
            self.look_at_clients();
            if self.now() - self.loaded > 5 && self.now() >= self.quiet {
                self.fetch();
            }
        }
        if self.boss.is_none() {
            return self.fail(self.no_boss());
        }
        match command {
            Command::KickGroup if self.hotkey_group().is_empty() => self.fail("Choose the group for the shortcuts first, on the page Groups".into()),
            Command::KickGroup => {
                let ids = self.hotkey_group().to_vec();
                self.kick_group(&ids);
            }
            Command::InviteBack => self.invite_group(&self.back()),
            Command::InviteAll => self.invite_group(&self.outside().iter().map(|o| o.0).collect::<Vec<_>>()),
            Command::Arrange if self.data.layout.is_empty() => self.fail("Choose the layout for the invites first, on the page Layouts".into()),
            Command::Arrange => self.arrange(&self.data.layout.clone()),
        }
    }
    pub fn kick_group(&mut self, ids: &[u64]) {
        let told = self.told;
        self.kick(ids);
        if self.told == told {
            self.say("There is nobody to kick".into());
        }
    }
    /// Who must still accept an invite gets no second one.
    pub fn invite_group(&mut self, ids: &[u64]) {
        let told = self.told;
        self.invite(&ids.iter().copied().filter(|id| !self.pending.contains_key(id)).collect::<Vec<_>>());
        self.idle(told, "There is nobody to invite");
    }
    /// Says it when nothing had to be done.
    fn idle(&mut self, told: u64, text: &str) {
        if self.told == told {
            let waiting = if self.pending.is_empty() { String::new() } else { format!(", {} must still accept", self.pending.len()) };
            self.say(format!("{text}{waiting}"));
        }
    }

    // --- groups, folders, layouts, history ---

    /// Changes the saved lists.
    pub fn change(&mut self, f: impl Fn(&mut Data)) {
        f(&mut self.data);
        self.save();
    }
    pub fn save_layout(&mut self, name: &str) {
        if self.now() >= self.quiet {
            self.fetch(); // somebody can have been moved in the game just now
        }
        let Some(token) = self.act() else { return };
        let wings = match self.wings(&token) {
            Ok(w) => w,
            Err(e) => return self.fail(format!("The layout {name} could not be saved: {}", e.text)),
        };
        let known = |m: &Member| (m.wing <= 0 || wings.iter().any(|w| w.0 == m.wing)) && (m.squad <= 0 || wings.iter().any(|w| w.1.contains(&m.squad)));
        if !self.members.iter().all(known) {
            return self.fail(format!("The layout {name} could not be saved: the EVE servers do not know the newest squads yet. Try again in some seconds"));
        }
        let seats = self.members.iter().map(|m| Seat {
            id: m.id,
            role: m.role,
            wing: wings.iter().position(|w| w.0 == m.wing).unwrap_or(0),
            squad: wings.iter().find_map(|w| w.1.iter().position(|s| *s == m.squad)).unwrap_or(0),
        });
        self.set_layout("", name, Layout::new(wings.iter().map(|w| w.1.len()).collect(), seats.collect()));
    }
    pub fn set_layout(&mut self, old: &str, name: &str, layout: Layout) {
        self.data.set_layout(old, name, layout);
        self.save();
        self.layout_saved(name);
    }
    pub fn layout_saved(&mut self, name: &str) {
        if self.unsaved || self.locked {
            self.fail(format!("The layout {name} is not on the disk yet: the fleet file cannot be saved"));
        } else {
            self.say(format!("Layout {name} saved"));
        }
    }
    /// Takes over everything that PochvenFleetMaker has saved. What is here already can be newer and stays.
    pub fn take_over(&mut self, from: &Value) {
        fn fill<K: Ord, V>(to: &mut BTreeMap<K, V>, from: BTreeMap<K, V>) {
            from.into_iter().for_each(|(k, v)| _ = to.entry(k).or_insert(v));
        }
        let d = Data::read(from);
        let n = d.logins.len();
        fill(&mut self.data.logins, d.logins);
        fill(&mut self.data.history, d.history);
        fill(&mut self.data.groups, d.groups);
        fill(&mut self.data.folders, d.folders);
        fill(&mut self.data.layouts, d.layouts);
        self.data.names.extend(d.names);
        self.data.ids.extend(d.ids.into_iter().filter(|i| i.1 != 0));
        for (to, from) in [(&mut self.data.layout, d.layout), (&mut self.data.group, d.group)] {
            if to.is_empty() {
                *to = from;
            }
        }
        self.save();
        self.say(format!("Taken over from PochvenFleetMaker. Logins: {n}, groups: {}, layouts: {}", self.data.groups.len(), self.data.layouts.len()));
        self.refresh();
    }

    fn state(&self) -> State {
        let mut data = self.data.clone();
        data.logins.values_mut().for_each(|l| l.refresh.clear());
        State {
            status: self.status,
            boss: self.boss,
            members: self.members.clone(),
            outside: self.outside(),
            clients: self.running.len(),
            back: self.back().iter().filter(|id| !self.pending.contains_key(id)).count(),
            log: self.log.clone(),
            data,
            expired: self.expired.clone(),
        }
    }
    /// How long nothing has to be done.
    fn rest(&self) -> Duration {
        let watched = WATCHED.load(Relaxed);
        let s = match self.boss {
            _ if self.data.logins.is_empty() => 3600,
            // more clients can be running
            Some(_) => (self.next_poll - self.now()).min(5),
            None if watched => 5,
            None => 3600,
        };
        Duration::from_secs(s.clamp(1, if self.unsaved { 5 } else { 3600 }) as u64)
    }

    // --- login in the browser ---

    pub fn login(&mut self) {
        let mut l = lock(&LISTENER);
        if !l.open {
            let server = match TcpListener::bind(("127.0.0.1", PORT)).and_then(|s| s.set_nonblocking(true).map(|_| s)) {
                Ok(s) => s,
                Err(_) => return self.fail("The login needs port 8766, which is taken. Close PochvenFleetMaker or restart the PC, and try again".into()),
            };
            l.open = true;
            std::thread::spawn(move || listen(server));
        }
        let (Some(state), Some(verifier)) = (net::random(24), net::random(48)) else { return };
        let challenge = net::for_url(&net::sha256(verifier.as_bytes()));
        let opened = net::browse(&format!(
            "{SSO}/authorize?response_type=code&redirect_uri={}&client_id={}&scope={}&state={state}&code_challenge={challenge}&code_challenge_method=S256",
            net::quote(CALLBACK), net::quote(&self.client_id()), net::quote(SCOPES)
        ));
        l.waiting.push((state, verifier));
        l.until = Some(Instant::now() + Duration::from_secs(600));
        if !opened {
            self.fail("The browser could not be opened".into());
        }
    }
}
/// '150/15m' = 150 requests in 15 minutes: seconds for each one.
fn seconds_each(limit: &str) -> f64 {
    let read = || {
        let (count, time) = limit.split_once('/')?;
        let (n, unit) = time.split_at_checked(time.len().checked_sub(1)?)?;
        let unit = match unit {
            "s" => 1.0,
            "m" => 60.0,
            "h" => 3600.0,
            _ => return None,
        };
        Some(n.parse::<u32>().ok()? as f64 * unit / count.parse::<u32>().ok().filter(|c| *c > 0)? as f64)
    };
    read().unwrap_or(0.0)
}
/// Character of an access token that came straight from the login server.
fn owner(got: &Value) -> Option<(u64, String)> {
    let claims: Value = serde_json::from_slice(&net::from_base64(got["access_token"].as_str()?.split('.').nth(1)?)?).ok()?;
    Some((claims["sub"].as_str()?.rsplit(':').next()?.parse().ok()?, claims["name"].as_str()?.into()))
}

/// Waits for the browser after a login.
struct Listener {
    open: bool,
    /// Logins that were started: state and PKCE verifier.
    waiting: Vec<(String, String)>,
    until: Option<Instant>,
}
static LISTENER: Mutex<Listener> = Mutex::new(Listener { open: false, waiting: vec![], until: None });

fn listen(server: TcpListener) {
    loop {
        if let Ok((s, _)) = server.accept() {
            // a browser can open a connection and never use it
            std::thread::spawn(move || answer(s));
            continue;
        }
        let mut l = lock(&LISTENER);
        if l.waiting.is_empty() || l.until.is_none_or(|u| Instant::now() > u) {
            l.waiting.clear();
            l.open = false;
            drop(server);
            return;
        }
        drop(l);
        std::thread::sleep(Duration::from_millis(100));
    }
}
fn answer(mut s: TcpStream) {
    _ = s.set_nonblocking(false);
    _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let (mut got, mut part) = (vec![], [0u8; 2048]);
    while got.len() < 16_384 && !got.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut part) {
            Ok(n) if n > 0 => got.extend_from_slice(&part[..n]),
            _ => return,
        }
    }
    let got = String::from_utf8_lossy(&got).into_owned();
    let path = got.strip_prefix("GET ").and_then(|r| r.split(' ').next()).unwrap_or("");
    let (status, text) = match path.strip_prefix("/callback") {
        Some(query) => ("200 OK", came_back(query, |code, verifier| {
            let (to, from) = mpsc::channel();
            run(true, move |d| {
                _ = to.send(d.finish_login(&code, &verifier));
                d.refresh();
            });
            from.recv_timeout(Duration::from_secs(90)).unwrap_or_else(|_| "The login is not finished yet. Look at the program.".into())
        })),
        None => ("404 Not Found", String::new()),
    };
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    let page = format!("<!doctype html><meta charset=utf-8><title>EVE-X-Preview</title><body style='background:#202020;color:#eee;font:18px Segoe UI,sans-serif;text-align:center;padding-top:20vh'>{text}");
    _ = write!(s, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}", page.len());
}
/// The browser is back from the login page with a code, or with an error.
fn came_back(query: &str, finish: impl FnOnce(String, String) -> String) -> String {
    let value = |key: &str| query.trim_start_matches('?').split('&').filter_map(|p| p.split_once('=')).find(|p| p.0 == key).map(|p| net::unquote(p.1));
    let state = value("state").unwrap_or_default();
    let started = {
        let mut l = lock(&LISTENER);
        l.waiting.iter().position(|w| w.0 == state).map(|i| l.waiting.remove(i))
    };
    match (started, value("code")) {
        (Some((_, verifier)), Some(code)) => finish(code, verifier),
        _ => "The login failed. Close this page and try again.".into(),
    }
}

// --- the thread and the window ---

type Job = Box<dyn FnOnce(&mut Desk) + Send>;
static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
static STATE: LazyLock<Mutex<Arc<State>>> = LazyLock::new(Default::default);
/// Jobs with requests that are not finished.
static BUSY: AtomicUsize = AtomicUsize::new(0);
type Change = Arc<dyn Fn(&mut Data) + Send + Sync>;
/// Changes of the lists that the thread has not made yet, because it is busy. The window shows them at once.
static CHANGES: Mutex<VecDeque<Change>> = Mutex::new(VecDeque::new());
/// The program is about to end: only save what is waiting.
static ENDING: AtomicBool = AtomicBool::new(false);
/// The window shows the fleet, so it has to be up to date.
static WATCHED: AtomicBool = AtomicBool::new(false);

pub fn start(dir: &Path) {
    let (to, from) = mpsc::channel::<Job>();
    if JOBS.set(to).is_err() {
        return;
    }
    let clients = || lock(&CLIENTS).iter().filter(|c| c.2).map(|c| c.1.clone()).collect();
    let mut desk = Desk::new(dir, Box::new(request), Box::new(clients), Box::new(crate::logs::now_utc));
    show(&desk);
    std::thread::spawn(move || loop {
        match from.recv_timeout(desk.rest()) {
            Ok(job) => job(&mut desk),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if desk.unsaved {
                    desk.save();
                }
                desk.poll();
                show(&desk);
            }
            Err(_) => return,
        }
    });
}
/// Like `net::request`, but an answer that does not come cannot keep the changes from being saved at the end.
fn request(method: &str, url: &str, headers: &str, body: &[u8]) -> Result<Reply, String> {
    let (to, from) = mpsc::channel();
    let (method, url, headers, body) = (method.to_string(), url.to_string(), headers.to_string(), body.to_vec());
    std::thread::Builder::new().spawn(move || to.send(net::request(&method, &url, &headers, &body))).map_err(|e| e.to_string())?;
    let mut left = 10;
    loop {
        match from.recv_timeout(Duration::from_millis(100)) {
            Ok(r) => return r,
            Err(mpsc::RecvTimeoutError::Timeout) if left > 0 => left -= ENDING.load(Relaxed) as i32,
            Err(_) => return Err("the request was not finished".into()),
        }
    }
}
/// The program ends: waits a moment until everything is saved.
pub fn finish() {
    ENDING.store(true, Relaxed);
    let (to, from) = mpsc::channel();
    run(false, move |d| {
        d.seen();
        if d.unsaved {
            d.save();
        }
        _ = to.send(());
    });
    _ = from.recv_timeout(Duration::from_millis(2500));
}
fn show(desk: &Desk) {
    let new = desk.state();
    let mut now = lock(&STATE);
    if **now != new {
        *now = Arc::new(new);
        drop(now);
        post(APP_FLEET, 0, 0);
    }
}
pub fn state() -> Arc<State> {
    let waiting = lock(&CHANGES);
    let mut state = lock(&STATE).clone();
    if !waiting.is_empty() {
        let data = &mut Arc::make_mut(&mut state).data;
        waiting.iter().for_each(|f| f(data));
    }
    state
}
/// Changes the saved lists.
pub fn change(f: impl Fn(&mut Data) + Send + Sync + 'static) {
    let f: Change = Arc::new(f);
    lock(&CHANGES).push_back(Arc::clone(&f));
    run(false, move |d| {
        d.change(&*f);
        let mut waiting = lock(&CHANGES);
        show(d);
        waiting.pop_front();
    });
}
/// Runs something on the thread of the fleet. `slow` = it needs the internet, the window shows that it is working.
pub fn run(slow: bool, job: impl FnOnce(&mut Desk) + Send + 'static) {
    let Some(jobs) = JOBS.get() else { return };
    BUSY.fetch_add(slow as usize, Relaxed);
    let job = move |d: &mut Desk| {
        job(d);
        show(d);
        BUSY.fetch_sub(slow as usize, Relaxed);
        post(APP_FLEET, 0, 0);
    };
    if jobs.send(Box::new(job)).is_err() {
        BUSY.store(0, Relaxed);
    }
}
pub fn busy() -> bool {
    BUSY.load(Relaxed) > 0
}
/// A shortcut. The result is shown next to the mouse, because the window is usually not open.
pub fn shortcut(command: Command) {
    run(true, move |d| {
        let told = d.told;
        d.command(command);
        if d.told != told {
            show(d);
            post(APP_FLEET, 1, 0);
        }
    });
}
pub fn watch(on: bool) {
    if WATCHED.swap(on, Relaxed) != on && on {
        run(false, |d| d.look());
    }
}
/// What PochvenFleetMaker has saved on this PC.
pub fn fleet_maker_data() -> Option<Value> {
    let path = PathBuf::from(std::env::var_os("APPDATA")?).join("PochvenFleetMaker").join("data.json");
    serde_json::from_slice(&std::fs::read(path).ok()?).ok().filter(Value::is_object)
}
/// A shortcut of PochvenFleetMaker ("Ctrl+Alt+F8") the way this program writes it ("^!F8").
pub fn fleet_maker_shortcut(text: &str) -> String {
    let mut parts: Vec<&str> = text.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    let Some(key) = parts.pop() else { return String::new() };
    let signs: String = parts.iter().filter_map(|p| ["Ctrl", "Alt", "Shift", "Win"].iter().position(|m| m.eq_ignore_ascii_case(p))).map(|i| ['^', '!', '+', '#'][i]).collect();
    // there a mouse button keeps its use in the game
    let key = match key {
        "Mouse3" => "~MButton",
        "Mouse4" => "~XButton1",
        "Mouse5" => "~XButton2",
        k => k,
    };
    match key.strip_prefix('~') {
        Some(k) => format!("~{signs}{k}"),
        None => signs + key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicI64;

    /// The part of ESI the program uses, with one fleet. Pilots 1000 to 1019 exist, "Pilot 0" to "Pilot 19".
    #[derive(Default)]
    struct Game {
        boss: u64,
        wings: Vec<(i64, Vec<i64>)>,
        rows: Vec<Value>,
        /// An old copy that is sent instead of the member list.
        old: Option<Vec<Value>>,
        invites: Vec<Value>,
        moves: Vec<Value>,
        /// Requests with this in the address fail with the status.
        broken: Option<(&'static str, u32)>,
        /// The real game refuses a seat that somebody still has.
        strict: bool,
        calls: Vec<String>,
        time: i64,
    }
    const NEW: i64 = 1_000_000;
    fn row(id: u64, role: &str, wing: i64, squad: i64, time: i64) -> Value {
        let s = time.rem_euclid(86_400);
        let joined = format!("1970-01-{:02}T{:02}:{:02}:{:02}Z", time / 86_400 + 1, s / 3600, s / 60 % 60, s % 60);
        json!({"character_id": id, "role": role, "wing_id": wing, "squad_id": squad, "ship_type_id": 587, "solar_system_id": 30_000_142, "join_time": joined})
    }
    impl Game {
        fn new(inside: u64) -> Self {
            let rows = (1000..1000 + inside).map(|id| row(id, if id == 1000 { "fleet_commander" } else { "squad_member" }, if id == 1000 { -1 } else { 10 }, if id == 1000 { -1 } else { 100 }, NEW - 500));
            Game { boss: 1000, wings: vec![(10, vec![100])], rows: rows.collect(), time: NEW, ..Game::default() }
        }
        fn accept(&mut self, id: u64) {
            let i = self.invites.iter().rposition(|i| i["character_id"] == id).unwrap();
            let v = self.invites[i].clone();
            self.rows.push(row(id, v["role"].as_str().unwrap(), v["wing_id"].as_i64().unwrap_or(10), v["squad_id"].as_i64().unwrap_or(-1), self.time));
        }
        fn send(&mut self, method: &str, url: &str, headers: &str, body: &[u8]) -> Result<Reply, String> {
            self.calls.push(format!("{method} {url}"));
            let ok = |v: Value| Ok(Reply { status: 200, headers: "HTTP/1.1 200 OK\r\nx-ratelimit-limit: 3600/15m\r\n".into(), body: if v.is_null() { vec![] } else { v.to_string().into_bytes() } });
            let bad = |status: u32| Ok(Reply { status, headers: String::new(), body: br#"{"error": "test"}"#.to_vec() });
            if let Some((_, status)) = self.broken.filter(|b| url.contains(b.0)) {
                return if status == 0 { Err("no answer in time".into()) } else { bad(status) };
            }
            let data: Value = serde_json::from_slice(body).unwrap_or_default();
            if url.ends_with("/token") {
                let form = String::from_utf8_lossy(body).into_owned();
                assert!(form.contains(&format!("client_id={CLIENT_ID}")), "{form}");
                let id = form.split("refresh_token=token%20").nth(1).map_or("1001", |r| r.split('&').next().unwrap()).to_string();
                let claims = net::for_url(format!(r#"{{"sub": "CHARACTER:EVE:{id}", "name": "Pilot {}"}}"#, id.parse::<u64>().unwrap() - 1000).as_bytes());
                return ok(json!({"access_token": format!("x.{claims}.y"), "refresh_token": format!("token {id}"), "expires_in": 1199}));
            }
            let path = url.strip_prefix(ESI).unwrap();
            if path == "/universe/ids" {
                let found = |n: &Value| n.as_str()?.to_lowercase().strip_prefix("pilot ")?.parse::<u64>().ok().filter(|n| *n < 20);
                return ok(json!({"characters": data.as_array().unwrap().iter().filter_map(found).map(|n| json!({"id": 1000 + n, "name": format!("Pilot {n}")})).collect::<Vec<_>>()}));
            }
            if path == "/universe/names" {
                return ok(data.as_array().unwrap().iter().map(|id| json!({"id": id, "name": match id.as_u64().unwrap() { 587 => "Rifter".into(), 30_000_142 => "Jita".into(), id => format!("Pilot {}", id - 1000) }})).collect());
            }
            assert!(headers.contains("Authorization: Bearer x."), "{headers}");
            let parts: Vec<&str> = path.split('/').skip(1).collect();
            let free = |rows: &[Value], id: u64, v: &Value| v["role"] == "squad_member" || !rows.iter().any(|r| r["character_id"] != id && r["role"] == v["role"] && ["wing_id", "squad_id"].iter().all(|k| r[k] == v.get(k).cloned().unwrap_or((-1).into())));
            match (method, &parts[..]) {
                ("GET", ["characters", id, "fleet"]) => {
                    if self.rows.iter().any(|r| r["character_id"].as_u64() == id.parse().ok()) { ok(json!({"fleet_id": 77, "fleet_boss_id": self.boss})) } else { bad(404) }
                }
                ("GET", ["fleets", "77", "members"]) => ok(self.old.clone().unwrap_or(self.rows.clone()).into()),
                ("POST", ["fleets", "77", "members"]) => {
                    let id = data["character_id"].as_u64().unwrap();
                    if id == 1019 || self.strict && !free(&self.rows, id, &data) {
                        return bad(422);
                    }
                    self.invites.push(data);
                    ok(Value::Null)
                }
                ("PUT", ["fleets", "77", "members", id]) => {
                    let id: u64 = id.parse().unwrap();
                    if self.strict && !free(&self.rows, id, &data) {
                        return bad(422);
                    }
                    let r = self.rows.iter_mut().find(|r| r["character_id"] == id).unwrap();
                    for k in ["role", "wing_id", "squad_id"] {
                        r[k] = data.get(k).cloned().unwrap_or((-1).into());
                    }
                    self.moves.push(data);
                    ok(Value::Null)
                }
                ("DELETE", ["fleets", "77", "members", id]) => {
                    self.rows.retain(|r| r["character_id"].as_u64() != id.parse().ok());
                    ok(Value::Null)
                }
                ("GET", ["fleets", "77", "wings"]) => ok(self.wings.iter().map(|w| json!({"id": w.0, "squads": w.1.iter().map(|s| json!({"id": s})).collect::<Vec<_>>()})).collect()),
                ("POST", ["fleets", "77", "wings"]) => {
                    let id = 10 + self.wings.len() as i64;
                    self.wings.push((id, vec![]));
                    ok(json!({"wing_id": id}))
                }
                ("POST", ["fleets", "77", "wings", wing, "squads"]) => {
                    let w = self.wings.iter_mut().find(|w| w.0.to_string() == *wing).unwrap();
                    let id = w.0 * 10 + w.1.len() as i64;
                    w.1.push(id);
                    ok(json!({"squad_id": id}))
                }
                _ => panic!("{method} {path}"),
            }
        }
    }
    struct Test {
        d: Desk,
        game: Arc<Mutex<Game>>,
        time: Arc<AtomicI64>,
    }
    impl Test {
        /// 20 running clients, 12 of them in the fleet, 8 of these in the group for the shortcuts.
        fn new(name: &str) -> Self {
            let mut t = Self::empty(name);
            for id in 1000..1020 {
                t.d.data.names.insert(id, format!("Pilot {}", id - 1000));
            }
            t.d.data.logins.insert(1000, Login { name: "Pilot 0".into(), refresh: net::protect("token 1000").unwrap() });
            t.d.data.groups.insert("Out 8".into(), (1004..1012).collect());
            t.d.data.group = "Out 8".into();
            t.d.options.boss = Some(Role::Wing);
            t.d.refresh();
            t
        }
        fn empty(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("lps-fleet-{name}-{}", std::process::id()));
            _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let (game, time) = (Arc::new(Mutex::new(Game::new(12))), Arc::new(AtomicI64::new(NEW)));
            let (g, t) = (game.clone(), time.clone());
            let d = Desk::new(&dir, Box::new(move |m, u, h, b| lock(&g).send(m, u, h, b)), Box::new(|| (0..20).map(|n| format!("Pilot {n}")).collect()), Box::new(move || t.load(Relaxed)));
            Test { d, game, time }
        }
        fn game(&self) -> std::sync::MutexGuard<'_, Game> {
            lock(&self.game)
        }
        fn later(&self, s: i64) {
            let now = self.time.fetch_add(s, Relaxed) + s;
            self.game().time = now;
        }
        fn poll(&mut self) {
            self.d.next_poll = 0;
            self.d.poll();
        }
        /// Role, wing and squad in the game.
        fn seats<const N: usize>(&self, ids: [u64; N]) -> [(String, i64, i64); N] {
            let game = self.game();
            ids.map(|id| {
                let r = game.rows.iter().find(|r| r["character_id"] == id).unwrap();
                (r["role"].as_str().unwrap().into(), r["wing_id"].as_i64().unwrap(), r["squad_id"].as_i64().unwrap())
            })
        }
        fn invited(&self) -> Vec<u64> {
            self.game().invites.iter().map(|i| i["character_id"].as_u64().unwrap()).collect()
        }
        fn inside(&self) -> Vec<u64> {
            self.d.members.iter().map(|m| m.id).collect()
        }
        fn fails(&self) -> usize {
            self.d.log.iter().filter(|e| e.bad).count()
        }
    }
    impl Drop for Test {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(self.d.path.parent().unwrap());
        }
    }
    fn member(id: u64, role: Role, wing: usize, squad: usize) -> Seat {
        Seat { id, role, wing, squad }
    }

    #[test]
    fn finds_the_boss() {
        let mut t = Test::new("boss");
        assert_eq!((t.d.status, t.d.boss, t.d.members.len()), (Status::Ok, Some(1000), 12));
        assert_eq!(t.d.outside(), (1012..1020).map(|id| (id, false)).collect::<Vec<_>>());
        assert_eq!((t.d.data.name(587), t.d.data.name(5)), ("Rifter".into(), "#5".into()));
        // in the fleet, but somebody else is the boss
        t.game().boss = 1001;
        t.d.refresh();
        assert_eq!((t.d.status, t.d.boss, t.d.members.len()), (Status::NotBoss, None, 0));
        // whoever of the logged-in characters is the boss counts
        t.d.data.logins.insert(1001, Login { name: "Pilot 1".into(), refresh: net::protect("token 1001").unwrap() });
        t.d.refresh();
        assert_eq!(t.d.boss, Some(1001));
        t.game().rows.clear();
        t.d.refresh();
        assert_eq!(t.d.status, Status::NoFleet);
        t.d.forget_login(1000);
        t.d.forget_login(1001);
        assert_eq!(t.d.status, Status::NoLogin);
    }
    #[test]
    fn nothing_is_sent_without_a_login() {
        let mut t = Test::empty("quiet");
        t.d.refresh();
        t.d.poll();
        t.d.look();
        t.d.command(Command::InviteAll);
        assert_eq!((t.game().calls.len(), t.d.status), (0, Status::NoLogin));
        // a file from another PC: Windows cannot read its logins here
        t.d.data.logins.insert(1000, Login { name: "Pilot 0".into(), refresh: "bm90IGEgdG9rZW4=".into() });
        t.d.refresh();
        t.d.poll();
        t.d.command(Command::InviteAll);
        assert_eq!((t.game().calls.len(), t.d.expired.len()), (0, 1));
    }
    #[test]
    fn logs_in() {
        let mut t = Test::empty("login");
        assert_eq!(t.d.finish_login("code", "verifier"), "Pilot 1 is logged in. You can close this page.");
        t.d.refresh();
        assert_eq!((t.d.status, t.d.data.logins[&1001].name.as_str()), (Status::NotBoss, "Pilot 1"));
        // it is on the disk, and not as plain text
        let saved = std::fs::read_to_string(&t.d.path).unwrap();
        assert!(!saved.contains("token 1001"));
        assert_eq!(Data::read(&serde_json::from_str(&saved).unwrap()), t.d.data);
        t.game().broken = Some(("/token", 400));
        assert_eq!(t.d.finish_login("code", "verifier"), "The login failed: test");
        // the login has ended
        t.d.tokens.clear();
        t.d.refresh();
        assert!(t.d.expired.contains(&1001) && t.d.status == Status::NoFleet);
        // saved on another PC
        t.game().broken = None;
        t.d.data.logins.get_mut(&1001).unwrap().refresh = "bm90IGEgdG9rZW4=".into();
        t.d.expired.clear();
        t.d.refresh();
        assert!(t.d.expired.contains(&1001));
    }
    #[test]
    fn another_application() {
        let mut t = Test::new("application");
        t.d.expired.insert(1019);
        t.d.set_options(Options::new("wing", format!(" {CLIENT_ID} ")));
        assert_eq!((t.d.tokens.len(), t.d.expired.len(), t.d.options.boss), (1, 1, Some(Role::Wing)));
        t.d.set_options(Options::new("", "another one".into()));
        assert_eq!((t.d.tokens.len(), t.d.expired.len()), (0, 0));
        t.game().broken = Some(("/token", 400));
        t.d.refresh();
        assert!(t.d.expired.contains(&1000) && t.d.status == Status::NoFleet);
        t.game().broken = None;
        t.d.set_options(Options::default());
        t.d.refresh();
        assert_eq!((t.d.expired.len(), t.d.status), (0, Status::Ok));
    }
    #[test]
    fn browser_comes_back() {
        lock(&LISTENER).waiting.push(("s1".into(), "v1".into()));
        let finish = |code: String, verifier: String| format!("{code}/{verifier}");
        assert!(came_back("?code=c&state=other", finish).contains("failed"));
        assert_eq!(came_back("?code=a%2Bb&state=s1", finish), "a+b/v1");
        assert!(came_back("?code=c&state=s1", finish).contains("failed")); // only once
        lock(&LISTENER).waiting.push(("s2".into(), "v2".into()));
        assert!(came_back("?error=access_denied&state=s2", finish).contains("failed"));
        assert!(lock(&LISTENER).waiting.is_empty());
        assert_eq!(owner(&json!({"access_token": "no.jwt"})), None);
    }
    #[test]
    fn invites_beside_the_boss() {
        let mut t = Test::new("invite");
        t.d.invite(&[1012, 1013, 1001]);
        assert_eq!(t.game().moves, [json!({"role": "wing_commander", "wing_id": 10})]);
        assert_eq!(t.game().invites[0], json!({"role": "squad_member", "wing_id": 10, "squad_id": 100, "character_id": 1012}));
        assert_eq!((t.invited(), &t.d.outside()[..3]), (vec![1012, 1013], &[(1012, true), (1013, true), (1014, false)][..]));
        t.game().accept(1012);
        t.poll();
        assert_eq!((t.d.pending.len(), t.d.members.len(), t.d.data.history[&1012].times), (1, 13, 1));
        // invites that are not answered end
        t.later(PENDING + 1);
        t.poll();
        assert!(t.d.pending.is_empty());
        // also when the clock of the PC is set back
        t.d.invite(&[1014]);
        t.later(-3600);
        t.poll();
        assert_eq!(t.d.pending.len(), 1);
        t.later(PENDING + 1);
        t.poll();
        assert!(t.d.pending.is_empty());
        // one that is refused is told, and not waiting
        t.d.invite(&[1019]);
        assert!(t.d.pending.is_empty() && t.d.log[0].bad && t.d.log[0].text.contains("Pilot 19"));
        // without moving the boss
        t.game().moves.clear();
        t.d.options.boss = None;
        t.d.invite(&[1014]);
        assert!(t.game().moves.is_empty());
        assert_eq!(t.game().invites.last().unwrap(), &json!({"role": "squad_member", "character_id": 1014}));
    }
    #[test]
    fn invites_by_name() {
        let mut t = Test::new("name");
        t.d.data.ids.insert("pilot 15".into(), 0); // was unknown before
        assert!(t.d.resolve(&["pilot 15".into()], false).is_empty());
        t.d.invite_name(" pilot 15 ");
        assert_eq!(t.invited(), [1015]);
        t.d.invite_name("Nobody");
        assert_eq!((t.invited().len(), t.d.log[0].text.as_str()), (1, "There is no character named Nobody"));
        t.d.add_name("pilot 15");
        assert_eq!(t.d.log[0].text, "Pilot 15 is in the list of pilots or has a seat");
        assert!(t.d.state().known().contains(&1015));
        // a running client whose character was unknown until now
        t.d.data.ids.insert("Pilot 13".into(), 0);
        t.d.look_at_clients();
        assert!(!t.d.running.contains(&1013));
        t.d.refresh();
        assert!(t.d.running.contains(&1013));
    }
    #[test]
    fn kicks_and_brings_back() {
        let mut t = Test::new("kick");
        t.d.kick(&[1000, 1001, 1015]);
        assert_eq!((t.inside().len(), t.inside().contains(&1000), t.inside().contains(&1001)), (11, true, false));
        t.d.command(Command::KickGroup);
        assert_eq!((t.inside(), t.d.log[0].text.as_str()), (vec![1000, 1002, 1003], "Kicked 8: Pilot 4, Pilot 5 and 6 more"));
        assert_eq!(t.d.state().back, 8);
        t.d.command(Command::InviteBack);
        assert_eq!(t.d.state().back, 0);
        t.d.command(Command::InviteBack); // sends nothing twice
        assert_eq!((t.invited(), t.d.log[0].text.as_str()), ((1004..1012).collect::<Vec<_>>(), "There is nobody to invite, 8 must still accept"));
        t.d.invite_group(&[1000, 1004]);
        t.d.kick_group(&[1004]);
        assert_eq!((t.invited().len(), t.d.log[1].text.as_str(), t.d.log[0].text.as_str()), (8, "There is nobody to invite, 8 must still accept", "There is nobody to kick"));
        t.d.command(Command::InviteAll);
        // 1019 is refused
        assert_eq!(t.invited()[8..], [1001, 1012, 1013, 1014, 1015, 1016, 1017, 1018]);
    }
    #[test]
    fn kicked_pilots_in_an_old_list() {
        let mut t = Test::new("cache");
        let old = t.game().rows.clone();
        t.d.command(Command::KickGroup);
        t.d.command(Command::InviteBack);
        t.game().old = Some(old);
        t.poll();
        // the list is 5 s old: that is no new visit
        assert_eq!((t.inside().len(), t.d.pending.len(), t.d.data.history[&1004].times), (4, 8, 1));
        t.game().old = None;
        t.later(2);
        t.game().accept(1004);
        t.poll();
        assert_eq!((t.inside().len(), t.d.data.history[&1004].times), (5, 2));
    }
    #[test]
    fn same_fleet_is_no_new_visit() {
        let mut t = Test::new("same");
        t.d.no_fleet();
        t.d.refresh();
        assert_eq!((t.d.data.history[&1001].times, t.d.log[0].text.as_str()), (1, "Fleet found, boss: Pilot 0"));
        t.game().rows.retain(|r| r["character_id"] != 1001);
        t.poll();
        assert_eq!(t.d.log[0].text, "Pilot 1 has left the fleet");
    }
    #[test]
    fn shortcuts_look_first() {
        let mut t = Test::new("fresh");
        // left in the game since the last look
        t.game().rows.retain(|r| r["character_id"] != 1004);
        t.later(60);
        t.d.command(Command::KickGroup);
        assert_eq!(t.d.last_kicked, (1005..1012).collect::<Vec<_>>());
        t.d.no_fleet();
        t.d.command(Command::InviteBack);
        assert_eq!((t.d.boss, t.invited().len()), (Some(1000), 7));
        t.game().rows.clear();
        t.d.no_fleet();
        t.d.command(Command::InviteAll);
        assert_eq!((t.invited().len(), t.d.log[0].bad), (7, true));
    }
    #[test]
    fn no_answer_keeps_the_fleet() {
        let mut t = Test::new("offline");
        t.game().broken = Some(("/fleet", 503));
        t.d.refresh();
        assert_eq!((t.d.boss, t.d.status), (Some(1000), Status::Ok));
        t.game().broken = Some(("/members", 0));
        t.poll();
        assert_eq!((t.d.quiet, t.d.next_poll, t.d.offline, t.fails()), (NEW + 15, NEW + 30, true, 1));
        // nothing is asked again while it waits, and it is told once
        let calls = t.game().calls.len();
        t.later(10);
        t.d.command(Command::KickGroup);
        t.d.poll();
        assert_eq!(t.game().calls[calls..].iter().filter(|c| c.starts_with("GET")).count(), 0);
        t.game().broken = Some(("/members", 420));
        t.poll();
        assert_eq!(t.d.next_poll, NEW + 70);
        assert_eq!(t.d.log.iter().filter(|e| e.text.contains("do not answer")).count(), 1);
        t.game().broken = None;
        t.poll();
        t.poll();
        assert_eq!((t.d.log[0].text.as_str(), t.d.log.iter().filter(|e| e.text.contains("answer again")).count()), ("The EVE servers answer again", 1));
        // another boss: ESI still tells the old one
        t.game().broken = Some(("/members", 404));
        t.poll();
        assert_eq!((t.d.boss, t.d.log[0].text.as_str()), (None, "Pilot 0 is not the boss of the fleet any more"));
        t.game().broken = None;
        t.d.refresh();
        // the fleet ended while nobody answered
        t.game().broken = Some(("/members", 0));
        t.poll();
        let rows = std::mem::take(&mut t.game().rows);
        t.game().broken = Some(("/members", 404));
        t.poll();
        assert_eq!((t.d.boss, t.d.offline, t.d.log[0].text.as_str()), (None, false, "Pilot 0 is not in a fleet any more"));
        t.game().rows = rows;
        t.game().broken = Some(("/fleet", 503));
        t.d.refresh();
        assert_eq!(t.d.status, Status::Offline);
        t.d.forget_login(1000);
        t.d.invite(&[1012]);
        assert_eq!(t.d.status, Status::NoLogin);
    }
    #[test]
    fn an_ended_login_is_no_ended_fleet() {
        let mut t = Test::new("ended while away");
        t.game().broken = Some(("/members", 0));
        t.poll();
        t.d.tokens.clear();
        t.game().broken = Some(("/token", 400));
        t.poll();
        assert_eq!((t.d.boss, t.d.log[0].text.as_str()), (None, "The EVE servers answer again"));
    }
    #[test]
    fn stops_when_the_servers_do_not_answer() {
        let mut t = Test::new("stops");
        let calls = |t: &Test, kind: &str| t.game().calls.iter().filter(|c| c.starts_with(kind)).count();
        t.game().broken = Some(("/members", 429));
        t.d.command(Command::KickGroup);
        t.d.invite(&[1012, 1013, 1014]);
        // one try each: a kick, the seat of the boss and an invite; the kick and the invite also tell for how many
        assert_eq!((calls(&t, "DELETE"), calls(&t, "PUT"), calls(&t, "POST https://esi.evetech.net/fleets"), t.fails()), (1, 1, 1, 5));
        assert_eq!((t.d.log[0].text.as_str(), t.d.log[3].text.as_str()), ("Not invited: 3. Pilot 12 could not be invited: test", "Not kicked: 8. Pilot 4 could not be kicked: test"));
        // one refused pilot stops nobody else
        t.game().broken = Some(("/members/1004", 520));
        t.d.command(Command::KickGroup);
        assert_eq!((calls(&t, "DELETE"), t.inside()), (9, (1000..1005).collect()));
        // names have a pause of their own
        t.game().broken = Some(("/universe", 0));
        t.later(60);
        t.d.command(Command::KickGroup);
        assert_eq!((t.d.loaded, t.inside()), (NEW + 60, (1000..1004).collect()));
        // also a name that was unknown some time ago
        for _ in 0..2 {
            t.d.invite_name("Pilot 13x");
            assert!(t.d.log[0].text.contains("do not answer"));
            t.d.data.ids.insert("Pilot 13x".into(), 0);
        }
    }
    #[test]
    fn says_why_nothing_happens() {
        let mut t = Test::new("why");
        t.d.command(Command::Arrange);
        assert!(t.d.log[0].text.starts_with("Choose the layout"));
        t.d.data.group.clear();
        t.d.command(Command::KickGroup);
        assert_eq!(t.d.log[0].text, "Choose the group for the shortcuts first, on the page Groups");
        // the same problem twice in one second
        t.d.data.group = "Out 8".into();
        t.game().broken = Some(("/members/", 420));
        for _ in 0..2 {
            t.d.command(Command::KickGroup);
            assert!(t.d.log[1].text.starts_with("Pilot 4 could not be kicked"), "{}", t.d.log[1].text);
            assert_eq!((t.d.log[0].text.as_str(), t.d.log[0].bad), (format!("Not kicked: 8. {}", t.d.log[1].text).as_str(), true));
        }
        // the servers do not reach the game: not all 8 are tried, which could take minutes
        t.game().broken = Some(("/members/", 504));
        t.game().calls.clear();
        t.d.command(Command::KickGroup);
        assert_eq!(t.game().calls.iter().filter(|c| c.starts_with("DELETE")).count(), 2);
        assert!(t.d.log[0].text.starts_with("Not kicked: 8"));
        // the fleet has ended since the last look
        t.game().rows.clear();
        t.game().broken = Some(("/members", 404));
        t.later(60);
        t.d.command(Command::InviteAll);
        assert_eq!((t.d.log[0].text.as_str(), t.d.boss), ("No fleet found. Form a fleet in the game first. EVE reports a new one up to a minute late", None));
        t.game().broken = Some(("/token", 400));
        t.d.tokens.clear();
        t.d.command(Command::InviteAll);
        assert!(t.d.log[0].text.starts_with("The login of Pilot 0 has ended"));
    }
    #[test]
    fn new_wings_are_not_made_twice() {
        let mut t = Test::new("wings");
        t.d.set_layout("", "L", Layout::new(vec![1, 1], vec![member(1001, Role::Member, 1, 0)]));
        t.d.arrange("L");
        // ESI sends the list from before for some seconds
        t.game().wings.truncate(1);
        t.d.arrange("L");
        t.d.save_layout("Now");
        assert_eq!((t.game().wings.len(), &t.d.data.layouts["Now"].pilots[1]), (1, &member(1001, Role::Member, 1, 0)));
        t.later(6);
        t.d.arrange("L");
        assert_eq!(t.game().wings.len(), 2);
    }
    #[test]
    fn another_boss_and_another_fleet() {
        let mut t = Test::new("other");
        t.d.invite(&[1012]);
        // the known boss is out, and the other login cannot be asked
        t.d.data.logins.insert(1001, Login { name: "Pilot 1".into(), refresh: net::protect("token 1001").unwrap() });
        t.game().rows.retain(|r| r["character_id"] != 1000);
        t.game().broken = Some(("/characters/1001", 503));
        t.later(30);
        t.d.refresh();
        assert_eq!((t.d.boss, t.d.status, t.d.data.history[&1002].last), (None, Status::Offline, NEW));
        *t.game() = Game::new(3);
        t.d.refresh();
        assert_eq!((t.d.boss, t.d.pending.len()), (Some(1000), 0)); // the invite was to the fleet before
        // a token that is refused is not used again
        t.game().broken = Some(("/members", 401));
        t.d.next_poll = 0;
        t.d.poll();
        assert!(!t.d.tokens.contains_key(&1000));
    }
    #[test]
    fn unreadable_file_is_not_replaced() {
        let mut t = Test::new("locked");
        let path = t.d.path.clone();
        t.d.save();
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap(); // cannot be read as a file
        let mut d = Desk::new(path.parent().unwrap(), Box::new(|_, _, _, _| Err(String::new())), Box::new(Vec::new), Box::new(|| 0));
        d.save();
        assert!(d.locked && d.log.len() == 1 && path.is_dir());
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, b"\xEF\xBB\xBF{\"groups\": {\"A\": [1]}, \"ids\": {\"new\": 0, \"b\": 2}}").unwrap();
        let d = Desk::new(path.parent().unwrap(), Box::new(|_, _, _, _| Err(String::new())), Box::new(Vec::new), Box::new(|| 0));
        assert_eq!((d.data.groups.len(), d.data.ids.len(), d.log.len()), (1, 1, 0));
    }
    #[test]
    fn folders() {
        let mut t = Test::empty("folders");
        t.d.data.set_folder("", "Logi");
        t.d.data.move_to_folder(1001, "Logi");
        t.d.data.set_folder("Logi", "Logistics");
        t.d.data.set_folder("Logi", "Logistics"); // clicked twice
        t.d.data.move_to_folder(1001, "Logi"); // it has another name now
        assert_eq!(t.d.data.folders, Lists::from([("Logistics".into(), vec![1001])]));
        t.d.data.move_to_folder(1001, "");
        assert!(t.d.data.folders["Logistics"].is_empty());
        t.d.data.set_folder("Logistics", "");
        assert!(t.d.data.folders.is_empty());
        for by_hand in [true, false] {
            t.d.data = Data { names: [(1001, "Pilot".into())].into(), folders: [("Logi".into(), vec![1001])].into(), ..Data::default() };
            if by_hand { t.d.data.move_to_folder(1001, "") } else { t.d.data.set_folder("Logi", "") }
            assert_eq!(State { data: t.d.data.clone(), ..State::default() }.known(), [1001].into(), "still in the list");
        }
    }
    #[test]
    fn reads_rarely_when_nobody_looks() {
        let mut t = Test::new("slow");
        t.poll();
        assert_eq!((t.d.next_poll, t.d.rest()), (NEW + 30, Duration::from_secs(5)));
        assert_eq!((seconds_each("150/15m"), seconds_each("3600/1h"), seconds_each("x"), seconds_each("0/1m"), seconds_each("5/")), (6.0, 1.0, 0.0, 0.0, 0.0));
        t.d.invite(&[1015]);
        assert_eq!(t.d.next_poll, NEW + 5, "waiting for Accept");
        t.d.cost = 20.0;
        t.poll();
        assert!(t.d.next_poll >= NEW + 30);
    }
    #[test]
    fn unchanged_list_is_not_sent_again() {
        let sent = Arc::new(Mutex::new(vec![]));
        let s = sent.clone();
        let mut d = Desk::new(Path::new(""), Box::new(move |_, _, h: &str, _| {
            lock(&s).push(h.to_string());
            let first = lock(&s).len() == 1;
            Ok(Reply { status: if first { 200 } else { 304 }, headers: "ETag: \"7\"\r\n".into(), body: if first { b"[1]".to_vec() } else { vec![] } })
        }), Box::new(Vec::new), Box::new(|| 0));
        for _ in 0..2 {
            assert_eq!(d.esi("GET", "/fleets/1/members", "t", None).unwrap(), json!([1]));
        }
        assert!(!lock(&sent)[0].contains("If-None-Match") && lock(&sent)[1].contains("If-None-Match: \"7\"\r\n"));
    }
    #[test]
    fn layout_in_a_new_fleet() {
        let mut t = Test::new("layout");
        t.game().wings = vec![(12, vec![120]), (10, vec![101, 100])];
        for (i, role, wing, squad) in [(1, "squad_commander", 10, 101), (2, "squad_member", 12, 120)] {
            t.game().rows[i] = row(1000 + i as u64, role, wing, squad, NEW - 500);
        }
        t.d.refresh();
        t.d.save_layout("Main");
        let l = &t.d.data.layouts["Main"];
        assert_eq!((&l.squads, &l.pilots[..3]), (&vec![2, 1], &[member(1000, Role::Fleet, 0, 0), member(1001, Role::Squad, 0, 1), member(1002, Role::Member, 1, 0)][..]));
        // a new fleet with one wing, one squad and three pilots
        *t.game() = Game::new(3);
        t.d.no_fleet();
        t.d.refresh();
        t.d.arrange("Main");
        t.d.fail("something older".into());
        t.d.arrange("Main"); // invites nobody twice
        assert_eq!((t.d.log[0].text.as_str(), t.d.log[0].bad), ("Everybody in the fleet has the right seat, 9 must still accept", false));
        t.d.log.remove(1);
        assert_eq!(t.seats([1000, 1001, 1002]), [("fleet_commander".into(), -1, -1), ("squad_commander".into(), 10, 101), ("squad_member".into(), 11, 110)]);
        assert_eq!((t.invited(), t.fails()), ((1003..1012).collect::<Vec<_>>(), 0));
    }
    #[test]
    fn layout_for_every_invite() {
        let mut t = Test::new("seats");
        t.d.set_layout("", "L", Layout::new(vec![1, 2], vec![member(1012, Role::Member, 1, 1)]));
        t.d.data.use_layout("L");
        t.d.invite(&[1013]);
        assert_eq!(t.game().wings.len(), 1); // nobody needs the second wing yet
        t.d.invite(&[1012]);
        assert_eq!(t.game().invites, [
            json!({"role": "squad_member", "wing_id": 10, "squad_id": 100, "character_id": 1013}),
            json!({"role": "squad_member", "wing_id": 11, "squad_id": 111, "character_id": 1012}),
        ]);
        assert_eq!(t.game().moves, [json!({"role": "wing_commander", "wing_id": 10})]);
        // a boss with a seat in the layout stays there, and so does one whose place somebody else has or gets
        t.game().moves.clear();
        t.d.members.iter_mut().find(|m| m.id == 1000).unwrap().role = Role::Fleet;
        t.d.set_layout("L", "L", Layout::new(vec![1, 2], vec![member(1015, Role::Wing, 0, 0)]));
        t.d.invite(&[1016]);
        t.d.set_layout("L", "L", Layout::new(vec![1, 2], vec![]));
        t.d.members[1].role = Role::Wing;
        (t.d.members[1].wing, t.d.members[1].squad) = (10, -1);
        t.d.invite(&[1017]);
        assert!(t.game().moves.is_empty() && !t.d.log[0].bad);
        t.d.set_layout("L", "M", Layout::new(vec![1], vec![member(1000, Role::Squad, 0, 0)]));
        assert_eq!((t.d.data.layout.as_str(), t.d.data.layouts.len()), ("M", 1));
        t.d.invite(&[1014]);
        assert!(t.game().moves.is_empty());
        t.d.data.delete_layout("M");
        assert_eq!(t.d.data.layout, "");
    }
    #[test]
    fn tells_what_did_not_work() {
        let mut t = Test::new("partly");
        t.d.invite(&[1012, 1019, 1013]);
        assert_eq!((t.d.log[0].text.as_str(), t.d.log[0].bad), ("Invited 2: Pilot 12 and Pilot 13, waiting for Accept. Not invited: 1", true));
        // one of two moves, then an invite
        t.d.set_layout("", "L", Layout::new(vec![1, 1], [1001, 1002, 1014].map(|id| member(id, Role::Member, 1, 0)).to_vec()));
        t.game().broken = Some(("/members/1001", 520));
        t.d.arrange("L");
        assert_eq!((t.d.log[0].text.as_str(), t.d.log[0].bad), ("Moved Pilot 2. Not moved: 1", true));
        assert_eq!((t.d.log[1].text.as_str(), t.d.log[1].bad), ("Invited Pilot 14, waiting for Accept", false));
        // the seats cannot be made: invited all the same
        t.later(60);
        t.d.data.use_layout("L");
        t.d.set_layout("L", "L", Layout::new(vec![1, 1, 1], vec![member(1015, Role::Member, 2, 0)]));
        t.game().broken = Some(("/wings", 520));
        t.d.invite(&[1015]);
        assert_eq!((t.invited().last(), t.d.log[0].text.starts_with("The layout could not be used"), t.d.log[0].bad), (Some(&1015), true, true));
        // clearing the history leaves the ones who are here
        let here = t.inside();
        t.d.data.clear_history(&here);
        assert_eq!((t.d.data.history.len(), t.d.data.history[&1001].name.as_str(), t.d.data.history[&1001].times), (12, "Pilot 1", 1));
    }
    #[test]
    fn commanders_change_places() {
        let mut t = Test::new("swap");
        t.game().strict = true;
        let first = [member(1000, Role::Fleet, 0, 0), member(1001, Role::Wing, 0, 0), member(1002, Role::Squad, 0, 0), member(1003, Role::Member, 0, 0)];
        let turn = |ids: [u64; 4]| first.iter().zip(ids).map(|(p, id)| Seat { id, ..p.clone() }).collect::<Vec<_>>();
        t.d.set_layout("", "First", Layout::new(vec![1], first.to_vec()));
        t.d.set_layout("", "Turned", Layout::new(vec![1], turn([1002, 1000, 1001, 1003])));
        for (name, ids) in [("First", [1000, 1001, 1002]), ("Turned", [1002, 1000, 1001]), ("First", [1000, 1001, 1002])] {
            t.d.arrange(name);
            assert_eq!(t.seats(ids).map(|s| s.0), ["fleet_commander", "wing_commander", "squad_commander"], "{name}");
        }
        assert_eq!(t.fails(), 0);
        // a seat that somebody outside of the layout has: invited as a plain member
        t.d.set_layout("", "Taken", Layout::new(vec![1], vec![member(1012, Role::Squad, 0, 0)]));
        t.d.arrange("Taken");
        assert_eq!(t.game().invites, [json!({"role": "squad_member", "wing_id": 10, "squad_id": 100, "character_id": 1012})]);
    }
    #[test]
    fn layouts_keep_the_limits() {
        let huge = Layout::new(vec![99; 40], (0..300).map(|i| member(i, Role::Member, 24, 24)).collect());
        assert_eq!((huge.squads, huge.pilots.len()), (vec![25; 25], 256));
        let odd = Layout::new(vec![], vec![member(1, Role::Member, 0, 0), member(1, Role::Squad, 0, 0), member(2, Role::Member, 1, 0), member(3, Role::Member, 0, 1)]);
        assert_eq!(odd, Layout { squads: vec![1], pilots: vec![member(1, Role::Squad, 0, 0)] });
        // a fleet without wings
        let mut t = Test::new("bare");
        t.game().wings.clear();
        t.game().rows.truncate(1);
        t.d.refresh();
        t.d.save_layout("Bare");
        assert_eq!(t.d.data.layouts["Bare"].squads, [1]);
    }
    #[test]
    fn known_fleet_stays_when_a_request_fails() {
        let mut t = Test::new("known");
        t.d.data.logins.insert(1001, Login { name: "Pilot 1".into(), refresh: net::protect("token 1001").unwrap() });
        t.game().boss = 1001; // the other one leads a fleet, too
        for status in [503, 429, 0] {
            t.game().broken = Some(("/characters/1000/fleet", status));
            t.d.refresh();
            assert_eq!((t.d.boss, t.d.status), (Some(1000), Status::Ok), "{status}");
        }
        t.game().broken = None;
        t.d.refresh();
        assert_eq!(t.d.boss, Some(1001));
    }
    #[test]
    fn ended_logins_are_not_asked_all_the_time() {
        let mut t = Test::new("ended");
        let asked = |t: &Test| t.game().calls.iter().filter(|c| c.ends_with("/token")).count();
        t.d.tokens.clear();
        t.game().broken = Some(("/token", 400));
        t.poll();
        let before = asked(&t);
        assert_eq!((t.d.boss, t.d.expired.len(), t.d.status), (None, 1, Status::NoFleet));
        t.d.search(false);
        assert_eq!((asked(&t), t.d.status), (before, Status::NoFleet));
        t.d.command(Command::KickGroup);
        assert_eq!(asked(&t), before + 1);
    }
    #[test]
    fn last_seen_and_names() {
        let mut t = Test::new("last");
        t.later(100);
        t.d.kick(&[1001]);
        assert_eq!((t.d.data.history[&1001].last, t.d.data.history[&1002].last), (NEW + 100, NEW));
        // another fleet: the ones of the fleet before were seen at the last look
        t.poll();
        t.d.loaded(1000, 78, vec![]);
        assert_eq!((t.d.data.history[&1001].last, t.d.data.history[&1002].last), (NEW + 100, NEW + 100));
        t.d.refresh();
        // a name that cannot be read is asked for again, but not all the time
        t.d.data.names.remove(&1012);
        t.d.invite(&[1012]);
        t.d.data.names.remove(&1012);
        t.game().accept(1012);
        t.game().broken = Some(("/universe/names", 500));
        let asked = |t: &Test| t.game().calls.iter().filter(|c| c.ends_with("/universe/names")).count();
        t.poll();
        let before = asked(&t);
        t.later(5);
        t.poll();
        assert_eq!((asked(&t), t.d.data.history[&1012].name.as_str()), (before, "#1012"));
        t.game().broken = None;
        t.later(15);
        t.poll();
        assert_eq!((asked(&t), t.d.data.history[&1012].name.as_str()), (before + 1, "Pilot 12"));
        // nobody waits for a fleet that has ended
        t.d.invite(&[1013]);
        assert_eq!(t.d.pending.len(), 1);
        t.game().rows.clear();
        t.d.refresh();
        assert!(t.d.pending.is_empty());
    }
    #[test]
    fn saves_again() {
        let mut t = Test::new("again");
        let path = std::mem::replace(&mut t.d.path, PathBuf::from("no such folder/x.json"));
        t.d.data.use_group("");
        t.d.save();
        assert_eq!((t.d.unsaved, t.fails(), t.d.rest() <= Duration::from_secs(5)), (true, 1, true));
        t.d.set_layout("", "L", Layout::new(vec![1], vec![]));
        assert!(t.d.log[0].bad && t.d.log[0].text.contains("not on the disk"));
        t.d.path = path;
        t.d.save();
        assert_eq!((t.d.log[0].text.as_str(), t.d.log[0].bad), ("The fleet file is saved now", false));
        assert!(!t.d.unsaved && Data::read(&serde_json::from_slice(&std::fs::read(&t.d.path).unwrap()).unwrap()).group.is_empty());
    }
    #[test]
    fn brings_everybody_back() {
        let mut t = Test::new("back");
        t.game().broken = Some(("/members/1004", 520));
        t.d.command(Command::KickGroup);
        assert_eq!((t.d.log[0].text.as_str(), t.d.log[0].bad), ("Kicked 7: Pilot 5, Pilot 6 and 5 more. Not kicked: 1", true));
        t.game().broken = None;
        t.d.command(Command::KickGroup);
        assert_eq!((t.d.last_kicked.len(), t.d.back().len(), t.d.log[0].text.as_str()), (8, 8, "Kicked Pilot 4"));
        // no answer, but it has worked: comes back with the ones before
        t.game().broken = Some(("/members/1003", 0));
        t.d.kick(&[1003]);
        assert_eq!(t.d.back().len(), 8);
        t.game().broken = None;
        t.game().rows.retain(|r| r["character_id"] != 1003);
        t.poll();
        assert_eq!((t.d.back().len(), t.d.back().contains(&1003)), (9, true));
        t.d.kick(&[1001]);
        assert_eq!(t.d.back(), [1001]);
        // the same fleet is found again, then another one
        let rows = t.d.members.clone();
        t.d.no_fleet();
        t.d.loaded(1000, 77, rows.clone());
        assert_eq!(t.d.back(), [1001]);
        t.d.loaded(1000, 78, rows);
        assert_eq!(t.d.back(), (1004..1012).collect::<Vec<_>>());
    }
    #[test]
    fn says_what_is_wrong() {
        let mut t = Test::new("wrong");
        t.d.save();
        let again = Desk::new(t.d.path.parent().unwrap(), Box::new(|_, _, _, _| Err(String::new())), Box::new(Vec::new), Box::new(|| NEW));
        assert_eq!(again.status, Status::Looking);
        t.d.data.logins.insert(1001, Login { name: "Pilot 1".into(), refresh: "ended".into() });
        t.game().rows.clear();
        t.d.refresh();
        t.d.command(Command::KickGroup);
        assert_eq!(t.d.log[0].text, "No fleet found. Form a fleet in the game first. EVE reports a new one up to a minute late. The login of Pilot 1 has ended. Log this character in again");
        t.d.tokens.clear();
        t.game().broken = Some(("/", 0));
        t.d.command(Command::KickGroup);
        assert_eq!(t.d.log[0].text, "The EVE servers do not answer");
        t.game().broken = Some(("/token", 400));
        t.d.command(Command::KickGroup);
        assert_eq!(t.d.log[0].text, "The login of Pilot 0 has ended. Log this character in again");
    }
    #[test]
    fn takes_over_twice() {
        let mut t = Test::new("twice");
        let mine = t.d.data.logins[&1000].refresh.clone();
        let old = json!({"chars": {"1000": {"name": "Pilot 0", "refresh": "old"}, "1002": {"name": "Pilot 2", "refresh": net::protect("token 1002").unwrap()}}, "groups": {"Out 8": [1], "More": [2]}, "settings": {"hotkey_group": "More"}});
        t.d.take_over(&old);
        t.d.take_over(&old);
        assert_eq!((t.d.data.logins.len(), &t.d.data.logins[&1000].refresh), (2, &mine));
        assert_eq!((t.d.data.groups["Out 8"].len(), &t.d.data.groups["More"], t.d.data.group.as_str()), (8, &vec![2], "Out 8"));
    }
    #[test]
    fn saves_the_seats_of_this_moment() {
        let mut t = Test::new("moment");
        t.d.boss = None; // lost a moment ago
        t.d.save_layout("Gone");
        assert!(t.fails() == 1 && !t.d.data.layouts.contains_key("Gone"));
        t.d.boss = Some(1000);
        t.game().rows[1]["squad_id"] = 101.into(); // moved in the game, into a squad made just now
        t.later(10);
        t.d.save_layout("Now");
        assert!(t.d.log[0].bad && t.d.data.layouts.is_empty());
        t.game().wings[0].1.push(101);
        t.d.save_layout("Now");
        assert_eq!(t.d.data.layouts["Now"].pilots[1], member(1001, Role::Member, 0, 1));
    }
    #[test]
    fn changes_of_the_window_stay() {
        change(|d| d.set_group("New", vec![1]));
        change(|d| d.rename_group("New", "Newer"));
        assert_eq!(state().data.groups.keys().collect::<Vec<_>>(), ["Newer"]);
        lock(&CHANGES).clear();
        assert!(state().data.groups.is_empty());
    }
    #[test]
    fn groups_and_folders() {
        let mut t = Test::new("lists");
        t.d.data.set_folder("", "Friends");
        t.d.data.set_folder("", "Logi");
        t.d.data.move_to_folder(1003, "Friends");
        t.d.data.move_to_folder(1003, "Logi");
        t.d.data.move_to_folder(1003, "Logi");
        t.d.data.toggle_folder("Logi");
        t.d.data.set_folder("Logi", "Logistics");
        assert_eq!((&t.d.data.folders["Friends"], &t.d.data.folders["Logistics"], t.d.data.shut.contains("Logistics")), (&vec![], &vec![1003], true));
        t.d.data.move_to_folder(1003, "");
        t.d.data.set_folder("Friends", "");
        assert_eq!(t.d.data.folders, Lists::from([("Logistics".into(), vec![])]));
        t.d.data.rename_group("Out 8", "Eight");
        assert_eq!((t.d.data.group.as_str(), t.d.data.groups["Eight"].len()), ("Eight", 8));
        t.d.data.set_group("Eight", vec![]);
        assert_eq!((t.d.data.group.as_str(), t.d.data.groups.len()), ("", 0));
        assert_eq!((clean_name("  a b  "), clean_name(" "), clean_name(&"x".repeat(60)).unwrap().len()), (Some("a b".into()), None, 40));
    }
    #[test]
    fn file_of_pochven_fleet_maker() {
        let token = net::protect("token 1000").unwrap();
        let old = json!({
            "chars": {"1000": {"name": "Pilot 0", "refresh": token}},
            "history": {"1001": {"name": "Pilot 1", "last": 1_766_000_000.25, "times": 3, "fleet": 77}},
            "groups": {"Out": [1004]}, "folders": {"Mine": [1005]}, "names": {"1000": "Pilot 0"}, "ids": {"Pilot 0": 1000, "Nobody": 0},
            "layouts": {"A": {"squads": [1], "pilots": [{"id": 1001, "role": "squad_member", "wing": 0, "squad": 0}, {"id": 1002, "role": "x"}, {"id": 1003, "role": "squad_member", "wing": 5, "squad": 0}]}},
            "settings": {"lang": "zh", "layout": "A", "hotkey_group": "Out", "boss_position": "squad"},
        });
        let mut t = Test::empty("old");
        t.d.take_over(&old);
        assert_eq!((t.d.status, t.d.boss), (Status::Ok, Some(1000)));
        let d = Data::read(&serde_json::from_slice(&std::fs::read(&t.d.path).unwrap()).unwrap());
        assert_eq!(d, t.d.data);
        assert_eq!((d.group.as_str(), d.layout.as_str(), d.history[&1001].times, d.layouts["A"].pilots.len(), d.folders["Mine"].len()), ("Out", "A", 3, 1, 1));
        for (a, b) in [("Ctrl+Alt+F8", "^!F8"), ("Shift+K", "+K"), ("Numpad7", "Numpad7"), ("Ctrl+Mouse4", "~^XButton1"), ("", "")] {
            assert_eq!(fleet_maker_shortcut(a), b);
            use crate::hotkeys::{Action, Hotkey, Scope};
            assert!(b.is_empty() || Hotkey::parse(b, Scope::Always, Action::Suspend).is_ok(), "{b}");
        }
    }
    #[test]
    fn odd_files() {
        let t = Test::empty("odd");
        let dir = t.d.path.parent().unwrap();
        let load = || Desk::new(dir, Box::new(|_, _, _, _| Err(String::new())), Box::new(Vec::new), Box::new(|| 5));
        std::fs::write(&t.d.path, r#"{"layouts": null, "chars": {"x": 1, "5": {}}, "groups": {"a": [1, "b", null]}, "history": [], "settings": 3}"#).unwrap();
        let d = load();
        assert_eq!((d.data.layouts.len(), d.data.logins.len(), &d.data.groups["a"], d.log.len()), (0, 1, &vec![1], 0));
        std::fs::write(&t.d.path, "{\"chars\": {").unwrap();
        let d = load();
        let kept = dir.join("EVE-X-Preview-Fleet.json.5.broken");
        assert!(d.data == Data::default() && d.log[0].bad && kept.exists());
        // another program has it open, so it cannot be moved
        std::fs::remove_file(&kept).unwrap();
        std::fs::write(&t.d.path, "{").unwrap();
        let open = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::File::options().read(true), 3).open(&t.d.path).unwrap();
        load();
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "{");
        drop(open);
    }
}
