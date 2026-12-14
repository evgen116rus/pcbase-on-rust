// Parses one AIDA64 text report into a table row.
#![allow(dead_code)]

use std::path::Path;

use crate::common::*;
use crate::db::*;

struct RepLine {
    label: String,
    value: String,
}

struct Rep {
    lines: Vec<RepLine>,
}

impl Rep {
    fn first(&self, label: &str) -> Option<&String> {
        self.lines.iter().find(|l| l.label == label).map(|l| &l.value)
    }
    fn all(&self, label: &str) -> Vec<String> {
        self.lines
            .iter()
            .filter(|l| l.label == label && !l.value.is_empty())
            .map(|l| l.value.clone())
            .collect()
    }
}

// AIDA64 prints "  label<padding>value". A label never contains two spaces in a row,
// so the first run of 2+ spaces separates label and value.
fn split_line(raw: &str) -> Option<RepLine> {
    let bytes: Vec<char> = raw.chars().collect();
    let mut a = 0usize;
    while a < bytes.len() && (bytes[a] as u32) <= 32 {
        a += 1;
    }
    let mut b = a;
    while b + 1 < bytes.len() {
        if bytes[b] == ' ' && bytes[b + 1] == ' ' {
            break;
        }
        b += 1;
    }
    if b + 1 >= bytes.len() {
        return None;
    }
    let mut v = b;
    while v < bytes.len() && bytes[v] == ' ' {
        v += 1;
    }
    let label: String = bytes[a..b].iter().collect();
    let value: String = bytes[v..].iter().collect();
    let label = trim(&label);
    let value = trim(&value);
    if label.is_empty() || value.is_empty() || label.chars().count() > 70 {
        return None;
    }
    Some(RepLine { label, value })
}

fn strip_double_space_tail(s: &str) -> String {
    match s.find("  ") {
        Some(p) => trim(&s[..p]),
        None => trim(s),
    }
}

fn parse_uint(s: &str) -> Option<i64> {
    let mut digits = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else if !digits.is_empty() {
            break;
        }
    }
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

fn gb_from_mb(mb: i64) -> String {
    if mb <= 0 {
        return String::new();
    }
    let gb = ((mb as f64 / 1024.0) + 0.5) as i64;
    format!("{} ГБ", gb)
}

// "1 ТБ" / "500 ГБ" from a disk description.
fn capacity_from_text(v: &str) -> String {
    for u in ["ТБ", "ГБ", "МБ"] {
        if let Some(up) = v.find(u) {
            let ch: Vec<char> = v.chars().collect();
            let up_chars = v[..up].chars().count();
            let mut start = up_chars;
            while start > 0 && ch[start - 1] == ' ' {
                start -= 1;
            }
            while start > 0 && (ch[start - 1].is_ascii_digit() || ch[start - 1] == '.' || ch[start - 1] == ',') {
                start -= 1;
            }
            let num = trim(&ch[start..up_chars].iter().collect::<String>());
            if num.is_empty() {
                continue;
            }
            return format!("{} {}", replace_all(&num, ",", "."), u);
        }
    }
    String::new()
}

fn looks_like_ipv4(s: &str) -> bool {
    let mut parts = 0;
    let mut octets: i32 = 0;
    let chars: Vec<char> = s.chars().collect();
    for i in 0..=chars.len() {
        let c = if i < chars.len() { chars[i] } else { '.' };
        if c.is_ascii_digit() {
            octets = octets * 10 + (c as i32 - '0' as i32);
        } else if c == '.' {
            if octets > 255 {
                return false;
            }
            parts += 1;
            octets = 0;
        } else {
            return false;
        }
    }
    parts == 4
}

pub fn report_name_from_file(path: &Path) -> String {
    let mut name = file_name_of(path);
    if lower_text(&name).starts_with("report") {
        name = name[6..].trim_start_matches(['_', ' ']).to_string();
    }
    if let Some(dot) = name.rfind('.') {
        name = name[..dot].to_string();
    }
    if let Some(p) = name.rfind('_') {
        let t = &name[p + 1..];
        if t.len() == 8 && t.as_bytes()[2] == b'-' && t.as_bytes()[5] == b'-' {
            if let Some(p2) = name[..p].rfind('_') {
                let d = &name[p2 + 1..p];
                if d.len() == 10 && d.as_bytes()[4] == b'-' && d.as_bytes()[7] == b'-' {
                    name = name[..p2].to_string();
                }
            }
        }
    }
    name
}

