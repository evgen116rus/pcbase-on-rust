// Table actions: filter, sort, import/export, ping and uptime checks.
#![allow(dead_code)]

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::*;
use crate::common::*;
use crate::db::*;
use crate::dialogs;
use crate::io;
use crate::report;
use crate::sysinfo;

// Pure check, no access to the global state. Every word of the search text
// must be found in some column; a row matches if all of them are present.
pub fn row_matches(r: &Row, words: &[String], cols: &[i32; 3], vals: &[BTreeSet<String>; 3]) -> bool {
    for w in words {
        let mut found = false;
        for c in 0..COL_COUNT {
            if icontains(&r[c], w) {
                found = true;
                break;
            }
        }
        if !found {
            return false;
        }
    }
    for i in 0..3 {
        let col = cols[i];
        if col < 0 || col >= COL_COUNT as i32 {
            continue;
        }
        if vals[i].is_empty() {
            continue;
        }
        if !vals[i].contains(&r[col as usize]) {
            return false;
        }
    }
    true
}

fn search_words(q: &str) -> Vec<String> {
    trim(q)
        .split_whitespace()
        .map(|w| w.to_string())
        .collect::<Vec<String>>()
}

pub unsafe fn update_filter_buttons() {
    let a = app();
    for i in 0..3 {
        let mut t = "\u{25BE}".to_string();
        if !a.filter_vals[i].is_empty() {
            t.push_str(&format!(" {}", a.filter_vals[i].len()));
        }
        set_text(a.filter_btn[i], &t);
    }
}

// ---------- saved filter sets ----------

pub unsafe fn apply_filter_set(idx: usize) {
    let a = app();
    let Some(s) = a.set.sets.get(idx).cloned() else {
        return;
    };
    set_text(a.search, &s.search);
    for i in 0..3 {
        a.filter_col[i] = s.cols[i];
        a.filter_vals[i] = s.vals[i].split(';').filter(|v| !v.is_empty()).map(|v| v.to_string()).collect();
        let sel = if s.cols[i] >= 0 { s.cols[i] + 1 } else { 0 };
        SendMessageW(a.filter[i], CB_SETCURSEL, sel as usize, 0);
    }
    update_filter_buttons();
    apply_filter();
    status(&format!("Набор фильтров: {}", s.name));
}

pub unsafe fn save_filter_set() {
    let a = app();
    let mut name = String::new();
    if !dialogs::prompt_text("Наборы фильтров", "Название набора:", &mut name) {
        return;
    }
    let name = trim(&name);
    if name.is_empty() {
        return;
    }
    let mut vals = [String::new(), String::new(), String::new()];
    for i in 0..3 {
        let joined: Vec<String> = a.filter_vals[i].iter().cloned().collect();
        vals[i] = joined.join(";");
    }
    let set = FilterSet {
        name: name.clone(),
        search: get_text(a.search),
        cols: a.filter_col,
        vals,
    };
    match a.set.sets.iter().position(|s| s.name.eq_ignore_ascii_case(&name)) {
        Some(p) => a.set.sets[p] = set,
        None => a.set.sets.push(set),
    }
    a.set.save();
    status(&format!("Набор сохранён: {}", name));
}

// Menu under the button: the saved sets, then save and delete.
pub unsafe fn filter_sets_menu() {
    let a = app();
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    for (i, s) in a.set.sets.iter().enumerate() {
        let t = wz(&s.name);
        AppendMenuW(menu, MF_STRING, 5000 + i, t.as_ptr());
    }
    if a.set.sets.is_empty() {
        let t = wz("Нет сохранённых наборов");
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 5000, t.as_ptr());
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    let t = wz("Сохранить текущий набор...");
    AppendMenuW(menu, MF_STRING, 5100, t.as_ptr());
    if !a.set.sets.is_empty() {
        let t = wz("Удалить набор...");
        AppendMenuW(menu, MF_STRING, 5101, t.as_ptr());
    }
    let mut rc: RECT = std::mem::zeroed();
    GetWindowRect(GetDlgItem(a.main, IDC_SETS), &mut rc);
    let cmd = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, rc.left, rc.bottom, 0, a.main, std::ptr::null()) as i32;
    DestroyMenu(menu);
    match cmd {
        c if (5000..5100).contains(&c) => apply_filter_set((c - 5000) as usize),
        5100 => save_filter_set(),
        5101 => delete_filter_set_menu(),
        _ => {}
    }
}

unsafe fn delete_filter_set_menu() {
    let a = app();
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    for (i, s) in a.set.sets.iter().enumerate() {
        let t = wz(&format!("Удалить: {}", s.name));
        AppendMenuW(menu, MF_STRING, 5200 + i, t.as_ptr());
    }
    let mut rc: RECT = std::mem::zeroed();
    GetWindowRect(GetDlgItem(a.main, IDC_SETS), &mut rc);
    let cmd = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, rc.left, rc.bottom, 0, a.main, std::ptr::null()) as i32;
    DestroyMenu(menu);
    let idx = (cmd - 5200) as usize;
    if (5200..5300).contains(&cmd) && idx < a.set.sets.len() {
        let name = a.set.sets.remove(idx).name;
        a.set.save();
        status(&format!("Набор удалён: {}", name));
    }
}

