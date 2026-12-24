//! Sounds of the alerts: every file Windows itself can play, several at once, each with its own
//! volume. Media Foundation is loaded only when needed, because Windows N does not have it.
//! Alerts can also be read aloud by the voice of Windows.
use crate::alerts::EVENTS;
use crate::extra::Extra;
use crate::shared::lock;
use crate::win::wide;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::core::GUID;

/// Sounds that are playing, the oldest first. True = stop.
static PLAYING: Mutex<Vec<Arc<AtomicBool>>> = Mutex::new(vec![]);
/// The one started last with "Play" in the settings window.
static TEST: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
static LAST: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Default::default);
/// Alerts to read aloud: text, speed, volume. None = nobody is speaking.
static ALOUD: Mutex<Option<VecDeque<(String, i32, u16)>>> = Mutex::new(None);

/// Plays the sound of an alert, if it has one.
pub fn play_alert(x: &Extra, event: usize) {
    let a = &x.alerts[event];
    let key = a.sound.to_lowercase();
    let gain = volume(x.master_volume, x.file_volumes.get(&key).copied().unwrap_or(100), a.volume);
    if a.sound.is_empty() || gain == 0.0 {
        return;
    }
    if again(key, x.repeat_after) {
        play(&a.sound, gain, x.max_sounds);
    }
}
/// Is it time for this sound again?
fn again(key: String, after: u32) -> bool {
    let now = Instant::now();
    let mut last = lock(&LAST);
    let long_ago = last.get(&key).is_none_or(|t| now - *t >= Duration::from_millis(after as u64));
    if long_ago {
        last.insert(key, now);
    }
    long_ago
}
/// Reads an alert aloud, the same one again after 10 seconds at the earliest. When more than three wait, the oldest is left out.
pub fn speak(x: &Extra, event: usize, name: &str) {
    let volume = (volume(x.master_volume, 100, x.alerts[event].volume) * 100.0).min(100.0) as u16;
    let text = if name.is_empty() { EVENTS[event].1.to_string() } else { format!("{name}: {}", EVENTS[event].1) };
    let Some(speed) = x.speak.filter(|_| volume > 0 && again(format!("say {text}"), x.repeat_after.max(10_000))) else { return };
    let mut aloud = lock(&ALOUD);
    let start = aloud.is_none();
    let waiting = aloud.get_or_insert_default();
    if waiting.len() == 3 {
        waiting.pop_front();
    }
    waiting.push_back((text, speed, volume));
    if start {
        std::thread::spawn(|| {
            // SAFETY: see `read_aloud`
            if unsafe { read_aloud() }.is_none() {
                crate::diag::log("an alert could not be read aloud");
                *lock(&ALOUD) = None;
            }
        });
    }
}
/// Three volumes in percent, multiplied.
pub fn volume(master: i32, file: i32, event: i32) -> f32 {
    (master * file * event) as f32 / 1_000_000.0
}
/// Plays a file. When already `max` sounds are playing, the oldest one stops.
fn play(path: &str, gain: f32, max: usize) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let mut playing = lock(&PLAYING);
    while playing.len() >= max.max(1) {
        playing.remove(0).store(true, Relaxed);
    }
    playing.push(Arc::clone(&stop));
    let (path, started) = (path.to_string(), Arc::clone(&stop));
    std::thread::spawn(move || {
        // SAFETY: see `run`
        if unsafe { run(&path, gain, &stop) }.is_none() {
            crate::diag::log("a sound could not be played");
        }
        lock(&PLAYING).retain(|p| !Arc::ptr_eq(p, &stop));
    });
    started
}
pub fn play_test(path: &str, gain: f32) {
    *lock(&TEST) = Some(play(path, gain, 1));
}
pub fn stop_test() {
    if let Some(p) = lock(&TEST).take() {
        p.store(true, Relaxed);
    }
}
/// 16-bit samples with another volume.
fn amplify(samples: &mut [u8], gain: f32) {
    for s in samples.as_chunks_mut::<2>().0 {
        // `as` stops at the largest value
        *s = ((i16::from_le_bytes(*s) as f32 * gain) as i16).to_le_bytes();
    }
}

