// Table actions: filter, sort, import/export, ping and uptime checks.
#![allow(dead_code)]

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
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

const FILTER_COLS: [usize; 3] = [COL_DEPT, COL_POS, COL_LOC];

pub fn row_matches_filters(r: &Row) -> bool {
    unsafe {
        let a = app();
        let q = trim(&get_text(a.search));
        if !q.is_empty() {
            let mut found = false;
            for c in 0..COL_COUNT {
                if icontains(&r[c], &q) {
                    found = true;
                    break;
                }
            }
            if !found {
                return false;
            }
        }
        for i in 0..3 {
            let col = a.filter_col[i];
            if col < 0 || col >= COL_COUNT as i32 {
                continue;
            }
            if a.filter_vals[i].is_empty() {
                continue;
            }
            if !a.filter_vals[i].contains(&r[col as usize]) {
                return false;
            }
        }
    }
    true
}

pub fn update_filter_buttons() {
    unsafe {
        let a = app();
        for i in 0..3 {
            let mut t = "\u{25BE}".to_string();
            if !a.filter_vals[i].is_empty() {
                t.push_str(&format!(" {}", a.filter_vals[i].len()));
            }
            set_text(a.filter_btn[i], &t);
        }
    }
}

pub fn fill_filter_combos() {
    unsafe {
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
}

fn try_parse_number(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<i64>().ok()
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

pub fn sort_view() {
    unsafe {
        let a = app();
        if a.sort_col < 0 || a.sort_col >= COL_COUNT as i32 {
            return;
        }
        let col = a.sort_col as usize;
        let asc = a.sort_asc;
        let rows = &a.rows;
        let uptime = col == COL_UPTIME;
        a.view.sort_by(|ia, ib| {
            let sa = &rows[*ia][col];
            let sb = &rows[*ib][col];
            let na = if uptime { parse_uptime_seconds(sa) } else { try_parse_number(sa) };
            let nb = if uptime { parse_uptime_seconds(sb) } else { try_parse_number(sb) };
            let mut ord = match (na, nb) {
                (Some(x), Some(y)) => x.cmp(&y),
                _ => sa.to_lowercase().cmp(&sb.to_lowercase()),
            };
            if !asc {
                ord = ord.reverse();
            }
            if ord == std::cmp::Ordering::Equal {
                ia.cmp(ib)
            } else {
                ord
            }
        });
    }
    update_sort_arrows();
    unsafe {
        let a = app();
        SendMessageW(a.list, LVM_SETITEMCOUNT, a.view.len(), (LVSICF_NOSCROLL | LVSICF_NOINVALIDATEALL) as isize);
        InvalidateRect(a.list, std::ptr::null(), 1);
    }
}

fn update_sort_arrows() {
    unsafe {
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
}

pub fn apply_filter() {
    unsafe {
        let a = app();
        a.view.clear();
        for i in 0..a.rows.len() {
            if row_matches_filters(&a.rows[i]) {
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
}

pub fn update_details(r: &Row) {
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
    unsafe {
        set_text(app().details, &text);
    }
}

pub fn load_row_into_fields(r: &Row) {
    const MAP: [usize; 9] = [COL_DEPT, COL_FIO, COL_POS, COL_LOC, COL_NAME, COL_PHONE, COL_INV, COL_SERIAL, COL_NOTE];
    unsafe {
        let a = app();
        for i in 0..9 {
            set_text(a.edits[i], &r[MAP[i]]);
        }
    }
}

pub fn clear_fields() {
    unsafe {
        let a = app();
        for i in 0..9 {
            set_text(a.edits[i], "");
        }
    }
}

pub fn on_selection_changed() {
    unsafe {
        let a = app();
        let idx = selected_row();
        if idx < 0 {
            clear_fields();
            unsafe { set_text(app().details, ""); }
            return;
        }
        let row = a.rows[idx as usize].clone();
        load_row_into_fields(&row);
        update_details(&row);
    }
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

pub fn import_reports_from_dir() {
    begin_busy();
    let dir = report_dir();
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = lower_ascii(&e.file_name().to_string_lossy());
            if name.starts_with("report_") && name.ends_with(".txt") {
                files.push(e.path());
            }
        }
    }
    if files.is_empty() {
        show_message("В папке репортов нет файлов report_*.txt", "Импорт репортов", MB_ICONINFORMATION);
        end_busy();
        return;
    }
    let mut count = 0;
    progress_show(true);
    progress_set(0, files.len() as i32, "Импорт репортов");
    for (k, f) in files.iter().enumerate() {
        let mut probe = new_row();
        if report::parse_report_file(f, &mut probe).is_ok() {
            import_report(f);
            count += 1;
        }
        progress_set((k + 1) as i32, files.len() as i32, "Импорт репортов");
    }
    progress_show(false);
    reload_all();
    status(&format!("Импортировано репортов: {}", count));
    show_message(&format!("Импортировано отчётов: {}", count), "Импорт репортов", MB_ICONINFORMATION);
    end_busy();
}

pub fn save_fields() {
    unsafe {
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
}

pub fn add_pc() {
    unsafe {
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
}

pub fn delete_selected() {
    unsafe {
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
    }
    refresh_list_keep_selection(-1);
}

fn confirm(text: &str, title: &str) -> bool {
    unsafe {
        let a = app();
        let t = wz(text);
        let c = wz(title);
        MessageBoxW(a.main, t.as_ptr(), c.as_ptr(), MB_ICONQUESTION | MB_YESNO) == IDYES
    }
}

pub fn open_selected_report() {
    unsafe {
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
}

pub fn show_report_in_total_commander() {
    unsafe {
        let idx = selected_row();
        if idx < 0 {
            return;
        }
        let a = app();
        let r = a.rows[idx as usize].clone();
        let dir = report_dir();
        let path = report::find_report_for_pc(&dir, &r[COL_NAME], &r[COL_FILE]);
        let mut tc = std::path::PathBuf::from(&a.set.tc_path);
        if !file_exists(&tc) {
            let candidates = [
                "C:\\Program Files\\totalcmd\\TOTALCMD64.EXE",
                "C:\\Program Files\\totalcmd\\TOTALCMD.EXE",
                "C:\\Program Files (x86)\\totalcmd\\TOTALCMD.EXE",
                "C:\\totalcmd\\TOTALCMD64.EXE",
                "C:\\Total Commander\\TOTALCMD64.EXE",
            ];
            tc = std::path::PathBuf::new();
            for c in candidates {
                let p = std::path::PathBuf::from(c);
                if file_exists(&p) {
                    tc = p;
                    break;
                }
            }
        }
        if !file_exists(&tc) {
            show_message("Total Commander не найден. Укажите путь в настройках.", "Total Commander", MB_ICONINFORMATION);
            return;
        }
        let cmd = format!("{} /O /T /R={}", quote_arg(&tc.to_string_lossy()), quote_arg(&dir.to_string_lossy()));
        run_process(&cmd, false, 5000, None);
        if let Some(p) = path {
            let name = file_name_of(&p);
            copy_to_clipboard(&name);
            status(&format!("Имя файла скопировано: {}", name));
        }
    }
}

pub fn begin_busy() -> bool {
    let a = app();
    if a.busy {
        return false;
    }
    a.busy = true;
    unsafe { MessageBeep(MB_ICONASTERISK); }
    true
}

pub fn end_busy() {
    app().busy = false;
}

pub fn ping_rows(rows: &[usize]) {
    let a = app();
    let mut names = Vec::new();
    for idx in rows {
        if !a.rows[*idx][COL_NAME].is_empty() {
            names.push(a.rows[*idx][COL_NAME].clone());
        }
    }
    start_check_job(names, false, false, 8);
}

pub fn uptime_selected() {
    unsafe {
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
}

pub fn start_check_job(names: Vec<String>, with_uptime: bool, auto_mode: bool, threads: i32) {
    unsafe {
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
}

pub fn stop_check_job() {
    unsafe {
        let a = app();
        KillTimer(a.main, IDT_PROG);
        if let Some(job) = a.job.take() {
            for t in job.threads {
                let _ = t.join();
            }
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
        InvalidateRect(a.list, std::ptr::null(), 1);
    }
}

pub fn job_tick() {
    let mut batch: Vec<(usize, bool, String)> = Vec::new();
    let mut total = 0usize;
    let mut with_uptime = false;
    {
        let a = app();
        let job = match a.job.as_ref() {
            Some(j) => j,
            None => return,
        };
        total = job.shared.total;
        with_uptime = job.shared.with_uptime;
        let up = job.shared.uptime.lock().unwrap();
        let mut budget = 100;
        for i in 0..total {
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
            let up_value = if with_uptime && !upt.is_empty() {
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
    let (applied, shown, what) = {
        let a = app();
        match a.job.as_ref() {
            Some(j) => (j.applied_count, j.shown, if j.shared.with_uptime { "Проверка пинга и времени работы" } else { "Пинг" }),
            None => return,
        }
    };
    if applied as i32 != shown {
        app().job.as_mut().unwrap().shown = applied as i32;
        progress_set(applied as i32, total as i32, what);
        unsafe {
            InvalidateRect(app().list, std::ptr::null(), 1);
        }
    }
    if applied >= total {
        stop_check_job();
    }
}

pub fn start_auto_check() {
    let a = app();
    let mut names = Vec::new();
    for r in &a.rows {
        if !r[COL_NAME].is_empty() {
            names.push(r[COL_NAME].clone());
        }
    }
    start_check_job(names, true, true, 8);
}

pub fn auto_tick() {
    unsafe {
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
    }
    start_auto_check();
}

pub fn request_ad() {
    if !begin_busy() {
        return;
    }
    unsafe {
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
    }
    end_busy();
}

pub fn do_import() {
    if !begin_busy() {
        return;
    }
    unsafe {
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
    }
    end_busy();
}

pub fn do_export() {
    if !begin_busy() {
        return;
    }
    unsafe {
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
    }
    end_busy();
}

pub fn refresh_reference(which: i32, title: &str) {
    let n = db_refresh_reference(which);
    let info = db_reference_info(which);
    let msg = format!("{}\nЗаписей: {}\nИзменено: {}", title, info, n);
    show_message(&msg, title, MB_ICONINFORMATION);
}

pub fn run_reports(all: bool) {
    if !begin_busy() {
        return;
    }
    unsafe {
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
    }
    end_busy();
}

#[allow(dead_code)]
fn _filter_cols(_: [usize; 3]) {}
