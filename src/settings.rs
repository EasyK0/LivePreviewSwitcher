//! The settings file (EVE-X-Preview.json). Same file and keys as the AutoHotkey version, odd spellings included.
use crate::extra::Extra;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::{fs, io, io::Write};

pub const FILE: &str = "EVE-X-Preview.json";

pub fn defaults() -> Value {
    let mut v = serde_json::from_str(include_str!("default.json")).expect("default.json is valid");
    merge_missing(&extra_defaults(), &mut v);
    v
}
/// The settings the AutoHotkey version does not have: alerts, DPS, labels, groups, mouse actions, the fleet and more.
/// Settings that the EVE-X-Preview by khivus has too have the key names used there.
fn extra_defaults() -> Value {
    serde_json::from_str(include_str!("extra.json")).expect("extra.json is valid")
}

pub enum LoadError {
    Io(io::Error),
    Corrupt,
}

pub type Rect4 = (i32, i32, i32, i32); // x, y, width, height

#[derive(Clone)]
pub struct Settings {
    root: Value,
    default: Value,
    path: PathBuf,
}

/// Text of a value; the AutoHotkey version stores numbers and switches as text or as numbers.
pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => (*b as i32).to_string(),
        _ => String::new(),
    }
}
pub fn stored_color(v: &Value) -> Option<u32> {
    // the AutoHotkey version sometimes stored a colour as a plain number
    let number = || v.as_u64().filter(|n| *n <= 0xFF_FFFF).and_then(|n| parse_color(&format!("{n:06x}")));
    parse_color(&text(v)).or_else(number)
}
/// Text of a color, also when it is stored as a plain number.
pub fn color_text(v: &Value) -> String {
    let t = text(v);
    match v.as_u64() {
        Some(n) if parse_color(&t).is_none() => format!("{n:06x}"),
        _ => t,
    }
}
pub fn int(v: &Value) -> Option<i32> {
    let n: f64 = text(v).trim().parse().ok()?;
    n.is_finite().then(|| n.round().clamp(-100_000.0, 100_000.0) as i32)
}
pub fn on(v: &Value) -> bool {
    !matches!(text(v).trim(), "" | "0" | "false")
}

/// "#RRGGBB", "0xRRGGBB" or "r, g, b" to "rrggbb"; anything else is returned unchanged.
pub fn convert_to_hex(s: &str) -> String {
    let t = s.trim();
    let hex = t.strip_prefix('#').or(t.strip_prefix("0x")).unwrap_or(t);
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return hex.to_lowercase();
    }
    let rgb = t.strip_prefix("rgb").unwrap_or(t).trim().trim_start_matches('(').trim_end_matches(')');
    let parts: Vec<Option<u8>> = rgb.split(',').map(|p| p.trim().parse().ok()).collect();
    if let [Some(r), Some(g), Some(b)] = parts[..] {
        return format!("{r:02X}{g:02X}{b:02X}");
    }
    s.to_string()
}
/// Colour text to a Windows COLORREF (0x00BBGGRR).
pub fn parse_color(s: &str) -> Option<u32> {
    let hex = convert_to_hex(s);
    // colour names AutoHotkey accepts
    let hex = match hex.trim().to_lowercase().as_str() {
        "black" => "000000",
        "silver" => "C0C0C0",
        "gray" => "808080",
        "white" => "FFFFFF",
        "maroon" => "800000",
        "red" => "FF0000",
        "purple" => "800080",
        "fuchsia" => "FF00FF",
        "green" => "008000",
        "lime" => "00FF00",
        "olive" => "808000",
        "yellow" => "FFFF00",
        "navy" => "000080",
        "blue" => "0000FF",
        "teal" => "008080",
        "aqua" => "00FFFF",
        _ => &hex,
    };
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some((n & 0xFF) << 16 | n & 0xFF00 | n >> 16)
}
/// Window title without the "EVE - " in front: the character name, or "" on the login screen.
pub fn clean_title(title: &str) -> &str {
    let Some(head) = title.get(..3) else { return title };
    if !head.eq_ignore_ascii_case("eve") {
        return title;
    }
    let rest = &title[3..];
    let trimmed = rest.trim_start();
    // a character can be called Eve Something or Eve-Something
    match trimmed.strip_prefix('-') {
        Some(name) if trimmed.len() < rest.len() => name.trim_start(),
        _ if trimmed.is_empty() => "",
        _ => title,
    }
}

fn merge_missing(from: &Value, into: &mut Value) {
    if let (Value::Object(from), Value::Object(into)) = (from, into) {
        for (k, v) in from {
            match into.get_mut(k) {
                Some(have) => merge_missing(v, have),
                None => {
                    into.insert(k.clone(), v.clone());
                }
            }
        }
    }
}
/// Profiles written by EVE-X-Preview before 1.0 used other section names.
fn migrate(root: &mut Value, default: &Value) {
    let Some(profiles) = root.get_mut("_Profiles").and_then(Value::as_object_mut) else { return };
    for p in profiles.values_mut().filter_map(Value::as_object_mut) {
        if !p.contains_key("ClientPossitions") {
            continue;
        }
        for (old, new) in [
            ("ClientPossitions", "Client Possitions"),
            ("ClientSettings", "Client Settings"),
            ("ThumbnailSettings", "Thumbnail Settings"),
            ("ThumbnailPositions", "Thumbnail Positions"),
            ("Thumbnail_visibility", "Thumbnail Visibility"),
            ("Hotkey_Groups", "Hotkey Groups"),
        ] {
            // the file can have both, then the new section is the one in use
            if let Some(v) = p.remove(old) {
                p.entry(new).or_insert(v);
            }
        }
        // the old colours had another structure; they stay in the file under their old name
        if p.contains_key("Custom_Colors") {
            p.entry("Custom Colors").or_insert_with(|| default["_Profiles"]["Default"]["Custom Colors"].clone());
        }
        if let Some(Value::Object(keys)) = p.get("Hotkeys") {
            let list = keys.iter().map(|(k, v)| Value::Object(Map::from_iter([(k.clone(), v.clone())]))).collect();
            p.insert("Hotkeys".into(), Value::Array(list));
        }
    }
}

