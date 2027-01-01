//! Settings for alerts, DPS, labels, groups, mouse actions, panels and other programs, in ready-to-use form.
use crate::alerts::{Dps, EVENTS, Figures, LONGEST_AVERAGE, LogCfg};
use crate::settings::{Settings, clean_title, int, on, parse_color, stored_color, text};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Gesture {
    Activate,
    Move { all: bool },
    Resize { all: bool },
    Hide,
    Minimize,
    Close,
    Exclude,
    Quick,
}
/// Mouse actions: settings name, what it does.
pub const GESTURES: [(&str, Gesture); 10] = [
    ("ActivateThumbnail", Gesture::Activate),
    ("MoveThumbnail", Gesture::Move { all: false }),
    ("MoveAllThumbnails", Gesture::Move { all: true }),
    ("ResizeThumbnail", Gesture::Resize { all: false }),
    ("ResizeAllThumbnails", Gesture::Resize { all: true }),
    ("HideThumbnail", Gesture::Hide),
    ("MinimizeClient", Gesture::Minimize),
    ("CloseClient", Gesture::Close),
    ("DisableFromGroups", Gesture::Exclude),
    ("QuickGroup", Gesture::Quick),
];
/// Mouse buttons and keys of a mouse action, as bits.
pub const LEFT: u32 = 1;
pub const RIGHT: u32 = 2;
pub const SHIFT: u32 = 4;
pub const CTRL: u32 = 8;

#[derive(Clone, Default)]
pub struct Alert {
    pub color: u32,
    pub sound: String,
    pub volume: i32, // percent
}
/// Another program: exe name and window title, which can be empty.
pub type Program = (String, String);
#[derive(Clone, Default)]
pub struct ProgramGroup {
    pub name: String,
    pub programs: Vec<Program>,
    pub next: String,
    pub previous: String,
}

#[derive(Clone, Default)]
pub struct Extra {
    // thumbnails
    pub fit_text: bool,
    pub anonymous: bool,
    pub aliases: Vec<String>,
    pub labels: HashMap<String, String>, // by lowercase name
    pub border_clear_delay: Option<u32>,
    pub alert_layout: i32, // 1 = inside the active border, 2 = around it, 3 = instead of it
    pub locked: bool,
    pub auto_save: bool,
    pub keep_place: bool,
    pub keep_label: bool,
    pub place_login: bool,
    pub place_unsaved: bool,
    pub place_free: bool,
    pub direction: i32,
    pub step: (i32, i32),
    pub hide_all: bool,
    pub hide_active: bool,
    pub no_capture: bool,
    pub click_through: bool,
    pub gestures: HashMap<u32, Gesture>,
    // switching
    pub any_modifiers: bool,
    pub keep_hotkeys: bool,
    pub keep_positions: bool,
    pub cycle_delay: u32,
    pub oldest_first: bool,
    pub quick_by_name: bool,
    pub quick_color: u32,
    pub excluded_color: u32,
    pub quick_skipped: bool,
    pub quick_restarts: bool,
    pub keep_quick: bool,
    pub keep_excluded: bool,
    // clients
    pub keep_login: bool,
    pub keep_active: bool,
    pub keep_excluded_open: bool,
    pub keep_quick_open: bool,
    pub dont_close: HashSet<String>, // lowercase
    // other programs
    pub programs: Vec<(Program, String)>,
    pub program_groups: Vec<ProgramGroup>,
    // alerts
    pub logs: LogCfg,
    pub system_colors: bool,
    pub alerts: Vec<Alert>, // in the order of `EVENTS`
    pub latest_alert: bool,
    pub hide_focused_alert: bool,
    pub mute_focused: bool,
    pub alert_text: bool,
    pub flash: Option<u32>,
    pub clear_on_switch: bool,
    pub alert_time: u32,
    pub hide_focused_dps: bool,
    pub speak: Option<i32>, // speed of the voice
    pub speak_name: bool,
    pub master_volume: i32,
    pub max_sounds: usize,
    pub repeat_after: u32,
    pub file_volumes: HashMap<String, i32>, // by lowercase path
    // figures on the thumbnails
    pub strip: bool,
    pub hide_focused_figures: bool,
    pub cpu: bool,
    pub memory: bool,
    // panels
    pub client_list: bool,
    pub only_list: bool,
    pub list_systems: bool,
    pub alert_lines: Option<usize>,
    pub keep_alerts: bool,
    pub zoom: Option<i32>, // percent
    // program
    pub poll: u32,
    pub slow_start: bool,
    pub pause_on_failure: bool,
    pub other_layouts: bool,
    pub tray: HashSet<&'static str>,
}