pub unsafe fn fill_filter_combos() {
    let a = app();
    for i in 0..3 {
        let cb = a.filter[i];
        SendMessageW(cb, CB_RESETCONTENT, 0, 0);
        let dash = wz("—");
        SendMessageW(cb, CB_ADDSTRING, 0, dash.as_ptr() as isize);
        for c in 0..COL_COUNT {
            let t = wz(COLS[c].title);
            SendMessageW(cb, CB_ADDSTRING, 0, t.as_ptr() as isize);
        }
        let sel = if a.filter_col[i] >= 0 { a.filter_col[i] + 1 } else { 0 };
        SendMessageW(cb, CB_SETCURSEL, sel as usize, 0);
    }
    update_filter_buttons();
}

fn try_parse_number(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<i64>().ok()
}

// Columns with a size value: "16 ГБ", "1 ТБ", "512 МБ".
fn is_size_col(col: usize) -> bool {
    col == COL_RAMSIZE || col == COL_DISKSIZE || col == COL_VRAM
}

// "16 ГБ" -> bytes, so the size columns sort by value and not by text.
fn parse_size_bytes(s: &str) -> Option<i64> {
    let t = trim(s).replace(',', ".").replace('\u{a0}', " ");
    let bytes = t.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let mut num = String::new();
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
        num.push(bytes[i] as char);
        i += 1;
    }
    let v: f64 = num.parse().ok()?;
    // Skip the space between the number and the unit: "16 ГБ".
    let rest = lower_text(&trim(&t[i..]));
    let mult: f64 = if rest.starts_with("тб") || rest.starts_with("tb") {
        1024.0 * 1024.0 * 1024.0 * 1024.0
    } else if rest.starts_with("гб") || rest.starts_with("gb") {
        1024.0 * 1024.0 * 1024.0
    } else if rest.starts_with("мб") || rest.starts_with("mb") {
        1024.0 * 1024.0
    } else if rest.starts_with("кб") || rest.starts_with("kb") {
        1024.0
    } else {
        1.0
    };
    Some((v * mult) as i64)
}

fn sort_value(s: &str, col: usize) -> Option<i64> {
    if col == COL_UPTIME {
        parse_uptime_seconds(s)
    } else if is_size_col(col) {
        parse_size_bytes(s)
    } else {
        try_parse_number(s)
    }
}

pub fn parse_uptime_seconds(s: &str) -> Option<i64> {
    let t = trim(s);
    if t.is_empty() {
        return None;
    }
    let mut days = 0i64;
    let mut h = 0i64;
    let mut m = 0i64;
    let mut sec = 0i64;
    let mut have_days = false;
    let mut have_time = false;
    if let Some(dn) = t.find("дн").or_else(|| t.find("д.")) {
        let mut i = dn;
        while i > 0 && (t.as_bytes()[i - 1] == b' ' || t.as_bytes()[i - 1] == b'\t') {
            i -= 1;
        }
        let mut start = i;
        while start > 0 && t.as_bytes()[start - 1].is_ascii_digit() {
            start -= 1;
        }
        if start < i {
            days = t[start..i].parse().unwrap_or(0);
            have_days = true;
        }
    }
    let bytes = t.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let sl = &t[i..];
            let digits: String = sl.chars().take_while(|c| c.is_ascii_digit()).collect();
            let after = i + digits.len();
            if after < bytes.len() && bytes[after] == b':' {
                let rest = &t[after + 1..];
                let mm: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                let p2 = after + 1 + mm.len();
                if p2 < bytes.len() && bytes[p2] == b':' {
                    let rest2 = &t[p2 + 1..];
                    let ss: String = rest2.chars().take_while(|c| c.is_ascii_digit()).collect();
                    h = digits.parse().unwrap_or(0);
                    m = mm.parse().unwrap_or(0);
                    sec = ss.parse().unwrap_or(0);
                    have_time = true;
                    break;
                }
            }
            i = after.max(i + 1);
        } else {
            i += 1;
        }
    }
    if !have_days && !have_time {
        return None;
    }
    Some(days * 86400 + h * 3600 + m * 60 + sec)
}

pub unsafe fn sort_view() {
    let a = app();
    if a.sort_col < 0 || a.sort_col >= COL_COUNT as i32 {
        return;
    }
    let col = a.sort_col as usize;
    let asc = a.sort_asc;
    let rows = &a.rows;
    a.view.sort_by(|ia, ib| {
        let sa = &rows[*ia][col];
        let sb = &rows[*ib][col];
        let na = sort_value(sa, col);
        let nb = sort_value(sb, col);
        // Rows without a value go first, both values are compared as text
        // when they are equal, so the order does not depend on the sort pass.
        let mut ord = match (na, nb) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => std::cmp::Ordering::Equal,
        };
        if ord == std::cmp::Ordering::Equal {
            ord = lower_text(sa).cmp(&lower_text(sb));
        }
        if !asc {
            ord = ord.reverse();
        }
        if ord == std::cmp::Ordering::Equal {
            ia.cmp(ib)
        } else {
            ord
        }
    });
    update_sort_arrows();
    let a = app();
    SendMessageW(a.list, LVM_SETITEMCOUNT, a.view.len(), (LVSICF_NOSCROLL | LVSICF_NOINVALIDATEALL) as isize);
    InvalidateRect(a.list, std::ptr::null(), 1);
}

