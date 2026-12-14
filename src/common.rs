// Common helpers: strings, paths, files, settings, process runner.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Globalization::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub static UI_THREAD_ID: AtomicU32 = AtomicU32::new(0);

// ---------- UTF-8 <-> UTF-16 ----------

pub fn w8(w: &[u16]) -> String {
    if w.is_empty() {
        return String::new();
    }
    unsafe {
        let n = WideCharToMultiByte(CP_UTF8, 0, w.as_ptr(), w.len() as i32, std::ptr::null_mut(), 0, std::ptr::null(), std::ptr::null_mut());
        if n <= 0 {
            return String::new();
        }
        let mut s = vec![0u8; n as usize];
        WideCharToMultiByte(CP_UTF8, 0, w.as_ptr(), w.len() as i32, s.as_mut_ptr(), n, std::ptr::null(), std::ptr::null_mut());
        String::from_utf8_lossy(&s).into_owned()
    }
}

pub fn u8w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub fn wz(s: &str) -> Vec<u16> {
    let mut v = u8w(s);
    v.push(0);
    v
}

pub fn wide_path(p: &Path) -> Vec<u16> {
    let mut v: Vec<u16> = p.as_os_str().encode_wide().collect();
    v.push(0);
    v
}

fn decode_cp1252_cp(s: &[u8], cp: u32) -> String {
    if s.is_empty() {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(cp, 0, s.as_ptr(), s.len() as i32, std::ptr::null_mut(), 0);
        if n <= 0 {
            return String::new();
        }
        let mut w = vec![0u16; n as usize];
        MultiByteToWideChar(cp, 0, s.as_ptr(), s.len() as i32, w.as_mut_ptr(), n);
        w8(&w)
    }
}

// Score a decoded line: prefer plausible Russian words over box drawing / math symbols.
fn decode_score(t: &str) -> i32 {
    let mut score: i32 = 0;
    for c in t.chars() {
        match c {
            '\u{0400}'..='\u{04FF}' => score += 3,
            ' ' | '\r' | '\n' | '\t' => score += 1,
            'a'..='z' | 'A'..='Z' | '0'..='9' => score += 1,
            ':' | '.' | ',' | '-' | '_' | '/' | '\\' | '(' | ')' | '%' => score += 1,
            // typical mojibake produced by decoding CP1251 text as CP866 and vice versa
            '\u{2500}'..='\u{259F}' => score -= 8,
            '\u{FFFD}' => score -= 20,
            '\u{2000}'..='\u{2FFF}' => score -= 4,
            _ => {}
        }
    }
    score
}

// Console tools write Russian text in different code pages on the same machine:
// ping uses the OEM code page (866), xcopy and many others use Windows-1251 (the ANSI code page)
// even after "chcp 866". So decode each line with both pages and keep the plausible one.
fn ansi_to_utf8(s: &[u8]) -> String {
    if std::str::from_utf8(s).is_ok() {
        return String::from_utf8_lossy(s).into_owned();
    }
    let mut out = String::with_capacity(s.len());
    for part in s.split(|b| *b == b'\n') {
        let (line, nl) = match part.last() {
            Some(b'\r') => (&part[..part.len() - 1], true),
            _ => (part, false),
        };
        if line.is_empty() {
            if nl { out.push_str("\r"); }
            out.push('\n');
            continue;
        }
        if std::str::from_utf8(line).is_ok() {
            out.push_str(&String::from_utf8_lossy(line));
        } else {
            let a = decode_cp1252_cp(line, CP_OEMCP);
            let b = decode_cp1252_cp(line, 1251);
            out.push_str(if decode_score(&a) >= decode_score(&b) { &a } else { &b });
        }
        if nl { out.push_str("\r"); }
        out.push('\n');
    }
    out
}

// ---------- paths ----------

pub fn exe_dir() -> PathBuf {
    let mut buf = [0u16; 2048];
    unsafe {
        let n = GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32);
        if n == 0 {
            return PathBuf::from(".");
        }
        let p = PathBuf::from(String::from_utf16_lossy(&buf[..n as usize]));
        p.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
    }
}