pub fn report_date_from_file(path: &Path) -> String {
    let name = file_name_of(path);
    let p = match name.rfind('_') {
        Some(p) => p,
        None => return String::new(),
    };
    let mut t = &name[p + 1..];
    if let Some(dot) = t.rfind('.') {
        t = &t[..dot];
    }
    if t.len() != 8 {
        return String::new();
    }
    let p2 = match name[..p].rfind('_') {
        Some(p) => p,
        None => return String::new(),
    };
    let d = &name[p2 + 1..p];
    if d.len() != 10 {
        return String::new();
    }
    format!("{} {}:{}", d, &t[0..2], &t[3..5])
}

pub fn apply_reference_lookups(r: &mut Row) {
    if r[COL_SOCKET].is_empty() && !r[COL_CPU].is_empty() {
        r[COL_SOCKET] = db_lookup_socket(&r[COL_CPU]);
    }
    if !r[COL_DISKMODEL].is_empty() {
        let first = r[COL_DISKMODEL].split(';').next().unwrap_or("").to_string();
        if r[COL_DISKTYPE].is_empty() {
            r[COL_DISKTYPE] = db_lookup_drive_type(&first);
        }
        if r[COL_DISKIF].is_empty() {
            r[COL_DISKIF] = db_lookup_drive_iface(&first);
        }
    }
}