unsafe fn update_sort_arrows() {
    let a = app();
    let header = SendMessageW(a.list, LVM_GETHEADER, 0, 0) as HWND;
    if header.is_null() {
        return;
    }
    let count = SendMessageW(header, HDM_GETITEMCOUNT, 0, 0) as i32;
    for c in 0..count {
        let mut hdi: HDITEMW = std::mem::zeroed();
        hdi.mask = HDI_FORMAT;
        SendMessageW(header, HDM_GETITEMW, c as usize, &mut hdi as *mut _ as isize);
        hdi.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
        if c == a.sort_col {
            hdi.fmt |= if a.sort_asc { HDF_SORTUP } else { HDF_SORTDOWN };
        }
        SendMessageW(header, HDM_SETITEMW, c as usize, &mut hdi as *mut _ as isize);
    }
}

pub unsafe fn apply_filter() {
    let a = app();
    let words = search_words(&get_text(a.search));
    let cols = a.filter_col;
    let vals = a.filter_vals.clone();
    a.view.clear();
    for i in 0..a.rows.len() {
        if row_matches(&a.rows[i], &words, &cols, &vals) {
            a.view.push(i);
        }
    }
    let sort_col = a.sort_col;
    let count = a.view.len();
    let rows_len = a.rows.len();
    if sort_col >= 0 {
        sort_view();
    } else {
        SendMessageW(a.list, LVM_SETITEMCOUNT, count, (LVSICF_NOSCROLL | LVSICF_NOINVALIDATEALL) as isize);
        InvalidateRect(a.list, std::ptr::null(), 1);
    }
    set_text(a.status, &format!("Записей в базе: {}, показано: {}", rows_len, count));
}

pub unsafe fn update_details(r: &Row) {
    const SHOW: [usize; 35] = [
        COL_NAME, COL_PING, COL_IP, COL_UPTIME, COL_CPU, COL_SOCKET, COL_MB, COL_RAMTYPE,
        COL_RAMSIZE, COL_RAMFREQ, COL_RAMSLOTS, COL_DISKMODEL, COL_DISKTYPE, COL_DISKIF,
        COL_DISKSIZE, COL_DISKCNT, COL_GPU, COL_VRAM, COL_MONMODEL, COL_MONDIAG, COL_MONSN,
        COL_OS, COL_OSBUILD, COL_OSBIT, COL_DATE, COL_FILE, COL_DEPT, COL_FIO, COL_POS,
        COL_LOC, COL_PHONE, COL_INV, COL_SERIAL, COL_NOTE, COL_NR,
    ];
    let mut text = String::new();
    for c in SHOW {
        text.push_str(&format!("{}: {}\r\n", COLS[c].title, r[c]));
    }
    set_text(app().details, &text);
}

pub unsafe fn load_row_into_fields(r: &Row) {
    const MAP: [usize; 9] = [COL_DEPT, COL_FIO, COL_POS, COL_LOC, COL_NAME, COL_PHONE, COL_INV, COL_SERIAL, COL_NOTE];
    let a = app();
    for i in 0..9 {
        set_text(a.edits[i], &r[MAP[i]]);
    }
}

pub unsafe fn clear_fields() {
    let a = app();
    for i in 0..9 {
        set_text(a.edits[i], "");
    }
}

pub unsafe fn on_selection_changed() {
    let a = app();
    let idx = selected_row();
    if idx < 0 {
        clear_fields();
        set_text(app().details, "");
        return;
    }
    let row = a.rows[idx as usize].clone();
    load_row_into_fields(&row);
    update_details(&row);
}

fn import_report(path: &std::path::Path) {
    let mut r = new_row();
    if report::parse_report_file(path, &mut r).is_err() {
        return;
    }
    let idx = find_row(&r[COL_NAME]);
    if idx >= 0 {
        let a = app();
        let dst = &mut a.rows[idx as usize];
        for c in COL_PING..=COL_FILE {
            if c == COL_PING {
                continue;
            }
            if !r[c].is_empty() {
                dst[c] = r[c].clone();
            }
        }
        if dst[COL_DATE].is_empty() {
            dst[COL_DATE] = r[COL_DATE].clone();
        }
        let mut dst = dst.clone();
        report::apply_reference_lookups(&mut dst);
        a.rows[idx as usize] = dst.clone();
        db_save_row(&dst);
    } else {
        let nr = db_next_number();
        r[COL_NR] = nr.to_string();
        report::apply_reference_lookups(&mut r);
        db_save_row(&r);
        app().rows.push(r);
    }
}

