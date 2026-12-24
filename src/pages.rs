//! What the settings window shows: pages with their settings, and how a text in the window
//! belongs to the settings file.
use crate::alerts::EVENTS;
use crate::extra::{GESTURES, gesture_bits, program_rows};
use crate::hotkeys::{Action, Hotkey, OTHER_LAYOUTS, Scope};
use crate::settings::{Settings, clean_title, color_text, convert_to_hex, on, text};
use serde_json::{Map, Value, json};
use std::sync::atomic::Ordering::Relaxed;

type Choices = &'static [(&'static str, &'static str)]; // shown text, value

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Switch,
    Int(i32, i32, &'static str),
    /// Any number from 0 on.
    Number(&'static str),
    Slider(i32, i32),
    Color,
    Font,
    Text,
    /// Character name.
    Name,
    Exe,
    /// Name of a profile or a group.
    Title,
    Key,
    Folder,
    Choice(Choices),
    Lines,
    Search,
}
use Kind::*;

/// One setting of a page.
pub struct Field {
    pub path: &'static str, // "g/..." for all profiles, "p/..." for the current profile
    pub label: &'static str,
    pub help: &'static str,
    pub kind: Kind,
    /// Switch this setting depends on, or several with "|" of which one is enough; "!" in front = it must be off.
    pub needs: &'static str,
    /// Heading above it.
    pub heading: &'static str,
}
const fn f(path: &'static str, label: &'static str, kind: Kind, help: &'static str) -> Field {
    Field { path, label, help, kind, needs: "", heading: "" }
}
const fn fx(path: &'static str, label: &'static str, kind: Kind, help: &'static str, needs: &'static str) -> Field {
    Field { path, label, help, kind, needs, heading: "" }
}
const fn headed(heading: &'static str, field: Field) -> Field {
    Field { heading, ..field }
}

/// A profile or group for a list. Older versions could make one without a name.
pub fn shown(name: &str) -> String {
    if name.is_empty() { "(no name)".into() } else { name.into() }
}
/// What the settings window calls a setting, for messages.
pub fn label(path: &[&str]) -> String {
    let name = path.join("/");
    let field = PAGES.iter().find_map(|p| Some((p, p.fields.iter().find(|f| f.path == name)?)));
    let event = || EVENTS.iter().find(|e| path.contains(&e.0)).map_or(name.clone(), |e| format!("Alert \"{}\"", e.1));
    field.map_or_else(event, |(page, f)| format!("{}, page {}", f.label, page.name))
}
/// What a page has besides simple settings.
#[derive(Clone, Copy)]
pub enum More {
    Nothing,
    Rows(fn() -> Table, &'static str), // table, heading
    Positions,
    Clients,
    Gestures,
    Group,
    AppGroup,
    Events,
    Sounds,
    Profile,
    Sharing,
    Tray,
    Fleet(Tab),
}
/// The pages of the fleet. Its buttons act at once, only the fields wait for "Apply".
#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Members,
    Groups,
    Layouts,
    History,
    Logins,
}
pub struct Page {
    pub group: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    /// Other words for the search.
    pub words: &'static str,
    pub fields: &'static [Field],
    pub more: More,
    /// Parts of the settings file this page changes, for the note about shared parts.
    pub parts: &'static [&'static str],
}

const LAYOUTS: Choices = &[("Alert inside, active outside", "1"), ("Active inside, alert outside", "2"), ("Alert instead of active", "3")];
const DIRECTIONS: Choices = &[
    ("Right, then down", "1"),
    ("Right, then up", "2"),
    ("Left, then down", "3"),
    ("Left, then up", "4"),
    ("Down, then right", "5"),
    ("Down, then left", "6"),
    ("Up, then right", "7"),
    ("Up, then left", "8"),
];
const SCOPES: Choices = &[("While a client is open", "1"), ("Only while a client is active", "0")];
const LOGIN_ORDER: Choices = &[("Oldest client first", "1"), ("Newest client first", "0")];
const QUICK_ORDER: Choices = &[("In the order they were added", "Added order"), ("By name", "Name")];
const PRIORITY: Choices = &[("Show the latest alert", "1"), ("Keep the first until it ends", "0")];
const DPS_ORDER: Choices = &[("Incoming first", "1"), ("Outgoing first", "2")];
const FIGURES: Choices = &[("Strip at the bottom", "strip"), ("Lines in the picture", "lines")];
const SPEEDS: Choices = &[("Slow", "-3"), ("Normal", "0"), ("Fast", "3")];
const THEMES: Choices = &[("Like Windows", "system"), ("Light", "light"), ("Dark", "dark")];
pub const GESTURE_CHOICES: Choices = &[
    ("Off", "0"),
    ("Left click", "1"),
    ("Right click / drag", "2"),
    ("Left + right drag", "3"),
    ("Shift + left click", "5"),
    ("Shift + right click / drag", "6"),
    ("Shift + left + right drag", "7"),
    ("Ctrl + left click", "9"),
    ("Ctrl + right click / drag", "10"),
    ("Ctrl + left + right drag", "11"),
    ("Ctrl + Shift + left click", "13"),
    ("Ctrl + Shift + right click / drag", "14"),
    ("Ctrl + Shift + left + right drag", "15"),
];
const BOSS: Choices = &[("Becomes wing commander", "wing"), ("Becomes squad commander", "squad"), ("Stays where it is", "none")];
const BUTTONS: Choices = &[("In a row", "bar"), ("In a column", "column"), ("Two by two", "square"), ("Separate, each at its own place", "separate")];
const PX: i32 = 16_384;
const FAR: i32 = 100_000;
const TEXT_ON: &str = "p/Thumbnail Settings/ShowThumbnailTextOverlay";
const FIT_OFF: &str = "!p/Thumbnail Settings/FitText";
const GAME_LOGS: &str = "p/Game Logs Monitoring/gameLogsMonitoringEnabled";

