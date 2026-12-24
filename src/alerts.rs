//! Alerts, damage meter and earnings: what happens to a character, read from its game log.
use crate::logs::{Folder, log_time, now_utc};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// Settings name and text on the thumbnail. The order is the one of the settings page.
pub const EVENTS: [(&str, &str); 21] = [
    ("underAttackByPlayer", "Under attack by a player"),
    ("underAttackByNPC", "Under attack by an NPC"),
    ("engagedWithFactionBSNPC", "Faction NPC"),
    ("engagedWithOfficerNPC", "Officer NPC"),
    ("engagedWithCapitalNPC", "Capital NPC"),
    ("warpDisrupted", "Warp disrupted"),
    ("decloaked", "Decloaked"),
    ("gateJumped", "Gate jump"),
    ("undockedFromNPCStation", "Undocked"),
    ("conduited", "Conduit jump"),
    ("fleetInvited", "Fleet invitation"),
    ("fleetWarped", "Fleet warp"),
    ("fleetRegrouped", "Fleet regroup"),
    ("convoRequest", "Conversation request"),
    ("crystalBroke", "Crystal broke"),
    ("miningStopped", "Asteroid depleted"),
    ("miningBayIsFull", "Mining hold is full"),
    ("stoppedShooting", "Shooting stopped"),
    ("outOfCharges", "Out of charges"),
    ("capacitorEmpty", "Capacitor empty"),
    ("jammed", "Jammed"),
];
pub const PLAYER: usize = 0;
pub const NPC: usize = 1;
pub const FACTION: usize = 2;
pub const OFFICER: usize = 3;
pub const CAPITAL: usize = 4;
pub const STOPPED: usize = 17;

/// What the log reader needs to know from the settings.
#[derive(Clone, Default, PartialEq)]
pub struct LogCfg {
    pub systems: bool,
    pub games: bool,
    pub chat_dir: String,
    pub game_dir: String,
    pub interval: u64,
    /// Only these characters, when set.
    pub only: Option<HashSet<String>>, // lowercase
    pub on: [bool; EVENTS.len()],
    /// Neutralizers and misses count as an attack: by a player, by an NPC.
    pub neuts: [bool; 2],
    pub misses: [bool; 2],
    pub ignore_smartbombs: bool,
    pub shooting_idle: u64,
    pub dps: Dps,
    pub figures: Figures,
}
impl LogCfg {
    /// Is there anything to look for in the lines? Without it the logs are not even opened.
    pub fn reads(&self) -> bool {
        self.on.contains(&true) || self.meters() || self.figures.bounty || self.figures.mining
    }
    fn meters(&self) -> bool {
        self.dps.incoming.is_some() || self.dps.outgoing.is_some()
    }
}
/// Minutes.
pub const LONGEST_AVERAGE: i64 = 240;
#[derive(Clone, Default, PartialEq)]
pub struct Figures {
    pub bounty: bool,
    pub mining: bool,
    pub session: bool,
    pub minutes: i64, // for the average, up to `LONGEST_AVERAGE`
}
impl Figures {
    pub fn any(&self) -> bool {
        self.bounty || self.mining || self.session
    }
}
#[derive(Clone, Default, PartialEq)]
pub struct Dps {
    pub incoming: Option<f64>, // lowest value to show
    pub outgoing: Option<f64>,
    pub types: bool,
    pub outgoing_first: bool,
    pub seconds: i64,
}

/// The line without colours and other markup.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut tag = false;
    for c in line.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

struct Npcs {
    special: HashMap<&'static str, usize>,
    general: HashSet<String>,
}
static NPCS: LazyLock<Npcs> = LazyLock::new(|| {
    let mut n = Npcs { special: HashMap::new(), general: HashSet::new() };
    let mut event = NPC;
    for line in include_str!("data/npc.txt").lines().filter(|l| !l.starts_with('#')) {
        match line {
            "[faction]" => event = FACTION,
            "[officer]" => event = OFFICER,
            "[capital]" => event = CAPITAL,
            "[general]" => event = NPC,
            name => {
                if event != NPC {
                    n.special.insert(name, event);
                }
                n.general.insert(name.to_lowercase());
            }
        }
    }
    n
});
/// PLAYER, NPC or, when its alert is on, the kind of special NPC.
fn kind_of(name: &str, on: &[bool; EVENTS.len()]) -> usize {
    let name = name.trim();
    match NPCS.special.get(name) {
        Some(kind) if on[*kind] => *kind,
        _ if NPCS.general.contains(&name.to_lowercase()) => NPC,
        // a player's corporation tag, or the name of nothing in the game
        _ => PLAYER,
    }
}

