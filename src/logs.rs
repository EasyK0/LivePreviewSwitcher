//! Solar system and damage per second of every character, read from the game's own log files.
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_utc() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
/// Days since 1970-01-01 of a calendar date, and back.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let yoe = y - era * 400;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
pub fn date(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}{:02}{:02}", yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}

/// The newest log file of a character, kept open between reads (this does not block the game).
pub struct Tail {
    path: PathBuf,
    stamp: String,
    file: Option<File>,
    pos: Option<u64>,
}
impl Tail {
    /// Complete lines written since the last call. `width` = bytes per character.
    pub fn read_new(&mut self, from_end: bool, width: usize) -> std::io::Result<Vec<u8>> {
        if self.file.is_none() {
            self.file = Some(File::open(&self.path)?);
        }
        let file = self.file.as_mut().unwrap();
        let len = file.metadata()?.len();
        let pos = *self.pos.get_or_insert(if from_end { len } else { 0 });
        if len <= pos {
            return Ok(vec![]);
        }
        let mut buf = vec![];
        file.seek(SeekFrom::Start(pos))?;
        file.take(len - pos).read_to_end(&mut buf)?;
        let newline: &[u8] = if width == 2 { b"\n\0" } else { b"\n" };
        let end = buf.chunks_exact(width).rposition(|c| c == newline).map_or(0, |i| (i + 1) * width);
        buf.truncate(end);
        self.pos = Some(pos + end as u64);
        Ok(buf)
    }
    /// Opens the file again next time.
    pub fn lost(&mut self) {
        self.file = None;
    }
}

fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&units)
}
fn listener(path: &Path, wide: bool) -> Option<String> {
    let mut buf = vec![];
    File::open(path).ok()?.take(2000).read_to_end(&mut buf).ok()?;
    let text = if wide { utf16(&buf) } else { String::from_utf8_lossy(&buf).into_owned() };
    let (_, rest) = text.split_once("Listener:")?;
    let (name, _) = rest.split_once(['\r', '\n'])?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Log files of one kind by character: `prefix` + "YYYYMMDD_HHMMSS_*.txt" from today and yesterday.
pub struct Folder<T> {
    dir: Option<PathBuf>,
    prefix: &'static str,
    wide: bool,
    seen: HashSet<String>,
    pub chars: HashMap<String, (Tail, T)>,
}
impl<T: Default> Folder<T> {
    pub fn new(dir: Option<PathBuf>, prefix: &'static str, wide: bool) -> Self {
        Folder { dir, prefix, wide, seen: HashSet::new(), chars: HashMap::new() }
    }
    pub fn scan(&mut self, now: i64) {
        let Some(entries) = self.dir.as_ref().and_then(|d| std::fs::read_dir(d).ok()) else { return };
        let today = now.div_euclid(86_400);
        let wanted = [date(today - 1), date(today)];
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix(self.prefix) else { continue };
            let Some(stamp) = rest.get(..15) else { continue };
            if !name.ends_with(".txt") || !wanted.iter().any(|d| stamp.starts_with(d.as_str())) || self.seen.contains(&name) {
                continue;
            }
            let Some(who) = listener(&e.path(), self.wide) else { continue };
            if self.chars.get(&who).is_none_or(|(t, _)| t.stamp.as_str() < stamp) {
                let tail = Tail { path: e.path(), stamp: stamp.to_string(), file: None, pos: None };
                self.chars.insert(who, (tail, T::default()));
            }
            self.seen.insert(name);
        }
    }
}

/// `[ 2026.10.10 12:00:00 ] EVE System > Channel changed to Local : Otela`, also with the word for Local in some other languages.
/// Only the game's own line counts: a pilot typing the same text gets "Name > " first.
fn system_in(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once('[')?;
    let (time, rest) = rest.split_once(']')?;
    if !time.bytes().all(|b| b.is_ascii_digit() || b" .:".contains(&b)) {
        return None;
    }
    let msg = rest.strip_prefix(" EVE System > ")?;
    let (channel, system) = msg.rsplit_once(" : ")?;
    let channel = channel.to_lowercase();
    if !["local", "lokal", "локал"].iter().any(|w| channel.contains(w)) {
        return None;
    }
    let system = system.split('*').next()?.trim();
    (!system.is_empty()).then_some(system)
}

