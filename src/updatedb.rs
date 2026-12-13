// Reference database updates: download data from the internet and rebuild
// monitors.sqlite3, sockets.sqlite3 and hddssd.sqlite3.
#![allow(dead_code)]

use std::collections::BTreeMap;

use rusqlite::{params, Connection};

use crate::common::*;
use crate::db::normalize_model;

// Monitor models with screen diagonal and year (EDID repository).
const MON_DIGITAL_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/linuxhw/EDID/master/DigitalDisplay.md",
    "https://cdn.jsdelivr.net/gh/linuxhw/EDID@master/DigitalDisplay.md",
];
const MON_ANALOG_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/linuxhw/EDID/master/AnalogDisplay.md",
    "https://cdn.jsdelivr.net/gh/linuxhw/EDID@master/AnalogDisplay.md",
];
// CPU name -> socket, first release year (PassMark based open dataset).
const SOCK_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/felixsteinke/cpu-spec-dataset/main/dataset/benchmark-cpus.csv",
    "https://cdn.jsdelivr.net/gh/felixsteinke/cpu-spec-dataset@main/dataset/benchmark-cpus.csv",
];
// Drive models by type and interface (linuxhw/SMART test reports).
const SMART_HDD_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/linuxhw/SMART/master/All_HDD.md",
    "https://cdn.jsdelivr.net/gh/linuxhw/SMART@master/All_HDD.md",
];
const SMART_SSD_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/linuxhw/SMART/master/All_SSD.md",
    "https://cdn.jsdelivr.net/gh/linuxhw/SMART@master/All_SSD.md",
];
const SMART_NVME_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/linuxhw/SMART/master/All_NVMe.md",
    "https://cdn.jsdelivr.net/gh/linuxhw/SMART@master/All_NVMe.md",
];
// Drive model families (smartmontools drive database).
const DRIVEDB_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/smartmontools/smartmontools/main/drivedb/drivedb.h",
    "https://cdn.jsdelivr.net/gh/smartmontools/smartmontools@main/drivedb/drivedb.h",
];

const DRIVEDB_SOURCE: &str = "smartmontools drivedb.h";
const SMARTDD_SOURCE: &str = "smarthdd.com/database";
const SMARTDD_INDEX: &str = "https://smarthdd.com/database/";
// Vendor pages are sorted by prevalence, so the first pages cover most drives.
const SMARTDD_MAX_VENDORS: usize = 90;

// Result of a reference database download, passed from the worker to the window.
pub static REF_RESULT: std::sync::Mutex<Option<(i32, Result<Vec<Download>, String>)>> =
    std::sync::Mutex::new(None);

pub struct Download {
    pub name: String,
    pub url: String,
    pub text: String,
}

pub fn title_of(which: i32) -> &'static str {
    match which {
        0 => "Обновить сокеты",
        1 => "Обновить мониторы",
        _ => "Обновить базу HDD/SSD",
    }
}