pub fn gesture_bits(s: &Settings, action: &str) -> u32 {
    [("lmb", LEFT), ("rmb", RIGHT), ("shift", SHIFT), ("ctrl", CTRL)].iter().filter(|(k, _)| on(s.get(&["p", "Thumbnails Interactions", action, k]))).map(|(_, bit)| bit).sum()
}
/// Rows of the settings "character" and "new name", which are texts with one entry per line.
pub fn label_rows(s: &Settings) -> Vec<(String, String)> {
    let part = |k| text(s.get(&["p", "Thumbnails Visuals", "CustomThumbnailNames", k]));
    let (names, labels) = (part("Characters"), part("Names"));
    let mut labels = labels.lines();
    names.lines().map(|n| (clean_title(n.trim()).to_string(), labels.next().unwrap_or("").trim().to_string())).filter(|(n, l)| !n.is_empty() || !l.is_empty()).collect()
}
/// Shortcuts for other programs: (exe, title), shortcut.
pub fn program_rows(s: &Settings) -> Vec<(Program, String)> {
    let part = |k| s.list(&["p", "Non-EVE Applications", "NonEVEHotkeys", k]);
    let (exe, title, key) = (part("exe"), part("title"), part("hotkey"));
    let at = |l: &[String], i: usize| l.get(i).map_or(String::new(), |t| t.trim().to_string());
    (0..exe.len()).map(|i| ((at(&exe, i), at(&title, i)), at(&key, i))).collect()
}