/// `100 from Name - Weapon - Hits` in a combat line without markup: (incoming, damage, name, weapon).
fn damage_in(text: &str) -> Option<(bool, f64, &str, &str)> {
    let (_, rest) = text.split_once("(combat)")?;
    let rest = rest.trim_start();
    let (number, rest) = rest.split_at(rest.find(|c: char| !c.is_ascii_digit() && c != '.')?);
    let damage = number.parse().ok()?;
    let (word, rest) = rest.trim_start().split_once(' ')?;
    let incoming = match word {
        "from" => true,
        "to" => false,
        _ => return None,
    };
    // some NPC names have the separator in them
    let cuts = || rest.match_indices(" - ").map(|(i, _)| i);
    let cut = cuts().filter(|i| NPCS.general.contains(&rest[..*i].trim().to_lowercase())).last().or_else(|| cuts().next());
    let (name, weapon) = cut.map_or((rest, ""), |i| (&rest[..i], &rest[i + 3..]));
    Some((incoming, damage, name.trim(), weapon.split(" - ").next()?.trim()))
}
/// Player names come with corporation and ship: `Name[CORP](Ship)`.
fn attack_in(line: &str, text: &str, cfg: &LogCfg) -> Option<usize> {
    if let Some((before, after)) = line.split_once("energy neutralized").or_else(|| line.split_once("energy drained to")) {
        // the amount is red when the character loses it
        let color = before.rfind("<b>").and_then(|b| before[..b].trim_end().strip_suffix('>')).and_then(|c| c.rsplit_once("<color="))?.1;
        if !color.eq_ignore_ascii_case("0xffe57f7f") {
            return None;
        }
        let source = plain(after);
        let source = source.split(" - ").next()?.trim();
        // the ship comes first, then the name in green
        let name = after.split_once("<color=0xFF40FF40><b>").and_then(|(_, n)| n.split_once("</b>")).map(|(n, _)| n);
        let kind = if source.contains('[') { PLAYER } else { kind_of(name.unwrap_or(source), &[false; EVENTS.len()]) };
        return (!source.is_empty() && cfg.on[kind] && cfg.neuts[kind]).then_some(kind);
    }
    let (incoming, missed, name, weapon) = if let Some((incoming, _, name, weapon)) = damage_in(text) {
        (incoming, false, name, weapon)
    } else {
        let (_, msg) = text.split_once("(combat)")?;
        if let Some((name, _)) = msg.split_once(" misses you completely") {
            (true, true, name.trim(), "")
        } else {
            let (_, name) = msg.split_once("Your ")?.1.split_once(" misses ")?;
            (false, true, name.split_once(" completely")?.0, "")
        }
    };
    let kind = kind_of(name, &cfg.on);
    let counts = match kind {
        PLAYER => incoming && (!missed || cfg.misses[PLAYER]) && !(cfg.ignore_smartbombs && weapon.contains("Smartbomb")),
        NPC => incoming && (!missed || cfg.misses[NPC]),
        _ => true,
    };
    (counts && cfg.on[kind]).then_some(kind)
}
/// The alert a log line stands for.
fn event_in(line: &str, cfg: &LogCfg) -> Option<usize> {
    let has = |s: &str| line.contains(s);
    let combat = has("(combat)");
    let simple = |name: &str| match name {
        "warpDisrupted" => combat && has("you!"),
        "jammed" => combat && has("jammed") && plain(line).contains("You're jammed by"),
        // the name of a pilot can have one of the texts below in it
        _ if combat => false,
        "fleetInvited" => has("wants you to join their fleet"),
        "fleetWarped" => line.split_once("Following ").is_some_and(|(_, r)| r.contains(" in warp")),
        "fleetRegrouped" => has("Regrouping"),
        "decloaked" => has("cloak deactivates"),
        "convoRequest" => has("is inviting you to a conversation"),
        "conduited" => has("A Conduit Field activated by"),
        "gateJumped" => has("Jumping from") || has("jumping to"),
        "crystalBroke" => has("deactivates due to the destruction"),
        "miningStopped" => has("pale shadow of its former glory"),
        "miningBayIsFull" => has("has completed operations"),
        "undockedFromNPCStation" => has("Undocking from"),
        "outOfCharges" => has("run out of charges"),
        "capacitorEmpty" => has("The capacitor has only"),
        _ => false,
    };
    (0..EVENTS.len()).find(|i| cfg.on[*i] && simple(EVENTS[*i].0)).or_else(|| if cfg.on[..=CAPITAL].contains(&true) && combat { attack_in(line, &plain(line), cfg) } else { None })
}
fn is_shot(text: &str) -> bool {
    damage_in(text).is_some_and(|(incoming, ..)| !incoming) || text.split_once("(combat)").is_some_and(|(_, m)| m.trim_start().starts_with("Your ") && m.contains(" misses ") && m.contains(" completely"))
}