fn files_of(which: i32) -> Vec<(&'static str, &'static [&'static str])> {
    match which {
        0 => vec![("PassMark CPU database", &SOCK_URLS[..])],
        1 => vec![
            ("linuxhw/EDID: Digital", &MON_DIGITAL_URLS[..]),
            ("linuxhw/EDID: Analog", &MON_ANALOG_URLS[..]),
        ],
        _ => vec![
            ("linuxhw/SMART: HDD", &SMART_HDD_URLS[..]),
            ("linuxhw/SMART: SSD", &SMART_SSD_URLS[..]),
            ("linuxhw/SMART: NVMe", &SMART_NVME_URLS[..]),
            (DRIVEDB_SOURCE, &DRIVEDB_URLS[..]),
        ],
    }
}

/// Downloads all source files of one reference database. Runs on a worker thread.
/// A source that fails is skipped, the other sources are still used.
pub fn download_reference(which: i32) -> Result<Vec<Download>, String> {
    let title = title_of(which);
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for (name, urls) in files_of(which) {
        let mut got = false;
        for url in urls {
            match http_get(url, 64 * 1024 * 1024) {
                Ok(bytes) => {
                    if bytes.len() < 1000 {
                        errors.push(format!("{}: пустой ответ", url));
                        continue;
                    }
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    log_line(&format!("{}: {} — {} байт с {}", title, name, bytes.len(), url));
                    out.push(Download { name: name.to_string(), url: url.to_string(), text });
                    got = true;
                    break;
                }
                Err(e) => {
                    log_line(&format!("{}: {}: {}", title, url, e));
                    errors.push(format!("{}: {}", url, e));
                }
            }
        }
        if !got {
            log_line(&format!("{}: источник {} недоступен", title, name));
        }
    }
    if which == 2 {
        match download_smarthdd() {
            Ok(d) => out.push(d),
            Err(e) => {
                log_line(&format!("{}: {}: {}", title, SMARTDD_SOURCE, e));
                errors.push(e);
            }
        }
    }
    if out.is_empty() {
        return Err(format!(
            "не удалось скачать данные из интернета.\n{}",
            errors.first().cloned().unwrap_or_default()
        ));
    }
    Ok(out)
}

/// Parses the downloaded texts and writes the rows to the database.
/// Returns (rows in database, rows changed).
pub fn apply_reference(which: i32, data: &[Download]) -> Result<(i64, i64), String> {
    let file = match which {
        0 => "sockets.sqlite3",
        1 => "monitors.sqlite3",
        _ => "hddssd.sqlite3",
    };
    let path = join_path(&exe_dir(), file);
    let db = Connection::open(&path).map_err(|e| format!("Не удалось открыть {}: {}", file, e))?;
    let _ = db.busy_timeout(std::time::Duration::from_millis(3000));
    let stamp = now_stamp();
    match which {
        0 => apply_sockets(&db, data, &stamp),
        1 => apply_monitors(&db, data, &stamp),
        _ => apply_drives(&db, data, &stamp),
    }
}

/// SMARTHDD database: the index lists the vendors, each vendor page lists its
/// drive models. Only the most common vendors are read to keep the update quick.
fn download_smarthdd() -> Result<Download, String> {
    let idx = http_get(SMARTDD_INDEX, 4 * 1024 * 1024)
        .map_err(|e| format!("{}: {}", SMARTDD_INDEX, e))?;
    let idx = String::from_utf8_lossy(&idx).into_owned();
    let mut vendors: Vec<String> = Vec::new();
    for part in idx.split("href=\"/database/").skip(1) {
        let end = match part.find('"') {
            Some(e) => e,
            None => continue,
        };
        let href = &part[..end];
        let name = match href.strip_suffix(".htm") {
            Some(n) => n,
            None => continue,
        };
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            if !vendors.iter().any(|v| v == name) {
                vendors.push(name.to_string());
            }
        }
    }
    if vendors.is_empty() {
        return Err("на главной странице не найдены марки дисков".to_string());
    }
    vendors.truncate(SMARTDD_MAX_VENDORS);

    let mut text = String::new();
    let mut pages = 0;
    for name in &vendors {
        let url = format!("{}{}.htm", SMARTDD_INDEX, name);
        let body = match http_get(&url, 8 * 1024 * 1024) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                log_line(&format!("{}: {}: {}", SMARTDD_SOURCE, url, e));
                continue;
            }
        };
        let vendor = name.replace('-', " ");
        let mut count = 0;
        for part in body.split("<tr><td><a href=\"/database/").skip(1) {
            let open = match part.find('>') {
                Some(p) => p + 1,
                None => continue,
            };
            let close = match part[open..].find("</a>") {
                Some(p) => open + p,
                None => continue,
            };
            let model = clean_html(&part[open..close]);
            if model.is_empty() {
                continue;
            }
            text.push_str(&vendor);
            text.push('\t');
            text.push_str(&model);
            text.push('\n');
            count += 1;
        }
        pages += 1;
        log_line(&format!("{}: {} — {} моделей", SMARTDD_SOURCE, name, count));
    }
    if text.is_empty() {
        return Err("не удалось прочитать модели дисков".to_string());
    }
    log_line(&format!("{}: прочитано страниц: {}", SMARTDD_SOURCE, pages));
    Ok(Download { name: SMARTDD_SOURCE.to_string(), url: SMARTDD_INDEX.to_string(), text })
}

