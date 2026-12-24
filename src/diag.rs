//! EVE-X-diag.log next to the program, only when started with --diag.
use crate::logs::{date, now_utc};
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

static LOG: OnceLock<Sender<String>> = OnceLock::new();

pub fn start(dir: &Path) {
    if let Ok(mut f) = File::options().create(true).append(true).open(dir.join("EVE-X-diag.log")) {
        let (sender, lines) = channel();
        // a slow disk must not hold up the program
        std::thread::spawn(move || {
            for line in lines {
                let _ = writeln!(f, "{line}");
            }
        });
        let _ = LOG.set(sender);
        log(concat!("=== started, version ", env!("CARGO_PKG_VERSION")));
    }
}
pub fn log(text: &str) {
    if let Some(sender) = LOG.get() {
        let now = now_utc();
        let s = now.rem_euclid(86_400);
        let _ = sender.send(format!("{} {:02}:{:02}:{:02} UTC {text}", date(now.div_euclid(86_400)), s / 3600, s / 60 % 60, s % 60));
    }
}