const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> GUID {
    GUID { data1, data2, data3, data4 }
}
const MAJOR_TYPE: GUID = guid(0x48eba18e, 0xf8c9, 0x4687, [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f]);
const SUBTYPE: GUID = guid(0xf7e34c9a, 0x42e8, 0x4714, [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5]);
const CHANNELS: GUID = guid(0x37e48bf5, 0x645e, 0x4c5b, [0x89, 0xde, 0xad, 0xa9, 0xe2, 0x9b, 0x69, 0x6a]);
const RATE: GUID = guid(0x5faeeae7, 0x0290, 0x4c31, [0x9e, 0x8a, 0xc5, 0x34, 0xf6, 0x8d, 0x9d, 0xba]);
const BITS: GUID = guid(0xf2deb57f, 0x40fa, 0x4764, [0xaa, 0x33, 0xed, 0x4f, 0x2d, 0x1f, 0xf6, 0x69]);
const AUDIO: GUID = guid(0x73647561, 0, 0x10, [0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]);
const PCM: GUID = guid(1, 0, 0x10, [0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]);
const ALL_STREAMS: u32 = 0xFFFF_FFFE;
const FIRST_AUDIO: u32 = 0xFFFF_FFFD;
const END_OF_STREAM: u32 = 2;

/// A COM object, released at the end.
struct Com(*mut c_void);
impl Com {
    /// Address of a method by its place in the interface.
    unsafe fn method(&self, i: usize) -> *const c_void {
        unsafe { *(*(self.0 as *const *const *const c_void)).add(i) }
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Release has the third place in every interface
            unsafe { std::mem::transmute::<*const c_void, unsafe extern "system" fn(*mut c_void) -> u32>(self.method(2))(self.0) };
        }
    }
}
/// Calls a method that returns an HRESULT. None = it failed.
macro_rules! call {
    ($o:expr, $i:expr $(, $t:ty = $v:expr)*) => {{
        let f: unsafe extern "system" fn(*mut c_void $(, $t)*) -> i32 = std::mem::transmute($o.method($i));
        (f($o.0 $(, $v)*) >= 0).then_some(())
    }};
}
/// Calls a function of a DLL that returns an HRESULT.
macro_rules! dll {
    ($dll:expr, $name:literal $(, $t:ty = $v:expr)*) => {{
        let f: unsafe extern "system" fn($($t),*) -> i32 = std::mem::transmute(GetProcAddress($dll, $name.as_ptr() as _)?);
        (f($($v),*) >= 0).then_some(())
    }};
}

