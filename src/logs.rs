//! The game's own log files by character, and the solar system from the Local chat. DPS and alerts: `alerts`.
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
    /// Everything up to the last line that was read.
    pub fn read_again(&mut self) -> std::io::Result<Vec<u8>> {
        let mut buf = vec![];
        if let (Some(file), Some(pos)) = (self.file.as_mut(), self.pos) {
            file.seek(SeekFrom::Start(0))?;
            file.take(pos).read_to_end(&mut buf)?;
        }
        Ok(buf)
    }
    /// Opens the file again next time.
    pub fn lost(&mut self) {
        self.file = None;
    }
    /// Closes the file. The next reading starts at its end again.
    pub fn forget(&mut self) {
        (self.file, self.pos) = (None, None);
    }
    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.file.is_some()
    }
    /// Unix time of "20261010_120000", when the log was begun.
    pub fn login(&self) -> Option<i64> {
        let n = |r: std::ops::Range<usize>| self.stamp.get(r)?.parse::<i64>().ok();
        Some(days(n(0..4)?, n(4..6)?, n(6..8)?) * 86_400 + n(9..11)? * 3600 + n(11..13)? * 60 + n(13..15)?)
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

/// EVE time of a log line, in seconds.
pub fn log_time(line: &str) -> Option<i64> {
    let at = line.find(" ] (")?;
    let time = line.get(at.checked_sub(21)?..at)?.strip_prefix("[ ")?;
    iso_time(time)
}
/// Unix time of "2026-12-23T21:14:05Z", whatever is between the numbers.
pub fn iso_time(time: &str) -> Option<i64> {
    let n = |r: std::ops::Range<usize>| time.get(r)?.parse::<i64>().ok();
    Some(days(n(0..4)?, n(5..7)?, n(8..10)?) * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?)
}
#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    pub fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lps-logs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    pub const NOW: i64 = 1_791_633_600; // 2026-10-10 12:00:00 UTC
    pub fn stamp(t: i64) -> String {
        let (d, s) = (date(t.div_euclid(86_400)), t.rem_euclid(86_400));
        format!("{}.{}.{} {:02}:{:02}:{:02}", &d[..4], &d[4..6], &d[6..], s / 3600, s / 60 % 60, s % 60)
    }
    #[test]
    fn dates() {
        assert_eq!(date(days(2026, 10, 10)), "20261010");
        assert_eq!(date(days(2028, 2, 29) + 1), "20280301");
        assert_eq!(date(days(2027, 1, 1) - 1), "20261231");
        assert_eq!(stamp(NOW), "2026.10.10 12:00:00");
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