pub fn parse_report_file(path: &Path, row: &mut Row) -> Result<(), String> {
    let text = read_text_file(path);
    if text.is_empty() {
        return Err("Файл пуст или не читается".into());
    }
    if !text.contains("AIDA64") && !text.contains("--------[") {
        return Err("Это не отчёт AIDA64".into());
    }
    let lines: Vec<RepLine> = split_lines(&text).iter().filter_map(|l| split_line(l)).collect();
    let rep = Rep { lines };

    let mut name = report_name_from_file(path);
    if let Some(comp) = rep.first("Компьютер") {
        let c = trim(comp);
        if !c.is_empty() && c.chars().count() < 64 && !c.contains(' ') {
            name = c;
        }
    }
    row[COL_NAME] = name;
    row[COL_FILE] = file_name_of(path);

    let mut date = report_date_from_file(path);
    if let Some(dt) = rep.first("Дата и время") {
        let v = replace_all(dt, " / ", " ");
        if v.len() >= 16 {
            date = v[..16].to_string();
        }
    } else if let Some(d) = rep.first("Дата") {
        if d.len() >= 10 {
            date = d[..10].to_string() + if date.len() > 10 { &date[10..] } else { "" };
        }
    }
    row[COL_DATE] = date;

    // Bitness
    let mut bit = String::new();
    if let Some(t) = rep.first("Тип компьютера") {
        let v = lower_ascii(t);
        if v.contains("x64") {
            bit = "x64".into();
        } else if v.contains("x86") {
            bit = "x86".into();
        }
    }
    if bit.is_empty() {
        if let Some(t) = rep.first("Тестовый модуль") {
            let v = lower_ascii(t);
            if v.contains("-x64") || v.contains("x64") {
                bit = "x64".into();
            } else if v.contains("-x32") || v.contains("x86") {
                bit = "x86".into();
            }
        }
    }
    row[COL_OSBIT] = bit;

    // CPU
    if let Some(cpu) = rep.first("Тип ЦП") {
        let mut v = cpu.clone();
        if let Some(mhz) = v.find(" MHz") {
            if let Some(comma) = v[..mhz].rfind(',') {
                v = v[..comma].to_string();
            }
        }
        row[COL_CPU] = trim(&v);
    }

    // Motherboard
    let mut board = String::new();
    let mut board_long = String::new();
    let mut any_board = String::new();
    for v in rep.all("Системная плата") {
        if v.contains("°C") || v.contains("Системная память") || !v.contains(' ') {
            continue;
        }
        let has_paren = v.contains('(');
        let double_paren = v.contains("  (");
        if board_long.is_empty() && v.contains("DIMM") {
            board_long = v.clone();
        }
        if any_board.is_empty() {
            any_board = v.clone();
        }
        if has_paren && !double_paren {
            board = v.clone();
            break;
        }
        if board.is_empty() && double_paren {
            board = v.clone();
        }
    }
    if board.is_empty() {
        board = any_board;
    }
    row[COL_MB] = strip_double_space_tail(&board);

    // Memory type
    if let Some(t) = rep.first("Тип памяти") {
        let v = t.clone();
        let typ = match v.find(' ') {
            Some(sp) => trim(&v[..sp]),
            None => trim(&v),
        };
        row[COL_RAMTYPE] = typ;
    }
    if row[COL_RAMTYPE].is_empty() {
        for l in &rep.lines {
            if l.label == "Тип" && l.value.starts_with("DDR") {
                let typ = match l.value.find(' ') {
                    Some(sp) => trim(&l.value[..sp]),
                    None => trim(&l.value),
                };
                row[COL_RAMTYPE] = typ;
                break;
            }
        }
    }
    if row[COL_RAMTYPE].is_empty() {
        for v in rep.all("Системная плата") {
            if let Some(p) = v.find("DDR") {
                let t: String = v[p..].chars().take(4).collect();
                if t.len() == 4 && t.as_bytes()[3].is_ascii_digit() {
                    row[COL_RAMTYPE] = t;
                    break;
                }
            }
        }
    }
    // Memory size
    for v in rep.all("Системная память") {
        if !v.contains("МБ") && !v.contains("мб") {
            continue;
        }
        if let Some(mb) = parse_uint(&v) {
            if mb > 0 {
                row[COL_RAMSIZE] = gb_from_mb(mb);
                break;
            }
        }
    }
    // Memory frequency
    let freq = rep
        .first("Скорость памяти (XMP)")
        .or_else(|| rep.first("Скорость памяти (EXPO)"))
        .or_else(|| rep.first("Скорость памяти"))
        .cloned();
    if let Some(v) = freq {
        if let Some(p) = v.find("DDR") {
            if let Some(dash) = v[p..].find('-').map(|d| p + d) {
                let model = v[p..dash].to_string();
                let num: String = v[dash + 1..].chars().take_while(|c| c.is_ascii_digit()).collect();
                if !num.is_empty() {
                    row[COL_RAMFREQ] = format!("{}-{}", model, num);
                }
            } else {
                row[COL_RAMFREQ] = trim(&v[p..]);
            }
        }
    }
    // Memory slots
    let used = rep.all("Размер модуля").len() as i64;
    let mut total: i64 = 0;
    {
        let mut from = 0;
        while let Some(rel) = board_long[from..].find(" DIMM") {
            let p = from + rel;
            let bytes = board_long.as_bytes();
            let mut q = p;
            while q > 0 && bytes[q - 1].is_ascii_digit() {
                q -= 1;
            }
            let n: i64 = board_long[q..p].parse().unwrap_or(0);
            if n > 0 && n < 64 {
                total = n;
                break;
            }
            from = p + 1;
        }
    }
    if total == 0 {
        if let Some(slots) = rep.first("Разъёмы ОЗУ") {
            if let Some(n) = parse_uint(slots) {
                if n > 0 && n < 64 {
                    total = n;
                }
            }
        }
    }
    if used > 0 {
        if total < used {
            total = used;
        }
        row[COL_RAMSLOTS] = if total > 0 {
            format!("{}/{}", used, total)
        } else {
            used.to_string()
        };
    }

    // Disks
    let disks = rep.all("Дисковый накопитель");
    let all_types = rep.all("Тип устройства");
    let mut models = Vec::new();
    let mut sizes = Vec::new();
    let mut ifaces = Vec::new();
    for v in &disks {
        let mut model = strip_double_space_tail(v);
        if let Some(paren) = model.find(" (") {
            model = trim(&model[..paren]);
        }
        models.push(model.clone());
        let size = capacity_from_text(v);
        sizes.push(if size.is_empty() { "-".to_string() } else { size });
        let lv = lower_ascii(v);
        let mut iface = String::new();
        if lv.contains("nvme") {
            iface = "NVMe".into();
        } else if lv.contains("sata") {
            iface = "SATA".into();
        } else if lv.contains("pci-e") || lv.contains("pci express") {
            iface = "PCI-E".into();
        } else if lv.contains("usb") {
            iface = "USB".into();
        }
        ifaces.push(iface);
    }
    let mut has_nvme = false;
    let mut has_sata = false;
    for t in &all_types {
        let lv = lower_ascii(t);
        if lv.contains("nvme") {
            has_nvme = true;
        }
        if lv.contains("sata") {
            has_sata = true;
        }
    }
    let mut disk_types = Vec::new();
    for (i, model) in models.iter().enumerate() {
        let mut typ = db_lookup_drive_type(model);
        if typ.is_empty() {
            let lv = lower_ascii(model);
            if lv.contains("ssd") || lv.contains("nvme") || lv.contains("kingston sa") || lv.contains("wd green sn") {
                typ = "SSD".into();
            } else if lv.contains("hdd") || lv.starts_with("wd") {
                typ = "HDD".into();
            }
        }
        disk_types.push(typ);
        if ifaces[i].is_empty() {
            let ifc = db_lookup_drive_iface(model);
            if ifc.contains("NVMe") {
                ifaces[i] = "NVMe".into();
            } else if !ifc.is_empty() {
                ifaces[i] = ifc;
            } else if has_nvme {
                ifaces[i] = "NVMe".into();
            } else if has_sata {
                ifaces[i] = "SATA".into();
            }
        }
    }
    let join = |v: &Vec<String>| -> String {
        v.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("; ")
    };
    if !models.is_empty() {
        row[COL_DISKMODEL] = join(&models);
        row[COL_DISKSIZE] = join(&sizes);
        row[COL_DISKTYPE] = join(&disk_types);
        row[COL_DISKIF] = join(&ifaces);
        row[COL_DISKCNT] = models.len().to_string();
    }

    // GPU
    for v in rep.all("Видеоадаптер") {
        let mut model = strip_double_space_tail(&v);
        if let Some(paren) = model.find(" (") {
            model = trim(&model[..paren]);
        }
        if model.is_empty() {
            continue;
        }
        let mut vram = String::new();
        if let Some(gb) = v.find("ГБ") {
            let chars: Vec<char> = v.chars().collect();
            let gb_pos = v[..gb].chars().count();
            let mut q = gb_pos;
            while q > 0 && (chars[q - 1].is_ascii_digit() || chars[q - 1] == ' ') {
                q -= 1;
            }
            let num = trim(&chars[q..gb_pos].iter().collect::<String>());
            if !num.is_empty() && num.len() < 6 {
                vram = format!("{} ГБ", num);
            }
        }
        if row[COL_GPU].is_empty() || (!vram.is_empty() && row[COL_VRAM].is_empty()) {
            row[COL_GPU] = model;
            if !vram.is_empty() {
                row[COL_VRAM] = vram;
            }
        }
        if !row[COL_VRAM].is_empty() {
            break;
        }
    }

    // Monitor: first block that has both a name and a type
    for i in 0..rep.lines.len() {
        if rep.lines[i].label != "Имя монитора" {
            continue;
        }
        let raw_mon = rep.lines[i].value.clone();
        if raw_mon.is_empty() {
            continue;
        }
        // AIDA64 wraps unknown monitors as "Generic Monitor (MODEL) [NoDB]".
        // Strip that wrapper so we store and look up the actual model code.
        let mon = {
            let s = trim(&raw_mon);
            let nodb = s.to_ascii_uppercase().ends_with("[NODB]");
            if nodb {
                let s2 = trim(&s[..s.len() - 6]);
                if let (Some(op), Some(cp)) = (s2.rfind('('), s2.rfind(')')) {
                    if op < cp {
                        let inner = trim(&s2[op + 1..cp]);
                        if !inner.is_empty() { inner } else { s }
                    } else { s }
                } else { s }
            } else { s }
        };
        let mut diag = String::new();
        let mut max_area = String::new();
        let mut sn = String::new();
        for j in i + 1..(i + 12).min(rep.lines.len()) {
            let l = &rep.lines[j];
            if l.label == "Имя монитора" {
                break;
            }
            if l.label == "Тип монитора" && diag.is_empty() {
                if let Some(q) = l.value.find('"') {
                    let mut num = String::new();
                    let chars: Vec<char> = l.value.chars().collect();
                    let qpos = l.value[..q].chars().count();
                    for k in (0..qpos).rev() {
                        let c = chars[k];
                        if c.is_ascii_digit() || c == '.' {
                            num.insert(0, c);
                        } else {
                            break;
                        }
                    }
                    diag = num;
                }
            }
            if l.label == "Макс. видимая область экрана" {
                max_area = l.value.clone();
            }
            if l.label == "Серийный номер" && sn.is_empty() {
                sn = l.value.clone();
            }
        }
        row[COL_MONMODEL] = mon.clone();
        if let Some((_name, db_diag)) = db_lookup_monitor(&mon) {
            if !db_diag.is_empty() {
                diag = db_diag;
            }
        }
        if diag.is_empty() {
            if let Some(q) = max_area.rfind('(') {
                let inner = &max_area[q + 1..];
                if let Some(q2) = inner.find('"') {
                    diag = inner[..q2].to_string();
                }
            }
        }
        if !diag.is_empty() {
            row[COL_MONDIAG] = format!("{}\"", diag);
        }
        if !sn.is_empty() && !iequals(&sn, "нет") && !iequals(&sn, "неизвестно") && !lower_ascii(&sn).contains("to be filled") {
            row[COL_MONSN] = sn;
        }
        break;
    }

    // IP address
    for v in rep.all("IP-адрес") {
        let parts = split_str(&v, ' ', false);
        let ip = trim(if parts.is_empty() { &v } else { &parts[0] });
        if looks_like_ipv4(&ip) && !ip.starts_with("127.") && !ip.starts_with("169.254.") {
            row[COL_IP] = ip;
            break;
        }
    }
    if row[COL_IP].is_empty() {
        for v in rep.all("Первичный адрес IP") {
            for tok in split_str(&v, ' ', false) {
                if looks_like_ipv4(&tok) && !tok.starts_with("127.") && !tok.starts_with("169.254.") {
                    row[COL_IP] = tok;
                    break;
                }
            }
            if !row[COL_IP].is_empty() {
                break;
            }
        }
    }

    // OS
    if let Some(osv) = rep.first("Операционная система") {
        let v = osv.clone();
        let mut os_name = v.clone();
        let mut version = String::new();
        for tok in split_str(&v, ' ', false) {
            let dots = tok.chars().filter(|c| *c == '.').count();
            let numeric = tok.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false);
            if numeric && dots >= 2 {
                version = tok.clone();
                if let Some(p) = v.find(&tok) {
                    os_name = trim(&v[..p]);
                }
                break;
            }
        }
        os_name = replace_all(&os_name, "Microsoft ", "");
        if !os_name.is_empty() {
            row[COL_OS] = os_name.clone();
        }
        if !version.is_empty() {
            let parts = split_str(&version, '.', true);
            let b: i64 = if parts.len() >= 3 { parts[2].parse().unwrap_or(0) } else { 0 };
            let fam = if os_name.contains("Windows 11") {
                "Windows 11"
            } else if os_name.contains("Windows 10") {
                "Windows 10"
            } else {
                ""
            };
            let rel = if b >= 26300 {
                "26H2"
            } else if b == 17763 {
                "1809"
            } else if b == 17134 {
                "1803"
            } else if b == 16299 {
                "1709"
            } else if b >= 26200 {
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
            } else if parts.len() >= 3 {
                parts[2].clone()
            } else {
                String::new()
            };
            row[COL_OSBUILD] = format!(
                "{}{}{}",
                if fam.is_empty() { String::new() } else { format!("{} ", fam) },
                if rel.is_empty() { String::new() } else { format!("{} ", rel) },
                tail
            );
        }
    }

    apply_reference_lookups(row);
    Ok(())
}