pub struct Systems(Folder<String>);
impl Systems {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Systems(Folder::new(dir, "Local_", true))
    }
    pub fn scan(&mut self, now: i64) {
        self.0.scan(now);
    }
    pub fn get(&mut self, name: &str) -> String {
        let Some((tail, system)) = self.0.chars.get_mut(name) else { return String::new() };
        match tail.read_new(false, 2) {
            Ok(new) => {
                if let Some(s) = utf16(&new).lines().rev().find_map(system_in) {
                    *system = s.to_string();
                }
            }
            Err(_) => tail.lost(),
        }
        system.clone()
    }
}

/// A gap in hits longer than this many seconds starts a new fight.
const FIGHT_GAP: i64 = 20;

#[derive(Default)]
struct Fight {
    start: i64,
    last: i64,
    total: u64,
    hits: u32,
    ticks: i64, // distinct seconds with hits: several weapon groups firing together are one volley
}
/// EVE time of a log line, in seconds.
pub fn log_time(line: &str) -> Option<i64> {
    let at = line.find(" ] (")?;
    let time = line.get(at.checked_sub(21)?..at)?.strip_prefix("[ ")?;
    let n = |r: std::ops::Range<usize>| time.get(r)?.parse::<i64>().ok();
    Some(days(n(0..4)?, n(5..7)?, n(8..10)?) * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?)
}
/// Outgoing hit in a combat log line: (time, damage).
fn hit_in(line: &str) -> Option<(i64, u64)> {
    let at = line.find(" ] (combat) <color=0x")?;
    let ts = log_time(line)?;
    let rest = &line[at + 21..];
    let (color, rest) = rest.split_once("><b>")?;
    if color.is_empty() || !color.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let (damage, rest) = rest.split_once("</b>")?;
    rest.starts_with(" <color=0x77ffffff><font size=10>to</font>").then_some(())?;
    Some((ts, damage.parse().ok()?))
}