pub static PAGES: &[Page] = &[
    Page {
        group: "Fleet",
        name: "Members",
        help: "",
        words: "invite kick boss accept watch list pilots",
        fields: &[],
        more: More::Fleet(Tab::Members),
        parts: &[],
    },
    Page {
        group: "Fleet",
        name: "Groups",
        help: "A group is a saved set of pilots, for example the ones who leave before the payout.",
        words: "invite kick pilots",
        fields: &[],
        more: More::Fleet(Tab::Groups),
        parts: &[],
    },
    Page {
        group: "Fleet",
        name: "Layouts",
        help: "A layout knows who sits in which wing and squad. Pilots are invited straight into their seat, and pilots who are in the fleet already are moved.",
        words: "wing squad commander seat arrange designer folder",
        fields: &[],
        more: More::Fleet(Tab::Layouts),
        parts: &[],
    },
    Page {
        group: "Fleet",
        name: "History",
        help: "Every pilot the program has seen in a fleet you led. It looks for a new fleet when it starts, while a fleet page is open and at every fleet shortcut.",
        words: "pilots last seen",
        fields: &[],
        more: More::Fleet(Tab::History),
        parts: &[],
    },
    Page {
        group: "Fleet",
        name: "Characters and shortcuts",
        help: "Log in every character that can be the fleet boss, one for each pack is enough. The login opens the EVE website in your browser, the program never sees your password.",
        words: "login boss hotkey button overlay always on top pochvenfleetmaker",
        fields: &[
            f("g/Fleet/KickGroupHotkey", "Kick the group", Key, "The group that is marked for the shortcuts on the page Groups."),
            f("g/Fleet/InviteBackHotkey", "Invite back", Key, "The pilots of the last kick, or else the group for the shortcuts."),
            f("g/Fleet/InviteAllHotkey", "Invite all", Key, "Every running client that is not in the fleet."),
            f("g/Fleet/ArrangeHotkey", "Arrange the fleet", Key, "Invites and moves everybody into the layout for the invites (page Layouts)."),
            f("g/Fleet/ButtonLayout", "Buttons on the screen", Choice(BUTTONS), "The shortcuts with \"On screen\" are also buttons in front of the game while a client is open. Hold the right mouse button to move them, if \"Lock positions and sizes\" (page Layout) is off. \"Kick\" asks for a second click."),
            f("g/Fleet/BossPosition", "The boss, when pilots are invited", Choice(BOSS), "When the boss becomes a commander, pilots without a seat in the layout land next to the boss, so one right click in the game adds them all to the watch list."),
            f("g/Fleet/ClientID", "Application ID", Text, "Only for an application of your own at developers.eveonline.com, with the callback http://localhost:8766/callback and the scopes esi-fleets.read_fleet.v1 and esi-fleets.write_fleet.v1. Empty = the built-in one."),
        ],
        more: More::Fleet(Tab::Logins),
        parts: &[],
    },
    Page {
        group: "Thumbnails",
        name: "Appearance",
        help: "",
        words: "look size transparent",
        fields: &[
            f(TEXT_ON, "Show text on thumbnails", Switch, "Character name, solar system, DPS, figures and alerts."),
            fx("p/Thumbnail Settings/ThumbnailTextFont", "Font", Font, "An installed font.", TEXT_ON),
            fx("p/Thumbnail Settings/FitText", "Fit the text to the thumbnail", Switch, "As large as possible: name at the top, system at the bottom. Off = your own size and position.", TEXT_ON),
            fx("p/Thumbnail Settings/ThumbnailTextSize", "Text size", Int(1, 200, "pt"), "", FIT_OFF),
            fx("p/Thumbnail Settings/ThumbnailTextColor", "Text color", Color, "Characters can have their own on the page Character colors.", FIT_OFF),
            fx("p/Thumbnail Settings/ThumbnailTextMargins/x", "Space left of the text", Int(0, PX, "px"), "", FIT_OFF),
            fx("p/Thumbnail Settings/ThumbnailTextMargins/y", "Space above the text", Int(0, PX, "px"), "", FIT_OFF),
            f("p/Thumbnail Settings/ThumbnailOpacity", "Opacity", Slider(0, 100), "0 % hides the picture. Text and borders stay."),
            f("g/ThumbnailBackgroundColor", "Background color", Color, "Behind the live picture."),
            f("p/Thumbnail Settings/ShowClientHighlightBorder", "Border around the active client", Switch, ""),
            fx("p/Thumbnail Settings/ClientHighligtColor", "Active border color", Color, "", "p/Thumbnail Settings/ShowClientHighlightBorder"),
            f("p/Thumbnail Settings/ClientHighligtBorderthickness", "Border width", Int(1, 100, "px"), "For the active client, alerts, the Quick Group and excluded characters."),
            fx("p/Thumbnails Visuals/UnfocusedBorderClearDelay", "Remove the active border after leaving EVE", Int(0, 60_000, "ms"), "How long it stays when another program becomes active.", "p/Thumbnail Settings/ShowClientHighlightBorder"),
            f("p/Thumbnails Visuals/EventActiveBorderMode", "Alert and active border together", Choice(LAYOUTS), "The test thumbnail shows it when the game logs, the alert border and at least one alert are on."),
            f("p/Thumbnail Settings/ShowAllColoredBorders", "Border around inactive clients", Switch, ""),
            fx("p/Thumbnail Settings/InactiveClientBorderColor", "Inactive border color", Color, "", "p/Thumbnail Settings/ShowAllColoredBorders"),
            fx("p/Thumbnail Settings/InactiveClientBorderthickness", "Inactive border width", Int(1, 100, "px"), "", "p/Thumbnail Settings/ShowAllColoredBorders"),
        ],
        more: More::Nothing,
        parts: &["Thumbnail Settings", "Thumbnails Visuals"],
    },
    Page {
        group: "Thumbnails",
        name: "Labels",
        help: "Only the text on the thumbnails changes, not the name of the character.",
        words: "alias anonymous random own names custom",
        fields: &[
            f("p/Thumbnails Visuals/AnonymizeThumbnails", "Hide the character names", Switch, "Every character gets a random name from the list below."),
            fx("p/Thumbnails Visuals/AnonymousNames", "Random names", Lines, "One per line. When the list is used up: Pilot and a number.", "p/Thumbnails Visuals/AnonymizeThumbnails"),
        ],
        more: More::Rows(|| Table::Labels, "Own names"),
        parts: &["Thumbnails Visuals"],
    },
    Page {
        group: "Thumbnails",
        name: "Character colors",
        help: "The text color counts only when Fit the text to the thumbnail is off, and a border color only when that border is on (page Appearance). An empty field stands for the normal color.",
        words: "custom border text per character colours",
        fields: &[f("p/Custom Colors/cColorActive", "Use own colors for characters", Switch, "Characters that are not in the list keep the normal colors.")],
        more: More::Rows(|| Table::Colors, "Characters"),
        parts: &["Custom Colors"],
    },
    Page {
        group: "Thumbnails",
        name: "Layout",
        help: "",
        words: "position size lock snap off-screen outside lost monitor bring back reset save sizes",
        fields: &[
            f("p/Thumbnails Behavior/AutoSaveThumbnailPositions", "Save positions and sizes automatically", Switch, "When you turn it on and each time you move or resize one with the mouse, also those without a saved place. Off = only with Save positions and Bring back, below or in the tray menu."),
            f("p/Thumbnails Behavior/LockThumbnailPositions", "Lock positions and sizes", Switch, "Thumbnails cannot be moved or resized with the mouse."),
            f("p/Thumbnails Behavior/PreserveThumbPosOnLogout", "Keep the place after logout", Switch, "Off = back to the start position on the login screen."),
            f("g/ThumbnailStartLocation/x", "Start position, from the left", Int(-FAR, FAR, "px"), "Can be negative for a monitor on the left."),
            f("g/ThumbnailStartLocation/y", "Start position, from the top", Int(-FAR, FAR, "px"), ""),
            f("g/ThumbnailStartLocation/width", "Start width", Int(1, PX, "px"), ""),
            f("g/ThumbnailStartLocation/height", "Start height", Int(1, PX, "px"), ""),
            f("g/ThumbnailMinimumSize/width", "Smallest width", Int(1, PX, "px"), "When you resize with the mouse."),
            f("g/ThumbnailMinimumSize/height", "Smallest height", Int(1, PX, "px"), ""),
            f("g/ThumbnailSnap", "Snap to other thumbnails", Switch, ""),
            fx("g/ThumbnailSnap_Distance", "Snap distance", Int(1, 1000, "px"), "", "g/ThumbnailSnap"),
        ],
        more: More::Positions,
        parts: &["Thumbnails Behavior"],
    },
    Page {
        group: "Thumbnails",
        name: "Automatic placement",
        help: "New thumbnails are placed next to each other, beginning at the start position.",
        words: "arrange grid login screen",
        fields: &[
            f("p/Thumbnails Behavior/ShiftThumbsForLoginScreen", "Place login screens", Switch, ""),
            f("p/Thumbnails Behavior/ShiftThumbsForLoggedInCharacters", "Place characters without a saved position", Switch, ""),
            f("p/Thumbnails Behavior/ShiftThumbsCollisionCheck", "Use only free places", Switch, "Skips places where another thumbnail is."),
            f("p/Thumbnails Behavior/ShiftThumbsDirection", "Direction", Choice(DIRECTIONS), ""),
            f("p/Thumbnails Behavior/ShiftThumbHorizontalStep", "Horizontal distance", Int(0, PX, "px"), "0 = the width of the thumbnail."),
            f("p/Thumbnails Behavior/ShiftThumbVerticalStep", "Vertical distance", Int(0, PX, "px"), "0 = the height of the thumbnail."),
        ],
        more: More::Nothing,
        parts: &["Thumbnails Behavior"],
    },
    Page {
        group: "Thumbnails",
        name: "Visibility",
        help: "",
        words: "hide topmost always on top screenshot stream obs capture hidden characters",
        fields: &[
            f("p/Thumbnails Behavior/HideThumbnails", "Hide all thumbnails", Switch, ""),
            f("p/Thumbnail Settings/HideThumbnailsOnLostFocus", "Hide them while another program is active", Switch, "The ones of clients on the login screen stay. Programs with a thumbnail of their own do not count."),
            f("p/Thumbnails Behavior/HideThumbForActiveWin", "Hide the thumbnail of the active client", Switch, ""),
            f("p/Thumbnail Settings/ShowThumbnailsAlwaysOnTop", "Keep thumbnails above other windows", Switch, ""),
            f("p/Thumbnails Behavior/ExcludeThumbnailsFromCapture", "Leave thumbnails out of screenshots and streams", Switch, "Depends on the recording program."),
            f("p/Thumbnails Behavior/PreserveCharNameOnLogout", "Keep the last name on the login screen", Switch, ""),
        ],
        more: More::Rows(|| Table::Hidden, "Characters without a thumbnail"),
        parts: &["Thumbnails Behavior", "Thumbnail Settings", "Thumbnail Visibility"],
    },
    Page {
        group: "Thumbnails",
        name: "Mouse actions",
        help: "What the mouse does on a thumbnail. For left + right press the right button first. A hidden thumbnail comes back when you turn Hide all thumbnails on and off again.",
        words: "click drag gesture move resize minimize close exclude",
        fields: &[f("p/Thumbnails Behavior/ClickThroughActive", "Click through thumbnails", Switch, "The mouse reaches the window behind them. Turn it off here or in the tray menu.")],
        more: More::Gestures,
        parts: &["Thumbnails Interactions", "Thumbnails Behavior"],
    },
    Page {
        group: "Thumbnails",
        name: "Client list and alert history",
        help: "Small windows in front of the game while a client is open. Hold the right mouse button to move them, if \"Lock positions and sizes\" (page Layout) is off.",
        words: "zoom enlarge larger hover log events panel overlay window",
        fields: &[
            headed("Client list", f("p/Client List/ShowClientList", "Show the client list", Switch, "One line for each client. A click switches to it.")),
            fx("p/Client List/HideThumbnails", "Hide the thumbnails meanwhile", Switch, "Only the list, for more room and less work for the PC.", "p/Client List/ShowClientList"),
            fx("p/Client List/ShowSystem", "Show the solar system in it", Switch, "", "p/Client List/ShowClientList"),
            headed("Alert history", f("p/Alert History/ShowAlertHistory", "Show the latest alerts", Switch, "The ones you have turned on on the page Event alerts, with the EVE time. A click switches to the client.")),
            fx("p/Alert History/Lines", "Number of lines", Int(3, 30, ""), "", "p/Alert History/ShowAlertHistory"),
            headed("Thumbnail under the mouse", f("p/Thumbnails Behavior/ZoomOnHover", "Zoom in", Switch, "Until you click or the mouse leaves it.")),
            fx("p/Thumbnails Behavior/ZoomPercent", "Size", Int(110, 600, "%"), "", "p/Thumbnails Behavior/ZoomOnHover"),
        ],
        more: More::Nothing,
        parts: &["Client List", "Alert History", "Thumbnails Behavior"],
    },
    Page {
        group: "Switching",
        name: "Keyboard shortcuts",
        help: "Press Record and then the keys, or type them the AutoHotkey way: ^ Ctrl, ! Alt, + Shift, # Win, for example ^F1 or XButton1 & 1.",
        words: "hotkey suspend pause reload exit",
        fields: &[
            f("p/Hotkeys Settings/SwitchToPreviousWindow_Hotkey", "Previous client", Key, "Back to the client or listed program you came from."),
            f("p/Hotkeys Settings/Newest_Alert_Hotkey", "To the client with the newest alert", Key, "When that one is active already: to the one before it."),
            f("p/Hotkeys Settings/CycleEveryLoggedIn_Hotkey", "Next logged-in character", Key, "Leaves out excluded characters, and the Quick Group when other groups skip it."),
            f("p/Hotkeys Settings/Login_Screen_Cycle_Hotkey", "Next login screen", Key, ""),
            f("p/Hotkeys Settings/LoginScreenCycleDirection", "Order of the login screens", Choice(LOGIN_ORDER), ""),
            f("g/Suspend_Hotkeys_Hotkey", "Suspend switching shortcuts", Key, "The ones for EVE. Shortcuts for other programs keep working."),
            f("p/Hotkeys Settings/Suspend_All_Hotkeys_Hotkey", "Suspend all shortcuts", Key, "Press it again to turn them on."),
            f("p/Hotkeys Settings/HideThumbnailsHotkey", "Hide thumbnails", Key, ""),
            f("p/Hotkeys Settings/ToggleLivePreviewsHotkey", "Pause live previews", Key, "Hides the thumbnails until you press it again."),
            f("p/Hotkeys Settings/ClickThroughHotkey", "Click through thumbnails", Key, ""),
            f("p/Hotkeys Settings/Minimize_All_Hotkey", "Minimize all clients", Key, "Without the characters that are never minimized (page Activation and placement)."),
            f("p/Hotkeys Settings/Close_Active_EVE_Win_Hotkey", "Close the active client", Key, ""),
            f("p/Hotkeys Settings/Close_All_EVE_Win_Hotkey", "Close all clients", Key, "Without the ones on the page Close protection."),
            f("p/Hotkeys Settings/Reload_Program_Hotkey", "Reload", Key, ""),
            f("p/Hotkeys Settings/Exit_Program_Hotkey", "Exit", Key, ""),
            f("g/Global_Hotkeys", "Switching shortcuts work", Choice(SCOPES), "Also the ones that close clients. Shortcuts for other programs always work."),
            f("p/Hotkeys Settings/AutoWildcardWindowHotkeys", "Also with other keys held", Switch, "Switching shortcuts, also those for other programs, work while Shift, Ctrl or Alt is held, like * in front of them."),
        ],
        more: More::Nothing,
        parts: &["Hotkeys Settings"],
    },
    Page {
        group: "Switching",
        name: "Character shortcuts",
        help: "When a shortcut is used more than once: Quick Group first, then the character, then groups. The next one counts when no such character is logged in.",
        words: "hotkey pilot",
        fields: &[],
        more: More::Rows(|| Table::Keys, ""),
        parts: &["Hotkeys"],
    },
    Page {
        group: "Switching",
        name: "Character groups",
        help: "A shortcut goes through the characters of a group in this order.",
        words: "hotkey cycle next previous first members",
        fields: &[],
        more: More::Group,
        parts: &["Hotkey Groups"],
    },
    Page {
        group: "Switching",
        name: "Quick Group",
        help: "Characters you pick while playing: Shift + right click on a thumbnail adds or removes one (page Mouse actions).",
        words: "hotkey excluded",
        fields: &[
            f("p/Hotkeys Settings/QuickGroupHotkey", "Next in the Quick Group", Key, "Counts before all other switching shortcuts with the same keys."),
            f("p/Hotkeys Settings/QuickGroupSortOrder", "Order", Choice(QUICK_ORDER), ""),
            f("p/Hotkeys Settings/QuickGroupColor", "Border color", Color, ""),
            f("p/Hotkeys Settings/QuickGroupIgnoredInOtherGroups", "Skip its members in other groups", Switch, ""),
            f("p/Hotkeys Settings/QuickGroupResetsPosition", "Other groups start over afterwards", Switch, ""),
            f("p/Hotkeys Settings/PreserveQuickGroupOnLogout", "Keep members after logout", Switch, ""),
            f("p/Hotkeys Settings/dynamicGroupsColor", "Border color of excluded characters", Color, "Shift + left click on a thumbnail excludes a character from all groups."),
            f("p/Hotkeys Settings/PreserveDisabledOnLogout", "Keep them excluded after logout", Switch, ""),
        ],
        more: More::Nothing,
        parts: &["Hotkeys Settings"],
    },
    Page {
        group: "Switching",
        name: "Switching behavior",
        help: "",
        words: "hold delay logout",
        fields: &[
            f("p/Hotkeys Settings/KeepGroupsPositions", "Remember the place in each group", Switch, "Off = a group goes on from the active character, as the Quick Group always does."),
            f("p/Hotkeys Settings/GroupsHoldDelay", "Shortest time between two switches", Int(30, 10_000, "ms"), "While a group shortcut is held. Single presses always count."),
            f("p/Hotkeys Settings/PreserveHotkeysOnLogout", "Shortcuts still find a client after logout", Switch, "The shortcut of the last character goes to its login screen."),
        ],
        more: More::Nothing,
        parts: &["Hotkeys Settings"],
    },
    Page {
        group: "EVE windows",
        name: "Activation and placement",
        help: "",
        words: "minimize maximize restore position size never",
        fields: &[
            f("p/Client Settings/MinimizeInactiveClients", "Minimize the other clients after switching", Switch, "Clients on the login screen stay as they are."),
            fx("g/Minimize_Delay", "Minimize after", Int(50, 60_000, "ms"), "", "p/Client Settings/MinimizeInactiveClients"),
            f("p/Client Settings/AlwaysMaximize", "Maximize a client when switching to it", Switch, "With a thumbnail or a shortcut."),
            f("p/Client Settings/TrackClientPossitions", "Restore saved client positions", Switch, "When a character logs in. One that was saved as maximized is also maximized when you switch to it."),
        ],
        more: More::Clients,
        parts: &["Client Settings"],
    },
    Page {
        group: "EVE windows",
        name: "Close protection",
        help: "Close all clients leaves these open.",
        words: "never close exceptions",
        fields: &[
            f("p/Client Settings/DontCloseOnLoginScreen", "Clients on the login screen", Switch, ""),
            f("p/Client Settings/dontCloseActiveClient", "The active client", Switch, "Also when another program is active: the client you used last."),
            f("p/Hotkeys Settings/DontCloseDisabledClients", "Characters excluded from groups", Switch, ""),
            f("p/Hotkeys Settings/DontCloseQuickGroupClients", "Members of the Quick Group", Switch, ""),
        ],
        more: More::Rows(|| Table::KeepOpen, "These characters"),
        parts: &["Client Settings", "Hotkeys Settings"],
    },
    Page {
        group: "Monitoring & alerts",
        name: "Log sources",
        help: "The program only reads the log files EVE writes itself.",
        words: "folder chat game monitored characters",
        fields: &[
            f(GAME_LOGS, "Read the game logs", Switch, "Needed for alerts, DPS, ISK, ore and session time. Turn on Log to file in EVE."),
            f("p/Game Logs Monitoring/gameLogsDirectory", "Folder of the game logs", Folder, "Empty = found automatically."),
            f("p/Game Logs Monitoring/chatLogsDirectory", "Folder of the chat logs", Folder, "For solar systems. Empty = found automatically."),
            f("p/Game Logs Monitoring/monitoringInterval", "Read every", Int(50, 60_000, "ms"), ""),
            f("p/Game Logs Monitoring/monitorOnlySelectedChars", "Alerts, DPS and figures only for some characters", Switch, "Figures from the game logs: ISK, ore and session time."),
        ],
        more: More::Rows(|| Table::Watched, "These characters"),
        parts: &["Game Logs Monitoring"],
    },
    Page {
        group: "Monitoring & alerts",
        name: "Solar systems",
        help: "",
        words: "local chat",
        fields: &[
            f("p/Game Logs Monitoring/systemTrackingEnabled", "Show the solar system", Switch, "Read from the log of the Local chat."),
            fx("p/Game Logs Monitoring/systemColorsEnabled", "Color for each solar system", Switch, "Characters in the same system have the same color.", "p/Game Logs Monitoring/systemTrackingEnabled"),
        ],
        more: More::Nothing,
        parts: &["Game Logs Monitoring"],
    },
    Page {
        group: "Monitoring & alerts",
        name: "Alert behavior",
        help: "",
        words: "flash event duration focused mute",
        fields: &[
            f("p/Game Logs Monitoring/showEventText", "Show the alert as text", Switch, "On the thumbnail, for example Warp disrupted."),
            f("p/Game Logs Monitoring/flashBorderEnabled", "Flash the border", Switch, "In the color of the alert."),
            fx("p/Game Logs Monitoring/flashBorderInterval", "Flash every", Int(50, 60_000, "ms"), "", "p/Game Logs Monitoring/flashBorderEnabled"),
            f("p/Game Logs Monitoring/eventDisplayDuration", "Show an alert for", Int(100, 3_600_000, "ms"), ""),
            f("p/Game Logs Monitoring/lastEventPriority", "Another alert arrives", Choice(PRIORITY), ""),
            f("p/Game Logs Monitoring/stopDisplayingOnSwitch", "End the alert when switching to the client", Switch, ""),
            f("p/Game Logs Monitoring/supressForFocused", "No alert on the active client", Switch, "Sounds have their own switch below."),
            f("p/Game Logs Monitoring/suppressFocusedEventSounds", "No sound for the active client", Switch, ""),
        ],
        more: More::Nothing,
        parts: &["Game Logs Monitoring"],
    },
    Page {
        group: "Monitoring & alerts",
        name: "Event alerts",
        help: "",
        words: "combat attack player npc faction officer capital neut miss smartbomb warp scram decloak gate jump fleet invite conversation dock mining crystal shooting ammo charges capacitor jam ecm color sound volume",
        fields: &[],
        more: More::Events,
        parts: &["Game Logs Monitoring"],
    },
    Page {
        group: "Monitoring & alerts",
        name: "DPS",
        help: "",
        words: "damage incoming outgoing em thermal kinetic explosive",
        fields: &[
            f("p/DPS Monitoring/outgoingDPSEnabled", "Show outgoing DPS", Switch, ""),
            fx("p/DPS Monitoring/outgoingDPSThreshold", "Only from", Number("DPS"), "0 = any damage.", "p/DPS Monitoring/outgoingDPSEnabled"),
            f("p/DPS Monitoring/incomingDPSEnabled", "Show incoming DPS", Switch, ""),
            fx("p/DPS Monitoring/incomingDPSThreshold", "Only from", Number("DPS"), "0 = any damage.", "p/DPS Monitoring/incomingDPSEnabled"),
            fx("p/DPS Monitoring/showIncomingDPSResistances", "Show the incoming damage types", Switch, "Estimate in percent for EM, thermal, kinetic and explosive. ? = unknown.", "p/DPS Monitoring/incomingDPSEnabled"),
            f("p/DPS Monitoring/dpsDisplayOrder", "Order", Choice(DPS_ORDER), "When both are shown."),
            f("p/DPS Monitoring/dpsAverageSeconds", "Average over", Int(1, 3600, "s"), ""),
            f("p/DPS Monitoring/hideDPSForFocused", "Hide it on the active client", Switch, ""),
        ],
        more: More::Nothing,
        parts: &["DPS Monitoring"],
    },
    Page {
        group: "Monitoring & alerts",
        name: "Figures on the thumbnails",
        help: "",
        words: "isk bounty ticks mining ore session time cpu ram memory counter meter",
        fields: &[
            headed("From the logs of the game", fx("p/Thumbnail Figures/bountyEnabled", "ISK from bounties", Switch, "Per hour, and the sum since the login.", GAME_LOGS)),
            fx("p/Thumbnail Figures/miningEnabled", "Mining", Switch, "Units per hour and how much was lost.", GAME_LOGS),
            fx("p/Thumbnail Figures/averageMinutes", "Average over", Int(1, 240, "min"), "", "p/Thumbnail Figures/bountyEnabled|p/Thumbnail Figures/miningEnabled"),
            fx("p/Thumbnail Figures/sessionTimeEnabled", "Session time", Switch, "How long the character is logged in.", GAME_LOGS),
            headed("From Windows", f("p/Thumbnail Figures/cpuEnabled", "CPU of the client", Switch, "In percent of the whole computer.")),
            f("p/Thumbnail Figures/memoryEnabled", "Memory of the client", Switch, ""),
            headed("Look", f("p/Thumbnail Figures/place", "Place", Choice(FIGURES), "")),
            f("p/Thumbnail Figures/hideForFocused", "Hide them on the active client", Switch, ""),
        ],
        more: More::Nothing,
        parts: &["Thumbnail Figures"],
    },
    Page {
        group: "Monitoring & alerts",
        name: "Sounds",
        help: "WAV, MP3 and every other file Windows can play.",
        words: "audio wav mp3 volume library voice speech tts",
        fields: &[
            f("g/MasterSoundVolume", "Volume of all alerts", Slider(0, 300), "More than 100 % makes a sound louder than the file."),
            f("g/MaxSimultaneousSounds", "Sounds at the same time", Int(1, 16, ""), "One more stops the oldest."),
            f("g/SoundRepeatTimeout", "Same sound again after", Int(0, 3_600_000, "ms"), "0 = at once."),
            headed("Read aloud", fx("p/Game Logs Monitoring/speakAlerts", "Read alerts aloud", Switch, "With the voice of Windows, without internet. The same alert again after 10 seconds.", GAME_LOGS)),
            fx("p/Game Logs Monitoring/speakName", "With the name of the character", Switch, "", "p/Game Logs Monitoring/speakAlerts"),
            fx("p/Game Logs Monitoring/speakSpeed", "Speed", Choice(SPEEDS), "", "p/Game Logs Monitoring/speakAlerts"),
        ],
        more: More::Sounds,
        parts: &["Game Logs Monitoring"],
    },
    Page {
        group: "Profiles",
        name: "Profile management",
        help: "The list at the top left chooses the profile. Apply makes it the active one.",
        words: "new create copy rename delete activate hotkey",
        fields: &[],
        more: More::Profile,
        parts: &[],
    },
    Page {
        group: "Profiles",
        name: "Shared sections",
        help: "A shared section uses the settings of the profile Default. The own settings are kept and come back when it is no longer shared. Saved positions always belong to one profile.",
        words: "inherit global default",
        fields: &[],
        more: More::Sharing,
        parts: &[],
    },
    Page {
        group: "Other applications",
        name: "Application shortcuts",
        help: "Programs in this list get a thumbnail and can have a shortcut. The window title can be empty or a part of it.",
        words: "exe program window hotkey",
        fields: &[],
        more: More::Rows(|| Table::Programs, ""),
        parts: &["Non-EVE Applications"],
    },
    Page {
        group: "Other applications",
        name: "Application groups",
        help: "A shortcut goes through the windows of a group in this order.",
        words: "exe program window hotkey cycle",
        fields: &[],
        more: More::AppGroup,
        parts: &["Non-EVE Applications"],
    },
    Page {
        group: "Application",
        name: "Tray menu",
        help: "Which commands the menu of the tray icon has.",
        words: "commands icon",
        fields: &[],
        more: More::Tray,
        parts: &["Tray Menu Settings"],
    },
    Page {
        group: "Application",
        name: "Advanced",
        help: "",
        words: "theme dark light polling performance keyboard layout",
        fields: &[
            f("g/SettingsTheme", "Colors of this window", Choice(THEMES), ""),
            f("p/Thumbnails Behavior/ThumbnailPollingInterval", "Look for windows every", Int(50, 1000, "ms"), "More = less work for the computer, but changes show later."),
            f("p/Other/SlowThumbnailCreation", "Create the live pictures one after another", Switch, "Starts after 3 seconds. For computers that stutter at the start."),
            f("p/Other/AutoPauseOnDwmFailure", "Pause live previews when Windows cannot show them", Switch, "Turn them on again in the tray menu."),
            f("p/Other/SwitchLangOnErr", "Look for keys in other keyboard layouts", Switch, "When a shortcut has a character that the current layout does not have."),
        ],
        more: More::Nothing,
        parts: &["Other", "Thumbnails Behavior"],
    },
];
/// Parts of the settings a profile can share with "Default": section, name, settings that another page shows.
pub const PARTS: [(&str, &str, &str); 18] = [
    ("Thumbnail Settings", "Text, borders, opacity", "With \"Hide them while another program is active\" and \"Keep thumbnails above other windows\"."),
    ("Thumbnails Visuals", "Labels, alert border", "With \"Remove the active border after leaving EVE\"."),
    ("Thumbnails Behavior", "Layout, placement, visibility", "With \"Click through thumbnails\", \"Look for windows every\" and the thumbnail under the mouse."),
    ("Thumbnails Interactions", "Mouse actions", ""),
    ("Custom Colors", "Character colors", ""),
    ("Thumbnail Visibility", "Hidden characters", ""),
    ("Hotkeys Settings", "Keyboard shortcuts, Quick Group", "With the page Switching behavior and the close protection of the Quick Group and excluded characters."),
    ("Hotkeys", "Character shortcuts", ""),
    ("Hotkey Groups", "Character groups", ""),
    ("Client Settings", "EVE windows", ""),
    ("Game Logs Monitoring", "Logs, solar systems, alerts", "With reading alerts aloud."),
    ("DPS Monitoring", "DPS", ""),
    ("Thumbnail Figures", "Figures on the thumbnails", ""),
    ("Client List", "Client list", ""),
    ("Alert History", "Alert history", ""),
    ("Non-EVE Applications", "Other applications", ""),
    ("Tray Menu Settings", "Tray menu", ""),
    ("Other", "Advanced", ""),
];
pub const EVENT_PATH: [&str; 3] = ["p", "Game Logs Monitoring", "monitoredEvents"];