/// Speaks until nothing is waiting any more. The places of the methods are those of `ISpVoice` in sapi.h.
unsafe fn read_aloud() -> Option<()> {
    const VOICE: GUID = guid(0x96749377, 0x3391, 0x11d2, [0x9e, 0xe3, 0x00, 0xc0, 0x4f, 0x79, 0x73, 0x96]);
    const ISPVOICE: GUID = guid(0x6c44df74, 0x72b9, 0x4992, [0xa1, 0xec, 0xef, 0x99, 0x6e, 0x04, 0x22, 0xd4]);
    const IS_XML: u32 = 8;
    unsafe {
        CoInitializeEx(null(), COINIT_MULTITHREADED as u32);
        let mut voice = Com(null_mut());
        if CoCreateInstance(&VOICE, null_mut(), CLSCTX_ALL, &ISPVOICE, &mut voice.0) < 0 {
            return None;
        }
        loop {
            let (text, speed, volume) = {
                let mut aloud = lock(&ALOUD);
                match aloud.as_mut().and_then(VecDeque::pop_front) {
                    Some(next) => next,
                    None => {
                        *aloud = None;
                        return Some(());
                    }
                }
            };
            call!(voice, 28, i32 = speed)?;
            call!(voice, 30, u16 = volume)?;
            // an English voice when there is one
            let text = text.replace('&', "&amp;").replace('<', "&lt;");
            call!(voice, 20, *const u16 = wide(&format!("<lang langid=\"409\">{text}</lang>")).as_ptr(), u32 = IS_XML, *mut u32 = null_mut())?;
        }
    }
}
/// Decodes and plays the file until its end. All method places and types are those of mfidl.h and mfreadwrite.h.
unsafe fn run(path: &str, gain: f32, stop: &AtomicBool) -> Option<()> {
    // Windows would also take an address on the internet
    if !std::path::Path::new(path).is_file() {
        return None;
    }
    unsafe {
        CoInitializeEx(null(), COINIT_MULTITHREADED as u32);
        let load = |name| LoadLibraryExW(name, null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        let (plat, reader_dll) = (load(windows_sys::w!("mfplat.dll")), load(windows_sys::w!("mfreadwrite.dll")));
        if plat.is_null() || reader_dll.is_null() {
            return None;
        }
        dll!(plat, c"MFStartup", u32 = 0x0002_0070, u32 = 1)?;
        let mut reader = Com(null_mut());
        dll!(reader_dll, c"MFCreateSourceReaderFromURL", *const u16 = wide(path).as_ptr(), *mut c_void = null_mut(), *mut *mut c_void = &mut reader.0)?;
        call!(reader, 4, u32 = ALL_STREAMS, i32 = 0)?;
        call!(reader, 4, u32 = FIRST_AUDIO, i32 = 1)?;
        let mut kind = Com(null_mut());
        dll!(plat, c"MFCreateMediaType", *mut *mut c_void = &mut kind.0)?;
        call!(kind, 24, *const GUID = &MAJOR_TYPE, *const GUID = &AUDIO)?;
        call!(kind, 24, *const GUID = &SUBTYPE, *const GUID = &PCM)?;
        call!(kind, 21, *const GUID = &BITS, u32 = 16)?;
        call!(reader, 7, u32 = FIRST_AUDIO, *mut u32 = null_mut(), *mut c_void = kind.0)?;
        let mut real = Com(null_mut());
        call!(reader, 6, u32 = FIRST_AUDIO, *mut *mut c_void = &mut real.0)?;
        let (mut channels, mut rate) = (0u32, 0u32);
        call!(real, 7, *const GUID = &CHANNELS, *mut u32 = &mut channels)?;
        call!(real, 7, *const GUID = &RATE, *mut u32 = &mut rate)?;

        let align = (channels * 2) as u16;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: channels as u16,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * align as u32,
            nBlockAlign: align,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let done = CreateEventW(null(), 0, 0, null());
        let mut out: HWAVEOUT = null_mut();
        if waveOutOpen(&mut out, WAVE_MAPPER, &format, done as usize, 0, CALLBACK_EVENT) != 0 {
            CloseHandle(done);
            return None;
        }
        const HEADER: u32 = size_of::<WAVEHDR>() as u32;
        let mut queue: VecDeque<(Box<WAVEHDR>, Vec<u8>)> = VecDeque::new();
        let mut more = true;
        while (more || !queue.is_empty()) && !stop.load(Relaxed) {
            if more && queue.len() < 8 {
                match next(&reader) {
                    Some(mut data) if !data.is_empty() => {
                        amplify(&mut data, gain);
                        let mut h = Box::new(WAVEHDR { lpData: data.as_mut_ptr(), dwBufferLength: data.len() as u32, ..std::mem::zeroed() });
                        waveOutPrepareHeader(out, &mut *h, HEADER);
                        more = waveOutWrite(out, &mut *h, HEADER) == 0;
                        if more {
                            queue.push_back((h, data));
                        }
                    }
                    Some(_) => {}
                    None => more = false,
                }
                continue;
            }
            WaitForSingleObject(done, 50);
            // Windows changes the header
            while queue.front().is_some_and(|(h, _)| std::ptr::read_volatile(&raw const h.dwFlags) & WHDR_DONE != 0) {
                if let Some((mut h, _)) = queue.pop_front() {
                    waveOutUnprepareHeader(out, &mut *h, HEADER);
                }
            }
        }
        waveOutReset(out);
        for (h, _) in &mut queue {
            waveOutUnprepareHeader(out, &mut **h, HEADER);
        }
        waveOutClose(out);
        CloseHandle(done);
        Some(())
    }
}
/// The next piece of sound. None = the end.
unsafe fn next(reader: &Com) -> Option<Vec<u8>> {
    unsafe {
        let (mut stream, mut flags, mut time) = (0u32, 0u32, 0i64);
        let mut sample = Com(null_mut());
        call!(reader, 9, u32 = FIRST_AUDIO, u32 = 0, *mut u32 = &mut stream, *mut u32 = &mut flags, *mut i64 = &mut time, *mut *mut c_void = &mut sample.0)?;
        if flags & END_OF_STREAM != 0 {
            return None;
        }
        if sample.0.is_null() {
            return Some(vec![]); // a gap
        }
        let mut buffer = Com(null_mut());
        call!(sample, 41, *mut *mut c_void = &mut buffer.0)?;
        let (mut data, mut len) = (null_mut::<u8>(), 0u32);
        call!(buffer, 3, *mut *mut u8 = &mut data, *mut u32 = null_mut(), *mut u32 = &mut len)?;
        let copy = std::slice::from_raw_parts(data, len as usize).to_vec();
        call!(buffer, 4)?;
        Some(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_window_stops_only_its_own_sound() {
        play_test("none.wav", 1.0);
        let test = lock(&TEST).clone().unwrap();
        let alert = play("none too.wav", 1.0, 5);
        stop_test();
        assert!(test.load(Relaxed) && !alert.load(Relaxed));
    }
    #[test]
    fn volumes() {
        assert_eq!(volume(100, 100, 100), 1.0);
        assert_eq!(volume(50, 200, 50), 0.5);
        assert_eq!(volume(300, 300, 300), 27.0);
        let mut s: Vec<u8> = [1000i16, -1000, 30_000, -30_000].iter().flat_map(|v| v.to_le_bytes()).collect();
        amplify(&mut s, 2.0);
        let s: Vec<i16> = s.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect();
        assert_eq!(s, [2000, -2000, 32_767, -32_768]);
    }
}