type Mix = [f64; 4]; // EM, thermal, kinetic, explosive
static PROFILES: LazyLock<HashMap<String, (Mix, bool)>> = LazyLock::new(|| {
    let row = |line: &str| {
        let mut f = line.split('|');
        let name = f.next()?.to_lowercase();
        let v: Vec<f64> = f.filter_map(|n| n.parse().ok()).collect();
        let sum: f64 = v.get(..4)?.iter().sum();
        Some((name, ([v[0] / sum, v[1] / sum, v[2] / sum, v[3] / sum], *v.get(4)? == 1.0)))
    };
    include_str!("data/damage.txt").lines().filter(|l| !l.starts_with('#')).filter_map(row).collect()
});
/// Damage types of a weapon, when its name tells them.
fn mix_of(attacker: &str, weapon: &str) -> Option<Mix> {
    let weapon = weapon.to_lowercase();
    if let Some((mix, _)) = PROFILES.get(&weapon) {
        return Some(*mix);
    }
    let words: Vec<&str> = weapon.split(|c: char| !c.is_alphanumeric()).collect();
    let bomb = |w: &str| words.windows(2).any(|p| p == [w, "smartbomb"]);
    let family = [("mjolnir", "emp"), ("inferno", "plasma"), ("scourge", "graviton"), ("nova", "proton")];
    if let Some(i) = family.iter().position(|(missile, smartbomb)| words.contains(missile) || bomb(smartbomb)) {
        let mut mix = [0.0; 4];
        mix[i] = 1.0;
        return Some(mix);
    }
    if bomb("multispectrum") {
        return Some([0.25; 4]);
    }
    PROFILES.get(&attacker.to_lowercase()).filter(|(_, craft)| *craft).map(|(mix, _)| *mix)
}

/// Damage of the last seconds, by the times in the log.
#[derive(Default)]
struct Meter {
    /// Second -> incoming, outgoing, incoming by type (the last one is unknown).
    seconds: BTreeMap<i64, (f64, f64, [f64; 5])>,
    /// Newest time in the log and when it was read: EVE time and the PC clock can differ.
    clock: Option<(i64, Instant)>,
    /// Last own shot.
    shot: Option<Instant>,
    /// When the character was last looked at.
    asked: Option<Instant>,
    earned: Earned,
}
impl Meter {
    fn now(&self) -> i64 {
        self.clock.map_or(0, |(t, at)| t + at.elapsed().as_secs() as i64)
    }
    fn add(&mut self, line: &str, text: &str) {
        let Some((incoming, damage, name, weapon)) = damage_in(text) else { return };
        let Some(time) = log_time(line) else { return };
        if self.clock.is_none() || time > self.now() {
            self.clock = Some((time, Instant::now()));
        }
        let s = self.seconds.entry(time).or_default();
        if !incoming {
            s.1 += damage;
            return;
        }
        s.0 += damage;
        match mix_of(name, weapon) {
            Some(mix) => mix.iter().zip(&mut s.2).for_each(|(share, sum)| *sum += damage * share),
            None => s.2[4] += damage,
        }
    }
    /// "DPS: In: 12 | Out: 34" and "% EM 25 Th 75".
    fn text(&mut self, d: &Dps) -> (String, String) {
        let first = self.now() - d.seconds;
        self.seconds.retain(|t, _| *t > first);
        let sum = |f: fn(&(f64, f64, [f64; 5])) -> f64| self.seconds.values().map(f).sum::<f64>();
        let (incoming, outgoing) = (sum(|s| s.0), sum(|s| s.1));
        let shown = |total: f64, lowest: Option<f64>, name: &str| {
            let dps = total / d.seconds as f64;
            lowest.filter(|l| dps > 0.0 && dps >= *l).map(|_| format!("{name}: {}", dps.round()))
        };
        let mut parts: Vec<String> = [shown(incoming, d.incoming, "In"), shown(outgoing, d.outgoing, "Out")].into_iter().flatten().collect();
        let mut types = String::new();
        if d.types && parts.first().is_some_and(|p| p.starts_with("In")) {
            for (i, name) in ["EM", "Th", "Ki", "Ex", "?"].iter().enumerate() {
                let share = (self.seconds.values().map(|s| s.2[i]).sum::<f64>() / incoming * 100.0).round();
                if share > 0.0 {
                    types += &format!("{} {name} {share}", if types.is_empty() { "%" } else { "" });
                }
            }
        }
        if d.outgoing_first {
            parts.reverse();
        }
        (if parts.is_empty() { String::new() } else { format!("DPS: {}", parts.join(" | ")) }, types)
    }
}