/// Copy without the "EVE - " in front of character names.
fn plain_names(v: &Value) -> Value {
    let plain = |s: &str| s.strip_prefix("EVE - ").unwrap_or(s).to_string();
    match v {
        Value::String(s) => plain(s).into(),
        Value::Array(a) => a.iter().map(plain_names).collect(),
        Value::Object(m) => m.iter().map(|(k, v)| (plain(k), plain_names(v))).collect(),
        _ => v.clone(),
    }
}
fn take(to: &mut Value, own: &Value) {
    if !own.is_null() {
        *to = plain_names(own);
    }
}
/// Settings of the EVE-X-Preview by khivus, which writes a "settings_version": the same settings in other
/// places. A profile can use a section of the profile "Default" instead of its own.
fn convert(root: &Value, default: &Value) -> Value {
    const LOOK: &str = "Thumbnails Visuals";
    const BEHAVIOR: &str = "Thumbnails Behavior";
    const KEYS: &str = "Hotkeys Settings";
    const CLIENT: &str = "Client Settings";
    const LOGS: &str = "Game Logs Monitoring";
    const MOUSE: &str = "Thumbnails Interactions";
    let profiles = &root["_Profiles"];
    // `group`: name in older files, `section`: name in newer files
    let inherited = |profile: &str, group: &str, section: &str| {
        let own = &profiles[profile];
        profile != "Default"
            && match own.get("SettingsInheritance") {
                Some(flags) => on(flags.get(section).unwrap_or(&flags[group])),
                None => on(&profiles["Default"]["Other"]["Global_Groups"][group]) && !on(&own["Other"]["Global_Groups"][group]),
            }
    };
    let source = |profile: &str, group: &str, section: &str| &profiles[if inherited(profile, group, section) { "Default" } else { profile }];
    // group and section there of the settings in extra.json
    let place = |section: &'static str, key: &str| match (section, key) {
        (BEHAVIOR, "HideThumbnails" | "HideThumbForActiveWin" | "ExcludeThumbnailsFromCapture" | "PreserveCharNameOnLogout") => (section, "visibility"),
        (BEHAVIOR, "ClickThroughActive") => (section, "mouse-actions"),
        (BEHAVIOR, "ThumbnailPollingInterval") => (section, "performance"),
        (BEHAVIOR, k) if k.starts_with("Shift") => (section, "placement"),
        (BEHAVIOR, _) => (section, "layout"),
        (LOOK, "UnfocusedBorderClearDelay" | "EventActiveBorderMode") => (section, "appearance"),
        (LOOK, _) => (section, "labels"),
        (MOUSE, _) => (section, "mouse-actions"),
        (KEYS, "DontCloseDisabledClients" | "DontCloseQuickGroupClients") => (MOUSE, "close-protection"),
        (KEYS, "PreserveQuickGroupOnLogout" | "PreserveDisabledOnLogout" | "dynamicGroupsColor") => (MOUSE, "quick-group"),
        (KEYS, k) if k.starts_with("Quick") => (MOUSE, "quick-group"),
        (KEYS, "PreserveHotkeysOnLogout" | "KeepGroupsPositions" | "GroupsHoldDelay") => ("Hotkey Groups", "switching-behavior"),
        (KEYS, "AutoWildcardWindowHotkeys") => ("Hotkey Groups", "shortcuts"),
        (KEYS, _) => (section, "shortcuts"),
        (LOGS, "monitoredEvents" | "shootingInterval") => ("Monitored Events", "events"),
        (LOGS, "systemTrackingEnabled" | "systemColorsEnabled") => (section, "systems"),
        (LOGS, "monitorOnlySelectedChars" | "charsToMonitor") => (section, "monitored-characters"),
        (LOGS, "gameLogsMonitoringEnabled" | "gameLogsDirectory" | "chatLogsDirectory" | "monitoringInterval") => (section, "sources"),
        (LOGS, _) => (section, "alert-behavior"),
        ("DPS Monitoring", _) => (section, "dps"),
        ("Tray Menu Settings", _) => (section, "tray"),
        ("Non-EVE Applications", "NonEVEGroups") => (section, "app-groups"),
        ("Non-EVE Applications", _) => (section, "app-shortcuts"),
        (CLIENT, _) => (section, "close-protection"),
        _ => (section, "performance"),
    };
    let extra = extra_defaults();
    let mut new = serde_json::json!({"global_Settings": {}, "_Profiles": {}});
    let mut put = |path: &[&str], v: &Value| {
        if !v.is_null() {
            *path.iter().fold(&mut new, |n, k| &mut n[*k]) = plain_names(v);
        }
    };
    for name in profiles.as_object().into_iter().flat_map(Map::keys) {
        put(&["_Profiles", name], &Value::Object(Map::new()));
        for key in default["_Profiles"]["Default"]["Thumbnail Settings"].as_object().into_iter().flat_map(Map::keys) {
            let (group, section) = match key.as_str() {
                "HideThumbnailsOnLostFocus" | "ShowThumbnailsAlwaysOnTop" => (BEHAVIOR, "visibility"),
                _ => (LOOK, "appearance"),
            };
            put(&["_Profiles", name, "Thumbnail Settings", key], &source(name, group, section)[group][key]);
        }
        for key in ["MinimizeInactiveClients", "AlwaysMaximize", "TrackClientPossitions"] {
            put(&["_Profiles", name, CLIENT, key], &source(name, CLIENT, "window-behavior")[CLIENT][key]);
        }
        let key = "Dont_Minimize_Clients";
        put(&["_Profiles", name, CLIENT, key], &source(name, CLIENT, "close-protection")[CLIENT][key]);
        put(&["_Profiles", name, "Hotkeys"], &source(name, "Character shortcuts", "character-shortcuts")[KEYS]["CharacterHotkeys"]);
        for (key, group, section) in [
            ("Hotkey Groups", "Character groups", "character-groups"),
            ("Custom Colors", "Custom Colors", "character-appearance"),
            ("Thumbnail Visibility", "Thumbnail Visibility", "hidden-characters"),
        ] {
            put(&["_Profiles", name, key], &source(name, group, section)[key]);
        }
        for key in ["Thumbnail Positions", "Client Possitions", "ActivationHotkey"] {
            put(&["_Profiles", name, key], &profiles[name][key]);
        }
        // where this program starts with another value than that version
        for (path, v) in [
            (["Thumbnail Settings", "FitText"], 0),
            ([KEYS, "AutoWildcardWindowHotkeys"], 1),
            (["DPS Monitoring", "outgoingDPSEnabled"], 0),
            ([LOGS, "gameLogsMonitoringEnabled"], 0),
            ([LOGS, "systemTrackingEnabled"], 0),
        ] {
            put(&["_Profiles", name, path[0], path[1]], &v.into());
        }
        // older files leave these two out, then others decide
        let focused = source(name, LOGS, "alert-behavior")[LOGS].get("supressForFocused").is_none_or(on);
        let mute = focused || on(&source(name, BEHAVIOR, "visibility")[BEHAVIOR]["HideThumbForActiveWin"]);
        put(&["_Profiles", name, LOGS, "suppressFocusedEventSounds"], &(mute as i32).into());
        put(&["_Profiles", name, "DPS Monitoring", "hideDPSForFocused"], &(focused as i32).into());
        // a section stays shared when all of its settings are
        let mut shared = vec![];
        for section in [BEHAVIOR, LOOK, MOUSE, KEYS, CLIENT, LOGS, "DPS Monitoring", "Tray Menu Settings", "Non-EVE Applications", "Other"] {
            let mut all = true;
            for key in extra["_Profiles"]["Default"][section].as_object().into_iter().flat_map(Map::keys) {
                let (group, part) = place(section, key);
                let from = source(name, group, part);
                // the random names were among the behavior settings at first
                put(&["_Profiles", name, section, key], from[section].get(key).unwrap_or(&from[BEHAVIOR][key]));
                all &= inherited(name, group, part);
            }
            if all && (section != CLIENT || inherited(name, CLIENT, "window-behavior")) {
                shared.push(Value::from(section));
            }
        }
        for (section, all) in [
            ("Thumbnail Settings", inherited(name, LOOK, "appearance") && inherited(name, BEHAVIOR, "visibility")),
            ("Hotkeys", inherited(name, "Character shortcuts", "character-shortcuts")),
            ("Hotkey Groups", inherited(name, "Character groups", "character-groups")),
            ("Custom Colors", inherited(name, "Custom Colors", "character-appearance")),
            ("Thumbnail Visibility", inherited(name, "Thumbnail Visibility", "hidden-characters")),
        ] {
            if all {
                shared.push(section.into());
            }
        }
        put(&["_Profiles", name, "SharedSections"], &shared.into());
    }
    // these belong to each profile there, but to the whole program here: the active profile counts
    let active = text(&root["LastUsedProfile"]);
    for (key, group, section) in [
        ("Suspend_Hotkeys_Hotkey", KEYS, "shortcuts"),
        ("Global_Hotkeys", KEYS, "shortcuts"),
        ("Minimize_Delay", CLIENT, "window-behavior"),
        ("ThumbnailStartLocation", BEHAVIOR, "layout"),
        ("ThumbnailSnap", BEHAVIOR, "layout"),
        ("ThumbnailSnap_Distance", BEHAVIOR, "layout"),
        ("ThumbnailBackgroundColor", LOOK, "appearance"),
        ("ThumbnailMinimumSize", LOOK, "layout"),
    ] {
        put(&["global_Settings", key], &source(&active, group, section)[group][key]);
    }
    for key in extra["global_Settings"].as_object().into_iter().flat_map(Map::keys) {
        put(&["global_Settings", key], &root[key]);
    }
    // a shared section keeps the profile's own settings, which come back when it is no longer shared
    for (name, own) in profiles.as_object().into_iter().flatten() {
        let p = &mut new["_Profiles"][name];
        for section in p["SharedSections"].as_array().cloned().unwrap_or_default().iter().filter_map(Value::as_str) {
            match section {
                "Hotkeys" => take(&mut p[section], &own[KEYS]["CharacterHotkeys"]),
                "Hotkey Groups" | "Custom Colors" | "Thumbnail Visibility" => take(&mut p[section], &own[section]),
                _ => {
                    for (key, v) in p[section].as_object_mut().into_iter().flatten() {
                        let group = match key.as_str() {
                            "HideThumbnailsOnLostFocus" | "ShowThumbnailsAlwaysOnTop" => BEHAVIOR,
                            _ if section == "Thumbnail Settings" => LOOK,
                            _ => section,
                        };
                        take(v, &own[group][key]);
                    }
                }
            }
        }
    }
    new["global_Settings"]["LastUsedProfile"] = active.into();
    new
}