pub fn join_path(a: &Path, b: &str) -> PathBuf {
    a.join(b)
}

pub fn file_exists(p: &Path) -> bool {
    fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

pub fn dir_exists(p: &Path) -> bool {
    fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

pub fn file_name_of(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

// ---------- strings ----------

pub fn trim(s: &str) -> String {
    s.trim_matches(|c: char| (c as u32) <= 32).to_string()
}

pub fn lower_ascii(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c }).collect()
}

// Unicode-aware lowercase: lower_ascii keeps Cyrillic uppercase, so a search
// for "иванов" did not find "Иванов". "ё" and "е" are treated as one letter.
pub fn lower_text(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c == 'ё' { 'е' } else { c })
        .collect()
}

// Keeps only letters and digits, so "каб. 305", "каб 305" and "каб305" match.
fn search_key(s: &str) -> String {
    lower_text(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

pub fn icontains(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = lower_text(hay);
    let n = lower_text(needle);
    if h.contains(&n) {
        return true;
    }
    let hk = search_key(&h);
    let nk = search_key(&n);
    !nk.is_empty() && hk.contains(&nk)
}

pub fn iequals(a: &str, b: &str) -> bool {
    lower_ascii(a) == lower_ascii(b)
}

pub fn replace_all(s: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        return s.to_string();
    }
    s.replace(from, to)
}

pub fn split_str(s: &str, sep: char, keep_empty: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c == sep {
            if keep_empty || !cur.is_empty() {
                out.push(cur.clone());
            }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if keep_empty || !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn split_lines(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for mut line in s.split('\n') {
        if line.ends_with('\r') {
            line = &line[..line.len() - 1];
        }
        out.push(line.to_string());
    }
    out
}

// ---------- files ----------

pub fn read_file_bytes(p: &Path) -> Option<Vec<u8>> {
    fs::read(p).ok()
}

pub fn write_file_bytes(p: &Path, data: &[u8]) -> bool {
    fs::write(p, data).is_ok()
}

pub fn write_file_bytes_bom(p: &Path, utf8: &str, bom: bool, crlf: bool) -> bool {
    let mut data: Vec<u8> = Vec::new();
    if bom {
        data.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    if crlf {
        let t = replace_all(utf8, "\r\n", "\n");
        data.extend_from_slice(replace_all(&t, "\n", "\r\n").as_bytes());
    } else {
        data.extend_from_slice(utf8.as_bytes());
    }
    write_file_bytes(p, &data)
}

pub fn read_text_file(p: &Path) -> String {
    let raw = match fs::read(p) {
        Ok(r) => r,
        Err(_) => return String::new(),
    };
    if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let w: Vec<u16> = raw[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return w8(&w);
    }
    if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        let w: Vec<u16> = raw[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return w8(&w);
    }
    if raw.len() >= 3 && raw[0] == 0xEF && raw[1] == 0xBB && raw[2] == 0xBF {
        return String::from_utf8_lossy(&raw[3..]).into_owned();
    }
    if raw.len() >= 4 && raw[0] != 0 && raw[1] == 0 && (raw[2] != 0xD || raw[3] != 0) {
        // heuristic for UTF-16LE without BOM; single bytes 0xD,0xA are newline, don't treat as wide chars
        let w: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let ws = w8(&w);
        if !ws.contains('\u{FFFD}') {
            return ws;
        }
    }
    match std::str::from_utf8(&raw) {
        Ok(s) => s.to_string(),
        Err(_) => ansi_to_utf8(&raw),
    }
}

pub fn temp_file(prefix: &str) -> PathBuf {
    use std::sync::atomic::AtomicU32 as AU;
    static SEQ: AU = AU::new(0);
    let dir = std::env::temp_dir();
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let name = format!("{}_{}_{}_{}.tmp", prefix, std::process::id(), now_millis(), n);
    dir.join(name)
}

fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn quote_arg(s: &str) -> String {
    format!("\"{}\"", s)
}

pub fn dir_name_of(p: &Path) -> PathBuf {
    p.parent().map(|x| x.to_path_buf()).unwrap_or_default()
}

// Runs a command line through CreateProcess and captures stdout as UTF-8.
// While the command runs the window messages are pumped, so the window stays alive.
pub fn run_process(cmd_line: &str, show_window: bool, timeout_ms: u32, work_dir: Option<&Path>) -> (String, i32) {
    let tmp = temp_file("pcbase_out");
    let tmp_w = wide_path(&tmp);
    unsafe {
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: TRUE,
        };
        let h_out = CreateFileW(
            tmp_w.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ,
            &sa,
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESTDHANDLES;
        if !show_window {
            si.dwFlags |= STARTF_USESHOWWINDOW;
            si.wShowWindow = SW_HIDE as u16;
        }
        si.hStdOutput = h_out;
        si.hStdError = h_out;
        let h_in = if show_window {
            GetStdHandle(STD_INPUT_HANDLE)
        } else {
            let nul = wz("NUL");
            CreateFileW(
                nul.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                &sa,
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        si.hStdInput = h_in;

        let mut cmd = wz(cmd_line);
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let wd = work_dir.map(wide_path);
        let flags = if show_window { CREATE_NEW_CONSOLE } else { CREATE_NO_WINDOW };
        let ok = CreateProcessW(
            std::ptr::null(),
            cmd.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            TRUE,
            flags,
            std::ptr::null_mut(),
            wd.as_ref().map(|w| w.as_ptr()).unwrap_or(std::ptr::null()),
            &si,
            &mut pi,
        );
        if h_out != INVALID_HANDLE_VALUE {
            CloseHandle(h_out);
        }
        if !show_window && h_in != INVALID_HANDLE_VALUE && !h_in.is_null() {
            CloseHandle(h_in);
        }
        let _ = cmd;
        if ok == 0 {
            let _ = fs::remove_file(&tmp);
            return (String::new(), -1);
        }

        let start = Instant::now();
        let mut wr;
        let mut quit_posted = false;
        loop {
            let used = start.elapsed().as_millis() as u32;
            if used >= timeout_ms {
                wr = WAIT_TIMEOUT;
                break;
            }
            let left = timeout_ms - used;
            wr = MsgWaitForMultipleObjectsEx(
                1,
                &pi.hProcess,
                left.min(100),
                QS_ALLINPUT,
                0,
            );
            if wr == WAIT_OBJECT_0 {
                break;
            }
            if wr == WAIT_TIMEOUT {
                continue;
            }
            if GetCurrentThreadId() != UI_THREAD_ID.load(Ordering::Relaxed) {
                continue;
            }
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    quit_posted = true;
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if quit_posted {
            PostQuitMessage(0);
        }
        if wr != WAIT_OBJECT_0 {
            TerminateProcess(pi.hProcess, 2);
            WaitForSingleObject(pi.hProcess, 3000);
        }
        let mut code: u32 = 0;
        GetExitCodeProcess(pi.hProcess, &mut code);
        CloseHandle(pi.hProcess);
        CloseHandle(pi.hThread);

        let raw = read_file_bytes(&tmp).unwrap_or_default();
        let _ = fs::remove_file(&tmp);
        let text = if std::str::from_utf8(&raw).is_ok() {
            String::from_utf8_lossy(&raw).into_owned()
        } else {
            ansi_to_utf8(&raw)
        };
        (text, code as i32)
    }
}

// ---------- error log (pcbase.log next to exe) ----------

// One line: local time and the text. The file is dropped when it reaches 1 MB,
// so it can stay next to the exe for a long time.
pub fn log_line(text: &str) {
    let path = join_path(&exe_dir(), "pcbase.log");
    if fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = fs::remove_file(&path);
    }
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let stamp = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond);
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(format!("{} {}\r\n", stamp, text).as_bytes());
    }
}

pub fn log_error(what: &str, text: &str) {
    log_line(&format!("ОШИБКА [{}] {}", what, text));
}

// ---------- update check ----------

pub static UPDATE_TAG: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);


// "1.3.2" is newer than "1.3.1".
fn version_parts(s: &str) -> Vec<u32> {
    s.trim_start_matches('v')
        .split('.')
        .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0))
        .collect()
}

pub fn version_newer(remote: &str, current: &str) -> bool {
    let r = version_parts(remote);
    let c = version_parts(current);
    for i in 0..3 {
        let a = r.get(i).copied().unwrap_or(0);
        let b = c.get(i).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    false
}

// Downloads a URL over WinHTTP. Follows redirects and returns the body.
pub fn http_get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let (secure, host, port, path) = split_url(url)?;
    unsafe {
        let agent = wz("pcbase");
        let session = WinHttpOpen(agent.as_ptr(), 0, std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() {
            return Err("WinHttpOpen не удался".to_string());
        }
        WinHttpSetTimeouts(session, 5000, 5000, 10000, 30000);
        let host_w = wz(&host);
        let conn = WinHttpConnect(session, host_w.as_ptr(), port, 0);
        if conn.is_null() {
            WinHttpCloseHandle(session);
            return Err(format!("нет соединения с {}", host));
        }
        let verb = wz("GET");
        let path_w = wz(&path);
        let flags: u32 = if secure { 0x0080_0000 } else { 0 };
        let req = WinHttpOpenRequest(
            conn,
            verb.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        );
        let mut res: Result<Vec<u8>, String> = Err("WinHttpOpenRequest не удался".to_string());
        if !req.is_null() {
            let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
            WinHttpSetOption(req, WINHTTP_OPTION_REDIRECT_POLICY, &policy as *const u32 as *const _, 4);
            let headers = wz("User-Agent: pcbase (Windows)\r\n");
            if WinHttpSendRequest(req, headers.as_ptr(), u32::MAX, std::ptr::null(), 0, 0, 0) == 0
                || WinHttpReceiveResponse(req, std::ptr::null_mut()) == 0
            {
                res = Err("сервер не ответил".to_string());
            } else {
                let mut code: u32 = 0;
                let mut len: u32 = 4;
                WinHttpQueryHeaders(
                    req,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    std::ptr::null(),
                    &mut code as *mut u32 as *mut _,
                    &mut len,
                    std::ptr::null_mut(),
                );
                if code != 200 {
                    res = Err(format!("ответ HTTP {}", code));
                } else {
                    let mut body: Vec<u8> = Vec::new();
                    loop {
                        let mut avail: u32 = 0;
                        if WinHttpQueryDataAvailable(req, &mut avail) == 0 || avail == 0 {
                            break;
                        }
                        let want = (avail as usize).min(max_bytes.saturating_sub(body.len()));
                        if want == 0 {
                            break;
                        }
                        let mut buf = vec![0u8; want];
                        let mut got: u32 = 0;
                        if WinHttpReadData(req, buf.as_mut_ptr() as *mut _, want as u32, &mut got) == 0 || got == 0 {
                            break;
                        }
                        body.extend_from_slice(&buf[..got as usize]);
                    }
                    res = if body.is_empty() { Err("пустой ответ".to_string()) } else { Ok(body) };
                }
            }
            WinHttpCloseHandle(req);
        }
        WinHttpCloseHandle(conn);
        WinHttpCloseHandle(session);
        res
    }
}

fn split_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("неверная ссылка {}", url));
    };
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host.is_empty() {
        return Err(format!("неверная ссылка {}", url));
    }
    Ok((secure, host.to_string(), if secure { 443 } else { 80 }, path.to_string()))
}

