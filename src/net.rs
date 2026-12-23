//! What the fleet needs from outside: HTTPS, random numbers, SHA-256, the encryption of saved logins
//! and the local time. Everything comes with Windows.
use crate::win::wide;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const TIMEOUT: i32 = 15_000;
/// No answer of the EVE servers is nearly as long.
const LONGEST: usize = 32 << 20;

#[derive(Default)]
pub struct Reply {
    pub status: u32,
    /// All header lines.
    pub headers: String,
    pub body: Vec<u8>,
}
impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.lines().filter_map(|l| l.split_once(':')).find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.trim())
    }
}
struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle of WinHTTP that is used nowhere else
        unsafe { WinHttpCloseHandle(self.0) };
    }
}
fn handle(h: *mut c_void) -> Result<Handle, String> {
    if h.is_null() { Err(error()) } else { Ok(Handle(h)) }
}
fn done(ok: i32) -> Result<(), String> {
    if ok == 0 { Err(error()) } else { Ok(()) }
}
/// What went wrong in the last call.
fn error() -> String {
    // SAFETY: no arguments
    match unsafe { GetLastError() } {
        12002 => "no answer in time".into(),
        12007 => "the server was not found, is the internet connected?".into(),
        12029 => "no connection to the server".into(),
        12030 | 12152 => "the connection was cut off".into(),
        12175 => "no secure connection to the server".into(),
        n => format!("connection error {n}"),
    }
}
/// The end-to-end tests have a game server of their own.
fn test_server(url: &str) -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let server = std::env::var("LPS_TEST_SERVER").ok()?;
    Some(format!("{server}/{}", url.splitn(4, '/').nth(3).unwrap_or_default()))
}
/// Sends a request and waits for the whole answer. `headers`: lines that end with "\r\n".
pub fn request(method: &str, url: &str, headers: &str, body: &[u8]) -> Result<Reply, String> {
    let test = test_server(url);
    let url = test.as_deref().unwrap_or(url);
    static SESSION: OnceLock<isize> = OnceLock::new();
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, url.strip_prefix("http://").unwrap_or(url)),
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = host.split_once(':').map_or((host, None), |(h, p)| (h, p.parse().ok()));
    let port = port.unwrap_or(if secure { 443 } else { 80 });
    // SAFETY: all texts and buffers live until the calls return, the handles are closed at the end
    unsafe {
        // one session for the whole program, so connections are used again
        let session = *SESSION.get_or_init(|| {
            let agent = wide(concat!("EVE-X-Preview/", env!("CARGO_PKG_VERSION")));
            WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0) as isize
        }) as *mut c_void;
        let server = handle(WinHttpConnect(session, wide(host).as_ptr(), port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let r = handle(WinHttpOpenRequest(server.0, wide(method).as_ptr(), wide(&format!("/{path}")).as_ptr(), null(), null(), null(), flags))?;
        WinHttpSetTimeouts(r.0, TIMEOUT, TIMEOUT, TIMEOUT, TIMEOUT);
        // the login must never go to another address
        let off = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
        done(WinHttpSetOption(r.0, WINHTTP_OPTION_DISABLE_FEATURE, &off as *const u32 as _, 4))?;
        done(WinHttpSendRequest(r.0, wide(headers).as_ptr(), u32::MAX, body.as_ptr() as _, body.len() as u32, body.len() as u32, 0))?;
        done(WinHttpReceiveResponse(r.0, null_mut()))?;
        let mut reply = Reply::default();
        let mut size = 4;
        done(WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), &mut reply.status as *mut u32 as _, &mut size, null_mut()))?;
        size = 0;
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, null(), null_mut(), &mut size, null_mut());
        let mut text = vec![0u16; size as usize / 2 + 1];
        if WinHttpQueryHeaders(r.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, null(), text.as_mut_ptr() as _, &mut size, null_mut()) != 0 {
            reply.headers = String::from_utf16_lossy(&text[..size as usize / 2]);
        }
        let mut part = vec![0u8; 32 << 10];
        loop {
            let mut n = 0;
            done(WinHttpReadData(r.0, part.as_mut_ptr() as _, part.len() as u32, &mut n))?;
            if n == 0 {
                return Ok(reply);
            }
            reply.body.extend_from_slice(&part[..n as usize]);
            if reply.body.len() > LONGEST {
                return Err("the answer is too long".into());
            }
        }
    }
}
/// Opens an address in the browser. False = there is none.
pub fn browse(url: &str) -> bool {
    if test_server(url).is_some() {
        return request("GET", url, "", &[]).is_ok();
    }
    // SAFETY: the text lives until the call returns
    unsafe { ShellExecuteW(null_mut(), windows_sys::w!("open"), wide(url).as_ptr(), null(), null(), SW_SHOWNORMAL) as usize > 32 }
}

/// `n` random bytes as text for an address.
pub fn random(n: usize) -> Option<String> {
    let mut b = vec![0u8; n];
    // SAFETY: the buffer is as long as stated
    let status = unsafe { BCryptGenRandom(null_mut(), b.as_mut_ptr(), n as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    (status == 0).then(|| for_url(&b))
}
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hash = [0u8; 32];
    // SAFETY: both buffers are as long as stated
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null(), 0, data.as_ptr(), data.len() as u32, hash.as_mut_ptr(), 32) };
    hash
}
/// Encrypts a text for this Windows account, or decrypts it. None = made on another PC or account.
fn windows_key(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as _ };
    let mut to = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: the input lives until the call returns; the output is copied and then freed
    unsafe {
        let ok = if protect {
            CryptProtectData(&from, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to)
        } else {
            CryptUnprotectData(&from, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to)
        };
        if ok == 0 || to.pbData.is_null() {
            return None;
        }
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(to.pbData as _);
        Some(out)
    }
}
pub fn protect(text: &str) -> Option<String> {
    windows_key(text.as_bytes(), true).map(|b| base64(&b, b"+/", true))
}
pub fn unprotect(text: &str) -> Option<String> {
    String::from_utf8(windows_key(&from_base64(text)?, false)?).ok()
}