/// A number of the game, which writes thousands like Windows does: 131 250, 131.250 or 131,250.
fn amount(text: &str) -> f64 {
    let text = text.trim();
    // one or two digits at the end are less than 1
    let whole = text.rfind([',', '.']).filter(|i| text.len() - i <= 3).map_or(text, |i| &text[..i]);
    whole.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0.0)
}
/// 950, 12.5K, 42.5M, 1.2B
fn short(n: f64) -> String {
    let (n, unit) = [(1e9, "B"), (1e6, "M"), (1e3, "K")].iter().find(|(of, _)| n >= of * 0.9995).map_or((n, ""), |(of, unit)| (n / of, *unit));
    if unit.is_empty() || n >= 99.95 { format!("{n:.0}{unit}") } else { format!("{n:.1}{unit}") }
}
/// 14 min, 2 h 05 min
fn duration(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02} min", minutes / 60, minutes % 60) }
}
/// ISK or units since the login.
#[derive(Default)]
struct Sum {
    all: f64,
    lost: f64,
    /// Time and amount, for the longest average.
    last: VecDeque<(i64, f64)>,
}
impl Sum {
    fn add(&mut self, time: i64, n: f64) {
        self.all += n;
        self.last.push_back((time, n));
        while self.last.front().is_some_and(|l| l.0 < time - LONGEST_AVERAGE * 60) {
            self.last.pop_front();
        }
    }
    fn per_hour(&self, now: i64, login: i64, minutes: i64) -> f64 {
        let sum = self.last.iter().rev().take_while(|l| l.0 > now - minutes * 60).fold(0.0, |sum, l| sum + l.1);
        // right after the login a minute counts at least
        sum * 3600.0 / (now - login).clamp(60, minutes * 60) as f64
    }
}
#[derive(Default)]
struct Earned {
    /// Bounties, mining: what the sums are of.
    kinds: (bool, bool),
    isk: Sum,
    units: Sum,
}
impl Earned {
    fn add(&mut self, line: &str) {
        let (bounty, mined) = (self.kinds.0 && line.contains("(bounty)"), self.kinds.1 && line.contains("mined"));
        if !bounty && !mined {
            return;
        }
        let (text, Some(time)) = (plain(line), log_time(line)) else { return };
        if bounty {
            if let Some((isk, _)) = text.split_once("(bounty)").and_then(|t| t.1.split_once("ISK")) {
                self.isk.add(time, amount(isk));
            }
        } else if let Some((units, rest)) = text.split_once("You mined ").and_then(|t| t.1.split_once(" units")) {
            self.units.add(time, amount(units.trim_start_matches("an additional ")));
            self.units.lost += rest.split_once("lost residue of ").and_then(|t| t.1.split_once(" units")).map_or(0.0, |t| amount(t.0));
        }
    }
    /// The large figures and the small ones next to them.
    fn text(&self, minutes: i64, login: i64, now: i64) -> Vec<(String, String)> {
        let mut rows = vec![];
        if self.isk.all > 0.0 {
            rows.push((format!("{} ISK/h", short(self.isk.per_hour(now, login, minutes))), short(self.isk.all)));
        }
        if self.units.all > 0.0 {
            let (n, lost) = (self.units.per_hour(now, login, minutes), (100.0 * self.units.lost / (self.units.all + self.units.lost)).round());
            let n = if n < 99_999.5 { format!("{n:.0}") } else { short(n) };
            rows.push((format!("{n} units/h"), if lost > 0.0 { format!("{lost} % lost") } else { String::new() }));
        }
        rows
    }
}

/// What the log of one character says.
#[derive(Default)]
pub struct Said {
    pub dps: String,
    pub types: String,
    pub figures: Vec<(String, String)>,
    /// With the EVE time.
    pub events: Vec<(usize, i64)>,
}
/// Reads the game logs of all characters. With it when this reading began, how late it is, and the seconds the PC clock is ahead of EVE time.
pub struct Watch(Folder<Meter>, pub Instant, pub Duration, i64);
impl Watch {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Watch(Folder::new(dir, "", false), Instant::now(), Duration::ZERO, 0)
    }
    pub fn scan(&mut self) {
        self.0.scan(now_utc());
    }
    /// DPS, figures and the alerts since the last call.
    pub fn get(&mut self, name: &str, cfg: &LogCfg) -> Said {
        let mut events = vec![];
        let now = self.1;
        let Some((tail, m)) = self.0.chars.get_mut(name) else { return Default::default() };
        if cfg.only.as_ref().is_some_and(|o| !o.contains(&name.to_lowercase())) {
            // forget the old lines, or they would all count when the character is chosen again
            tail.forget();
            m.earned = Earned::default();
            return Default::default();
        }
        // the name of the file tells when the character logged in
        let login = tail.login();
        let session = |today: i64| login.filter(|_| cfg.figures.session).map(|t| (duration(today - t), String::new()));
        if !cfg.reads() {
            tail.forget();
            m.earned = Earned::default();
            return Said { figures: session(now_utc() - self.3).into_iter().collect(), ..Default::default() };
        }
        // logged out in between: the last shot and the last lines from before have nothing to do with now
        if m.asked.replace(now).is_some_and(|t| now - t > Duration::from_millis(cfg.interval + 3000) + self.2) {
            m.shot = None;
            m.earned = Earned::default();
            let _ = tail.read_new(true, 1);
        }
        match tail.read_new(true, 1) {
            Ok(new) => {
                let kinds = (cfg.figures.bounty, cfg.figures.mining);
                let again = m.earned.kinds != kinds;
                if again {
                    // once from the start: what was earned before counts too
                    m.earned = Earned { kinds, ..Default::default() };
                    let all = if kinds == (false, false) { vec![] } else { tail.read_again().unwrap_or_default() };
                    String::from_utf8_lossy(&all).lines().for_each(|line| m.earned.add(line));
                }
                let (dps, shots, new) = (cfg.meters(), cfg.on[STOPPED], String::from_utf8_lossy(&new));
                if (cfg.figures.any() || shots)
                    && let Some(time) = new.lines().rev().find_map(log_time)
                {
                    self.3 = now_utc() - time;
                }
                for line in new.lines() {
                    events.extend(event_in(line, cfg).map(|e| (e, log_time(line).unwrap_or_else(now_utc))));
                    if !again {
                        m.earned.add(line);
                    }
                    if (dps || shots) && line.contains("(combat)") {
                        let text = plain(line);
                        if dps {
                            m.add(line, &text);
                        }
                        if shots && is_shot(&text) {
                            m.shot = Some(Instant::now());
                        }
                    }
                }
            }
            Err(_) => tail.lost(),
        }
        if m.shot.take_if(|s| s.elapsed() >= Duration::from_millis(cfg.shooting_idle)).is_some() && cfg.on[STOPPED] {
            events.push((STOPPED, now_utc() - self.3));
        }
        let (dps, types) = m.text(&cfg.dps);
        let today = now_utc() - self.3;
        let mut figures = m.earned.text(cfg.figures.minutes, login.unwrap_or(today), today);
        figures.extend(session(today));
        Said { dps, types, figures, events }
    }
}