// Reads the tag name of the latest GitHub release. Runs on a worker thread.
pub fn latest_release_tag() -> Option<String> {
    unsafe {
        let agent = wz("pcbase");
        let session = WinHttpOpen(agent.as_ptr(), 0, std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() {
            return None;
        }
        WinHttpSetTimeouts(session, 3000, 3000, 3000, 5000);
        let host = wz("api.github.com");
        let mut tag = None;
        let conn = WinHttpConnect(session, host.as_ptr(), 443, 0);
        if !conn.is_null() {
            let path = wz("/repos/evgen116rus/pcbase-on-rust/releases/latest");
            let verb = wz("GET");
            let req = WinHttpOpenRequest(conn, verb.as_ptr(), path.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0x0080_0000);
            if !req.is_null() {
                let headers = wz("User-Agent: pcbase\r\nAccept: application/vnd.github+json\r\n");
                if WinHttpSendRequest(req, headers.as_ptr(), u32::MAX, std::ptr::null(), 0, 0, 0) != 0
                    && WinHttpReceiveResponse(req, std::ptr::null_mut()) != 0
                {
                    let mut body: Vec<u8> = Vec::new();
                    loop {
                        let mut avail: u32 = 0;
                        if WinHttpQueryDataAvailable(req, &mut avail) == 0 || avail == 0 {
                            break;
                        }
                        let mut buf = vec![0u8; avail as usize];
                        let mut got: u32 = 0;
                        if WinHttpReadData(req, buf.as_mut_ptr() as *mut _, avail, &mut got) == 0 || got == 0 {
                            break;
                        }
                        body.extend_from_slice(&buf[..got as usize]);
                        if body.len() > 65536 {
                            break;
                        }
                    }
                    let text = String::from_utf8_lossy(&body).into_owned();
                    if let Some(p) = text.find("\"tag_name\":") {
                        let rest = &text[p + 11..];
                        if let Some(a) = rest.find('"') {
                            if let Some(b) = rest[a + 1..].find('"') {
                                let name = rest[a + 1..a + 1 + b].trim().to_string();
                                if !name.is_empty() {
                                    tag = Some(name);
                                }
                            }
                        }
                    }
                }
                WinHttpCloseHandle(req);
            }
            WinHttpCloseHandle(conn);
        }
        WinHttpCloseHandle(session);
        tag
    }
}

// ---------- saved filter sets ----------

#[derive(Clone, Default)]
pub struct FilterSet {
    pub name: String,
    pub search: String,
    pub cols: [i32; 3],
    // Values are joined with ';', fields in the ini are joined with '|'.
    pub vals: [String; 3],
}

fn encode_filter_set(s: &FilterSet) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}",
        s.name, s.search, s.cols[0], s.vals[0], s.cols[1], s.vals[1], s.cols[2], s.vals[2]
    )
    .replace(['\r', '\n'], " ")
}