pub unsafe fn import_reports_from_dir() {
    begin_busy();
    let dir = report_dir();
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = lower_text(&e.file_name().to_string_lossy());
            if (name.starts_with("report_") || name.starts_with("report ")) && name.ends_with(".txt") {
                files.push(e.path());
            }
        }
    }
    files.sort();
    if files.is_empty() {
        show_message(&format!("В папке репортов «{}» нет файлов report*.txt. Папка задаётся в настройках.", dir.display()), "Импорт репортов", MB_ICONINFORMATION);
        end_busy();
        return;
    }
    let mut count = 0;
    let mut failed: Vec<String> = Vec::new();
    progress_show(true);
    progress_set(0, files.len() as i32, "Импорт репортов");
    for (k, f) in files.iter().enumerate() {
        let mut probe = new_row();
        if report::parse_report_file(f, &mut probe).is_ok() {
            import_report(f);
            count += 1;
        } else {
            failed.push(file_name_of(f));
        }
        progress_set((k + 1) as i32, files.len() as i32, "Импорт репортов");
    }
    progress_show(false);
    reload_all();
    status(&format!("Импортировано репортов: {}", count));
    let mut msg = format!("Импортировано отчётов: {}", count);
    if !failed.is_empty() {
        msg.push_str(&format!("\nНе прочитано файлов: {}\n{}", failed.len(), failed.join("\n")));
    }
    show_message(&msg, "Импорт репортов", MB_ICONINFORMATION);
    end_busy();
}

pub unsafe fn import_selected_report() {
    if !begin_busy() {
        return;
    }
    let idx = selected_row();
    if idx < 0 {
        show_message("Выберите строку в таблице", "Импорт репорта", MB_ICONINFORMATION);
        end_busy();
        return;
    }
    let a = app();
    let name = a.rows[idx as usize][COL_NAME].clone();
    let file = a.rows[idx as usize][COL_FILE].clone();
    let dir = report_dir();
    let path = report::find_report_for_pc(&dir, &name, &file);
    match path {
        None => {
            show_message(
                &format!("Репорт для «{}» не найден в папке репортов", name),
                "Импорт репорта",
                MB_ICONINFORMATION,
            );
            end_busy();
        }
        Some(p) => {
            import_report(&p);
            reload_all();
            status(&format!("Репорт «{}» импортирован", name));
            end_busy();
        }
    }
}

pub unsafe fn save_fields() {
    let idx = selected_row();
    if idx < 0 {
        show_message("Выберите строку в таблице", "Сохранение", MB_ICONINFORMATION);
        return;
    }
    const MAP: [usize; 9] = [COL_DEPT, COL_FIO, COL_POS, COL_LOC, COL_NAME, COL_PHONE, COL_INV, COL_SERIAL, COL_NOTE];
    let a = app();
    for i in 0..9 {
        let v = get_text(a.edits[i]);
        a.rows[idx as usize][MAP[i]] = v;
    }
    if a.rows[idx as usize][COL_NAME].is_empty() {
        show_message("Имя ПК не может быть пустым", "Сохранение", MB_ICONWARNING);
        return;
    }
    if a.rows[idx as usize][COL_NR].is_empty() {
        let nr = db_next_number();
        a.rows[idx as usize][COL_NR] = nr.to_string();
    }
    let row = a.rows[idx as usize].clone();
    db_save_row(&row);
    refresh_list_keep_selection(idx);
    status(&format!("Сохранено: {}", row[COL_NAME]));
}

pub unsafe fn add_pc() {
    let mut name = String::new();
    if !dialogs::prompt_text("Добавить ПК", "Введите имя компьютера:", &mut name) {
        return;
    }
    let n = trim(&name);
    if n.is_empty() {
        return;
    }
    if find_row(&n) >= 0 {
        show_message("Такой ПК уже есть в базе", "Добавить ПК", MB_ICONINFORMATION);
        return;
    }
    let mut r = new_row();
    r[COL_NAME] = n.clone();
    let nr = db_next_number();
    r[COL_NR] = nr.to_string();
    db_insert_pc_if_missing(&n);
    db_save_row(&r);
    let a = app();
    a.rows.push(r);
    let idx = a.rows.len() as i32 - 1;
    set_text(a.search, "");
    for i in 0..3 {
        a.filter_vals[i].clear();
        a.filter_col[i] = -1;
        SendMessageW(a.filter[i], CB_SETCURSEL, 0, 0);
    }
    update_filter_buttons();
    refresh_list_keep_selection(idx);
    let a = app();
    for i in 0..a.view.len() {
        if a.view[i] as i32 == idx {
            let item = LVITEMW {
                mask: LVIF_STATE,
                iItem: i as i32,
                iSubItem: 0,
                state: (LVIS_SELECTED | LVIS_FOCUSED) as u32,
                stateMask: (LVIS_SELECTED | LVIS_FOCUSED) as u32,
                ..std::mem::zeroed()
            };
            SendMessageW(a.list, LVM_SETITEMSTATE, i, &item as *const _ as isize);
            SendMessageW(a.list, LVM_ENSUREVISIBLE, i, 0);
            SetFocus(a.list);
            break;
        }
    }
    status(&format!("Добавлен ПК: {}", n));
}