/// Stands for the clients without a character in the list of hidden ones, whose key is an empty name.
pub const LOGIN_SCREENS: &str = "(login screens)";
/// Lists of which each entry is one row.
#[derive(Clone, PartialEq, Debug)]
pub enum Table {
    Keys,
    Colors,
    Labels,
    Hidden,
    KeepOpen,
    KeepShown,
    Watched,
    Group(String),
    Programs,
    AppGroup(String),
    Library,
}
impl Table {
    pub fn columns(&self) -> &'static [(&'static str, Kind, i32)] {
        match self {
            Table::Keys => &[("Character", Name, 5), ("Shortcut", Key, 4)],
            Table::Colors => &[("Character", Name, 4), ("Active border", Color, 3), ("Inactive border", Color, 3), ("Text", Color, 3)],
            Table::Labels => &[("Character", Name, 1), ("Shown name", Text, 1)],
            Table::Hidden | Table::KeepOpen | Table::KeepShown | Table::Watched | Table::Group(_) => &[("Character", Name, 1)],
            Table::Programs => &[("Program", Exe, 3), ("Window title", Text, 3), ("Shortcut", Key, 4)],
            Table::AppGroup(_) => &[("Program", Exe, 1), ("Window title", Text, 1)],
            Table::Library => &[("File", Text, 4), ("Volume in %", Int(0, 300, "%"), 1)],
        }
    }
    /// Does the order of the rows matter?
    pub fn ordered(&self) -> bool {
        matches!(self, Table::Keys | Table::Group(_) | Table::AppGroup(_))
    }
    /// Are two rows with the same first column (and title of a program) one too many?
    fn same(&self, a: &[String], b: &[String]) -> bool {
        let n = if matches!(self, Table::Programs | Table::AppGroup(_)) { 2 } else { 1 };
        !matches!(self, Table::Keys) && a.iter().zip(b).take(n).all(|(a, b)| a.trim().to_lowercase() == b.trim().to_lowercase())
    }
    pub fn rows(&self, s: &Settings) -> Vec<Vec<String>> {
        let names = |path: &[&str]| s.list(path).iter().map(|n| vec![clean_title(n.trim()).to_string()]).collect();
        match self {
            Table::Keys => s.hotkeys().into_iter().map(|(n, k)| vec![clean_title(&n).to_string(), k]).collect(),
            Table::Colors => {
                let part = |k| s.get(&["p", "Custom Colors", "cColors", k]).as_array().map(|a| a.iter().map(color_text).collect()).unwrap_or_default();
                let lists: [Vec<String>; 4] = [part("CharNames"), part("Bordercolor"), part("IABordercolor"), part("TextColor")];
                let n = lists.iter().map(Vec::len).max().unwrap_or(0);
                let mut rows: Vec<Vec<String>> = (0..n).map(|i| lists.iter().map(|l| l.get(i).cloned().unwrap_or_default()).collect()).collect();
                rows.iter_mut().for_each(|r| r[0] = clean_title(r[0].trim()).to_string());
                rows
            }
            Table::Labels => {
                let part = |k| text(s.get(&["p", "Thumbnails Visuals", "CustomThumbnailNames", k]));
                let (names, labels) = (part("Characters"), part("Names"));
                let labels: Vec<&str> = labels.split('\n').map(str::trim).collect();
                if names.is_empty() {
                    return vec![];
                }
                let names = names.strip_suffix('\n').unwrap_or(&names).split('\n');
                names.enumerate().map(|(i, n)| vec![clean_title(n.trim()).to_string(), labels.get(i).unwrap_or(&"").to_string()]).collect()
            }
            Table::Hidden => {
                let shown = |n: String| if n.is_empty() { LOGIN_SCREENS.into() } else { n.trim().to_string() };
                s.keys(&["p", "Thumbnail Visibility"]).into_iter().map(|n| vec![shown(n)]).collect()
            }
            Table::KeepOpen => names(&["p", "Client Settings", "DontCloseClients"]),
            Table::KeepShown => names(&["p", "Client Settings", "Dont_Minimize_Clients"]),
            Table::Watched => names(&["p", "Game Logs Monitoring", "charsToMonitor"]),
            Table::Group(g) => names(&["p", "Hotkey Groups", g, "Characters"]),
            Table::Programs => program_rows(s).into_iter().map(|((e, t), k)| vec![e, t, k]).collect(),
            Table::AppGroup(g) => {
                let part = |k| s.list(&["p", "Non-EVE Applications", "NonEVEGroups", g, k]);
                let (exe, title) = (part("exe"), part("title"));
                exe.into_iter().enumerate().map(|(i, e)| vec![e, title.get(i).cloned().unwrap_or_default()]).collect()
            }
            Table::Library => {
                let volumes = s.get(&["g", "SoundVolumes"]);
                let volume = |f: &str| volumes.as_object().into_iter().flatten().find(|(k, _)| k.to_lowercase() == f.to_lowercase()).map_or("100".into(), |(_, v)| text(v));
                s.list(&["g", "SoundLibrary"]).into_iter().map(|f| vec![volume(&f), f]).map(|mut r| { r.reverse(); r }).collect()
            }
        }
    }
    pub fn set_rows(&self, s: &mut Settings, rows: &[Vec<String>]) {
        let column = |i: usize| Value::from(rows.iter().map(|r| r[i].clone()).collect::<Vec<_>>());
        // a line end behind the last line only when that line is empty
        let lines = |i: usize| Value::from(rows.iter().map(|r| r[i].as_str()).collect::<Vec<_>>().join("\n") + if rows.last().is_some_and(|r| r[i].is_empty()) { "\n" } else { "" });
        match self {
            Table::Keys => s.set(&["p", "Hotkeys"], rows.iter().map(|r| json!({ r[0].as_str(): r[1] })).collect()),
            Table::Colors => {
                for (i, k) in ["CharNames", "Bordercolor", "IABordercolor", "TextColor"].into_iter().enumerate() {
                    s.set(&["p", "Custom Colors", "cColors", k], column(i));
                }
            }
            Table::Labels => {
                for (i, k) in ["Characters", "Names"].into_iter().enumerate() {
                    s.set(&["p", "Thumbnails Visuals", "CustomThumbnailNames", k], lines(i));
                }
            }
            Table::Hidden => {
                let key = |n: &str| if n == LOGIN_SCREENS { "" } else if n.is_empty() { " " } else { n }.to_string();
                s.set(&["p", "Thumbnail Visibility"], Value::Object(rows.iter().map(|r| (key(&r[0]), 1.into())).collect()));
            }
            Table::KeepOpen => s.set(&["p", "Client Settings", "DontCloseClients"], column(0)),
            Table::KeepShown => s.set(&["p", "Client Settings", "Dont_Minimize_Clients"], column(0)),
            Table::Watched => s.set(&["p", "Game Logs Monitoring", "charsToMonitor"], column(0)),
            Table::Group(g) => s.set(&["p", "Hotkey Groups", g, "Characters"], column(0)),
            Table::Programs => {
                for (i, k) in ["exe", "title", "hotkey"].into_iter().enumerate() {
                    s.set(&["p", "Non-EVE Applications", "NonEVEHotkeys", k], column(i));
                }
            }
            Table::AppGroup(g) => {
                for (i, k) in ["exe", "title"].into_iter().enumerate() {
                    s.set(&["p", "Non-EVE Applications", "NonEVEGroups", g, k], column(i));
                }
            }
            Table::Library => {
                s.set(&["g", "SoundLibrary"], column(0));
                let volumes: Map<String, Value> = rows.iter().map(|r| (r[0].clone(), whole(&r[1]).unwrap_or(100).into())).collect();
                s.set(&["g", "SoundVolumes"], volumes.into());
            }
        }
    }
    /// Adds a row at the end and returns its place. A row that exists already is returned instead.
    pub fn add(&self, s: &mut Settings, first: &str, title: &str) -> usize {
        let mut rows = self.rows(s);
        let mut row = vec![String::new(); self.columns().len()];
        row[0] = first.to_string();
        match self {
            Table::Colors => {
                let color = |k: &str| convert_to_hex(&color_text(s.get(&["p", "Thumbnail Settings", k])));
                row = vec![first.to_string(), color("ClientHighligtColor"), color("InactiveClientBorderColor"), color("ThumbnailTextColor")];
            }
            Table::Library => row[1] = "100".into(),
            Table::Programs | Table::AppGroup(_) => row[1] = title.into(),
            _ => {}
        }
        if let Some(i) = rows.iter().position(|r| self.same(r, &row)) {
            return i;
        }
        rows.push(row.clone());
        self.set_rows(s, &rows);
        self.rows(s).iter().position(|r| *r == row).unwrap_or(rows.len() - 1)
    }
}