fn decode_filter_set(v: &str) -> Option<FilterSet> {
    let p: Vec<&str> = v.split('|').collect();
    if p.len() < 8 {
        return None;
    }
    let num = |x: &str| x.trim().parse::<i32>().unwrap_or(-1);
    Some(FilterSet {
        name: p[0].to_string(),
        search: p[1].to_string(),
        cols: [num(p[2]), num(p[4]), num(p[6])],
        vals: [p[3].to_string(), p[5].to_string(), p[7].to_string()],
    })
}

// ---------- app settings (pcbase.ini next to exe) ----------

#[derive(Clone)]
pub struct Settings {
    pub report_dir: String,
    pub script_path: String,
    pub ad_script: String,
    pub tc_path: String,
    pub theme: i32,
    pub show_console: bool,
    pub auto_check: bool,
    pub startup_check: bool,
    pub win_rect: (i32, i32, i32, i32),
    pub has_rect: bool,
    pub cols: Vec<i32>,
    pub sets: Vec<FilterSet>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            report_dir: String::new(),
            script_path: String::new(),
            ad_script: String::new(),
            tc_path: String::new(),
            theme: 0,
            show_console: false,
            auto_check: true,
            startup_check: true,
            win_rect: (0, 0, 0, 0),
            has_rect: false,
            cols: Vec::new(),
            sets: Vec::new(),
        }
    }
}