/// The profile whose copy of a section counts: "Default" for the sections a profile shares with it.
fn owner<'a>(root: &Value, profile: &'a str, section: &str) -> &'a str {
    let shared = profile != "Default" && root["_Profiles"][profile]["SharedSections"].as_array().is_some_and(|a| a.iter().any(|s| s == section));
    if shared { "Default" } else { profile }
}
fn find<'a>(root: &'a Value, profile: &str, path: &[&str]) -> Option<&'a Value> {
    let profile = path.get(1).map_or(profile, |s| owner(root, profile, s));
    let start = if path[0] == "g" { root.get("global_Settings")? } else { root.get("_Profiles")?.get(profile)? };
    path[1..].iter().try_fold(start, |v, k| v.get(k))
}

/// Writes a .tmp file first and moves it over the real one, so a crash never leaves half a file.
pub fn replace_file(path: &Path, content: &[u8], backup: bool) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(content)?;
    f.sync_all()?;
    drop(f);
    if backup && path.exists() {
        _ = fs::copy(path, path.with_extension("json.bak")); // it can be read-only, that must not keep the settings from being saved
    }
    fs::rename(&tmp, path)
}
/// Content of a settings file. None = damaged, or some other file.
pub fn parse(bytes: &[u8]) -> Option<Value> {
    let json = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(json).ok().filter(|v: &Value| v["_Profiles"].is_object())
}