pub fn find_report_for_pc(dir: &Path, pc_name: &str, stored_file: &str) -> Option<std::path::PathBuf> {
    if !stored_file.is_empty() {
        let p = join_path(dir, stored_file);
        if file_exists(&p) {
            return Some(p);
        }
    }
    if !dir_exists(dir) {
        return None;
    }
    // AIDA64 writes report_<PC>_<date>.txt, older files use "Report <PC>.txt".
    // Match without case and allow '_' or ' ' after the PC name, so a file
    // without a date suffix (report_<PC>.txt) is found too.
    let pc = lower_text(&trim(pc_name));
    let mut best: Option<(String, std::path::PathBuf)> = None;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let lower = lower_text(&name);
            if !lower.ends_with(".txt") {
                continue;
            }
            let Some(rest) = lower.strip_prefix("report") else { continue };
            let Some(rest) = rest.strip_prefix(['_', ' ']) else { continue };
            let Some(rest) = rest.strip_prefix(&pc) else { continue };
            if !rest.is_empty() && !rest.starts_with(['_', ' ', '.']) {
                continue;
            }
            let p = e.path();
            if best.as_ref().map(|(n, _)| name > *n).unwrap_or(true) {
                best = Some((name, p));
            }
        }
    }
    best.map(|(_, p)| p)
}