impl Settings {
    pub fn ini_path(&self) -> PathBuf {
        join_path(&exe_dir(), "pcbase.ini")
    }

    pub fn load(&mut self) {
        let path = self.ini_path();
        let text = read_text_file(&path);
        let mut map: Vec<(String, String)> = Vec::new();
        for line in split_lines(&text) {
            let l = trim(&line);
            if l.is_empty() || l.starts_with('[') || l.starts_with(';') {
                continue;
            }
            if let Some(eq) = l.find('=') {
                map.push((trim(&l[..eq]), trim(&l[eq + 1..])));
            }
        }
        let get = |k: &str, def: &str| -> String {
            map.iter().rev().find(|(kk, _)| kk.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()).unwrap_or_else(|| def.to_string())
        };
        self.report_dir = get("reportDir", "");
        self.script_path = get("scriptPath", "");
        self.ad_script = get("adScript", "");
        self.tc_path = get("tcPath", "");
        self.theme = get("theme", "0").trim().parse().unwrap_or(0);
        self.show_console = get("console", "0").trim().parse::<i32>().unwrap_or(0) != 0;
        self.auto_check = get("auto", "1").trim().parse::<i32>().unwrap_or(1) != 0;
        self.startup_check = get("startupCheck", "1").trim().parse::<i32>().unwrap_or(1) != 0;
        self.has_rect = get("maximized", "0").trim().parse::<i32>().unwrap_or(0) != 0;
        self.win_rect.0 = get("x", "0").trim().parse().unwrap_or(0);
        self.win_rect.1 = get("y", "0").trim().parse().unwrap_or(0);
        self.win_rect.2 = get("w", "0").trim().parse().unwrap_or(0);
        self.win_rect.3 = get("h", "0").trim().parse().unwrap_or(0);
        if self.win_rect.2 <= 0 || self.win_rect.3 <= 0 {
            self.has_rect = false;
        }
        self.cols.clear();
        for s in split_str(&get("cols", ","), ',', false) {
            self.cols.push(s.trim().parse().unwrap_or(0));
        }
        self.sets.clear();
        let count: usize = get("sets", "0").trim().parse().unwrap_or(0);
        for i in 0..count {
            if let Some(s) = decode_filter_set(&get(&format!("set{}", i), "")) {
                self.sets.push(s);
            }
        }
    }