impl Extra {
    pub fn new(s: &Settings, warnings: &mut Vec<String>) -> Self {
        const BEHAVIOR: &str = "Thumbnails Behavior";
        const LOOK: &str = "Thumbnails Visuals";
        const KEYS: &str = "Hotkeys Settings";
        const LOGS: &str = "Game Logs Monitoring";
        const DPS: &str = "DPS Monitoring";
        const FIGURES: &str = "Thumbnail Figures";
        let flag = |section: &str, key: &str| on(s.get(&["p", section, key]));
        let num = |path: &[&str], min: i32, max: i32| int(s.get(path)).or(int(s.default_value(path))).unwrap_or(min).clamp(min, max);
        let number = |section: &str, key: &str, min, max| num(&["p", section, key], min, max);
        // up to an hour
        let ms = |path: &[&str], min: f64| text(s.get(path)).trim().parse::<f64>().unwrap_or_else(|_| int(s.default_value(path)).unwrap_or(0) as f64).clamp(min, 3_600_000.0);
        let mut color = |path: &[&str]| {
            stored_color(s.get(path)).unwrap_or_else(|| {
                warnings.push(format!("{}: \"{}\" is not a color, the default is used. Write #FFFFFF, 0xFFFFFF, FFFFFF or 255, 255, 255.", crate::pages::label(path), text(s.get(path))));
                parse_color(&text(s.default_value(path))).unwrap_or(0)
            })
        };
        let mut gestures = HashMap::new();
        for (name, action) in GESTURES {
            let bits = gesture_bits(s, name);
            if bits & (LEFT | RIGHT) != 0 {
                gestures.entry(bits).or_insert(action);
            }
        }
        let event = |i: usize, key: &str| s.get(&["p", LOGS, "monitoredEvents", EVENTS[i].0, key]);
        let logs_on = flag(LOGS, "gameLogsMonitoringEnabled");
        let threshold = |on: &str, key: &str| (logs_on && flag(DPS, on)).then(|| text(s.get(&["p", DPS, key])).trim().parse().unwrap_or(0.0));
        let alerts = (0..EVENTS.len())
            .map(|i| Alert {
                color: color(&["p", LOGS, "monitoredEvents", EVENTS[i].0, "color"]),
                sound: text(event(i, "sound")).trim().to_string(),
                volume: num(&["p", LOGS, "monitoredEvents", EVENTS[i].0, "soundVolume"], 0, 300),
            })
            .collect();
        let mut programs: Vec<_> = program_rows(s).into_iter().filter(|(p, _)| !p.0.is_empty()).collect();
        let mut program_groups: Vec<_> = s.keys(&["p", "Non-EVE Applications", "NonEVEGroups"]).into_iter().map(|name| {
            let part = |k: &str| s.list(&["p", "Non-EVE Applications", "NonEVEGroups", &name, k]);
            let key = |k: &str| text(s.get(&["p", "Non-EVE Applications", "NonEVEGroups", &name, k]));
            let (exes, titles) = (part("exe"), part("title"));
            let programs = exes.iter().enumerate().map(|(i, e)| (e.trim().to_string(), titles.get(i).map_or(String::new(), |t| t.trim().to_string())));
            ProgramGroup { programs: programs.filter(|p| !p.0.is_empty()).collect(), next: key("fkey"), previous: key("bkey"), name }
        }).collect();
        // the same line in another spelling is the same program
        let mut lines: Vec<&mut Program> = programs.iter_mut().map(|p| &mut p.0).chain(program_groups.iter_mut().flat_map(|g| &mut g.programs)).collect();
        lines.sort();
        let small = |p: &Program| (p.0.to_lowercase(), p.1.to_lowercase());
        for i in 1..lines.len() {
            if let Some(first) = lines[..i].iter().find(|f| small(f) == small(lines[i])).map(|f| (**f).clone()) {
                *lines[i] = first;
            }
        }
        let names = |path: &[&str]| s.list(path).iter().map(|n| clean_title(n.trim()).to_lowercase()).collect::<HashSet<_>>();
        let mut logs = LogCfg {
            systems: flag(LOGS, "systemTrackingEnabled"),
            games: logs_on,
            chat_dir: text(s.get(&["p", LOGS, "chatLogsDirectory"])).trim().to_string(),
            game_dir: text(s.get(&["p", LOGS, "gameLogsDirectory"])).trim().to_string(),
            interval: number(LOGS, "monitoringInterval", 50, 60_000) as u64,
            only: flag(LOGS, "monitorOnlySelectedChars").then(|| names(&["p", LOGS, "charsToMonitor"])),
            on: std::array::from_fn(|i| on(event(i, "enabled"))),
            neuts: [0, 1].map(|i| on(event(i, "includeNeutralization"))),
            misses: [0, 1].map(|i| on(event(i, "includeMisses"))),
            ignore_smartbombs: on(event(0, "ignoreSmartbombDamage")),
            shooting_idle: ms(&["p", LOGS, "shootingInterval"], 100.0) as u64,
            dps: Dps {
                incoming: threshold("incomingDPSEnabled", "incomingDPSThreshold"),
                outgoing: threshold("outgoingDPSEnabled", "outgoingDPSThreshold"),
                types: flag(DPS, "showIncomingDPSResistances"),
                outgoing_first: number(DPS, "dpsDisplayOrder", 1, 2) == 2,
                seconds: number(DPS, "dpsAverageSeconds", 1, 3600) as i64,
            },
            figures: Figures {
                bounty: flag(FIGURES, "bountyEnabled"),
                mining: flag(FIGURES, "miningEnabled"),
                session: flag(FIGURES, "sessionTimeEnabled"),
                minutes: number(FIGURES, "averageMinutes", 1, LONGEST_AVERAGE as i32) as i64,
            },
        };
        // nobody looks for the logs when nothing needs them
        logs.games &= logs.reads() || logs.figures.session;
        Extra {
            fit_text: flag("Thumbnail Settings", "FitText"),
            anonymous: flag(LOOK, "AnonymizeThumbnails"),
            aliases: text(s.get(&["p", LOOK, "AnonymousNames"])).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect(),
            labels: label_rows(s).into_iter().filter(|(n, l)| !n.is_empty() && !l.is_empty()).map(|(n, l)| (n.to_lowercase(), l)).collect(),
            border_clear_delay: Some(number(LOOK, "UnfocusedBorderClearDelay", 0, 60_000) as u32),
            alert_layout: number(LOOK, "EventActiveBorderMode", 1, 3),
            locked: flag(BEHAVIOR, "LockThumbnailPositions"),
            auto_save: flag(BEHAVIOR, "AutoSaveThumbnailPositions"),
            keep_place: flag(BEHAVIOR, "PreserveThumbPosOnLogout"),
            keep_label: flag(BEHAVIOR, "PreserveCharNameOnLogout"),
            place_login: flag(BEHAVIOR, "ShiftThumbsForLoginScreen"),
            place_unsaved: flag(BEHAVIOR, "ShiftThumbsForLoggedInCharacters"),
            place_free: flag(BEHAVIOR, "ShiftThumbsCollisionCheck"),
            direction: number(BEHAVIOR, "ShiftThumbsDirection", 1, 8),
            step: (number(BEHAVIOR, "ShiftThumbHorizontalStep", 0, 16_384), number(BEHAVIOR, "ShiftThumbVerticalStep", 0, 16_384)),
            hide_all: flag(BEHAVIOR, "HideThumbnails"),
            hide_active: flag(BEHAVIOR, "HideThumbForActiveWin"),
            no_capture: flag(BEHAVIOR, "ExcludeThumbnailsFromCapture"),
            click_through: flag(BEHAVIOR, "ClickThroughActive"),
            gestures,
            any_modifiers: flag(KEYS, "AutoWildcardWindowHotkeys"),
            keep_hotkeys: flag(KEYS, "PreserveHotkeysOnLogout"),
            keep_positions: flag(KEYS, "KeepGroupsPositions"),
            cycle_delay: number(KEYS, "GroupsHoldDelay", 30, 10_000) as u32,
            oldest_first: flag(KEYS, "LoginScreenCycleDirection"),
            quick_by_name: text(s.get(&["p", KEYS, "QuickGroupSortOrder"])) == "Name",
            quick_color: color(&["p", KEYS, "QuickGroupColor"]),
            excluded_color: color(&["p", KEYS, "dynamicGroupsColor"]),
            quick_skipped: flag(KEYS, "QuickGroupIgnoredInOtherGroups"),
            quick_restarts: flag(KEYS, "QuickGroupResetsPosition"),
            keep_quick: flag(KEYS, "PreserveQuickGroupOnLogout"),
            keep_excluded: flag(KEYS, "PreserveDisabledOnLogout"),
            keep_login: flag("Client Settings", "DontCloseOnLoginScreen"),
            keep_active: flag("Client Settings", "dontCloseActiveClient"),
            keep_excluded_open: flag(KEYS, "DontCloseDisabledClients"),
            keep_quick_open: flag(KEYS, "DontCloseQuickGroupClients"),
            dont_close: names(&["p", "Client Settings", "DontCloseClients"]),
            programs,
            program_groups,
            system_colors: flag(LOGS, "systemColorsEnabled"),
            alerts,
            latest_alert: flag(LOGS, "lastEventPriority"),
            hide_focused_alert: flag(LOGS, "supressForFocused"),
            mute_focused: flag(LOGS, "suppressFocusedEventSounds"),
            alert_text: flag(LOGS, "showEventText"),
            flash: flag(LOGS, "flashBorderEnabled").then(|| number(LOGS, "flashBorderInterval", 50, 60_000) as u32),
            clear_on_switch: flag(LOGS, "stopDisplayingOnSwitch"),
            alert_time: ms(&["p", LOGS, "eventDisplayDuration"], 100.0) as u32,
            hide_focused_dps: flag(DPS, "hideDPSForFocused"),
            master_volume: num(&["g", "MasterSoundVolume"], 0, 300),
            max_sounds: num(&["g", "MaxSimultaneousSounds"], 1, 16) as usize,
            repeat_after: ms(&["g", "SoundRepeatTimeout"], 0.0) as u32,
            file_volumes: s.keys(&["g", "SoundVolumes"]).into_iter().map(|k| (k.to_lowercase(), num(&["g", "SoundVolumes", &k], 0, 300))).collect(),
            poll: number(BEHAVIOR, "ThumbnailPollingInterval", 50, 1000) as u32,
            slow_start: flag("Other", "SlowThumbnailCreation"),
            pause_on_failure: flag("Other", "AutoPauseOnDwmFailure"),
            other_layouts: flag("Other", "SwitchLangOnErr"),
            // by name and not by what the profile has: one from an older version has only what was changed
            tray: crate::tray::OPTIONAL.iter().map(|o| o.0).filter(|k| on(s.get(&["p", "Tray Menu Settings", "TrayMenuShortcuts", k]))).collect(),
            logs,
            speak: (logs_on && flag(LOGS, "speakAlerts")).then(|| number(LOGS, "speakSpeed", -10, 10)),
            speak_name: flag(LOGS, "speakName"),
            strip: text(s.get(&["p", FIGURES, "place"])) != "lines",
            hide_focused_figures: flag(FIGURES, "hideForFocused"),
            cpu: flag(FIGURES, "cpuEnabled"),
            memory: flag(FIGURES, "memoryEnabled"),
            client_list: flag("Client List", "ShowClientList"),
            only_list: flag("Client List", "ShowClientList") && flag("Client List", "HideThumbnails"),
            list_systems: flag("Client List", "ShowSystem"),
            keep_alerts: flag("Alert History", "ShowAlertHistory") || !text(s.get(&["p", KEYS, "Newest_Alert_Hotkey"])).trim().is_empty(),
            alert_lines: flag("Alert History", "ShowAlertHistory").then(|| number("Alert History", "Lines", 3, 30) as usize),
            zoom: flag(BEHAVIOR, "ZoomOnHover").then(|| number(BEHAVIOR, "ZoomPercent", 110, 600)),
        }
    }
}
