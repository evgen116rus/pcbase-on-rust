// Ping, remote uptime and Active Directory lookup.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;

use crate::common::*;
use crate::db::Row;

pub fn ping_host(host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    let cmd = format!("ping.exe -n 1 -w 1000 {}", host);
    let (_, code) = run_process(&cmd, false, 8000, None);
    code == 0
}

pub fn format_uptime(ps_output: &str) -> String {
    let mut s = trim(ps_output);
    if s.is_empty() {
        return String::new();
    }
    let mut days: i64 = 0;
    let dot = s.find('.');
    let colon = s.find(':');
    if let (Some(dot), Some(colon)) = (dot, colon) {
        if dot < colon {
            days = s[..dot].parse().unwrap_or(0);
            s = s[dot + 1..].to_string();
        }
    }
    let mut s = s;
    if let Some(f) = s.find('.') {
        s = s[..f].to_string();
    }
    let parts = split_str(&s, ':', true);
    if parts.len() < 3 {
        return String::new();
    }
    let hours: i64 = parts[0].trim().parse().unwrap_or(0);
    let mins: i64 = parts[1].trim().parse().unwrap_or(0);
    let secs: i64 = parts[2].trim().parse().unwrap_or(0);
    format!("{} дн. {:02}:{:02}:{:02}", days, hours, mins, secs)
}

pub fn uptime_of_host(host: &str) -> String {
    if host.is_empty() {
        return String::new();
    }
    let cmd = format!(
        "powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command \"\
         [Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); \
         $ErrorActionPreference='Stop'; $remotePC='{}'; \
         $os=Get-WmiObject Win32_OperatingSystem -ComputerName $remotePC; \
         ((Get-Date)-$os.ConvertToDateTime($os.LastBootupTime)).ToString()\"",
        host
    );
    let (out, code) = run_process(&cmd, false, 45000, None);
    if code != 0 {
        return String::new();
    }
    format_uptime(&out)
}

fn parse_key_value_blocks(text: &str) -> BTreeMap<String, String> {
    let mut first: BTreeMap<String, String> = BTreeMap::new();
    let mut cur: BTreeMap<String, String> = BTreeMap::new();
    for line in split_lines(text) {
        let l = line.trim_end_matches('\r').to_string();
        let t = trim(&l);
        if t == "---COMP_END---" || t == "---USER_END---" {
            if !cur.is_empty() && first.is_empty() {
                first = cur.clone();
            }
            cur.clear();
            continue;
        }
        if let Some(eq) = l.find('=') {
            if eq == 0 {
                continue;
            }
            let key = trim(&l[..eq]);
            let val = trim(&l[eq + 1..]);
            if val == "---USER_END---" || val == "---COMP_END---" {
                continue;
            }
            if !key.is_empty() {
                cur.insert(key, val);
            }
        }
    }
    if first.is_empty() {
        first = cur;
    }
    first
}

fn map_get(m: &BTreeMap<String, String>, key: &str) -> String {
    m.get(key).cloned().unwrap_or_default()
}

pub fn normalize_os_name(ad_os: &str) -> String {
    let s = trim(ad_os);
    if s.starts_with("Microsoft ") {
        s[10..].to_string()
    } else {
        s
    }
}

pub fn build_os_version(ad_os: &str, ad_ver: &str) -> String {
    let parts = split_str(ad_ver, '.', true);
    let b: i64 = if parts.len() >= 3 { parts[2].parse().unwrap_or(0) } else { 0 };
    if b <= 0 {
        return trim(ad_ver);
    }
    let name = normalize_os_name(ad_os);
    let fam = if name.contains("Windows 11") {
        "Windows 11"
    } else if name.contains("Windows 10") {
        "Windows 10"
    } else if name.contains("Server") {
        &name
    } else {
        ""
    };
    let rel = if b >= 26200 {
        "25H2"
    } else if b >= 26100 {
        "24H2"
    } else if b >= 22631 {
        "23H2"
    } else if b >= 22621 {
        "22H2"
    } else if b >= 22000 {
        "21H2"
    } else if b >= 19045 {
        "22H2"
    } else if b >= 19044 {
        "21H2"
    } else {
        ""
    };
    let tail = if parts.len() >= 4 {
        format!("{}.{}", parts[2], parts[3])
    } else if parts.len() == 3 {
        parts[2].clone()
    } else {
        String::new()
    };
    if fam.is_empty() {
        format!("{}{}", if rel.is_empty() { String::new() } else { format!("{} ", rel) }, tail)
    } else {
        format!(
            "{}{}{}",
            fam,
            if rel.is_empty() { String::new() } else { format!(" {}", rel) },
            if tail.is_empty() { String::new() } else { format!(" {}", tail) }
        )
    }
}