fn clean_html(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&shy;", "")
        .trim()
        .to_string()
}

/// Type and interface from rows already read from SMART and drivedb.
fn drive_hint(
    fresh: &BTreeMap<(String, String, String), (String, String, String)>,
    model: &str,
) -> Option<(String, String)> {
    let n = normalize_model(model);
    let mut best: Option<(usize, (String, String))> = None;
    for ((key, _, source), (_, kind, iface)) in fresh {
        if source == SMARTDD_SOURCE || kind.is_empty() || key.len() < 5 {
            continue;
        }
        if n.contains(key) && best.as_ref().map(|b| key.len() > b.0).unwrap_or(true) {
            best = Some((key.len(), (kind.clone(), iface.clone())));
        }
    }
    best.map(|b| b.1)
}

/// Type and interface of a SMARTHDD model. The site has no type field, so
/// obvious names and known makers are used. Unknown rows are skipped.
fn smarthdd_kind(vendor: &str, model: &str) -> (&'static str, &'static str) {
    let m = model.to_ascii_lowercase();
    let v = vendor.to_ascii_lowercase();
    let iface = if m.contains("nvme") || m.contains("m.2") || m.contains("pcie") {
        "NVMe"
    } else {
        ""
    };
    if m.contains("ssd") || m.contains("nvme") || m.contains("m.2") {
        return ("SSD", iface);
    }
    const SSD_MAKERS: [&str; 16] = [
        "crucial", "adata", "xpg", "intel", "sk hynix", "corsair", "pny", "transcend", "plextor",
        "ocz", "sandisk", "micron", "patriot", "teamgroup", "kingston", "kingston technology",
    ];
    if SSD_MAKERS.contains(&v.as_str()) {
        return ("SSD", "");
    }
    if v.contains("samsung") || v.contains("toshiba") {
        let own = m.trim_start_matches(&v).trim();
        for p in ["mz", "thn", "kxg", "ssd"] {
            if own.starts_with(p) || m.starts_with(p) {
                return ("SSD", iface);
            }
        }
        return ("HDD", "");
    }
    const HDD_MAKERS: [&str; 12] = [
        "seagate", "western digital", "wdc", "hitachi", "hgst", "maxtor", "quantum", "fujitsu", "ibm",
        "excelstor", "mdt", "samsung",
    ];
    if HDD_MAKERS.contains(&v.as_str()) {
        return ("HDD", "");
    }
    ("", "")
}

// ---------- common helpers ----------

fn now_stamp() -> String {
    let mut tm: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe {
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut tm);
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tm.wYear, tm.wMonth, tm.wDay, tm.wHour, tm.wMinute, tm.wSecond
    )
}

fn ensure_table(db: &Connection, create: &str, table: &str, cols: &[(&str, &str)]) {
    let _ = db.execute_batch(create);
    for (name, kind) in cols {
        let sql = format!("ALTER TABLE {} ADD COLUMN {} {}", table, name, kind);
        let _ = db.execute_batch(&sql);
    }
}

fn table_count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT COUNT(*) FROM {}", table), [], |r| r.get(0))
        .unwrap_or(0)
}

/// Rows of a markdown table: cells without the outer pipes.
fn md_rows(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('|') || line.contains("---") {
            continue;
        }
        let cells: Vec<String> = line
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().replace("<br>", " ").replace("&amp;", "&"))
            .collect();
        if cells.len() >= 3 {
            out.push(cells);
        }
    }
    out
}

fn year_of(s: &str) -> i64 {
    for w in s.split(|c: char| !c.is_ascii_digit()) {
        if w.len() == 4 {
            if let Ok(y) = w.parse::<i64>() {
                if (1970..=2100).contains(&y) {
                    return y;
                }
            }
        }
    }
    0
}

// ---------- sockets ----------