/// A colour for every solar system with a character in it; a system keeps its colour.
#[derive(Default)]
pub struct SystemColors {
    active: HashMap<String, u32>,
    before: HashMap<String, u32>,
    made: u32,
}
impl SystemColors {
    const PALETTE: [u32; 16] = [0x00D4FF, 0xFFD166, 0xC792EA, 0x70E080, 0xFF8FA3, 0xFF9F43, 0xA3B8FF, 0xF6F58C, 0x38D9A9, 0xFF6B6B, 0xE599F7, 0xB8E986, 0x7AB8FF, 0xE5C3A6, 0xD0D7DE, 0xF783AC];

    pub fn update<'a>(&mut self, systems: impl Iterator<Item = &'a str>) {
        let mut now: Vec<String> = systems.filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
        now.sort();
        now.dedup();
        self.active.retain(|s, _| now.contains(s));
        for remembered in [true, false] {
            for s in &now {
                if self.active.contains_key(s) {
                    continue;
                }
                let free = |c: &u32, active: &HashMap<String, u32>| !active.values().any(|a| a == c);
                let color = if remembered { self.before.get(s).copied().filter(|c| free(c, &self.active)) } else { Self::PALETTE.into_iter().find(|c| free(c, &self.active)) };
                let color = match color {
                    Some(c) => c,
                    None if remembered => continue,
                    None => loop {
                        let c = Self::made(self.made);
                        self.made += 1;
                        if free(&c, &self.active) {
                            break c;
                        }
                    },
                };
                self.active.insert(s.clone(), color);
                self.before.insert(s.clone(), color);
            }
        }
    }
    /// 0xRRGGBB
    pub fn get(&self, system: &str) -> Option<u32> {
        self.active.get(&system.to_lowercase()).copied()
    }
    /// More systems than colours in the list: bright colours far from each other.
    fn made(i: u32) -> u32 {
        let hue = (i as f64 * 137.507_764) % 360.0 / 60.0;
        let part = |shift: f64| {
            let k = (hue + shift) % 6.0;
            ((0.35 + 0.65 * (2.0 - (k - 3.0).abs()).clamp(0.0, 1.0)) * 255.0).round() as u32
        };
        part(3.0) << 16 | part(1.0) << 8 | part(5.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> LogCfg {
        LogCfg { on: [true; EVENTS.len()], misses: [true; 2], ignore_smartbombs: true, ..Default::default() }
    }
    fn name(line: &str, cfg: &LogCfg) -> &'static str {
        event_in(line, cfg).map_or("", |i| EVENTS[i].0)
    }
    const PLAYER_NEUT: &str = "[ 2026.09.08 20:48:31 ] (combat) <color=0xffe57f7f><b>50 GJ</b><color=0x77ffffff><font size=10> energy neutralized </font><b><color=0xffffffff><color=0xFF40FFFF><b>Drekavac</b></color> <color=0xFF40FF40><b>Test Pilot</b></color> <color=0xFFFFFF40>[CORP]</color></b><color=0x77ffffff><font size=10> - Small Gremlin</font>";
    const NPC_NEUT: &str = "[ 2026.09.08 20:09:16 ] (combat) <color=0xffe57f7f><b>285 GJ</b><color=0x77ffffff><font size=10> energy neutralized </font><b><color=0xffffffff><color=0xFF40FFFF><b>Guristas Pirates Stronghold</b></color> <color=0xFF40FF40><b>Guristas Pirates Stronghold</b></color> </b><color=0x77ffffff><font size=10> - Standup Heavy</font>";
    const PLAYER_HIT: &str = "[ 2026.09.08 22:44:30 ] (combat) <color=0xffcc0000><b>209</b> <color=0x77ffffff><font size=10>from</font> <b><color=0xffffffff>Test Pilot[CORP](Proteus)</b><font size=10><color=0x77ffffff> - Heavy Pulse Laser II - Hits";

    #[test]
    fn simple_events() {
        let c = cfg();
        for (line, want) in [
            ("[ 2026.09.08 20:00:00 ] (combat) <color=0xffffffff><b>Warp scramble attempt</b> <color=0x77ffffff><font size=10>from</font> <b>Test Pilot</b> <font size=10>to <b>you!</b>", "warpDisrupted"),
            ("[ 2026.09.08 20:00:00 ] (question) <a href=\"x\">Bob</a> wants you to join their fleet, do you accept?", "fleetInvited"),
            ("[ 2026.09.08 20:00:00 ] (notify) Following Bob in warp", "fleetWarped"),
            ("[ 2026.09.08 20:00:00 ] (notify) Following reasons", ""),
            ("[ 2026.09.08 20:00:00 ] (notify) Your cloak deactivates due to proximity to a nearby Stargate.", "decloaked"),
            ("[ 2026.09.08 20:00:00 ] (None) Jumping from Otela to Niarja", "gateJumped"),
            ("[ 2026.09.08 20:00:00 ] (None) Undocking from Jita to Jita solar system.", "undockedFromNPCStation"),
            ("[ 2026.09.08 20:00:00 ] (notify) Ship stopping", ""),
            ("[ 2026.09.08 20:00:00 ] (notify) Light Missile Launcher II has run out of charges", "outOfCharges"),
            ("[ 2026.09.08 20:00:00 ] (notify) Medium Shield Booster II requires 171,0 units of charge. The capacitor has only 156,2 units.", "capacitorEmpty"),
            ("[ 2026.09.08 20:00:00 ] (combat) <color=0xffffffff><b>You're jammed by</b> <b>Test Pilot</b> - <font size=10>ECM - Multispectral</font>", "jammed"),
            ("[ 2026.09.08 20:00:00 ] (combat) <color=0xffffffff><b>Angel Warlord</b> <font size=10>jammed</font> - Hornet EC-300", ""),
        ] {
            assert_eq!(name(line, &c), want, "{line}");
        }
        assert_eq!(name("[ 2026.09.08 20:00:00 ] (None) Jumping from Otela to Niarja", &LogCfg::default()), "");
    }
    #[test]
    fn attacks() {
        let mut c = cfg();
        assert_eq!(name(PLAYER_HIT, &c), "underAttackByPlayer");
        assert_eq!(name(&PLAYER_HIT.replace(">from<", ">to<"), &c), "");
        assert_eq!(name(&PLAYER_HIT.replace("Test Pilot[CORP](Proteus)", "angel Warlord"), &c), "underAttackByNPC");
        assert_eq!(name(&PLAYER_HIT.replace("Test Pilot[CORP](Proteus)", "Domination Warlord"), &c), "engagedWithFactionBSNPC");
        assert_eq!(name(&PLAYER_HIT.replace(">from<", ">to<").replace("Test Pilot[CORP](Proteus)", "Estamel Tharchon"), &c), "engagedWithOfficerNPC");
        assert_eq!(name(&PLAYER_HIT.replace("Test Pilot[CORP](Proteus)", "Ramaku Basta"), &c), "engagedWithOfficerNPC");
        assert_eq!(name(&PLAYER_HIT.replace("Test Pilot[CORP](Proteus)", "Lieutenant Marshal"), &c), "underAttackByNPC");
        for name_ in ["Regrouping Bob", "Jumping from Kino", "Undocking from Jita"] {
            assert_eq!(name(&PLAYER_HIT.replace("Test Pilot", name_), &c), "underAttackByPlayer");
        }
        // names with the separator in them
        let drone = PLAYER_HIT.replace("Test Pilot[CORP](Proteus)", "Metadrones - LM-A-1 - B");
        assert_eq!(name(&drone, &c), "underAttackByNPC");
        assert_eq!(damage_in(&plain(&drone)), Some((true, 209.0, "Metadrones - LM-A-1 - B", "Heavy Pulse Laser II")));
        assert_eq!(damage_in(&plain(PLAYER_HIT)), Some((true, 209.0, "Test Pilot[CORP](Proteus)", "Heavy Pulse Laser II")));
        let bomb = PLAYER_HIT.replace("Heavy Pulse Laser II", "Large Plasma Smartbomb");
        assert_eq!(name(&bomb, &c), "");
        assert_eq!(name(&bomb.replace("Test Pilot[CORP](Proteus)", "Guristas Pirates Stronghold"), &c), "underAttackByNPC");
        c.ignore_smartbombs = false;
        assert_eq!(name(&bomb, &c), "underAttackByPlayer");
        // without its own alert a faction NPC is an NPC like the others
        c.on[FACTION] = false;
        assert_eq!(name(&PLAYER_HIT.replace("Test Pilot[CORP](Proteus)", "Domination Warlord"), &c), "underAttackByNPC");
    }
    #[test]
    fn neutralizers_and_misses() {
        let mut c = cfg();
        assert_eq!((name(PLAYER_NEUT, &c), name(NPC_NEUT, &c)), ("", ""));
        c.neuts = [true, false];
        assert_eq!((name(PLAYER_NEUT, &c), name(NPC_NEUT, &c)), ("underAttackByPlayer", ""));
        c.neuts = [false, true];
        assert_eq!((name(PLAYER_NEUT, &c), name(NPC_NEUT, &c)), ("", "underAttackByNPC"));
        c.neuts = [true, true];
        assert_eq!(name(&PLAYER_NEUT.replace("0xffe57f7f", "0xff7fffff"), &c), "", "own neutralizer");
        assert_eq!(name(&PLAYER_NEUT.replace("<color=0xffe57f7f>", ""), &c), "");
        assert_eq!(name(&PLAYER_NEUT.replace("50 GJ", "-9 GJ").replace("energy neutralized", "energy drained to"), &c), "underAttackByPlayer");
        assert_eq!(name(&PLAYER_NEUT.replace("50 GJ", "+7 GJ").replace("energy neutralized", "energy drained from"), &c), "");
        let miss = "[ 2026.09.18 20:00:00 ] (combat) <b>Test Pilot[CORP](Rifter)</b> misses you completely";
        assert_eq!(name(miss, &c), "underAttackByPlayer");
        assert_eq!(name(&miss.replace("Test Pilot[CORP](Rifter)", "Angel Warlord"), &c), "underAttackByNPC");
        c.misses = [false, true];
        assert_eq!(name(miss, &c), "");
        assert_eq!(name("[ 2026.09.18 20:00:00 ] (combat) Your Autocannon misses Angel Warlord completely", &c), "");
    }
    #[test]
    fn lines_from_before_a_logout() {
        let d = crate::logs::tests::dir("game");
        let put = |text: &str| {
            use std::io::Write;
            std::fs::File::options().create(true).append(true).open(d.join("20261010_100000_1.txt")).unwrap().write_all(text.as_bytes()).unwrap();
        };
        put("  Listener: Aria Voss\r\n");
        let mut w = Watch::new(Some(d.clone()));
        w.0.scan(crate::logs::tests::NOW);
        let jump = "[ 2026.10.10 10:00:00 ] (None) Jumping from Kino to Archee\r\n";
        let mut alerts = || w.get("Aria Voss", &cfg()).events.len();
        assert_eq!(alerts(), 0);
        put(jump);
        assert_eq!(alerts(), 1);
        put(jump);
        w.0.chars.get_mut("Aria Voss").unwrap().1.asked = Instant::now().checked_sub(Duration::from_secs(60));
        let mut alerts = || w.get("Aria Voss", &cfg()).events.len();
        assert_eq!(alerts(), 0);
        put(jump);
        assert_eq!(alerts(), 1);
        // a reading that began a minute ago and hung at another character: nothing is lost
        w.1 = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
        w.0.chars.get_mut("Aria Voss").unwrap().1.asked = Some(w.1);
        put(jump);
        assert_eq!(w.get("Aria Voss", &cfg()).events.iter().map(|e| e.1).collect::<Vec<_>>(), [crate::logs::tests::NOW - 7200], "with the time in the log");
    }
    #[test]
    fn numbers() {
        for text in ["131 250", "131.250", "131,250", "131\u{a0}250", "131\u{202f}250", " 131 250,75 ", "131,250.5"] {
            assert_eq!(amount(text), 131_250.0, "{text}");
        }
        assert_eq!([0.0, 950.0, 12_500.0, 99_960.0, 999_600.0, 42_480_000.0, 1.2e9].map(short), ["0", "950", "12.5K", "100K", "1.0M", "42.5M", "1.2B"]);
        assert_eq!([-5, 59, 840, 3599, 7500, 90_000].map(duration), ["0 min", "0 min", "14 min", "59 min", "2 h 05 min", "25 h 00 min"]);
    }
    const BOUNTY: &str = "(bounty) <font size=12><b><color=0xff00aa00>1 200 000 ISK</b><color=0x77ffffff> added to next bounty payout";
    #[test]
    fn earnings() {
        let mut e = Earned { kinds: (true, true), ..Default::default() };
        let start = crate::logs::tests::NOW - 7200; // 10:00
        let mut add = |time: &str, text: &str| e.add(&format!("[ 2026.10.10 {time} ] {text}"));
        add("10:01:00", BOUNTY);
        add("11:50:00", BOUNTY);
        add("11:51:00", "(mining) You mined <color=0xff8dc169>150</color> units of <color=0xffffffff>Veldspar</color> with a lost residue of <color=0xffff454b>50</color> units");
        add("11:52:00", "(mining) Critical mining success! You mined an additional <color=0xfff0ff45>100</color> units of <color=0xffffffff>Veldspar</color>");
        add("11:53:00", "(notify) Bounty hunters wanted: ISK");
        let now = start + 7200;
        assert_eq!(e.text(15, start, now), [("4.8M ISK/h".to_string(), "2.4M".to_string()), ("1000 units/h".into(), "17 % lost".into())]);
        // what is older than the average only counts for the sum, and is still known when the average gets longer
        assert_eq!(e.text(5, start, now)[0], ("0 ISK/h".into(), "2.4M".into()));
        assert_eq!(e.text(15, start, now)[0].0, "4.8M ISK/h");
        // nobody wants it
        let mut off = Earned::default();
        off.add(&format!("[ 2026.10.10 10:01:00 ] {BOUNTY}"));
        assert!(off.text(15, start, now).is_empty());
    }
    /// The clock of the PC is an hour ahead of EVE. A login begins a new log, the old figures are gone.
    #[test]
    fn other_clock_and_new_login() {
        use crate::logs::tests::{dir, stamp};
        let (d, now) = (dir("clock"), now_utc());
        let log = |login: i64, text: &str| std::fs::write(d.join(stamp(login).replace(['.', ':'], "").replace(' ', "_") + "_1.txt"), format!("  Listener: Aria Voss\r\n{text}")).unwrap();
        let cfg = LogCfg { figures: Figures { bounty: true, session: true, minutes: 15, ..Default::default() }, ..Default::default() };
        let mut w = Watch::new(Some(d.clone()));
        log(now - 4200, "");
        w.scan();
        let said = |w: &mut Watch| w.get("Aria Voss", &cfg).figures.into_iter().map(|f| f.0).collect::<Vec<_>>();
        assert_eq!(said(&mut w), ["1 h 10 min"]);
        log(now - 4200, &format!("[ {} ] {BOUNTY}\r\n", stamp(now - 3600)));
        assert_eq!(said(&mut w), ["7.2M ISK/h", "10 min"]);
        log(now - 3600, "");
        w.scan();
        assert_eq!(said(&mut w), ["0 min"]);
    }
    /// What is off costs nothing: the log is not opened, and a switch that is turned on later still knows the whole session.
    #[test]
    fn only_what_is_on_is_read() {
        let d = crate::logs::tests::dir("figures");
        std::fs::write(d.join("20261010_100000_1.txt"), format!("  Listener: Aria Voss\r\n[ 2026.10.10 10:00:00 ] {BOUNTY}\r\n")).unwrap();
        let mut w = Watch::new(Some(d.clone()));
        w.0.scan(crate::logs::tests::NOW);
        let mut get = |cfg: &LogCfg| {
            let said = w.get("Aria Voss", cfg);
            (said.figures.len(), w.0.chars["Aria Voss"].0.is_open())
        };
        let figures = |bounty, session| LogCfg { figures: Figures { bounty, session, minutes: 15, ..Default::default() }, ..Default::default() };
        assert_eq!(get(&figures(false, false)), (0, false));
        assert_eq!(get(&figures(false, true)), (1, false));
        assert_eq!(get(&figures(true, true)), (2, true));
        assert_eq!(get(&figures(true, false)), (1, true));
        assert_eq!(get(&figures(false, true)), (1, false));
        // the settings: without anything to look for nobody looks for the logs
        let mut s = crate::settings::Settings::new(std::path::Path::new(""));
        let games = |s: &crate::settings::Settings| crate::settings::Cfg::new(s).extra.logs.games;
        assert!(games(&s));
        s.set(&["p", "DPS Monitoring", "outgoingDPSEnabled"], 0.into());
        assert!(!games(&s));
        s.set(&["p", "Thumbnail Figures", "sessionTimeEnabled"], 1.into());
        assert!(games(&s));
    }
    #[test]
    fn dps_window() {
        let d = Dps { incoming: Some(0.0), outgoing: Some(0.0), types: true, outgoing_first: false, seconds: 10 };
        let mut m = Meter::default();
        let hit = |t: u32, dmg: u32, dir: &str, weapon: &str| format!("[ 2026.10.10 12:00:{t:02} ] (combat) <b>{dmg}</b> <font size=10>{dir}</font> <b>Test Pilot[X](Drake)</b> - {weapon} - Hits");
        let mut add = |l: String| m.add(&l, &plain(&l));
        add(hit(0, 9000, "from", "x")); // too old in the end
        add(hit(10, 300, "from", "Inferno Rage Heavy Assault Missile"));
        add(hit(12, 100, "from", "Heavy Pulse Laser II"));
        add(hit(12, 2000, "to", "Hornet II"));
        assert_eq!(m.text(&d), ("DPS: In: 40 | Out: 200".into(), "% Th 75 ? 25".into()));
        assert_eq!(m.text(&Dps { outgoing_first: true, ..d.clone() }).0, "DPS: Out: 200 | In: 40");
        assert_eq!(m.text(&Dps { incoming: Some(41.0), ..d.clone() }), ("DPS: Out: 200".into(), String::new()));
        assert_eq!(m.text(&Dps { incoming: None, outgoing: Some(201.0), ..d }).0, "");
    }
    #[test]
    fn damage_types() {
        assert_eq!(mix_of("x", "Caldari Navy Large EMP Smartbomb"), Some([1.0, 0.0, 0.0, 0.0]));
        assert_eq!(mix_of("x", "Multispectrum Smartbomb"), Some([0.25; 4]));
        assert_eq!(mix_of("Wasp II", ""), Some([0.0, 0.0, 1.0, 0.0]));
        assert_eq!(mix_of("Nova Pilot[X](Drake)", "Heavy Pulse Laser II"), None);
        assert!(PROFILES.len() > 170 && NPCS.general.len() > 6800);
    }
    #[test]
    fn system_colors_stay() {
        let mut c = SystemColors::default();
        c.update(["Otela", "Niarja"].into_iter());
        let (a, b) = (c.get("otela"), c.get("Niarja"));
        assert!(a.is_some() && a != b);
        c.update(["Niarja"].into_iter());
        assert_eq!((c.get("Otela"), c.get("Niarja")), (None, b));
        c.update(["Niarja", "Otela", "Kino"].into_iter());
        assert_eq!(c.get("Otela"), a);
        let many: Vec<String> = (0..40).map(|i| format!("S{i}")).collect();
        c.update(many.iter().map(String::as_str));
        let mut all: Vec<_> = many.iter().map(|s| c.get(s).unwrap()).collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 40);
    }
}