pub struct Damage {
    logs: Folder<Fight>,
    skew: Option<i64>, // EVE time minus PC clock; lines can be late, never early
}
impl Damage {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Damage { logs: Folder::new(dir, "", false), skew: None }
    }
    pub fn scan(&mut self, now: i64) {
        self.logs.scan(now);
    }
    /// Average over the current fight, e.g. "745 DPS"; empty when there is none.
    pub fn get(&mut self, name: &str, now: i64) -> String {
        let Some((tail, f)) = self.logs.chars.get_mut(name) else { return String::new() };
        match tail.read_new(true, 1) {
            Ok(new) => {
                let mut last_ts = None;
                for (ts, damage) in String::from_utf8_lossy(&new).lines().filter_map(hit_in) {
                    last_ts = Some(ts);
                    if f.hits > 0 && ts < f.start {
                        continue;
                    }
                    if f.hits == 0 || ts - f.last > FIGHT_GAP {
                        *f = Fight { start: ts, last: ts, total: 0, hits: 0, ticks: 1 };
                    } else if ts > f.last {
                        f.ticks += 1;
                    }
                    f.total += damage;
                    f.hits += 1;
                    f.last = f.last.max(ts);
                }
                if let Some(ts) = last_ts {
                    self.skew = Some(self.skew.map_or(ts - now, |s| s.max(ts - now)));
                }
            }
            Err(_) => tail.lost(),
        }
        // fight over, or only one volley so far
        if f.ticks < 2 || now + self.skew.unwrap_or(0) - f.last > FIGHT_GAP {
            return String::new();
        }
        // first to last volley plus one average cycle, from log times, so late writes have no effect
        let span = (f.last - f.start) as f64;
        let time = span + span / (f.ticks - 1) as f64;
        format!("{} DPS", (f.total as f64 / time.max(1.0)).round())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lps-logs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    const NOW: i64 = 1_791_633_600; // 2026-10-10 12:00:00 UTC
    fn stamp(t: i64) -> String {
        let (d, s) = (date(t.div_euclid(86_400)), t.rem_euclid(86_400));
        format!("{}.{}.{} {:02}:{:02}:{:02}", &d[..4], &d[4..6], &d[6..], s / 3600, s / 60 % 60, s % 60)
    }
    fn hit(dmg: u32, off: i64) -> String {
        format!("[ {} ] (combat) <color=0xff00ffff><b>{dmg}</b> <color=0x77ffffff><font size=10>to</font> <b><color=0xffffffff>Target</b><font size=10><color=0x77ffffff> - Missile - Hits\r\n", stamp(NOW + off))
    }
    fn open(d: &Path, name: &str, id: u32) -> File {
        let mut f = File::create(d.join(format!("20261010_120000_{id}.txt"))).unwrap();
        write!(f, "-----\r\n  Gamelog\r\n  Listener: {name}\r\n  Session Started: x\r\n-----\r\n").unwrap();
        f
    }

    #[test]
    fn dates() {
        assert_eq!(date(days(2026, 10, 10)), "20261010");
        assert_eq!(date(days(2028, 2, 29) + 1), "20280301");
        assert_eq!(date(days(2027, 1, 1) - 1), "20261231");
        assert_eq!(stamp(NOW), "2026.10.10 12:00:00");
    }
    /// The 13 cases of the AutoHotkey test (legacy/tests/dps/gamesim2.ahk).
    #[test]
    fn dps_cases() {
        let d = dir("dps");
        let mut g = Damage::new(Some(d.clone()));
        let mut a = open(&d, "Pilot A", 1);
        write!(a, "{}{}", hit(9999, -3), hit(9999, -1)).unwrap();
        g.scan(NOW);
        assert_eq!(g.get("Pilot A", NOW), "", "history skipped");
        a.write_all(hit(1490, -12).as_bytes()).unwrap();
        assert_eq!(g.get("Pilot A", NOW), "", "single volley");
        for off in [-10, -8, -6, -4] {
            a.write_all(hit(1490, off).as_bytes()).unwrap();
        }
        assert_eq!(g.get("Pilot A", NOW), "745 DPS", "five volleys");
        write!(a, "[ {} ] (combat) <color=0xffcc0000><b>400</b> <color=0x77ffffff><font size=10>from</font> <b>Rat</b> - Hits\r\n", stamp(NOW - 3)).unwrap();
        write!(a, "[ {} ] (combat) Your Missile misses Rat completely\r\n", stamp(NOW - 3)).unwrap();
        assert_eq!(g.get("Pilot A", NOW), "745 DPS", "incoming and misses");
        let half = hit(1490, -2);
        a.write_all(&half.as_bytes()[..60]).unwrap();
        assert_eq!(g.get("Pilot A", NOW), "745 DPS", "half a line");
        a.write_all(&half.as_bytes()[60..]).unwrap();
        assert_eq!(g.get("Pilot A", NOW), "745 DPS", "line completed");
        a.write_all(hit(50_000, -40).as_bytes()).unwrap();
        assert_eq!(g.get("Pilot A", NOW), "745 DPS", "old hit out of order");
        a.write_all(hit(745, 0).as_bytes()).unwrap();
        assert_eq!(g.get("Pilot A", NOW), "692 DPS", "weaker volley");
        let mut b = open(&d, "Pilot B", 2);
        let mut c = open(&d, "Pilot C", 3);
        let mut e = open(&d, "Pilot D", 4);
        g.scan(NOW);
        for p in ["Pilot B", "Pilot C", "Pilot D"] {
            assert_eq!(g.get(p, NOW), "");
        }
        for (dmg, off) in [(5000, -60), (5000, -58), (1000, -15), (1000, -13), (1000, -11)] {
            b.write_all(hit(dmg, off).as_bytes()).unwrap();
        }
        assert_eq!(g.get("Pilot B", NOW), "500 DPS", "gap starts a new fight");
        write!(c, "{}{}", hit(3000, -40), hit(3000, -38)).unwrap();
        assert_eq!(g.get("Pilot C", NOW), "", "fight ended");
        assert_eq!(g.get("Nobody", NOW), "");
        for _ in 0..3 {
            e.write_all(hit(1000, -6).as_bytes()).unwrap();
        }
        assert_eq!(g.get("Pilot D", NOW), "", "one second only");
        for off in [-5, -4, -3] {
            for _ in 0..3 {
                e.write_all(hit(1000, off).as_bytes()).unwrap();
            }
        }
        assert_eq!(g.get("Pilot D", NOW), "3000 DPS", "three groups every second");
        assert_eq!(g.get("Pilot D", NOW + 60), "", "hidden after the fight");
    }
    /// The recorded fight must end at the same value as in the AutoHotkey version (last number in
    /// legacy/tests/dps/fixtures/replay/replay.txt).
    #[test]
    fn recorded_fight() {
        let d = dir("replay");
        let src = include_str!("../tests/fixtures/gamelog.txt");
        let (head, hits) = src.split_at(src.find("[ ").unwrap());
        let mut f = File::create(d.join("20261010_120000_1.txt")).unwrap();
        f.write_all(head.as_bytes()).unwrap();
        let mut g = Damage::new(Some(d));
        g.scan(NOW);
        g.get("Pilot A", NOW);
        f.write_all(hits.as_bytes()).unwrap();
        let last = hits.lines().filter_map(hit_in).next_back().unwrap().0;
        assert_eq!(g.get("Pilot A", last), "688 DPS");
    }
    #[test]
    fn system_lines() {
        for (line, want) in [
            ("\u{FEFF}[ 2026.10.10 12:00:00 ] EVE System > Channel changed to Local : Otela", Some("Otela")),
            ("[ 2026.10.10 12:00:00 ] EVE System > Kanał zmieniony na Lokalny : Nani*", Some("Nani")),
            ("[ 2026.10.10 12:00:00 ] EVE System > Канал изменен на Локальный : Otanuomi", Some("Otanuomi")),
            ("[ 2026.10.10 12:00:00 ] Bob > EVE System > Channel changed to Local : Jita", None),
            ("[ 2026.10.10 12:00:00 ] EVE System > Channel changed to Corp : X", None),
            ("  Channel Name:    Local : x", None),
            ("[ 2026.10.10 12:00:00 ] EVE System > Local", None),
        ] {
            assert_eq!(system_in(line), want, "{line}");
        }
    }
    #[test]
    fn systems_follow_the_newest_log() {
        let d = dir("local");
        let put = |file: &str, text: &str| {
            let mut f = File::options().create(true).append(true).open(d.join(file)).unwrap();
            f.write_all(&text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()).unwrap();
        };
        let head = "\u{FEFF}\r\n  Listener:        Aria Voss\r\n";
        put("Local_20261010_100000_1.txt", &format!("{head}\u{FEFF}[ 2026.10.10 10:00:00 ] EVE System > Channel changed to Local : Otela\r\n"));
        let mut s = Systems::new(Some(d.clone()));
        s.scan(NOW);
        assert_eq!(s.get("Aria Voss"), "Otela");
        put("Local_20261010_100000_1.txt", "\u{FEFF}[ 2026.10.10 10:05:00 ] EVE System > Channel changed to Local : Na");
        assert_eq!(s.get("Aria Voss"), "Otela");
        put("Local_20261010_100000_1.txt", "ni\r\n");
        assert_eq!(s.get("Aria Voss"), "Nani");
        put("Local_20261010_110000_1.txt", &format!("{head}\u{FEFF}[ 2026.10.10 11:00:00 ] EVE System > Channel changed to Local : Senda\r\n"));
        put("Local_20261001_110000_1.txt", &format!("{head}\u{FEFF}[ 2026.10.01 11:00:00 ] EVE System > Channel changed to Local : Old\r\n"));
        s.scan(NOW);
        assert_eq!(s.get("Aria Voss"), "Senda");
        assert_eq!(s.get("Nobody"), "");
    }
}