fn apply_sockets(db: &Connection, data: &[Download], _stamp: &str) -> Result<(i64, i64), String> {
    const CREATE: &str = "CREATE TABLE IF NOT EXISTS cpu_sockets (cpu_norm TEXT PRIMARY KEY, cpu_model TEXT NOT NULL DEFAULT '', socket TEXT NOT NULL DEFAULT '', year INTEGER NOT NULL DEFAULT 2000, source TEXT NOT NULL DEFAULT 'builtin')";
    ensure_table(
        db,
        CREATE,
        "cpu_sockets",
        &[
            ("cpu_model", "TEXT NOT NULL DEFAULT ''"),
            ("socket", "TEXT NOT NULL DEFAULT ''"),
            ("year", "INTEGER NOT NULL DEFAULT 2000"),
            ("source", "TEXT NOT NULL DEFAULT 'builtin'"),
        ],
    );

    // cpu_norm -> (cpu_model, socket, year, source)
    let mut fresh: BTreeMap<String, (String, String, i64, String)> = BTreeMap::new();
    for d in data {
        for row in csv_rows(&d.text).iter().skip(1) {
            if row.len() < 8 {
                continue;
            }
            let mut name = row[0].trim().to_string();
            let socket = clean_socket(row[1].trim());
            let year = year_of(&row[7]);
            if name.is_empty() || socket.is_empty() || name.starts_with('[') {
                continue;
            }
            if year != 0 && year < 2000 {
                continue;
            }
            // "Intel Core i7-2600K @ 3.40GHz" -> "Intel Core i7-2600K"
            if let Some(p) = name.find(" @ ") {
                name.truncate(p);
            }
            let name = name.trim().to_string();
            let norm = normalize_model(&name);
            if norm.len() < 4 {
                continue;
            }
            fresh.insert(norm, (name, socket, year, d.name.clone()));
        }
    }
    if fresh.is_empty() {
        return Err("в загруженных данных нет процессоров с сокетами".to_string());
    }

    let mut have: BTreeMap<String, (String, String, i64)> = BTreeMap::new();
    if let Ok(mut st) = db.prepare("SELECT cpu_norm,cpu_model,socket,year FROM cpu_sockets") {
        if let Ok(mut q) = st.query([]) {
            while let Ok(Some(r)) = q.next() {
                have.insert(
                    r.get(0).unwrap_or_default(),
                    (r.get(1).unwrap_or_default(), r.get(2).unwrap_or_default(), r.get::<_, i64>(3).unwrap_or(0)),
                );
            }
        }
    }

    let _ = db.execute_batch("BEGIN");
    let mut changed = 0i64;
    {
        let mut upd = db
            .prepare("UPDATE cpu_sockets SET cpu_model=?,socket=?,year=?,source=? WHERE cpu_norm=?")
            .map_err(|e| e.to_string())?;
        let mut ins = db
            .prepare("INSERT OR IGNORE INTO cpu_sockets (cpu_norm,cpu_model,socket,year,source) VALUES (?,?,?,?,?)")
            .map_err(|e| e.to_string())?;
        for (norm, (name, socket, year, source)) in &fresh {
            match have.get(norm) {
                Some((n, s, y)) if n == name && s == socket && (year == &0 || y == year) => {}
                Some(_) => {
                    upd.execute(params![name, socket, year, source, norm]).map_err(|e| e.to_string())?;
                    changed += 1;
                }
                None => {
                    ins.execute(params![norm, name, socket, year, source]).map_err(|e| e.to_string())?;
                    changed += 1;
                }
            }
        }
    }
    let _ = db.execute_batch("COMMIT");
    let _ = db.execute_batch("ANALYZE");
    Ok((table_count(db, "cpu_sockets"), changed))
}

fn clean_socket(s: &str) -> String {
    let mut s = s.to_string();
    if let Some(p) = s.find(" (") {
        s.truncate(p);
    }
    let s = s.trim().to_string();
    if s.is_empty() || s.eq_ignore_ascii_case("unknown") || s.eq_ignore_ascii_case("n/a") {
        return String::new();
    }
    if let Some(rest) = s.strip_prefix("Intel Socket ") {
        return format!("LGA {}", rest.trim());
    }
    if let Some(rest) = s.strip_prefix("AMD Socket ") {
        return rest.trim().to_string();
    }
    s
}

