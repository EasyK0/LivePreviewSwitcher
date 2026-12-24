//! Alerts and damage meter: what happens to a character, read from its game log.
use crate::logs::{Folder, log_time, now_utc};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// Settings name and text on the thumbnail. The order is the one of the settings page.
pub const EVENTS: [(&str, &str); 18] = [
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
    pub on: [bool; 18],
    /// Neutralizers and misses count as an attack: by a player, by an NPC.
    pub neuts: [bool; 2],
    pub misses: [bool; 2],
    pub ignore_smartbombs: bool,
    pub shooting_idle: u64,
    pub dps: Dps,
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
fn kind_of(name: &str, on: &[bool; 18]) -> usize {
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
        let kind = if source.contains('[') { PLAYER } else { kind_of(name.unwrap_or(source), &[false; 18]) };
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

/// Reads the game logs of all characters. With it when this reading began and how late it is.
pub struct Watch(Folder<Meter>, pub Instant, pub Duration);
impl Watch {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Watch(Folder::new(dir, "", false), Instant::now(), Duration::ZERO)
    }
    pub fn scan(&mut self) {
        self.0.scan(now_utc());
    }
    /// DPS, damage types and the alerts since the last call.
    pub fn get(&mut self, name: &str, cfg: &LogCfg) -> (String, String, Vec<usize>) {
        let mut events = vec![];
        let now = self.1;
        let Some((tail, m)) = self.0.chars.get_mut(name) else { return Default::default() };
        if cfg.only.as_ref().is_some_and(|o| !o.contains(&name.to_lowercase())) {
            // forget the old lines, or they would all count when the character is chosen again
            let _ = tail.read_new(true, 1);
            return Default::default();
        }
        // logged out in between: the last shot and the last lines from before have nothing to do with now
        if m.asked.replace(now).is_some_and(|t| now - t > Duration::from_millis(cfg.interval + 3000) + self.2) {
            m.shot = None;
            let _ = tail.read_new(true, 1);
        }
        match tail.read_new(true, 1) {
            Ok(new) => {
                let dps = cfg.dps.incoming.is_some() || cfg.dps.outgoing.is_some();
                for line in String::from_utf8_lossy(&new).lines() {
                    events.extend(event_in(line, cfg));
                    if line.contains("(combat)") {
                        let text = plain(line);
                        if dps {
                            m.add(line, &text);
                        }
                        if cfg.on[STOPPED] && is_shot(&text) {
                            m.shot = Some(Instant::now());
                        }
                    }
                }
            }
            Err(_) => tail.lost(),
        }
        if m.shot.take_if(|s| s.elapsed() >= Duration::from_millis(cfg.shooting_idle)).is_some() && cfg.on[STOPPED] {
            events.push(STOPPED);
        }
        let (dps, types) = m.text(&cfg.dps);
        (dps, types, events)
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
        LogCfg { on: [true; 18], misses: [true; 2], ignore_smartbombs: true, ..Default::default() }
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
        let mut alerts = || w.get("Aria Voss", &cfg()).2.len();
        assert_eq!(alerts(), 0);
        put(jump);
        assert_eq!(alerts(), 1);
        put(jump);
        w.0.chars.get_mut("Aria Voss").unwrap().1.asked = Instant::now().checked_sub(Duration::from_secs(60));
        let mut alerts = || w.get("Aria Voss", &cfg()).2.len();
        assert_eq!(alerts(), 0);
        put(jump);
        assert_eq!(alerts(), 1);
        // a reading that began a minute ago and hung at another character: nothing is lost
        w.1 = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
        w.0.chars.get_mut("Aria Voss").unwrap().1.asked = Some(w.1);
        put(jump);
        assert_eq!(w.get("Aria Voss", &cfg()).2.len(), 1);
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