pub fn whole(value: &str) -> Option<i32> {
    value.trim().parse::<f64>().ok().map(|n| n.round() as i32)
}
/// One text, number or switch in the settings.
#[derive(Clone, PartialEq, Debug)]
pub enum Slot {
    Path(Vec<String>),
    Cell(Table, usize, usize),
    /// Buttons and keys of a mouse action as bits.
    Gesture(&'static str),
    /// Is a part shared with "Default"? True = the choice for new profiles.
    Share(bool, &'static str),
    /// Names of the current profile and of the shown groups.
    Profile,
    Group(String),
    AppGroup(String),
    Search,
    Fleet(Entry),
}
/// A text on the pages of the fleet. It is no setting.
#[derive(Clone, PartialEq, Debug)]
pub enum Entry {
    Invite,
    Group,
    Layout,
    History,
    GroupName(String),
    // of the designer
    Design,
    Pilots,
    Find,
    Folder,
    FolderName(String),
}
impl Slot {
    pub fn path(path: &[&str]) -> Self {
        Slot::Path(path.iter().map(|p| p.to_string()).collect())
    }
    pub fn read(&self, s: &Settings) -> String {
        match self {
            Slot::Path(p) => {
                let v = s.get(&p.iter().map(String::as_str).collect::<Vec<_>>());
                let color = || p.last().is_some_and(|k| k == "color") || PAGES.iter().flat_map(|p| p.fields).any(|f| f.kind == Color && f.path == p.join("/"));
                if v.is_number() && color() { color_text(v) } else { text(v) }
            }
            Slot::Cell(t, row, col) => t.rows(s).get(*row).map_or(String::new(), |r| r[*col].clone()),
            Slot::Gesture(action) => gesture_bits(s, action).to_string(),
            Slot::Share(new, part) => (s.list(&Self::shared(*new)).iter().any(|p| p == part) as i32).to_string(),
            Slot::Profile => s.profile(),
            Slot::Group(g) | Slot::AppGroup(g) => g.clone(),
            Slot::Search | Slot::Fleet(_) => String::new(),
        }
    }
    fn shared(new: bool) -> [&'static str; 2] {
        if new { ["g", "NewProfileShared"] } else { ["p", "SharedSections"] }
    }
    /// Stores a text that `check` has accepted.
    pub fn write(&self, s: &mut Settings, kind: Kind, value: &str) {
        match self {
            Slot::Path(p) => {
                let path: Vec<&str> = p.iter().map(String::as_str).collect();
                let v = match kind {
                    // keeps the type, or going back to the old choice would count as a change
                    Switch if s.get(&path).is_boolean() => (value == "1").into(),
                    Switch if s.get(&path).is_string() => value.into(),
                    Switch | Int(..) | Slider(..) => whole(value).unwrap_or(0).into(),
                    Choice(_) => value.parse::<i32>().map_or_else(|_| value.into(), Value::from),
                    _ => value.into(),
                };
                s.set(&path, v);
            }
            Slot::Cell(t, row, col) => {
                let mut rows = t.rows(s);
                if let Some(r) = rows.get_mut(*row) {
                    r[*col] = value.to_string();
                    t.set_rows(s, &rows);
                }
            }
            Slot::Gesture(action) => {
                let bits: u32 = value.parse().unwrap_or(0);
                for (i, k) in ["lmb", "rmb", "shift", "ctrl"].into_iter().enumerate() {
                    s.set(&["p", "Thumbnails Interactions", action, k], (bits >> i & 1).into());
                }
            }
            Slot::Share(new, part) => {
                let mut list = s.list(&Self::shared(*new));
                list.retain(|p| p != part);
                if value == "1" {
                    list.push(part.to_string());
                }
                s.set(&Self::shared(*new), list.into());
            }
            Slot::Profile => {
                let old = s.profile();
                s.rename_profile(&old, value);
            }
            Slot::Group(g) => Self::rename(s, &["p", "Hotkey Groups"], g, value),
            Slot::AppGroup(g) => Self::rename(s, &["p", "Non-EVE Applications", "NonEVEGroups"], g, value),
            Slot::Search | Slot::Fleet(_) => {}
        }
    }
    fn rename(s: &mut Settings, path: &[&str], from: &str, to: &str) {
        let Some(mut m) = s.get(path).as_object().cloned() else { return };
        if let Some(v) = m.remove(from) {
            m.insert(to.to_string(), v);
        }
        s.set(path, m.into());
    }
    /// The text as it is stored, or what is wrong with it.
    pub fn check(&self, s: &Settings, kind: Kind, value: &str) -> Result<String, String> {
        let v = value.trim();
        let taken = |used: bool| if used { Err(format!("There is already one with the name \"{v}\".")) } else { Ok(v.to_string()) };
        match kind {
            Int(min, max, _) | Slider(min, max) => match v.trim_end_matches('%').trim().parse::<i64>() {
                Ok(n) if (min as i64..=max as i64).contains(&n) => Ok(n.to_string()),
                _ => Err(format!("\"{v}\" is not a whole number from {min} to {max}.")),
            },
            Number(_) => {
                // "1,000" is a thousand
                let n = match v.split_once([',', '.']) {
                    Some((a, b)) if b.len() == 3 => format!("{a}{b}"),
                    _ => v.replace(',', "."),
                };
                match n.parse::<f64>() {
                    Ok(n) if (0.0..=1e12).contains(&n) => Ok(n.to_string()),
                    _ => Err(format!("\"{v}\" is not a number from 0 on.")),
                }
            }
            // the normal color
            Color if v.is_empty() && matches!(self, Slot::Cell(..)) => Ok(String::new()),
            Color => {
                let c = convert_to_hex(v);
                if crate::settings::parse_color(&c).is_none() {
                    return Err(format!("\"{v}\" is not a color. Write for example FF8800 or 255, 136, 0."));
                }
                Ok(c.to_uppercase())
            }
            Key if !v.is_empty() => parse(s, v).map(|_| v.to_string()).map_err(|e| format!("\"{v}\" is not a shortcut: {e}.")),
            Font if v.is_empty() => Err("The font needs a name.".into()),
            Exe if !v.is_empty() && (!v.to_lowercase().ends_with(".exe") || v.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])) => Err(format!("\"{v}\" is not a program name like notepad.exe (without a folder).")),
            Title if v.is_empty() => Err("The name cannot be empty.".into()),
            Title => match self {
                Slot::Profile => taken(s.profile() != v && s.profiles().iter().any(|p| p == v)),
                Slot::Group(g) => taken(g != v && s.keys(&["p", "Hotkey Groups"]).iter().any(|p| p == v)),
                Slot::AppGroup(g) => taken(g != v && s.keys(&["p", "Non-EVE Applications", "NonEVEGroups"]).iter().any(|p| p == v)),
                _ => Ok(v.into()),
            },
            Name | Exe | Text if matches!(self, Slot::Cell(..)) => {
                let Slot::Cell(t, row, col) = self else { return Ok(v.into()) };
                let v = if kind == Name { clean_title(v) } else { v };
                let rows = t.rows(s);
                let mut new = rows.get(*row).cloned().unwrap_or_default();
                if let Some(c) = new.get_mut(*col) {
                    *c = v.to_string();
                }
                if !new.is_empty() && !new[0].is_empty() && rows.iter().enumerate().any(|(i, r)| i != *row && t.same(r, &new)) {
                    return Err(format!("\"{v}\" is already in the list."));
                }
                Ok(v.to_string())
            }
            Lines => Ok(value.replace('\r', "").trim_end().to_string()),
            _ => Ok(v.to_string()),
        }
    }
}
/// Reads a shortcut the way these settings want it.
fn parse(s: &Settings, key: &str) -> Result<Hotkey, String> {
    let now = OTHER_LAYOUTS.swap(on(s.get(&["p", "Other", "SwitchLangOnErr"])), Relaxed);
    let h = Hotkey::parse(key, Scope::Always, Action::Suspend);
    OTHER_LAYOUTS.store(now, Relaxed);
    h
}
/// Every table of the current profile.
pub fn tables(s: &Settings) -> Vec<Table> {
    let mut all = vec![Table::Keys, Table::Colors, Table::Labels, Table::Hidden, Table::KeepOpen, Table::KeepShown, Table::Watched, Table::Programs, Table::Library];
    all.extend(s.keys(&["p", "Hotkey Groups"]).into_iter().map(Table::Group));
    all.extend(s.keys(&["p", "Non-EVE Applications", "NonEVEGroups"]).into_iter().map(Table::AppGroup));
    all
}
/// All shortcuts with the place they belong to and a name for it.
pub fn shortcuts(s: &Settings) -> Vec<(Slot, String, Hotkey)> {
    let mut list: Vec<(Slot, String)> = vec![];
    for page in PAGES {
        list.extend(page.fields.iter().filter(|f| f.kind == Key).map(|f| (f.slot(), f.label.to_string())));
    }
    for (i, r) in Table::Keys.rows(s).into_iter().enumerate() {
        list.push((Slot::Cell(Table::Keys, i, 1), r[0].clone()));
    }
    for g in s.keys(&["p", "Hotkey Groups"]) {
        for (k, name) in GROUP_KEYS {
            list.push((Slot::path(&["p", "Hotkey Groups", &g, k]), format!("group {g}, {}", name.to_lowercase())));
        }
    }
    for (i, r) in Table::Programs.rows(s).into_iter().enumerate() {
        list.push((Slot::Cell(Table::Programs, i, 2), r[0].clone()));
    }
    for g in s.keys(&["p", "Non-EVE Applications", "NonEVEGroups"]) {
        for (k, name) in APP_GROUP_KEYS {
            list.push((Slot::path(&["p", "Non-EVE Applications", "NonEVEGroups", &g, k]), format!("application group {g}, {}", name.to_lowercase())));
        }
    }
    let mut list: Vec<(Slot, String, String)> = list.into_iter().map(|(slot, name)| (slot.read(s), slot, name)).map(|(key, slot, name)| (slot, name, key)).collect();
    list.extend(s.profiles().iter().filter(|p| **p != s.profile()).map(|p| (Slot::path(&["g", "other profile", p]), format!("profile {p}"), s.profile_hotkey(p))));
    list.push((Slot::path(&PROFILE_KEY), "this profile".into(), s.profile_hotkey(&s.profile())));
    list.into_iter().filter(|l| !l.2.trim().is_empty()).filter_map(|(slot, name, key)| Some((slot, name, parse(s, &key).ok()?))).collect()
}
pub const PROFILE_KEY: [&str; 2] = ["p", "ActivationHotkey"];
pub const GROUP_KEYS: [(&str, &str); 4] = [("ForwardsHotkey", "Next"), ("BackwardsHotkey", "Previous"), ("FirstCharHotkey", "First logged-in"), ("MinimizeHotkey", "Minimize all of them")];
pub const APP_GROUP_KEYS: [(&str, &str); 2] = [("fkey", "Next"), ("bkey", "Previous")];
pub const GESTURE_NAMES: [&str; GESTURES.len()] = [
    "Switch to the client",
    "Move the thumbnail",
    "Move all thumbnails",
    "Resize the thumbnail",
    "Resize all thumbnails",
    "Hide the thumbnail",
    "Minimize the client",
    "Close the client",
    "Exclude from groups",
    "Quick Group: add or remove",
];