// ---------- monitors ----------

fn apply_monitors(db: &Connection, data: &[Download], _stamp: &str) -> Result<(i64, i64), String> {
    const CREATE: &str = "CREATE TABLE IF NOT EXISTS monitor_models (code_norm TEXT PRIMARY KEY, code TEXT NOT NULL DEFAULT '', name TEXT NOT NULL DEFAULT '', diag TEXT NOT NULL DEFAULT '', year INTEGER NOT NULL DEFAULT 2009, source TEXT NOT NULL DEFAULT 'builtin')";
    ensure_table(
        db,
        CREATE,
        "monitor_models",
        &[
            ("code", "TEXT NOT NULL DEFAULT ''"),
            ("name", "TEXT NOT NULL DEFAULT ''"),
            ("diag", "TEXT NOT NULL DEFAULT ''"),
            ("year", "INTEGER NOT NULL DEFAULT 2009"),
            ("source", "TEXT NOT NULL DEFAULT 'builtin'"),
        ],
    );

    let generic = [
        "lcd", "hdmi", "tv", "monitor", "display", "ftv", "dvi", "vga", "panel", "lcd tv",
        "fhd lcd", "digital", "analog",
    ];
    // code_norm -> (code, name, diag, year, source)
    let mut fresh: BTreeMap<String, (String, String, String, i64, String)> = BTreeMap::new();
    for d in data {
        for cells in md_rows(&d.text) {
            if cells.len() < 7 || cells[0].eq_ignore_ascii_case("MFG") || cells[0].is_empty() {
                continue;
            }
            let mfg = &cells[0];
            let model = &cells[1];
            let name = &cells[2];
            let diag = match cells[4].parse::<f64>() {
                Ok(v) if v >= 5.0 && v <= 120.0 => format!("{:.1}", v),
                _ => continue,
            };
            let year = year_of(&cells[5]);
            // The user wants monitors since 2009; rows without a year are
            // usually too old to prove the date.
            if year < 2009 {
                continue;
            }
            let full = if name.is_empty() { mfg.clone() } else { format!("{} {}", mfg, name) };
            let mut add = |code: &str| {
                let norm = normalize_model(code);
                if norm.len() >= 4 {
                    fresh.insert(norm, (code.to_string(), full.clone(), diag.clone(), year, d.name.clone()));
                }
            };
            add(model);
            if !name.is_empty() {
                let low = name.to_ascii_lowercase();
                if !generic.contains(&low.as_str()) && name.chars().any(|c| c.is_ascii_digit()) {
                    add(name);
                }
            }
            let low_full = full.to_ascii_lowercase();
            if !name.is_empty() && !generic.contains(&low_full.as_str()) {
                add(&full);
            }
        }
    }
    if fresh.is_empty() {
        return Err("в загруженных данных нет моделей мониторов с 2009 года".to_string());
    }

    let mut have: BTreeMap<String, (String, String, i64)> = BTreeMap::new();
    if let Ok(mut st) = db.prepare("SELECT code_norm,name,diag,year FROM monitor_models") {
        if let Ok(mut q) = st.query([]) {
            while let Ok(Some(r)) = q.next() {
                have.insert(
                    r.get(0).unwrap_or_default(),
                    (r.get(1).unwrap_or_default(), r.get(2).unwrap_or_default(), r.get::<_, i64>(3).unwrap_or(0)),
                );
            }
        }
    }

    let _ = db.execute_batch("BEGIN");
    let mut changed = 0i64;
    {
        let mut upd = db
            .prepare("UPDATE monitor_models SET code=?,name=?,diag=?,year=?,source=? WHERE code_norm=?")
            .map_err(|e| e.to_string())?;
        let mut ins = db
            .prepare("INSERT OR IGNORE INTO monitor_models (code_norm,code,name,diag,year,source) VALUES (?,?,?,?,?,?)")
            .map_err(|e| e.to_string())?;
        for (norm, (code, name, diag, year, source)) in &fresh {
            match have.get(norm) {
                Some((n, dd, y)) if n == name && dd == diag && y == year => {}
                Some(_) => {
                    upd.execute(params![code, name, diag, year, source, norm]).map_err(|e| e.to_string())?;
                    changed += 1;
                }
                None => {
                    ins.execute(params![norm, code, name, diag, year, source]).map_err(|e| e.to_string())?;
                    changed += 1;
                }
            }
        }
    }
    let _ = db.execute_batch("COMMIT");
    let _ = db.execute_batch("ANALYZE");
    Ok((table_count(db, "monitor_models"), changed))
}