pub unsafe fn delete_selected() {
    let a = app();
    let mut names: Vec<String> = Vec::new();
    let mut i = -1isize;
    loop {
        i = SendMessageW(a.list, LVM_GETNEXTITEM, i as usize, LVNI_SELECTED as isize);
        if i < 0 {
            break;
        }
        if (i as usize) < a.view.len() {
            names.push(a.rows[a.view[i as usize]][COL_NAME].clone());
        }
    }
    if names.is_empty() {
        return;
    }
    let msg = format!("Удалить из базы: {} запись(ей)?", names.len());
    if !confirm(&msg, "Удаление") {
        return;
    }
    for n in &names {
        db_delete_pc(n);
        if let Some(pos) = a.rows.iter().position(|r| iequals(&r[COL_NAME], n)) {
            a.rows.remove(pos);
        }
    }
    refresh_list_keep_selection(-1);
}

unsafe fn confirm(text: &str, title: &str) -> bool {
    let a = app();
    let t = wz(text);
    let c = wz(title);
    MessageBoxW(a.main, t.as_ptr(), c.as_ptr(), MB_ICONQUESTION | MB_YESNO) == IDYES
}

pub unsafe fn open_selected_report() {
    let idx = selected_row();
    if idx < 0 {
        return;
    }
    let a = app();
    let r = &a.rows[idx as usize];
    let dir = report_dir();
    let path = report::find_report_for_pc(&dir, &r[COL_NAME], &r[COL_FILE]);
    match path {
        Some(p) => {
            let op = wz("open");
            let f = wz(&p.to_string_lossy());
            ShellExecuteW(a.main, op.as_ptr(), f.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
        }
        None => {
            show_message("Репорт для этого ПК не найден в папке репортов", "Репорт", MB_ICONINFORMATION);
        }
    }
}

pub unsafe fn show_report_in_total_commander() {
    let idx = selected_row();
    if idx < 0 {
        return;
    }
    let a = app();
    let r = &a.rows[idx as usize];
    let name = r[COL_NAME].clone();
    let stored = r[COL_FILE].clone();
    let dir = report_dir();
    let Some(report) = report::find_report_for_pc(&dir, &name, &stored) else {
        show_message("Репорт для этого ПК не найден в папке репортов", "Репорт", MB_ICONINFORMATION);
        return;
    };
    let configured = std::path::PathBuf::from(&a.set.tc_path);
    let tc = if file_exists(&configured) {
        configured
    } else {
        const CANDIDATES: [&str; 7] = [
            "C:\\Program Files\\totalcmd\\TOTALCMD64.EXE",
            "C:\\Program Files\\totalcmd\\TOTALCMD.EXE",
            "C:\\Program Files (x86)\\totalcmd\\TOTALCMD.EXE",
            "C:\\totalcmd\\TOTALCMD64.EXE",
            "C:\\totalcmd\\TOTALCMD.EXE",
            "C:\\Total Commander\\TOTALCMD64.EXE",
            "C:\\Total Commander\\TOTALCMD.EXE",
        ];
        CANDIDATES
            .iter()
            .map(|c| std::path::PathBuf::from(*c))
            .find(|p| file_exists(p))
            .unwrap_or_default()
    };
    if tc.as_os_str().is_empty() {
        show_message("Total Commander не найден. Укажите путь в настройках.", "Total Commander", MB_ICONINFORMATION);
        return;
    }
    // New window every time (/N), right panel active (/P=R), the path goes to the
    // right panel (/R=) and the cursor is put on the file (/A) without opening it.
    let params = format!("/N /A /P=R /R={}", quote_arg(&report.to_string_lossy()));
    let op = wz("open");
    let file = wz(&tc.to_string_lossy());
    let par = wz(&params);
    ShellExecuteW(a.main, op.as_ptr(), file.as_ptr(), par.as_ptr(), std::ptr::null(), SW_SHOWNORMAL);
    status(&format!("Total Commander: {}", file_name_of(&report)));
}

pub unsafe fn begin_busy() -> bool {
    let a = app();
    if a.busy {
        return false;
    }
    a.busy = true;
    true
}

pub unsafe fn end_busy() {
    app().busy = false;
}

pub unsafe fn ping_rows(rows: &[usize]) {
    let a = app();
    let mut names = Vec::new();
    for idx in rows {
        if !a.rows[*idx][COL_NAME].is_empty() {
            names.push(a.rows[*idx][COL_NAME].clone());
        }
    }
    start_check_job(names, false, false, 8);
}

pub unsafe fn uptime_selected() {
    let a = app();
    let mut rows = Vec::new();
    let mut i = -1isize;
    loop {
        i = SendMessageW(a.list, LVM_GETNEXTITEM, i as usize, LVNI_SELECTED as isize);
        if i < 0 {
            break;
        }
        if (i as usize) < a.view.len() {
            rows.push(a.view[i as usize]);
        }
    }
    if rows.is_empty() {
        for k in 0..a.rows.len() {
            rows.push(k);
        }
    }
    let mut names = Vec::new();
    for idx in rows {
        if !a.rows[idx][COL_NAME].is_empty() {
            names.push(a.rows[idx][COL_NAME].clone());
        }
    }
    start_check_job(names, true, false, 8);
}

pub unsafe fn start_check_job(names: Vec<String>, with_uptime: bool, auto_mode: bool, threads: i32) {
    let a = app();
    if names.is_empty() || a.job.is_some() {
        return;
    }
    let n = names.len();
    let shared = Arc::new(JobShared {
        names,
        done: (0..n).map(|_| std::sync::atomic::AtomicBool::new(false)).collect(),
        ping_ok: (0..n).map(|_| std::sync::atomic::AtomicBool::new(false)).collect(),
        uptime: Mutex::new(vec![String::new(); n]),
        next: std::sync::atomic::AtomicUsize::new(0),
        online: std::sync::atomic::AtomicI32::new(0),
        uptime_count: std::sync::atomic::AtomicI32::new(0),
        total: n,
        with_uptime,
        auto_mode,
    });
    let threads = threads.clamp(1, 16);
    let mut handles = Vec::new();
    for _ in 0..threads {
        let s = shared.clone();
        handles.push(thread::spawn(move || loop {
            let i = s.next.fetch_add(1, Ordering::SeqCst);
            if i >= s.total {
                break;
            }
            let name = s.names[i].clone();
            let ok = sysinfo::ping_host(&name);
            if ok {
                s.online.fetch_add(1, Ordering::SeqCst);
                if s.with_uptime {
                    let up = sysinfo::uptime_of_host(&name);
                    if !up.is_empty() {
                        s.uptime.lock().unwrap()[i] = up;
                        s.uptime_count.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
            s.ping_ok[i].store(ok, Ordering::SeqCst);
            s.done[i].store(true, Ordering::SeqCst);
        }));
    }
    a.job = Some(JobHandle {
        shared,
        threads: handles,
        applied: vec![false; n],
        applied_count: 0,
        shown: -1,
    });
    let what = if with_uptime { "Проверка пинга и времени работы" } else { "Пинг" };
    progress_show(true);
    progress_set(0, n as i32, what);
    SetTimer(a.main, IDT_PROG, 250, None);
}

pub unsafe fn stop_check_job() {
    let a = app();
    KillTimer(a.main, IDT_PROG);
    if let Some(job) = a.job.take() {
        // Drop threads without joining — workers hold Arc<JobShared> and finish
        // independently; joining them here would block the UI thread for up to
        // the full per-host timeout (ping: 8 s, uptime: 45 s).
        drop(job.threads);
        let total = job.shared.total;
        let online = job.shared.online.load(Ordering::SeqCst);
        let uptime_count = job.shared.uptime_count.load(Ordering::SeqCst);
        progress_show(false);
        if job.shared.auto_mode {
            status(&format!(
                "Автопроверка: доступно {} из {}, время работы получено {}",
                online, total, uptime_count
            ));
        } else if job.shared.with_uptime {
            status(&format!("Время работы получено для {} из {}", uptime_count, total));
        } else {
            status(&format!("Пинг: доступно {} из {}", online, total));
        }
    } else {
        progress_show(false);
    }
    let sel = selected_row();
    refresh_list_keep_selection(sel);
}

pub unsafe fn job_tick() {
    let mut batch: Vec<(usize, bool, String)> = Vec::new();
    {
        let a = app();
        let job = match a.job.as_ref() {
            Some(j) => j,
            None => return,
        };
        let up = job.shared.uptime.lock().unwrap();
        let mut budget = 100;
        for i in 0..job.shared.total {
            if job.applied[i] {
                continue;
            }
            if job.shared.done[i].load(Ordering::SeqCst) {
                batch.push((i, job.shared.ping_ok[i].load(Ordering::SeqCst), up[i].clone()));
                budget -= 1;
                if budget == 0 {
                    break;
                }
            }
        }
    }
    for (i, ok, upt) in batch {
        let name = app().job.as_ref().unwrap().shared.names[i].clone();
        if let Some(row) = {
            let r = find_row(&name);
            if r >= 0 {
                Some(r as usize)
            } else {
                None
            }
        } {
            let a = app();
            a.rows[row][COL_PING] = if ok { "доступен".into() } else { "недоступен".into() };
            let ping = a.rows[row][COL_PING].clone();
            let up_value = if app().job.as_ref().unwrap().shared.with_uptime && !upt.is_empty() {
                Some(upt.clone())
            } else {
                None
            };
            if let Some(u) = &up_value {
                a.rows[row][COL_UPTIME] = u.clone();
            }
            db_update_pc(&name, "ping", &ping);
            if let Some(u) = &up_value {
                db_update_pc(&name, "uptime", u);
            }
        }
        let a = app();
        if let Some(job) = a.job.as_mut() {
            job.applied[i] = true;
            job.applied_count += 1;
        }
    }
    let (applied, shown, total, what) = {
        let a = app();
        match a.job.as_ref() {
            Some(j) => (
                j.applied_count,
                j.shown,
                j.shared.total,
                if j.shared.with_uptime { "Проверка пинга и времени работы" } else { "Пинг" },
            ),
            None => return,
        }
    };
    if applied as i32 != shown {
        app().job.as_mut().unwrap().shown = applied as i32;
        progress_set(applied as i32, total as i32, what);
        InvalidateRect(app().list, std::ptr::null(), 1);
    }
    if applied >= total {
        stop_check_job();
    }
}

pub unsafe fn start_auto_check() {
    let a = app();
    let mut names = Vec::new();
    for r in &a.rows {
        if !r[COL_NAME].is_empty() {
            names.push(r[COL_NAME].clone());
        }
    }
    start_check_job(names, true, true, 8);
}

pub unsafe fn auto_tick() {
    let a = app();
    if !a.set.auto_check || a.job.is_some() {
        return;
    }
    let mut st: SYSTEMTIME = std::mem::zeroed();
    windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
    if st.wHour < 7 || st.wHour > 17 {
        return;
    }
    if a.auto_last_hour == st.wHour as i32 {
        return;
    }
    a.auto_last_hour = st.wHour as i32;
    start_auto_check();
}

pub unsafe fn request_ad() {
    if !begin_busy() {
        return;
    }
    let a = app();
    let mut rows = Vec::new();
    let mut i = -1isize;
    loop {
        i = SendMessageW(a.list, LVM_GETNEXTITEM, i as usize, LVNI_SELECTED as isize);
        if i < 0 {
            break;
        }
        if (i as usize) < a.view.len() {
            rows.push(a.view[i as usize]);
        }
    }
    if rows.is_empty() {
        for k in 0..a.rows.len() {
            rows.push(k);
        }
    }
    let mut script = std::path::PathBuf::from(&a.set.ad_script);
    if !file_exists(&script) {
        script = join_path(&exe_dir(), "ad_lookup.ps1");
    }
    if !file_exists(&script) {
        show_message("Не найден ad_lookup.ps1. Укажите путь в настройках.", "AD", MB_ICONWARNING);
        end_busy();
        return;
    }
    let exceptions = sysinfo::load_exceptions(&join_path(&exe_dir(), "exceptions.txt"));
    let excepted = |host: &str, user: &str| -> bool {
        exceptions.iter().any(|(h, u)| iequals(h, host) && (u.is_empty() || iequals(u, user)))
    };
    let mut ok_count = 0;
    let mut mism = 0;
    let mut skipped = 0;
    let mut problems = String::new();
    progress_show(true);
    progress_set(0, rows.len() as i32, "Запрос AD");
    for (k, idx) in rows.iter().enumerate() {
        let name = app().rows[*idx][COL_NAME].clone();
        progress_set(k as i32, rows.len() as i32, "Запрос AD");
        let info = sysinfo::ad_lookup(&script, &name);
        if !info.ok || info.user_disabled {
            skipped += 1;
            continue;
        }
        if info.name_mismatch && !excepted(&name, &info.login) {
            mism += 1;
            problems.push_str(&format!("{}: в AD числится за {}\n", name, info.login));
            continue;
        }
        let a = app();
        let r = &mut a.rows[*idx];
        if !info.fio.is_empty() {
            r[COL_FIO] = info.fio.clone();
        }
        if !info.dept.is_empty() {
            r[COL_DEPT] = info.dept.clone();
        }
        if !info.pos.is_empty() {
            r[COL_POS] = info.pos.clone();
        }
        if !info.loc.is_empty() {
            r[COL_LOC] = info.loc.clone();
        }
        if !info.phone.is_empty() {
            r[COL_PHONE] = info.phone.clone();
        }
        if !info.os.is_empty() {
            r[COL_OS] = info.os.clone();
        }
        if !info.osbuild.is_empty() {
            r[COL_OSBUILD] = info.osbuild.clone();
        }
        if r[COL_NR].is_empty() {
            let nr = db_next_number();
            r[COL_NR] = nr.to_string();
        }
        let row = r.clone();
        db_save_row(&row);
        ok_count += 1;
    }
    progress_set(rows.len() as i32, rows.len() as i32, "Запрос AD");
    progress_show(false);
    let keep = selected_row();
    refresh_list_keep_selection(keep);
    let mut msg = format!(
        "Обновлено из AD: {}\nНе найдено/отключено: {}\nНесовпадение имени ПК: {}",
        ok_count, skipped, mism
    );
    if !problems.is_empty() {
        msg.push_str(&format!("\n\n{}\nДобавьте такие пары в exceptions.txt", problems));
    }
    show_message(&msg, "Запрос данных из AD", MB_ICONINFORMATION);
    end_busy();
}

pub unsafe fn do_import() {
    if !begin_busy() {
        return;
    }
    let a = app();
    let mut file = [0u16; 2048];
    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = a.main;
    let filter = wz("Таблицы (*.xlsx;*.xls;*.csv;*.txt)\0*.xlsx;*.xls;*.csv;*.txt\0Все файлы (*.*)\0*.*\0");
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = 2048;
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
    if GetOpenFileNameW(&mut ofn) == 0 {
        end_busy();
        return;
    }
    let len = file.iter().position(|c| *c == 0).unwrap_or(0);
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&file[..len]));
    match io::import_rows(&path) {
        Err(e) => show_message(&e, "Импорт", MB_ICONWARNING),
        Ok(in_rows) => {
            let mut added = 0;
            let mut updated = 0;
            for r in in_rows {
                let idx = find_row(&r[COL_NAME]);
                if idx >= 0 {
                    let a = app();
                    let dst = &mut a.rows[idx as usize];
                    for c in 0..COL_COUNT {
                        if !r[c].is_empty() {
                            dst[c] = r[c].clone();
                        }
                    }
                    if dst[COL_NR].is_empty() {
                        let nr = db_next_number();
                        dst[COL_NR] = nr.to_string();
                    }
                    let dst = dst.clone();
                    db_save_row(&dst);
                    updated += 1;
                } else {
                    let mut r = r;
                    if r[COL_NR].is_empty() {
                        let nr = db_next_number();
                        r[COL_NR] = nr.to_string();
                    }
                    db_save_row(&r);
                    app().rows.push(r);
                    added += 1;
                }
            }
            reload_all();
            show_message(&format!("Добавлено: {}, обновлено: {}", added, updated), "Импорт", MB_ICONINFORMATION);
        }
    }
    end_busy();
}

pub unsafe fn do_export() {
    if !begin_busy() {
        return;
    }
    let a = app();
    let mut file = [0u16; 2048];
    for (i, c) in "pcbase".encode_utf16().enumerate() {
        file[i] = c;
    }
    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = a.main;
    let filter = wz("Excel (*.xlsx)\0*.xlsx\0Excel 97-2003 (*.xls)\0*.xls\0CSV (*.csv)\0*.csv\0Текст (*.txt)\0*.txt\0");
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = 2048;
    let ext = wz("xlsx");
    ofn.lpstrDefExt = ext.as_ptr();
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
    if GetSaveFileNameW(&mut ofn) == 0 {
        end_busy();
        return;
    }
    let len = file.iter().position(|c| *c == 0).unwrap_or(0);
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&file[..len]));
    let fmt = match ofn.nFilterIndex {
        2 => io::FMT_XLS,
        3 => io::FMT_CSV,
        4 => io::FMT_TXT,
        _ => io::FMT_XLSX,
    };
    let out: Vec<Row> = a.view.iter().map(|i| a.rows[*i].clone()).collect();
    match io::export_rows(&path, fmt, &out) {
        Err(e) => show_message(&e, "Экспорт", MB_ICONWARNING),
        Ok(()) => {
            status(&format!("Экспортировано строк: {}", out.len()));
            show_message("Экспорт выполнен", "Экспорт", MB_ICONINFORMATION);
        }
    }
    end_busy();
}