/// Often another program only has the file open for a moment.
pub fn patient<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..10 {
        match f() {
            Err(e) if e.kind() != io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(50)),
            r => return r,
        }
    }
    f()
}
/// Takes the folders and sounds on other computers out of the settings and returns them.
pub fn take_network_paths(v: &mut Value, path: bool) -> Vec<String> {
    // `\??\` stands for the names inside Windows, which can be those of other computers too
    // and `plain_names` later cuts the "EVE - "
    let outside = |s: &str| [r"\\", r"\??\"].iter().any(|p| s.trim_start_matches("EVE - ").trim_start().replace('/', r"\").starts_with(p));
    match v {
        Value::String(s) if path && outside(s) => vec![std::mem::take(s)],
        Value::Array(a) => {
            let mut found = vec![];
            a.retain_mut(|v| {
                let new = take_network_paths(v, path);
                let keep = new.is_empty() || !v.is_string();
                found.extend(new);
                keep
            });
            found
        }
        Value::Object(o) => o.iter_mut().flat_map(|(k, v)| {
            let k = k.to_lowercase();
            take_network_paths(v, path || k.contains("sound") || k.contains("directory"))
        }).collect(),
        _ => vec![],
    }
}
impl Settings {
    pub fn new(dir: &Path) -> Self {
        Settings { root: defaults(), default: defaults(), path: dir.join(FILE) }
    }
    pub fn load(dir: &Path) -> Result<Self, LoadError> {
        let mut s = Self::new(dir);
        let bytes = match patient(|| fs::read(&s.path)) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                patient(|| s.save()).map_err(LoadError::Io)?;
                return Ok(s);
            }
            Err(e) => return Err(LoadError::Io(e)),
        };
        let read = parse(&bytes).ok_or(LoadError::Corrupt)?;
        let other = !read["global_Settings"].is_object() && read.get("settings_version").is_some();
        s.root = if other { convert(&read, &s.default) } else { read.clone() };
        if !s.root["global_Settings"].is_object() {
            s.root["global_Settings"] = s.default["global_Settings"].clone();
        }
        migrate(&mut s.root, &s.default);
        merge_missing(&s.default, &mut s.root);
        if !s.root["_Profiles"][s.profile()].is_object() {
            s.set(&["g", "LastUsedProfile"], "Default".into());
        }
        if other {
            fs::copy(&s.path, s.path.with_extension("json.original")).map_err(LoadError::Io)?;
        }
        if s.root != read {
            patient(|| s.save()).map_err(LoadError::Io)?;
        }
        Ok(s)
    }
    /// Reads the file again.
    pub fn reload(&self) -> Result<Self, LoadError> {
        Self::load(self.path.parent().unwrap_or(Path::new("")))
    }
    /// Starts over with default settings. The broken file is kept, and the last good copy (.bak)
    /// gets a name of its own, because later saves replace the .bak file.
    pub fn replace_broken(dir: &Path, stamp: &str) -> io::Result<Self> {
        let s = Self::new(dir);
        let bak = s.path.with_extension("json.bak");
        if bak.exists() {
            fs::rename(&bak, s.path.with_extension(format!("json.{stamp}.bak")))?;
        }
        fs::rename(&s.path, s.path.with_extension(format!("json.{stamp}.broken")))?;
        s.write(false)?;
        Ok(s)
    }
    pub fn save(&self) -> io::Result<()> {
        self.write(true)
    }
    fn write(&self, backup: bool) -> io::Result<()> {
        replace_file(&self.path, serde_json::to_string_pretty(&self.root)?.as_bytes(), backup)
    }

    pub fn profile(&self) -> String {
        text(&self.root["global_Settings"]["LastUsedProfile"])
    }
    pub fn profiles(&self) -> Vec<String> {
        self.root["_Profiles"].as_object().map(|p| p.keys().cloned().collect()).unwrap_or_default()
    }
    pub fn default_value(&self, path: &[&str]) -> &Value {
        find(&self.default, "Default", path).unwrap_or(&Value::Null)
    }
    /// Value at a path: "g" = global settings, "p" = the current profile. Falls back to the default value.
    pub fn get(&self, path: &[&str]) -> &Value {
        find(&self.root, &self.profile(), path).or_else(|| find(&self.default, "Default", path)).unwrap_or(&Value::Null)
    }
    pub fn set(&mut self, path: &[&str], value: Value) {
        let profile = self.profile();
        let profile = path.get(1).map_or(profile.as_str(), |s| owner(&self.root, &profile, s)).to_string();
        let mut v = if path[0] == "g" { &mut self.root["global_Settings"] } else { &mut self.root["_Profiles"][&profile] };
        for k in &path[1..] {
            if !v.is_object() {
                *v = Value::Object(Map::new());
            }
            v = &mut v[*k];
        }
        *v = value;
    }
    pub fn remove(&mut self, path: &[&str], key: &str) {
        let mut parent = self.get(path).clone();
        if let Some(m) = parent.as_object_mut() {
            m.remove(key);
            self.set(path, parent);
        }
    }
    pub fn profile_hotkey(&self, name: &str) -> String {
        text(&self.root["_Profiles"][name]["ActivationHotkey"])
    }
    pub fn add_profile(&mut self, name: &str, copy_current: bool) {
        let from = if copy_current {
            self.root["_Profiles"][self.profile()].clone()
        } else {
            self.default["_Profiles"]["Default"].clone()
        };
        self.root["_Profiles"][name] = from;
        self.set(&["g", "LastUsedProfile"], name.into());
    }
    /// Adds a profile that shares the chosen settings with "Default".
    pub fn new_profile(&mut self, name: &str, copy_current: bool) {
        let shared = self.get(&["g", "NewProfileShared"]).clone();
        self.add_profile(name, copy_current);
        let p = &mut self.root["_Profiles"][name];
        p["ActivationHotkey"] = "".into(); // two profiles cannot have the same one
        if !copy_current {
            p["SharedSections"] = shared;
        } else if p["SharedSections"].is_null() {
            p["SharedSections"] = Value::Array(vec![]);
        }
    }
    /// Has the profile in use been deleted, and another one got its name?
    pub fn replaced(&self, renamed: &[(String, String)]) -> bool {
        let mut own = &self.profile();
        renamed.iter().any(|(from, to)| {
            let other = from != own && to == own;
            own = if from == own { to } else { own };
            other
        })
    }
    pub fn rename_profile(&mut self, from: &str, to: &str) {
        if let Some(p) = self.root["_Profiles"].as_object_mut().and_then(|m| m.remove(from)) {
            self.root["_Profiles"][to] = p;
        }
        if self.profile() == from {
            self.set(&["g", "LastUsedProfile"], to.into());
        }
    }
    pub fn is_shared(&self, section: &str) -> bool {
        let name = self.profile();
        owner(&self.root, &name, section) != name
    }
    pub fn same(&self, other: &Self) -> bool {
        self.root == other.root
    }
    /// Takes over what changed from `base` to `now`, except where this copy has a change of its own.
    pub fn take_changes(&mut self, base: &Self, now: &Self) {
        fn merge(base: Option<&Value>, own: Option<&Value>, now: Option<&Value>) -> Option<Value> {
            if own == base || own == now {
                return now.cloned();
            }
            if let (Some(Value::Object(o)), Some(Value::Object(n))) = (own, now)
                && base != now
            {
                let keys = o.keys().chain(n.keys().filter(|k| !o.contains_key(*k)));
                return Some(Value::Object(keys.filter_map(|k| Some((k.clone(), merge(base.and_then(|b| b.get(k)), o.get(k), n.get(k))?))).collect()));
            }
            own.cloned()
        }
        if let Some(v) = merge(Some(&base.root), Some(&self.root), Some(&now.root)) {
            self.root = v;
        }
        if !self.root["_Profiles"][self.profile()].is_object() {
            self.set(&["g", "LastUsedProfile"], "Default".into());
        }
    }
    pub fn delete_profile(&mut self, name: &str) {
        if name != "Default" {
            if let Some(p) = self.root["_Profiles"].as_object_mut() {
                p.remove(name);
            }
            if self.profile() == name {
                self.set(&["g", "LastUsedProfile"], "Default".into());
            }
        }
    }

    pub fn list(&self, path: &[&str]) -> Vec<String> {
        self.get(path).as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default()
    }
    /// Keys of an object, sorted.
    pub fn keys(&self, path: &[&str]) -> Vec<String> {
        self.get(path).as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default()
    }
    /// Character hotkeys in file order.
    pub fn hotkeys(&self) -> Vec<(String, String)> {
        let list = self.get(&["p", "Hotkeys"]).as_array().cloned().unwrap_or_default();
        list.iter().filter_map(Value::as_object).flatten().map(|(k, v)| (k.clone(), text(v))).collect()
    }
    pub fn thumb_pos(&self, name: &str) -> Option<Rect4> {
        let v = self.get(&["p", "Thumbnail Positions", name]);
        let r = (int(&v["x"])?, int(&v["y"])?, int(&v["width"])?, int(&v["height"])?);
        (r.2 > 0 && r.3 > 0).then_some(r)
    }
    pub fn set_thumb_pos(&mut self, name: &str, r: Rect4) {
        // a window that is just being closed has no size
        if r.2 > 0 && r.3 > 0 {
            self.set(&["p", "Thumbnail Positions", name], serde_json::json!({"x": r.0, "y": r.1, "width": r.2, "height": r.3}));
        }
    }
    pub fn client_pos(&self, name: &str) -> Option<(Rect4, bool)> {
        let v = self.get(&["p", "Client Possitions", name]);
        let r = (int(&v["x"])?, int(&v["y"])?, int(&v["width"])?, int(&v["height"])?);
        (r.2 > 0 && r.3 > 0).then_some((r, on(&v["IsMaximized"])))
    }
    pub fn set_client_pos(&mut self, name: &str, r: Rect4, maximized: bool) {
        if r.2 > 0 && r.3 > 0 {
            let v = serde_json::json!({"x": r.0, "y": r.1, "width": r.2, "height": r.3, "IsMaximized": maximized as i32});
            self.set(&["p", "Client Possitions", name], v);
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct CustomColor {
    pub border: Option<u32>,
    pub text: Option<u32>,
    pub inactive: Option<u32>,
}
/// Settings of the current profile in ready-to-use form.
#[derive(Default)]
pub struct Cfg {
    pub start: Rect4,
    pub min_size: (i32, i32),
    pub snap: Option<i32>,
    pub minimize_delay: u32,
    pub background: u32,
    pub global_hotkeys: bool,
    pub show_text: bool,
    pub text_color: u32,
    pub text_size: i32,
    pub text_font: String,
    pub text_margin: (i32, i32),
    pub highlight: bool,
    pub highlight_color: u32,
    pub highlight_width: i32,
    pub hide_on_lost_focus: bool,
    pub opacity: u8,
    pub topmost: bool,
    pub all_borders: bool,
    pub inactive_color: u32,
    pub inactive_width: i32,
    pub minimize_inactive: bool,
    pub always_maximize: bool,
    pub track_positions: bool,
    /// These names are in lower case.
    pub dont_minimize: HashSet<String>,
    pub hidden: HashSet<String>,
    pub custom: HashMap<String, CustomColor>, // by lowercase name; empty when switched off
    pub warnings: Vec<String>,
    pub extra: Extra,
}
impl Cfg {
    pub fn new(s: &Settings) -> Self {
        let mut warnings = vec![];
        let default = Settings { root: s.default.clone(), default: s.default.clone(), path: PathBuf::new() };
        let num = |path: &[&str], min: i32| int(s.get(path)).or(int(default.get(path))).map_or(min, |n| n.max(min));
        let ts = |key: &'static str| ["p", "Thumbnail Settings", key];
        let mut color = |path: &[&str]| {
            let value = text(s.get(path));
            stored_color(s.get(path)).unwrap_or_else(|| {
                warnings.push(format!("{}: \"{value}\" is not a color, the default is used. Write #FFFFFF, 0xFFFFFF, FFFFFF or 255, 255, 255.", crate::pages::label(path)));
                parse_color(&text(default.get(path))).unwrap_or(0)
            })
        };
        let background = color(&["g", "ThumbnailBackgroundColor"]);
        let text_color = color(&ts("ThumbnailTextColor"));
        let highlight_color = color(&ts("ClientHighligtColor"));
        let inactive_color = color(&ts("InactiveClientBorderColor"));
        let mut custom = HashMap::new();
        if on(s.get(&["p", "Custom Colors", "cColorActive"])) {
            let mut at = |key: &str, i: usize, name: &str| {
                let value = s.get(&["p", "Custom Colors", "cColors", key]).get(i).filter(|c| !text(c).trim().is_empty())?;
                let color = stored_color(value);
                if color.is_none() {
                    warnings.push(format!("Character colors, {name}: \"{}\" is not a color, the normal one is used. Write #FFFFFF, 0xFFFFFF, FFFFFF or 255, 255, 255.", text(value)));
                }
                color
            };
            for (i, name) in s.list(&["p", "Custom Colors", "cColors", "CharNames"]).iter().map(|n| clean_title(n.trim())).enumerate().filter(|(_, n)| !n.is_empty()) {
                let c = CustomColor { border: at("Bordercolor", i, name), text: at("TextColor", i, name), inactive: at("IABordercolor", i, name) };
                custom.entry(name.to_lowercase()).or_insert(c);
            }
        }
        let font = text(s.get(&ts("ThumbnailTextFont")));
        let extra = Extra::new(s, &mut warnings);
        Cfg {
            start: (
                num(&["g", "ThumbnailStartLocation", "x"], -100_000),
                num(&["g", "ThumbnailStartLocation", "y"], -100_000),
                num(&["g", "ThumbnailStartLocation", "width"], 1),
                num(&["g", "ThumbnailStartLocation", "height"], 1),
            ),
            min_size: (num(&["g", "ThumbnailMinimumSize", "width"], 1), num(&["g", "ThumbnailMinimumSize", "height"], 1)),
            snap: on(s.get(&["g", "ThumbnailSnap"])).then(|| num(&["g", "ThumbnailSnap_Distance"], 1).min(10_000)),
            minimize_delay: num(&["g", "Minimize_Delay"], 1).max(50) as u32,
            background,
            global_hotkeys: on(s.get(&["g", "Global_Hotkeys"])),
            show_text: on(s.get(&ts("ShowThumbnailTextOverlay"))),
            text_color,
            text_size: num(&ts("ThumbnailTextSize"), 1),
            text_font: if font.is_empty() { text(default.get(&ts("ThumbnailTextFont"))) } else { font },
            text_margin: (num(&["p", "Thumbnail Settings", "ThumbnailTextMargins", "x"], 0), num(&["p", "Thumbnail Settings", "ThumbnailTextMargins", "y"], 0)),
            highlight: on(s.get(&ts("ShowClientHighlightBorder"))),
            highlight_color,
            highlight_width: num(&ts("ClientHighligtBorderthickness"), 1),
            hide_on_lost_focus: on(s.get(&ts("HideThumbnailsOnLostFocus"))),
            // Windows sends no clicks to a window with 0
            opacity: (num(&ts("ThumbnailOpacity"), 0).min(100) as f64 * 2.55).round().max(1.0) as u8,
            topmost: on(s.get(&ts("ShowThumbnailsAlwaysOnTop"))),
            all_borders: on(s.get(&ts("ShowAllColoredBorders"))),
            inactive_color,
            inactive_width: num(&ts("InactiveClientBorderthickness"), 1),
            minimize_inactive: on(s.get(&["p", "Client Settings", "MinimizeInactiveClients"])),
            always_maximize: on(s.get(&["p", "Client Settings", "AlwaysMaximize"])),
            track_positions: on(s.get(&["p", "Client Settings", "TrackClientPossitions"])),
            dont_minimize: s.list(&["p", "Client Settings", "Dont_Minimize_Clients"]).iter().map(|n| clean_title(n).to_lowercase()).collect(),
            hidden: s.keys(&["p", "Thumbnail Visibility"]).iter().map(|n| n.to_lowercase()).collect(),
            custom,
            warnings,
            extra,
        }
    }
    /// The settings say: no thumbnail for this name.
    pub fn is_hidden(&self, name: &str) -> bool {
        self.hidden.contains(&name.to_lowercase())
    }
    pub fn custom(&self, name: &str) -> CustomColor {
        self.custom.get(&name.to_lowercase()).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lps-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn load(d: &Path) -> Settings {
        Settings::load(d).unwrap_or_else(|_| panic!("settings did not load"))
    }

    #[test]
    fn one_program_in_two_spellings() {
        let mut s = Settings::new(Path::new(""));
        s.set(&["p", "Non-EVE Applications", "NonEVEHotkeys"], serde_json::json!({"exe": ["Firefox.exe"], "title": ["Mail"], "hotkey": ["F1"]}));
        s.set(&["p", "Non-EVE Applications", "NonEVEGroups"], serde_json::json!({"G": {"exe": ["firefox.exe", "firefox.exe"], "title": ["mail", ""], "fkey": "", "bkey": ""}}));
        let x = Cfg::new(&s).extra;
        assert_eq!(x.program_groups[0].programs, [("Firefox.exe".into(), "Mail".into()), ("firefox.exe".to_string(), String::new())]);
        assert_eq!(x.programs[0].0, x.program_groups[0].programs[0]);
        // always the spelling that comes first, also when it stands in a group
        s.set(&["p", "Non-EVE Applications", "NonEVEHotkeys", "exe"], serde_json::json!(["firefox.exe"]));
        s.set(&["p", "Non-EVE Applications", "NonEVEGroups", "G", "exe"], serde_json::json!(["Firefox.exe"]));
        assert_eq!(Cfg::new(&s).extra.programs[0].0, ("Firefox.exe".into(), "mail".into()));
    }
    #[test]
    fn profile_replaced_by_another_one() {
        let mut s = Settings::new(Path::new(""));
        s.set(&["g", "LastUsedProfile"], "A".into());
        for (renamed, replaced) in [(vec!["BA"], true), (vec!["AC", "BA"], false), (vec!["AB", "BA"], false), (vec!["AC", "BC"], true), (vec!["BD"], false), (vec![], false)] {
            let renamed: Vec<_> = renamed.iter().map(|r| (r[..1].to_string(), r[1..].to_string())).collect();
            assert_eq!(s.replaced(&renamed), replaced, "{renamed:?}");
        }
    }
    #[test]
    fn titles() {
        for (t, want) in [("EVE - Aria Voss", "Aria Voss"), ("EVE", ""), ("eve - Bob", "Bob"), ("EVE - ", ""), ("Eve-Lynn Foo", "Eve-Lynn Foo"), ("EVE - Eve-Lynn Foo", "Eve-Lynn Foo"), ("Everest", "Everest"), ("Eve Smith", "Eve Smith"), ("EVE - Eve Smith", "Eve Smith"), ("EVE ", ""), ("", ""), ("EV", "EV"), ("Zażółć", "Zażółć"), ("ąęó", "ąęó")] {
            assert_eq!(clean_title(t), want, "{t}");
        }
    }
    #[test]
    fn colors() {
        assert_eq!(parse_color("#E36A0D"), Some(0x0D6AE3));
        assert_eq!(parse_color(" 0xffffff "), Some(0xFFFFFF));
        assert_eq!(parse_color("rgb(255, 0, 1)"), Some(0x0100FF));
        assert_eq!(parse_color("227,106,13"), parse_color("e36a0d"));
        assert_eq!(parse_color("Red"), Some(0x0000FF));
        for bad in ["", "#12", "1,2", "300,0,0", "zzzzzz", "żółty1"] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
    }
    #[test]
    fn first_start_writes_defaults() {
        let d = dir("first");
        let s = load(&d);
        assert_eq!(s.profile(), "Default");
        assert!(d.join(FILE).exists() && !d.join("EVE-X-Preview.json.bak").exists());
        assert!(Cfg::new(&s).warnings.is_empty());
        assert_eq!(Cfg::new(&s).opacity, 204);
    }
    #[test]
    fn autohotkey_file_with_bom_and_text_numbers() {
        let d = dir("ahk");
        let json = r##"{"_Profiles":{"PvP":{"Thumbnail Settings":{"ThumbnailOpacity":"50","ShowThumbnailTextOverlay":0,"ClientHighligtColor":"nope"},
            "Hotkeys":[{"Zed":"F2"},{"Abe":"^1"}],"Thumbnail Positions":{"Zed":{"x":"5","y":6,"width":"100","height":50}},"Thumbnail Visibility":{"Abe":1}}},
            "global_Settings":{"LastUsedProfile":"PvP","Minimize_Delay":"10","ThumbnailSnap":0}}"##;
        fs::write(d.join(FILE), format!("\u{FEFF}{json}")).unwrap();
        let s = load(&d);
        let c = Cfg::new(&s);
        assert_eq!((c.opacity, c.show_text, c.snap, c.minimize_delay), (127, false, None, 50));
        assert_eq!(c.highlight_color, 0x0D6AE3);
        assert!(c.warnings.len() == 1 && c.warnings[0].starts_with("Active border color, page Appearance: \"nope\""));
        assert_eq!(s.hotkeys(), [("Zed".into(), "F2".into()), ("Abe".into(), "^1".to_string())]);
        assert_eq!(s.thumb_pos("Zed"), Some((5, 6, 100, 50)));
        assert_eq!(s.thumb_pos("Abe"), None);
        assert!(c.hidden.contains("abe"));
        assert_eq!(c.highlight_width, 4); // missing in the profile: default
        // one switch of a section that is missing changes only this one
        let mut t = s.clone();
        t.set(&["p", "Tray Menu Settings", "TrayMenuShortcuts", "Hide Thumbnails"], 0.into());
        let (all, less) = (c.extra.tray, Cfg::new(&t).extra.tray);
        assert!(all.contains("Hide Thumbnails") && !less.contains("Hide Thumbnails") && less.len() + 1 == all.len());
        assert_eq!(load(&d).root, s.root);
    }
    #[test]
    fn folders_and_sounds_on_other_computers() {
        let own = r"C:\Users\Ann\chat";
        let mut v = serde_json::json!({
            "global_Settings": {"SoundLibrary": [r"\\pc\a.wav", "", r"C:\b.wav", "//pc/c.wav"], "Name": r"\\no path\x"},
            "_Profiles": {"\\\\P": {"Client Settings": {"chatLogsDirectory": r" \\1.2.3.4\logs", "gameLogsDirectory": own},
                "Game Logs Monitoring": {"monitoredEvents": {"attack": {"sound": r"\/?\UNC/pc\d.wav", "soundVolume": 50}, "jump": {"SOUND": r"\??\UNC\pc\e.wav"}, "warp": {"sound": ""}, "decloak": {"sound": r"EVE - \\pc\f.wav"}}}}}
        });
        assert_eq!(take_network_paths(&mut v, false).len(), 6);
        let p = &v["_Profiles"][r"\\P"];
        assert_eq!((&v["global_Settings"]["SoundLibrary"], &v["global_Settings"]["Name"]), (&serde_json::json!(["", r"C:\b.wav"]), &serde_json::json!(r"\\no path\x")));
        assert_eq!(p["Client Settings"], serde_json::json!({"chatLogsDirectory": "", "gameLogsDirectory": own}));
        assert_eq!(p["Game Logs Monitoring"]["monitoredEvents"], serde_json::json!({"attack": {"sound": "", "soundVolume": 50}, "jump": {"SOUND": ""}, "warp": {"sound": ""}, "decloak": {"sound": ""}}));
        assert!(take_network_paths(&mut v, false).is_empty());
    }
    #[test]
    fn unknown_profile_falls_back() {
        let d = dir("gone");
        fs::write(d.join(FILE), r#"{"_Profiles":{},"global_Settings":{"LastUsedProfile":"Gone"}}"#).unwrap();
        assert_eq!(load(&d).profile(), "Default");
    }
    #[test]
    fn broken_file_keeps_last_good_copy() {
        let d = dir("broken");
        for bad in ["{}", "[]", "", "{\"half"] {
            fs::write(d.join(FILE), bad).unwrap();
            assert!(matches!(Settings::load(&d), Err(LoadError::Corrupt)), "{bad}");
        }
        fs::write(d.join("EVE-X-Preview.json.bak"), "good").unwrap();
        Settings::replace_broken(&d, "20270101120000").unwrap().save().unwrap();
        assert_eq!(fs::read_to_string(d.join("EVE-X-Preview.json.20270101120000.bak")).unwrap(), "good");
        assert_eq!(fs::read_to_string(d.join("EVE-X-Preview.json.20270101120000.broken")).unwrap(), "{\"half");
        load(&d);
    }
    #[test]
    fn odd_values() {
        let d = dir("odd");
        let json = r#"{"_Profiles":{"Default":{"Thumbnail Settings":{"ClientHighligtBorderthickness":"0","ThumbnailOpacity":-5,"ThumbnailTextSize":"x","ThumbnailTextColor":111111}}}}"#;
        fs::write(d.join(FILE), json).unwrap();
        let mut s = load(&d); // without the global section
        s.set(&["g", "ThumbnailBackgroundColor"], 5722190.into());
        let c = Cfg::new(&s);
        assert_eq!((c.highlight_width, c.opacity, c.text_size, c.text_color, c.background), (1, 1, 12, 0x111111, 0x4E5057));
        assert!(c.warnings.is_empty());
    }
    #[test]
    fn profile_from_before_1_0() {
        let d = dir("old");
        let json = r#"{"_Profiles":{"Mine":{"ClientPossitions":{"Zed":{"x":1,"y":2,"width":3,"height":4,"IsMaximized":1}},"ClientSettings":{"AlwaysMaximize":1},"Custom_Colors":{"Zed":"x"},
            "Hotkey_Groups":{"G":{"Characters":["Zed"],"ForwardsHotkey":"F1","BackwardsHotkey":""}},"Hotkeys":{"Zed":"F2"},"Thumbnail_visibility":{"Zed":1},"ThumbnailPositions":{"Zed":{"x":1,"y":2,"width":30,"height":40}}}},
            "global_Settings":{"LastUsedProfile":"Mine"}}"#;
        fs::write(d.join(FILE), json).unwrap();
        for _ in 0..2 {
            let s = load(&d);
            let c = Cfg::new(&s);
            assert!(c.always_maximize && c.hidden.contains("zed"));
            assert_eq!(s.client_pos("Zed"), Some(((1, 2, 3, 4), true)));
            assert_eq!(s.thumb_pos("Zed"), Some((1, 2, 30, 40)));
            assert_eq!(s.hotkeys(), [("Zed".to_string(), "F2".to_string())]);
            assert_eq!(s.keys(&["p", "Hotkey Groups"]), ["G"]);
            assert_eq!(text(s.get(&["p", "Custom_Colors", "Zed"])), "x");
        }
    }
    #[test]
    fn waits_for_a_file_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = dir("in-use");
        let mut s = load(&d);
        s.set(&["g", "Minimize_Delay"], 70.into());
        s.save().unwrap();
        let other = fs::OpenOptions::new().read(true).share_mode(0).open(d.join(FILE)).unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            drop(other);
        });
        assert_eq!(Cfg::new(&load(&d)).minimize_delay, 70);
        t.join().unwrap();
    }
    #[test]
    fn save_keeps_previous_file() {
        let d = dir("bak");
        let mut s = load(&d);
        let before = fs::read(d.join(FILE)).unwrap();
        s.set(&["g", "Minimize_Delay"], 70.into());
        s.save().unwrap();
        assert_eq!(fs::read(d.join("EVE-X-Preview.json.bak")).unwrap(), before);
        assert!(!d.join("EVE-X-Preview.json.tmp").exists());
        assert_eq!(Cfg::new(&load(&d)).minimize_delay, 70);
        // a backup that cannot be written does not stop it
        fs::remove_file(d.join("EVE-X-Preview.json.bak")).unwrap();
        fs::create_dir(d.join("EVE-X-Preview.json.bak")).unwrap();
        s.set(&["g", "Minimize_Delay"], 80.into());
        s.save().unwrap();
        assert_eq!(Cfg::new(&load(&d)).minimize_delay, 80);
    }
    #[test]
    fn profiles_do_not_share_settings() {
        let mut s = Settings::new(Path::new("."));
        s.add_profile("A", false);
        s.set(&["p", "Thumbnail Settings", "ThumbnailOpacity"], 10.into());
        s.add_profile("B", false);
        assert_eq!(text(s.get(&["p", "Thumbnail Settings", "ThumbnailOpacity"])), "80");
        s.delete_profile("B");
        assert_eq!(s.profile(), "Default");
        s.delete_profile("Default");
        assert_eq!(s.profiles(), ["A", "Default"]);
    }
    #[test]
    fn new_section_wins_over_old() {
        let d = dir("both");
        let json = r#"{"_Profiles":{"Default":{"ClientPossitions":{},"ThumbnailPositions":{"Zed":{"x":1,"y":1,"width":10,"height":10}},"Thumbnail Positions":{"Zed":{"x":2,"y":2,"width":20,"height":20}},
            "Custom_Colors":{},"Custom Colors":{"cColorActive":1,"cColors":{"CharNames":["Zed"],"Bordercolor":["ff0000"],"TextColor":[],"IABordercolor":[]}}}}}"#;
        fs::write(d.join(FILE), json).unwrap();
        let s = load(&d);
        assert_eq!(s.thumb_pos("Zed"), Some((2, 2, 20, 20)));
        assert_eq!(Cfg::new(&s).custom("Zed").border, Some(0xFF));
    }
    #[test]
    fn file_of_the_khivus_version() {
        let d = dir("khivus");
        let file = r#"{"settings_version": "3", "LastUsedProfile": "Pack", "_Profiles": {
            "Default": {"Other": {"Global_Groups": {"Thumbnails Visuals": 1, "Client Settings": 1}},
                "Client Settings": {"AlwaysMaximize": 1, "Dont_Minimize_Clients": ["EVE - Bob"]},
                "Thumbnails Behavior": {"AnonymizeThumbnails": 1},
                "Thumbnails Visuals": {"ThumbnailTextSize": "9", "ThumbnailBackgroundColor": "112233"}},
            "Pack": {"Other": {"Global_Groups": {"Thumbnails Visuals": 0, "Client Settings": 1}},
                "Client Settings": {"AlwaysMaximize": 0, "Minimize_Delay": 200},
                "Thumbnails Visuals": {"ThumbnailTextSize": "20"},
                "Thumbnails Behavior": {"HideThumbnailsOnLostFocus": 1, "ThumbnailSnap": 0, "ThumbnailStartLocation": {"x": 5, "y": 6, "width": 70, "height": 80}},
                "Hotkeys Settings": {"CharacterHotkeys": [{"EVE - Eve Two": "F1"}], "Global_Hotkeys": 0, "Suspend_Hotkeys_Hotkey": "F9"},
                "Hotkey Groups": {"main": {"Characters": ["EVE - Bob", "EVE - Eve Two"], "ForwardsHotkey": "LAlt", "BackwardsHotkey": "F19", "FirstCharHotkey": ""}},
                "Custom Colors": {"cColorActive": "1", "cColors": {"CharNames": ["EVE - Bob"], "Bordercolor": ["ff0000"]}},
                "Thumbnail Visibility": {"EVE - Zed": 1},
                "Client Possitions": {"EVE - Bob": {"x": 0, "y": 0, "width": 800, "height": 600, "IsMaximized": 0}},
                "Thumbnail Positions": {"EVE - Bob": {"x": 1, "y": 2, "width": 3, "height": 4}}},
            "New": {"SettingsInheritance": {"Thumbnails Visuals": 0, "appearance": 1}, "Thumbnails Visuals": {"ThumbnailTextSize": "20"},
                "Hotkey Groups": {"main": {"Characters": [], "ForwardsHotkey": "XButton1 & 1", "BackwardsHotkey": ""}}},
            "Exact": {"Hotkeys Settings": {"AutoWildcardWindowHotkeys": 0}, "Hotkey Groups": {"main": {"Characters": [], "ForwardsHotkey": "F1", "BackwardsHotkey": ""}}}}}"#;
        fs::write(d.join(FILE), file).unwrap();
        let mut s = load(&d);
        let c = Cfg::new(&s);
        assert!(c.warnings.is_empty() && s.profile() == "Pack" && s.profiles().len() == 4);
        assert_eq!((c.start, c.snap, c.minimize_delay, c.global_hotkeys), ((5, 6, 70, 80), None, 200, false));
        assert_eq!((c.text_size, c.background, c.hide_on_lost_focus, c.always_maximize), (9, 0x332211, true, false));
        assert!(on(s.get(&["p", "Thumbnails Visuals", "AnonymizeThumbnails"])));
        let places = (Some((1, 2, 3, 4)), Some(((0, 0, 800, 600), false)));
        assert_eq!((s.thumb_pos("Bob"), s.client_pos("Bob")), places);
        // a window that has just been closed
        s.set_thumb_pos("Bob", (0, 0, 0, 0));
        s.set_client_pos("Bob", (0, 0, 0, 0), false);
        assert_eq!((s.thumb_pos("Bob"), s.client_pos("Bob")), places);
        assert_eq!(s.hotkeys(), [("Eve Two".to_string(), "F1".to_string())]);
        assert_eq!(s.list(&["p", "Hotkey Groups", "main", "Characters"]), ["Bob", "Eve Two"]);
        let forward = |s: &Settings| text(s.get(&["p", "Hotkey Groups", "main", "ForwardsHotkey"]));
        assert_eq!((text(s.get(&["g", "Suspend_Hotkeys_Hotkey"])), forward(&s)), ("F9".into(), "LAlt".into()));
        assert!(c.custom("Bob").border == Some(0xFF) && c.hidden.contains("zed"));
        s.set(&["g", "LastUsedProfile"], "New".into());
        assert_eq!((Cfg::new(&s).text_size, forward(&s)), (9, "XButton1 & 1".into()));
        s.set(&["g", "LastUsedProfile"], "Exact".into());
        assert_eq!(forward(&s), "F1");
        // the file stays, and is only converted once
        assert_eq!(fs::read_to_string(d.join("EVE-X-Preview.json.original")).unwrap(), file);
        assert!(load(&d).root == load(&d).root && load(&d).root["settings_version"].is_null());
    }
    /// Every setting of that version is taken over.
    #[test]
    fn all_settings_of_the_khivus_version() {
        let d = dir("khivus-all");
        let mut p = extra_defaults()["_Profiles"]["Default"].clone();
        for (section, key, v) in [
            ("Thumbnails Behavior", "ShiftThumbsDirection", Value::from(7)),
            ("Thumbnails Interactions", "HideThumbnail", serde_json::json!({"lmb": 1, "rmb": 1, "shift": 1, "ctrl": 0})),
            ("Hotkeys Settings", "Login_Screen_Cycle_Hotkey", "End".into()),
            ("Client Settings", "DontCloseClients", serde_json::json!(["EVE - Bob"])),
            ("Game Logs Monitoring", "eventDisplayDuration", 3000.into()),
            ("Non-EVE Applications", "NonEVEHotkeys", serde_json::json!({"exe": ["notes.exe"], "title": [""], "hotkey": ["F7"]})),
            ("DPS Monitoring", "dpsAverageSeconds", 33.into()),
        ] {
            p[section][key] = v;
        }
        p["Game Logs Monitoring"]["monitoredEvents"]["warpDisrupted"]["enabled"] = 1.into();
        for k in ["FitText", "suppressFocusedEventSounds", "hideDPSForFocused"] {
            p.as_object_mut().unwrap().values_mut().filter_map(Value::as_object_mut).for_each(|s| _ = s.remove(k));
        }
        let shared = serde_json::json!({"SettingsInheritance": {"mouse-actions": 1, "dps": 1, "labels": 1, "layout": 1}, "ActivationHotkey": "^F5", "DPS Monitoring": {"dpsAverageSeconds": 44}});
        let file = serde_json::json!({"settings_version": "3", "LastUsedProfile": "Default", "MasterSoundVolume": 150, "_Profiles": {"Default": p, "Two": shared}});
        fs::write(d.join(FILE), file.to_string()).unwrap();
        let mut s = load(&d);
        for (section, v) in p.as_object().unwrap() {
            for (key, v) in v.as_object().into_iter().flatten() {
                assert_eq!(s.get(&["p", section, key]), &plain_names(v), "{section}, {key}");
            }
        }
        assert_eq!(text(s.get(&["p", "Thumbnail Settings", "FitText"])), "0");
        assert_eq!(text(s.get(&["p", "DPS Monitoring", "hideDPSForFocused"])), "1");
        assert_eq!((text(s.get(&["g", "MasterSoundVolume"])), s.profile_hotkey("Two")), ("150".into(), "^F5".into()));
        // sections that are shared as a whole stay shared: a change counts for both profiles
        s.set(&["g", "LastUsedProfile"], "Two".into());
        assert_eq!(s.list(&["p", "SharedSections"]), ["Thumbnails Interactions", "DPS Monitoring"]);
        s.set(&["p", "DPS Monitoring", "dpsAverageSeconds"], 5.into());
        s.set(&["g", "LastUsedProfile"], "Default".into());
        assert_eq!(text(s.get(&["p", "DPS Monitoring", "dpsAverageSeconds"])), "5");
        // the own settings come back when a section is no longer shared
        s.set(&["g", "LastUsedProfile"], "Two".into());
        s.set(&["p", "SharedSections"], Value::Array(vec![]));
        assert_eq!(text(s.get(&["p", "DPS Monitoring", "dpsAverageSeconds"])), "44");
        s.set(&["g", "LastUsedProfile"], "Default".into());
        let c = Cfg::new(&s);
        assert!(c.warnings.is_empty(), "{:?}", c.warnings);
        let x = c.extra;
        assert_eq!((x.direction, x.gestures.get(&7), x.alert_time, x.master_volume), (7, Some(&crate::extra::Gesture::Hide), 3000, 150));
        assert!(x.dont_close.contains("bob") && x.logs.on[5] && !x.logs.on[0] && x.logs.games);
        assert_eq!(x.programs, [(("notes.exe".to_string(), String::new()), "F7".to_string())]);
    }
    #[test]
    fn custom_colors_by_line() {
        let mut s = Settings::new(Path::new("."));
        s.set(&["p", "Custom Colors", "cColorActive"], 1.into());
        s.set(&["p", "Custom Colors", "cColors", "CharNames"], serde_json::json!(["EVE - Bob", "Eve Two"]));
        s.set(&["p", "Custom Colors", "cColors", "Bordercolor"], serde_json::json!(["ff0000"]));
        let c = Cfg::new(&s);
        assert_eq!(c.custom("BOB").border, Some(0xFF));
        assert_eq!(c.custom("Eve Two").border, None);
        assert_eq!(c.custom("Nobody"), CustomColor::default());
        assert!(c.warnings.is_empty());
        s.set(&["p", "Custom Colors", "cColors", "TextColor"], serde_json::json!(["", "#FF00", "no character"]));
        let c = Cfg::new(&s);
        assert!(c.warnings.len() == 1 && c.warnings[0].contains("Eve Two") && c.warnings[0].contains("#FF00"));
        s.set(&["p", "Custom Colors", "cColors", "TextColor"], serde_json::json!([0, 112233]));
        let c = Cfg::new(&s);
        assert!(c.warnings.is_empty() && c.custom("Bob").text == Some(0) && c.custom("Eve Two").text == Some(0x332211));
    }
}