// ---------- drives ----------

fn apply_drives(db: &Connection, data: &[Download], stamp: &str) -> Result<(i64, i64), String> {
    const CREATE: &str = "CREATE TABLE IF NOT EXISTS drive_model ( key TEXT NOT NULL, vendor TEXT NOT NULL DEFAULT '', model TEXT NOT NULL, type TEXT NOT NULL, iface TEXT NOT NULL DEFAULT '', source TEXT NOT NULL, prio INTEGER NOT NULL DEFAULT 0, trunc INTEGER NOT NULL DEFAULT 0, updated TEXT NOT NULL DEFAULT '', PRIMARY KEY (key, vendor, source))";
    ensure_table(
        db,
        CREATE,
        "drive_model",
        &[
            ("vendor", "TEXT NOT NULL DEFAULT ''"),
            ("model", "TEXT NOT NULL DEFAULT ''"),
            ("type", "TEXT NOT NULL DEFAULT ''"),
            ("iface", "TEXT NOT NULL DEFAULT ''"),
            ("source", "TEXT NOT NULL DEFAULT ''"),
            ("prio", "INTEGER NOT NULL DEFAULT 0"),
            ("trunc", "INTEGER NOT NULL DEFAULT 0"),
            ("updated", "TEXT NOT NULL DEFAULT ''"),
        ],
    );
    ensure_table(
        db,
        "CREATE TABLE IF NOT EXISTS drive_pattern (ord INTEGER PRIMARY KEY, regex TEXT NOT NULL, family TEXT NOT NULL DEFAULT '', type TEXT NOT NULL, source TEXT NOT NULL, updated TEXT NOT NULL DEFAULT '')",
        "drive_pattern",
        &[],
    );
    ensure_table(
        db,
        "CREATE TABLE IF NOT EXISTS drive_source (source TEXT PRIMARY KEY, url TEXT NOT NULL DEFAULT '', records INTEGER NOT NULL DEFAULT 0, updated TEXT NOT NULL DEFAULT '')",
        "drive_source",
        &[],
    );

    // (key, vendor, source) -> (model, type, iface)
    let mut fresh: BTreeMap<(String, String, String), (String, String, String)> = BTreeMap::new();
    let mut sources: Vec<(String, String)> = Vec::new();
    let mut patterns: Vec<(String, String, String)> = Vec::new();

    for d in data {
        sources.push((d.name.clone(), d.url.clone()));
        if d.name == DRIVEDB_SOURCE {
            for entry in drivedb_entries(&d.text) {
                if entry.len() < 2 {
                    continue;
                }
                let family = entry[0].trim().to_string();
                let re = entry[1].trim().to_string();
                let presets = entry.get(4).map(|s| s.as_str()).unwrap_or("");
                if re.is_empty()
                    || family.is_empty()
                    || family.starts_with('$')
                    || family.starts_with("VERSION")
                    || family == "DEFAULT"
                    || family.starts_with("USB:")
                {
                    continue;
                }
                let fam = family.to_ascii_lowercase();
                let pre = presets.to_ascii_lowercase();
                let kind = if fam.contains("ssd") || fam.contains("nvme") {
                    "SSD"
                } else if fam.contains("hard disk") || fam.contains("hard drive") || fam.contains("hdd") {
                    "HDD"
                } else {
                    ""
                };
                let iface = if pre.contains("-d nvme") || fam.contains("nvme") {
                    "NVMe"
                } else if pre.contains("-d sat") || fam.contains("sata") {
                    "SATA"
                } else if fam.contains("sas") {
                    "SAS"
                } else {
                    ""
                };
                patterns.push((re.clone(), family.clone(), kind.to_string()));
                for key in literal_prefixes(&re) {
                    fresh.insert(
                        (normalize_model(&key), family.clone(), d.name.clone()),
                        (key, kind.to_string(), iface.to_string()),
                    );
                }
            }
        } else if d.name == SMARTDD_SOURCE {
            for line in d.text.lines() {
                let mut it = line.splitn(2, '\t');
                let vendor = it.next().unwrap_or("").trim();
                let model = it.next().unwrap_or("").trim();
                if vendor.is_empty() || model.is_empty() {
                    continue;
                }
                let key = normalize_model(model);
                if key.len() < 4 {
                    continue;
                }
                // A model already known from SMART or drivedb keeps its type.
                let (kind, iface) = smarthdd_kind(vendor, model);
                let (mut kind, mut iface) = (kind.to_string(), iface.to_string());
                if let Some((k, i)) = drive_hint(&fresh, model) {
                    kind = k;
                    iface = i;
                }
                if kind.is_empty() {
                    continue;
                }
                fresh.insert(
                    (key, vendor.to_string(), d.name.clone()),
                    (model.to_string(), kind.to_string(), iface.to_string()),
                );
            }
        } else {
            let kind = if d.name.contains("HDD") { "HDD" } else { "SSD" };
            let iface = if d.name.contains("NVMe") { "NVMe" } else { "" };
            for cells in md_rows(&d.text) {
                if cells.len() < 2 || cells[0].eq_ignore_ascii_case("MFG") {
                    continue;
                }
                let vendor = cells[0].trim();
                let model = cells[1].trim();
                let key = normalize_model(model);
                if vendor.is_empty() || key.len() < 4 {
                    continue;
                }
                fresh.insert(
                    (key, vendor.to_string(), d.name.clone()),
                    (model.to_string(), kind.to_string(), iface.to_string()),
                );
            }
        }
    }
    // Record count per source: unique model rows, patterns for drivedb.
    let mut source_rows: Vec<(String, String, i64)> = Vec::new();
    for (name, url) in &sources {
        let records = if name == DRIVEDB_SOURCE {
            patterns.len() as i64
        } else {
            fresh.keys().filter(|(_, _, s)| s == name).count() as i64
        };
        source_rows.push((name.clone(), url.clone(), records));
    }
    if fresh.is_empty() {
        return Err("в загруженных данных нет моделей дисков".to_string());
    }

    let mut have: BTreeMap<(String, String, String), (String, String, String)> = BTreeMap::new();
    if let Ok(mut st) = db.prepare("SELECT key,vendor,source,type,iface FROM drive_model") {
        if let Ok(mut q) = st.query([]) {
            while let Ok(Some(r)) = q.next() {
                have.insert(
                    (r.get(0).unwrap_or_default(), r.get(1).unwrap_or_default(), r.get(2).unwrap_or_default()),
                    (String::new(), r.get(3).unwrap_or_default(), r.get(4).unwrap_or_default()),
                );
            }
        }
    }

    let _ = db.execute_batch("BEGIN");
    let mut changed = 0i64;
    {
        let mut upd = db
            .prepare("UPDATE drive_model SET model=?,type=?,iface=?,prio=100,updated=? WHERE key=? AND vendor=? AND source=?")
            .map_err(|e| e.to_string())?;
        let mut ins = db
            .prepare("INSERT OR IGNORE INTO drive_model (key,vendor,model,type,iface,source,prio,trunc,updated) VALUES (?,?,?,?,?,?,100,0,?)")
            .map_err(|e| e.to_string())?;
        for ((key, vendor, source), (model, kind, iface)) in &fresh {
            match have.get(&(key.clone(), vendor.clone(), source.clone())) {
                Some((_, t, i)) if t == kind && i == iface => {}
                Some(_) => {
                    upd.execute(params![model, kind, iface, stamp, key, vendor, source]).map_err(|e| e.to_string())?;
                    changed += 1;
                }
                None => {
                    ins.execute(params![key, vendor, model, kind, iface, source, stamp]).map_err(|e| e.to_string())?;
                    changed += 1;
                }
            }
        }

        let mut src = db
            .prepare("INSERT INTO drive_source (source,url,records,updated) VALUES (?,?,?,?) ON CONFLICT(source) DO UPDATE SET url=excluded.url,records=excluded.records,updated=excluded.updated")
            .map_err(|e| e.to_string())?;
        for (name, url, records) in &source_rows {
            src.execute(params![name, url, records, stamp]).map_err(|e| e.to_string())?;
        }

        let _ = db.execute_batch(&format!("DELETE FROM drive_pattern WHERE source='{}'", DRIVEDB_SOURCE));
        let mut pat = db
            .prepare("INSERT OR REPLACE INTO drive_pattern (regex,family,type,source,updated) VALUES (?,?,?,?,?)")
            .map_err(|e| e.to_string())?;
        for (re, family, kind) in &patterns {
            pat.execute(params![re, family, kind, DRIVEDB_SOURCE, stamp]).map_err(|e| e.to_string())?;
        }
    }
    let _ = db.execute_batch("COMMIT");
    let _ = db.execute_batch("ANALYZE");
    Ok((table_count(db, "drive_model"), changed))
}