impl Field {
    pub fn slot(&self) -> Slot {
        Slot::Path(self.path.split('/').map(String::from).collect())
    }
    /// Is the switch it depends on set?
    pub fn enabled(&self, s: &Settings) -> bool {
        let on = |p: &str| crate::settings::on(s.get(&p.split('/').collect::<Vec<_>>()));
        let set = |p: &str| p.strip_prefix('!').map_or_else(|| on(p), |p| !on(p));
        // text settings also need the text itself
        self.needs.is_empty() || self.needs.split('|').any(set) && (self.needs != FIT_OFF || on(TEXT_ON))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Every setting on a page exists in the defaults, has a valid value there and can be changed and read again.
    #[test]
    fn settings_exist() {
        let mut s = Settings::new(Path::new(""));
        for page in PAGES {
            for f in page.fields {
                let slot = f.slot();
                let path: Vec<&str> = f.path.split('/').collect();
                let v = slot.read(&s);
                assert!(!s.default_value(&path).is_null(), "{}", f.path);
                assert!(path[0] == "g" || page.parts.contains(&path[1]), "{}: part missing on {}", f.path, page.name);
                assert!(f.needs.is_empty() || f.needs.split('|').all(|n| !s.default_value(&n.trim_start_matches('!').split('/').collect::<Vec<_>>()).is_null()), "{}", f.needs);
                match f.kind {
                    Choice(c) => assert!(c.iter().any(|c| c.1 == v), "{}: {v}", f.path),
                    Switch => {
                        let before = s.clone();
                        slot.write(&mut s, Switch, if v == "1" { "0" } else { "1" });
                        slot.write(&mut s, Switch, &v);
                        assert!(s.same(&before), "{}: {v}", f.path);
                    }
                    k => _ = slot.check(&s, k, &v).unwrap_or_else(|e| panic!("{}: {e}", f.path)),
                }
                let new = match f.kind {
                    Switch => "1",
                    Int(_, max, _) | Slider(_, max) => &max.to_string(),
                    Choice(c) => c[c.len() - 1].1,
                    Color => "#12ab34",
                    Number(_) => "1,5",
                    Key => "^F5",
                    _ => "x",
                };
                let new = slot.check(&s, f.kind, new).unwrap();
                slot.write(&mut s, f.kind, &new);
                assert_eq!(slot.read(&s), new, "{}", f.path);
            }
            for p in page.parts {
                assert!(PARTS.iter().any(|x| x.0 == *p), "{p}");
            }
        }
        assert!(crate::settings::Cfg::new(&s).warnings.is_empty());
        assert_eq!(shortcuts(&s).iter().filter(|h| h.2.same_keys(&Hotkey::parse("^F5", Scope::Always, Action::Quick).unwrap())).count(), 19);
    }
    #[test]
    fn rows() {
        let mut s = Settings::new(Path::new(""));
        s.set(&["p", "Hotkey Groups", "a/b"], json!({"Characters": []}));
        s.set(&["p", "Non-EVE Applications", "NonEVEGroups", "x"], json!({}));
        for t in tables(&s) {
            t.set_rows(&mut s, &[]);
            assert_eq!(t.rows(&s), Vec::<Vec<String>>::new());
            assert_eq!((t.add(&mut s, "Ann", ""), t.add(&mut s, "Bob", "")), (0, 1), "{t:?}");
            let blank = t.add(&mut s, "", "");
            let mut rows = t.rows(&s);
            assert_eq!((rows.len(), rows[blank][0].as_str()), (3, ""), "{t:?}");
            let last = t.columns().len() - 1;
            let c = Slot::Cell(t.clone(), blank, last);
            c.write(&mut s, t.columns()[last].1, "7");
            rows[blank][last] = "7".into();
            rows.sort();
            let mut now = t.rows(&s);
            now.sort();
            assert_eq!(now, rows, "{t:?}");
            // a name that is there already
            let ann = t.rows(&s).iter().position(|r| r[0] != "Ann").unwrap();
            let first = Slot::Cell(t.clone(), ann, 0).check(&s, t.columns()[0].1, "ann");
            assert_eq!(first.is_err(), t != Table::Keys, "{t:?}");
        }
    }
    #[test]
    fn hidden_login_screens() {
        let mut s = Settings::new(Path::new(""));
        let path = ["p", "Thumbnail Visibility"];
        s.set(&path, json!({"": 1, "Ann": 1}));
        let mut rows = Table::Hidden.rows(&s);
        assert_eq!(rows, [[LOGIN_SCREENS], ["Ann"]]);
        Table::Hidden.set_rows(&mut s, &rows);
        assert_eq!(*s.get(&path), json!({"": 1, "Ann": 1}));
        rows.remove(0);
        Table::Hidden.set_rows(&mut s, &rows);
        assert_eq!(*s.get(&path), json!({"Ann": 1}));
    }
    #[test]
    fn names() {
        let mut s = Settings::new(Path::new(""));
        s.new_profile("Two", true);
        let number = |v| Slot::Profile.check(&s, Number(""), v).ok();
        assert_eq!(["1,5", "1,000", "1.500", "0.25", "1,000,000"].map(number), [Some("1.5"), Some("1000"), Some("1500"), Some("0.25"), None].map(|n| n.map(String::from)));
        assert!(Slot::Profile.check(&s, Title, "Default").is_err() && Slot::Profile.check(&s, Title, " ").is_err());
        Slot::Profile.write(&mut s, Title, "Three");
        assert_eq!((s.profile(), s.profiles()), ("Three".into(), vec!["Default".to_string(), "Three".into()]));
        Slot::Share(false, "DPS Monitoring").write(&mut s, Switch, "1");
        assert!(s.is_shared("DPS Monitoring") && !s.is_shared("Hotkeys"));
        Slot::Gesture("QuickGroup").write(&mut s, Switch, "13");
        assert_eq!(Slot::Gesture("QuickGroup").read(&s), "13");
    }
}