    pub fn save(&self) {
        let path = self.ini_path();
        let old = read_text_file(&path);
        let mut pairs: Vec<(String, String)> = vec![
            ("reportDir".into(), self.report_dir.clone()),
            ("scriptPath".into(), self.script_path.clone()),
            ("adScript".into(), self.ad_script.clone()),
            ("tcPath".into(), self.tc_path.clone()),
            ("theme".into(), self.theme.to_string()),
            ("console".into(), if self.show_console { "1" } else { "0" }.into()),
            ("auto".into(), if self.auto_check { "1" } else { "0" }.into()),
            ("startupCheck".into(), if self.startup_check { "1" } else { "0" }.into()),
            ("maximized".into(), if self.has_rect { "1" } else { "0" }.into()),
        ];
        if self.has_rect {
            pairs.push(("x".into(), self.win_rect.0.to_string()));
            pairs.push(("y".into(), self.win_rect.1.to_string()));
            pairs.push(("w".into(), self.win_rect.2.to_string()));
            pairs.push(("h".into(), self.win_rect.3.to_string()));
        }
        let cols: Vec<String> = self.cols.iter().map(|c| c.to_string()).collect();
        pairs.push(("cols".into(), cols.join(",")));
        pairs.push(("sets".into(), self.sets.len().to_string()));
        for (i, s) in self.sets.iter().enumerate() {
            pairs.push((format!("set{}", i), encode_filter_set(s)));
        }

        let mut seen: Vec<String> = Vec::new();
        let mut out = String::from("[main]\r\n");
        for line in split_lines(&old) {
            let l = trim(&line);
            if l.is_empty() || l.starts_with('[') || l.starts_with(';') {
                continue;
            }
            if let Some(eq) = l.find('=') {
                let key = trim(&l[..eq]);
                if let Some((_, v)) = pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(&key)) {
                    out.push_str(&format!("{}={}\r\n", key, v));
                    seen.push(lower_ascii(&key));
                } else {
                    out.push_str(&line);
                    out.push_str("\r\n");
                }
            }
        }
        for (k, v) in &pairs {
            if !seen.iter().any(|s| s == &lower_ascii(k)) {
                out.push_str(&format!("{}={}\r\n", k, v));
            }
        }
        let _ = write_file_bytes(&path, out.as_bytes());
    }
}

#[allow(dead_code)]
pub fn os_str(p: &Path) -> &OsStr {
    p.as_os_str()
}