pub struct AdInfo {
    pub ok: bool,
    pub user_disabled: bool,
    pub name_mismatch: bool,
    pub ad_host: String,
    pub login: String,
    pub fio: String,
    pub dept: String,
    pub pos: String,
    pub loc: String,
    pub phone: String,
    pub os: String,
    pub osbuild: String,
    pub raw: String,
    pub error: String,
}

impl AdInfo {
    fn new() -> Self {
        AdInfo {
            ok: false,
            user_disabled: false,
            name_mismatch: false,
            ad_host: String::new(),
            login: String::new(),
            fio: String::new(),
            dept: String::new(),
            pos: String::new(),
            loc: String::new(),
            phone: String::new(),
            os: String::new(),
            osbuild: String::new(),
            raw: String::new(),
            error: String::new(),
        }
    }
}

pub fn ad_lookup(script: &Path, host: &str) -> AdInfo {
    let mut out = AdInfo::new();
    if script.as_os_str().is_empty() || !file_exists(script) {
        out.error = "Не найден ad_lookup.ps1".into();
        return out;
    }
    let base = format!(
        "powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File {} -AsKeyValue -Mode ",
        quote_arg(&script.to_string_lossy())
    );
    let (comp_out, code) = run_process(
        &(base.clone() + "Computer -Query " + &quote_arg(&format!("\\\\{}", host))),
        false,
        60000,
        None,
    );
    out.raw = comp_out.clone();
    if code != 0 {
        out.error = if trim(&comp_out).is_empty() { "AD недоступен".into() } else { trim(&comp_out) };
        return out;
    }
    let comp = parse_key_value_blocks(&comp_out);
    if comp.is_empty() {
        out.error = "Компьютер не найден в AD".into();
        return out;
    }
    out.ad_host = map_get(&comp, "Имя ПК");
    out.login = map_get(&comp, "Имя пользователя");
    out.os = normalize_os_name(&map_get(&comp, "ОС"));
    out.osbuild = build_os_version(&out.os, &map_get(&comp, "Версия ОС"));
    if !out.ad_host.is_empty() && !iequals(&out.ad_host, host) {
        out.name_mismatch = true;
    }
    if out.login.is_empty() {
        out.error = "У компьютера в AD не указан пользователь".into();
        return out;
    }
    let (user_out, ucode) = run_process(
        &(base + "User -Query " + &quote_arg(&out.login)),
        false,
        60000,
        None,
    );
    if ucode != 0 {
        out.error = format!("Пользователь {} не найден", out.login);
        return out;
    }
    let user = parse_key_value_blocks(&user_out);
    if user.is_empty() {
        out.error = format!("Пользователь {} не найден", out.login);
        return out;
    }
    let uac = map_get(&user, "Статус УЗ (UAC)");
    let uac_val: i64 = uac.trim().parse().unwrap_or(0);
    let lock = map_get(&user, "Блок УЗ");
    out.user_disabled = (uac_val & 2) != 0
        || iequals(&lock, "true")
        || iequals(&map_get(&user, "Статус УЗ"), "Отключен");
    out.fio = map_get(&user, "ФИО");
    out.pos = map_get(&user, "Должность");
    out.loc = map_get(&user, "Расположение");
    out.phone = map_get(&user, "Телефон");
    let dept = map_get(&user, "Отдел");
    let dept_code = map_get(&user, "Код подр.");
    out.dept = if !dept_code.is_empty() && !dept.is_empty() && !dept.contains(&dept_code) {
        format!("{}, {}", dept, dept_code)
    } else if !dept_code.is_empty() {
        dept_code
    } else {
        dept
    };
    if out.user_disabled {
        out.fio.clear();
    }
    out.ok = true;
    out
}

pub fn load_exceptions(path: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let text = read_text_file(path);
    if text.is_empty() {
        return out;
    }
    for line in split_lines(&text) {
        let l = trim(&line);
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let sep = l.find(';').or_else(|| l.find('=')).or_else(|| l.find('\t'));
        match sep {
            None => out.push((l, String::new())),
            Some(s) => out.push((trim(&l[..s]), trim(&l[s + 1..]))),
        }
    }
    out
}

#[allow(dead_code)]
fn _row(_r: &Row) {}