/// Reads the five string fields of every smartmontools drivedb.h entry.
fn drivedb_entries(text: &str) -> Vec<Vec<String>> {
    let b = text.as_bytes();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut i = 0usize;
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    let mut line_comment = false;
    let mut block_comment = false;
    while i < b.len() {
        let c = b[i];
        if line_comment {
            if c == b'\n' {
                line_comment = false;
            }
            i += 1;
            continue;
        }
        if block_comment {
            if c == b'*' && i + 1 < b.len() && b[i + 1] == b'/' {
                block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if in_str {
            if esc {
                field.push(c as char);
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            } else {
                field.push(c as char);
            }
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            line_comment = true;
            i += 2;
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            block_comment = true;
            i += 2;
            continue;
        }
        match c {
            b'"' => {
                in_str = true;
                i += 1;
            }
            b'{' => {
                if depth == 0 {
                    fields.clear();
                }
                depth += 1;
                i += 1;
            }
            b'}' => {
                if depth == 1 {
                    fields.push(field.clone());
                    field.clear();
                    if fields.len() >= 2 {
                        out.push(fields.clone());
                    }
                    fields.clear();
                }
                if depth > 0 {
                    depth -= 1;
                }
                i += 1;
            }
            b',' if depth == 1 => {
                fields.push(field.clone());
                field.clear();
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// Literal model prefixes of a POSIX regular expression, e.g. "ST(1000|2000)"
/// gives "ST" (too short) and "Samsung SSD 850.*" gives "Samsung SSD 850".
fn literal_prefixes(re: &str) -> Vec<String> {
    let mut out = Vec::new();
    for alt in re.split('|') {
        let mut s = String::new();
        let mut chars = alt.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(n) = chars.next() {
                    s.push(n);
                }
                continue;
            }
            if ".*?+[](){}^$".contains(c) {
                break;
            }
            s.push(c);
        }
        let s = s.trim().to_string();
        let key: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let has_letter = key.chars().any(|c| c.is_ascii_alphabetic());
        let has_digit = key.chars().any(|c| c.is_ascii_digit());
        if key.len() >= 5 && has_letter && has_digit && !s.starts_with('-') {
            out.push(s);
        }
    }
    out
}

/// Small CSV reader with quotes, CRLF and quoted commas.
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' => in_quotes = true,
            ',' => {
                row.push(field.clone());
                field.clear();
            }
            '\r' => {}
            '\n' => {
                row.push(field.clone());
                field.clear();
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}