pub unsafe fn refresh_reference(which: i32, title: &str) {
    if !begin_busy() {
        return;
    }
    let main = app().main as usize;
    let title = title.to_string();
    // The download runs on a worker thread, the window only shows the result.
    status(&format!("{}: загрузка из интернета…", title));
    thread::spawn(move || {
        let res = crate::updatedb::download_reference(which);
        if let Ok(mut g) = crate::updatedb::REF_RESULT.lock() {
            *g = Some((which, res));
        }
        PostMessageW(main as HWND, WM_APP_REF, 0, 0);
    });
}

pub unsafe fn run_reports(all: bool) {
    if !begin_busy() {
        return;
    }
    let a = app();
    let mut names: Vec<String> = Vec::new();
    if all {
        for r in &a.rows {
            names.push(r[COL_NAME].clone());
        }
    } else {
        let mut i = -1isize;
        loop {
            i = SendMessageW(a.list, LVM_GETNEXTITEM, i as usize, LVNI_SELECTED as isize);
            if i < 0 {
                break;
            }
            if (i as usize) < a.view.len() {
                names.push(a.rows[a.view[i as usize]][COL_NAME].clone());
            }
        }
    }
    if names.is_empty() {
        show_message("Выберите ПК в таблице", "Репорт", MB_ICONINFORMATION);
        end_busy();
        return;
    }
    let script = std::path::PathBuf::from(&a.set.script_path);
    if a.set.script_path.is_empty() || !file_exists(&script) {
        show_message("Не найден скрипт report2.cmd. Укажите путь в настройках.", "Репорт", MB_ICONWARNING);
        end_busy();
        return;
    }
    let script_dir = dir_name_of(&script);
    let show_console = a.set.show_console;
    let mut done = 0;
    let mut failed = String::new();
    progress_show(true);
    progress_set(0, names.len() as i32, "Репорты");
    for (k, n) in names.iter().enumerate() {
        let cmd = format!(
            "cmd.exe /c call {} {}",
            quote_arg(&script.to_string_lossy()),
            quote_arg(n)
        );
        let (out, code) = run_process(&cmd, show_console, 300000, Some(&script_dir));
        let dir = report_dir();
        let path = report::find_report_for_pc(&dir, n, "");
        if let Some(p) = path {
            import_report(&p);
            done += 1;
        } else {
            failed.push_str(&format!("{} — нет файла отчёта, код {}\n{}\n", n, code, trim(&out)));
        }
        progress_set((k + 1) as i32, names.len() as i32, "Репорты");
    }
    progress_show(false);
    reload_all();
    let mut msg = format!("Собрано отчётов: {}", done);
    if !failed.is_empty() {
        let cut: String = failed.chars().take(1200).collect();
        msg.push_str(&format!("\nНе получилось:\n{}", cut));
    }
    show_message(&msg, "Репорт", MB_ICONINFORMATION);
    end_busy();
}