fn base64(data: &[u8], last: &[u8; 2], fill: bool) -> String {
    let sign = |v: u32| match v as u8 {
        v @ 0..=25 => b'A' + v,
        v @ 26..=51 => b'a' + v - 26,
        v @ 52..=61 => b'0' + v - 52,
        v => last[v as usize - 62],
    } as char;
    let mut out = String::new();
    for part in data.chunks(3) {
        let n = part.iter().fold(0, |n, b| n << 8 | *b as u32) << (8 * (3 - part.len()));
        for i in 0..4 {
            if i <= part.len() {
                out.push(sign(n >> (18 - 6 * i) & 63));
            } else if fill {
                out.push('=');
            }
        }
    }
    out
}
/// Base64 the way it is used in addresses.
pub fn for_url(data: &[u8]) -> String {
    base64(data, b"-_", false)
}
/// Both kinds of base64.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut n, mut bits) = (vec![], 0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}
/// A text as part of an address or a form.
pub fn quote(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
pub fn unquote(text: &str) -> String {
    let (b, mut out, mut i) = (text.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).filter(|_| b[i] == b'%').and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(if b[i] == b'+' { b' ' } else { b[i] }));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Date and time on this PC of a Unix time: "2026-12-23 21:14".
pub fn local_time(t: i64) -> String {
    let ticks = (t.max(0) as u64 + 11_644_473_600) * 10_000_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all structures are valid
    unsafe {
        FileTimeToSystemTime(&file, &mut utc);
        if SystemTimeToTzSpecificLocalTime(null(), &utc, &mut here) == 0 {
            here = utc;
        }
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}", here.wYear, here.wMonth, here.wDay, here.wHour, here.wMinute)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn texts() {
        for t in ["", "a", "ab", "abc", "zażółć?>~"] {
            assert_eq!(from_base64(&base64(t.as_bytes(), b"+/", true)).unwrap(), t.as_bytes());
            assert_eq!(from_base64(&for_url(t.as_bytes())).unwrap(), t.as_bytes());
            assert_eq!(unquote(&quote(t)), t);
        }
        assert_eq!((base64(b"ab", b"+/", true).as_str(), for_url(&[251, 255]).as_str()), ("YWI=", "-_8"));
        assert_eq!(from_base64("a b"), None);
        assert_eq!((quote("a b&c/é").as_str(), unquote("100%+%zz%4").as_str()), ("a%20b%26c%2F%C3%A9", "100% %zz%4"));
        // the example of RFC 7636
        assert_eq!(for_url(&sha256(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_ne!(random(48).unwrap(), random(48).unwrap());
        assert_eq!(random(48).unwrap().len(), 64);
    }
    #[test]
    fn saved_logins() {
        let secret = protect("token").unwrap();
        assert!(!secret.contains("token"));
        assert_eq!(unprotect(&secret).as_deref(), Some("token"));
        assert_eq!(unprotect("bm90IGEgdG9rZW4="), None); // from another PC
    }
    #[test]
    fn times() {
        let t = local_time(1_798_000_000);
        assert!(t.starts_with("2026-12-2") && t.len() == 16, "{t}");
    }
    #[test]
    fn requests() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a/b?c=1", server.local_addr().unwrap());
        let answers = std::thread::spawn(move || {
            let mut asked = vec![];
            for answer in ["HTTP/1.1 200 OK\r\nETag: \"x\"\r\nConnection: close\r\nContent-Length: 2\r\n\r\n{}", "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/\r\nConnection: close\r\nContent-Length: 0\r\n\r\n", ""] {
                let (mut s, _) = server.accept().unwrap();
                let mut got = vec![0u8; 4096];
                let mut n = 0;
                while !got[..n].windows(4).any(|w| w == b"\r\n\r\n") || got.starts_with(b"POST") && !got[..n].ends_with(b"body") {
                    n += s.read(&mut got[n..]).unwrap();
                }
                asked.push(String::from_utf8_lossy(&got[..n]).into_owned());
                s.write_all(answer.as_bytes()).unwrap();
            }
            asked
        });
        let r = request("POST", &url, "X-Test: 1\r\n", b"body").unwrap();
        assert_eq!((r.status, r.header("etag"), r.body.as_slice()), (200, Some("\"x\""), &b"{}"[..]));
        // never goes to another address, and a dropped connection is an error
        assert_eq!(request("GET", &url, "", b"").unwrap().status, 302);
        assert!(request("DELETE", &url, "", b"").is_err());
        let asked = answers.join().unwrap();
        assert!(asked[0].starts_with("POST /a/b?c=1 HTTP/1.1\r\n") && asked[0].contains("X-Test: 1\r\n") && asked[0].contains("Content-Length: 4"), "{}", asked[0]);
        assert!(asked[0].contains("User-Agent: EVE-X-Preview/"));
    }
}
