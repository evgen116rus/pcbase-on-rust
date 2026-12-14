// Shared application state and helpers.
#![allow(dead_code)]

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::*;

const CF_UNICODETEXT: u32 = 13;

pub fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::common::*;
use crate::db::*;

// Control ids
pub const IDC_REPDIR: i32 = 1001;
pub const IDC_SCRIPT: i32 = 1003;
pub const IDC_SETTINGS: i32 = 1005;
pub const IDC_BTN_BASE: i32 = 1100;
pub const IDC_REP_SEL: i32 = IDC_BTN_BASE;
pub const IDC_REP_ALL: i32 = IDC_BTN_BASE + 1;
pub const IDC_IMP_REPORTS: i32 = IDC_BTN_BASE + 2;
pub const IDC_IMP_SEL_REPORT: i32 = IDC_BTN_BASE + 15;
pub const IDC_PING_SEL: i32 = IDC_BTN_BASE + 3;
pub const IDC_PING_ALL: i32 = IDC_BTN_BASE + 4;
pub const IDC_UPTIME: i32 = IDC_BTN_BASE + 5;
pub const IDC_AD: i32 = IDC_BTN_BASE + 6;
pub const IDC_IMPORT: i32 = IDC_BTN_BASE + 7;
pub const IDC_EXPORT: i32 = IDC_BTN_BASE + 8;
pub const IDC_REF_SOCK: i32 = IDC_BTN_BASE + 9;
pub const IDC_REF_DRIVE: i32 = IDC_BTN_BASE + 10;
pub const IDC_REF_MON: i32 = IDC_BTN_BASE + 11;
pub const IDC_OPEN_REPORT: i32 = IDC_BTN_BASE + 12;
pub const IDC_SHOW_REPORT: i32 = IDC_BTN_BASE + 13;
pub const IDC_CONSOLE: i32 = IDC_BTN_BASE + 14;
pub const IDC_SEARCH: i32 = 1006;
pub const IDC_FILTER1: i32 = 1007;
pub const IDC_FILTER2: i32 = 1008;
pub const IDC_FILTER3: i32 = 1009;
pub const IDC_RESET: i32 = 1010;
pub const IDC_FVAL1: i32 = 1051;
pub const IDC_FVAL2: i32 = 1052;
pub const IDC_FVAL3: i32 = 1053;
pub const IDC_LIST: i32 = 1011;
pub const IDC_SAVE: i32 = 1012;
pub const IDC_ADD: i32 = 1013;
pub const IDC_DEL: i32 = 1014;
pub const IDC_STATUS: i32 = 1015;
pub const IDC_DETAILS: i32 = 1016;
pub const IDC_PROGRESS: i32 = 1017;
pub const IDC_SETS: i32 = 1018;
pub const IDC_E_DEPT: i32 = 1030;
pub const IDC_E_FIO: i32 = 1031;
pub const IDC_E_POS: i32 = 1032;
pub const IDC_E_LOC: i32 = 1033;
pub const IDC_E_NAME: i32 = 1034;
pub const IDC_E_PHONE: i32 = 1035;
pub const IDC_E_INV: i32 = 1036;
pub const IDC_E_SERIAL: i32 = 1037;
pub const IDC_E_NOTE: i32 = 1038;
pub const IDC_GRP_MANUAL: i32 = 1039;
pub const IDC_GRP_DETAILS: i32 = 1040;

pub const IDT_AUTO: usize = 1;
pub const IDT_PROG: usize = 2;
pub const WM_APP_AUTO_DONE: u32 = WM_APP + 1;
pub const WM_APP_UPDATE: u32 = WM_APP + 2;
pub const WM_APP_REF: u32 = WM_APP + 3;

pub struct JobShared {
    pub names: Vec<String>,
    pub done: Vec<AtomicBool>,
    pub ping_ok: Vec<AtomicBool>,
    pub uptime: Mutex<Vec<String>>,
    pub next: AtomicUsize,
    pub online: AtomicI32,
    pub uptime_count: AtomicI32,
    pub total: usize,
    pub with_uptime: bool,
    pub auto_mode: bool,
}

pub struct JobHandle {
    pub shared: Arc<JobShared>,
    pub threads: Vec<JoinHandle<()>>,
    pub applied: Vec<bool>,
    pub applied_count: usize,
    pub shown: i32,
}

pub struct App {
    pub hinst: HINSTANCE,
    pub main: HWND,
    pub list: HWND,
    pub status: HWND,
    pub details: HWND,
    pub progress: HWND,
    pub prog_pos: i32,
    pub prog_total: i32,
    pub edits: [HWND; 9],
    pub filter: [HWND; 3],
    pub filter_btn: [HWND; 3],
    pub search: HWND,
    pub filter_col: [i32; 3],
    pub filter_vals: [BTreeSet<String>; 3],
    pub set: Settings,
    pub rows: Vec<Row>,
    pub view: Vec<usize>,
    pub last_sub_item: i32,
    pub sort_col: i32,
    pub sort_asc: bool,
    pub dark: bool,
    pub bg_brush: HBRUSH,
    pub edit_brush: HBRUSH,
    pub font: HFONT,
    pub font_bold: HFONT,
    pub job: Option<JobHandle>,
    pub auto_last_hour: i32,
    pub busy: bool,
    pub old_font: HFONT,
    pub card1: RECT,
    pub card2: RECT,
}

pub static mut APP: Option<App> = None;

#[allow(static_mut_refs)]
pub fn app() -> &'static mut App {
    unsafe { APP.as_mut().expect("app not ready") }
}

pub fn loword(v: usize) -> u16 {
    (v & 0xFFFF) as u16
}
pub fn hiword(v: usize) -> u16 {
    ((v >> 16) & 0xFFFF) as u16
}

pub unsafe fn get_text(h: HWND) -> String {
    let n = GetWindowTextLengthW(h);
    if n <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; n as usize + 1];
    let got = GetWindowTextW(h, buf.as_mut_ptr(), n + 1);
    w8(&buf[..got as usize])
}

pub unsafe fn set_text(h: HWND, s: &str) {
    let w = wz(s);
    SetWindowTextW(h, w.as_ptr());
}

pub fn status(text: &str) {
    unsafe {
        set_text(app().status, text);
    }
}

pub fn progress_show(show: bool) {
    unsafe {
        let a = app();
        if a.progress.is_null() {
            return;
        }
        ShowWindow(a.progress, if show { SW_SHOW } else { SW_HIDE });
        if !show {
            a.prog_pos = 0;
            SendMessageW(a.progress, PBM_SETPOS, 0, 0);
        }
    }
}

pub fn progress_set(done: i32, total: i32, what: &str) {
    unsafe {
        let a = app();
        if a.progress.is_null() {
            return;
        }
        let total = total.max(1);
        let done = done.max(0).min(total);
        a.prog_total = total;
        a.prog_pos = done;
        SendMessageW(a.progress, PBM_SETRANGE32, 0, total as isize);
        SendMessageW(a.progress, PBM_SETPOS, done as usize, 0);
        InvalidateRect(a.progress, std::ptr::null(), 0);
        let text = format!("{}: обработано {} из {}", what, done, total);
        set_text(a.status, &text);
    }
}

pub fn selected_row() -> i32 {
    unsafe {
        let a = app();
        let idx = SendMessageW(a.list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
        if idx < 0 || idx as usize >= a.view.len() {
            return -1;
        }
        a.view[idx as usize] as i32
    }
}

pub fn find_row(name: &str) -> i32 {
    let a = app();
    for (i, r) in a.rows.iter().enumerate() {
        if iequals(&r[COL_NAME], name) {
            return i as i32;
        }
    }
    -1
}

pub fn cell_text(r: &Row, col: usize, display_index: usize) -> String {
    if col == COL_NR && r[COL_NR].is_empty() {
        return (display_index + 1).to_string();
    }
    r[col].clone()
}

pub fn copy_to_clipboard(text: &str) {
    unsafe {
        let a = app();
        if OpenClipboard(a.main) == 0 {
            status("Буфер обмена недоступен");
            return;
        }
        EmptyClipboard();
        let w = wz(text);
        let bytes = w.len() * std::mem::size_of::<u16>();
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if h.is_null() {
            status("Ошибка GlobalAlloc");
            CloseClipboard();
            return;
        }
        let p = GlobalLock(h);
        if p.is_null() {
            GlobalFree(h);
            status("Ошибка GlobalLock");
            CloseClipboard();
            return;
        }
        std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p as *mut u8, bytes);
        GlobalUnlock(h);
        if SetClipboardData(CF_UNICODETEXT, h).is_null() {
            status("Ошибка SetClipboardData");
            GlobalFree(h);
        }
        CloseClipboard();
    }
}

pub fn default_report_dir() -> std::path::PathBuf {
    let d = join_path(&exe_dir(), "reports");
    if dir_exists(&d) {
        d
    } else {
        exe_dir()
    }
}

pub fn report_dir() -> std::path::PathBuf {
    let a = app();
    if a.set.report_dir.is_empty() {
        default_report_dir()
    } else {
        std::path::PathBuf::from(&a.set.report_dir)
    }
}

pub fn refresh_list_keep_selection(keep_row: i32) {
    unsafe {
        crate::actions::fill_filter_combos();
        crate::actions::apply_filter();
        let a = app();
        if keep_row >= 0 {
            let mut wanted = None;
            for (i, r) in a.view.iter().enumerate() {
                if *r as i32 == keep_row {
                    wanted = Some(i);
                    break;
                }
            }
            if let Some(i) = wanted {
                let flags = (LVIS_SELECTED | LVIS_FOCUSED) as u32;
                let item = LVITEMW {
                    mask: LVIF_STATE,
                    iItem: i as i32,
                    state: flags,
                    stateMask: flags,
                    ..std::mem::zeroed()
                };
                SendMessageW(a.list, LVM_SETITEMSTATE, i, &item as *const _ as isize);
                SendMessageW(a.list, LVM_ENSUREVISIBLE, i, 0);
            }
        }
        crate::actions::on_selection_changed();
    }
}

pub fn reload_all() {
    let a = app();
    a.rows = db_load_all();
    let mut changed = false;
    for i in 0..a.rows.len() {
        if a.rows[i][COL_NR].is_empty() {
            let nr = db_next_number();
            a.rows[i][COL_NR] = nr.to_string();
            let row = a.rows[i].clone();
            db_save_user(&row);
            changed = true;
        }
    }
    if changed {
        a.rows = db_load_all();
    }
    refresh_list_keep_selection(-1);
}

pub fn find_report_dir() -> std::path::PathBuf {
    report_dir()
}

pub fn add_thread_count(threads: i32) -> i32 {
    threads.clamp(1, 16)
}

pub struct Palette {
    pub bg: u32,
    pub card: u32,
    pub border: u32,
    pub text: u32,
    pub text2: u32,
    pub accent: u32,
    pub accent_press: u32,
    pub btn: u32,
    pub btn_press: u32,
    pub btn_text: u32,
    pub list_bg: u32,
    pub list_text: u32,
    pub sel: u32,
    pub sel_text: u32,
    pub header: u32,
    pub header_text: u32,
    pub edit_bg: u32,
    pub field: u32,
    pub green: u32,
    pub red: u32,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: rgb(0x17, 0x21, 0x2B),
            card: rgb(0x1E, 0x2B, 0x38),
            border: rgb(0x2A, 0x39, 0x47),
            text: rgb(0xFF, 0xFF, 0xFF),
            text2: rgb(0x7D, 0x8E, 0x98),
            accent: rgb(0x33, 0x90, 0xEC),
            accent_press: rgb(0x2B, 0x7C, 0xD3),
            btn: rgb(0x23, 0x2E, 0x3C),
            btn_press: rgb(0x2A, 0x39, 0x47),
            btn_text: rgb(0x64, 0xB5, 0xEF),
            list_bg: rgb(0x0E, 0x16, 0x21),
            list_text: rgb(0xFF, 0xFF, 0xFF),
            sel: rgb(0x33, 0x90, 0xEC),
            sel_text: rgb(0xFF, 0xFF, 0xFF),
            header: rgb(0x17, 0x21, 0x2B),
            header_text: rgb(0x7D, 0x8E, 0x98),
            edit_bg: rgb(0x0E, 0x16, 0x21),
            field: rgb(0x33, 0x42, 0x52),
            green: rgb(0x64, 0xC4, 0x66),
            red: rgb(0xEF, 0x53, 0x50),
        }
    } else {
        Palette {
            bg: rgb(0xF4, 0xF4, 0xF5),
            card: rgb(0xFF, 0xFF, 0xFF),
            border: rgb(0xE4, 0xE7, 0xEA),
            text: rgb(0x1A, 0x1A, 0x1A),
            text2: rgb(0x70, 0x75, 0x79),
            accent: rgb(0x33, 0x90, 0xEC),
            accent_press: rgb(0x2B, 0x7C, 0xD3),
            btn: rgb(0xF1, 0xF3, 0xF5),
            btn_press: rgb(0xE4, 0xE7, 0xEA),
            btn_text: rgb(0x33, 0x90, 0xEC),
            list_bg: rgb(0xFF, 0xFF, 0xFF),
            list_text: rgb(0x00, 0x00, 0x00),
            sel: rgb(0x33, 0x90, 0xEC),
            sel_text: rgb(0xFF, 0xFF, 0xFF),
            header: rgb(0xF4, 0xF4, 0xF5),
            header_text: rgb(0x70, 0x75, 0x79),
            edit_bg: rgb(0xFF, 0xFF, 0xFF),
            field: rgb(0xD5, 0xDA, 0xDF),
            green: rgb(0x31, 0xA2, 0x4C),
            red: rgb(0xE5, 0x39, 0x35),
        }
    }
}

pub fn is_primary_button(id: u32) -> bool {
    matches!(id, 1012 | 1013 | 1104 | 1101 | 1)
}

pub unsafe fn draw_owner_button(di: &DRAWITEMSTRUCT) {
    let a = app();
    let p = palette(a.dark);
    let primary = is_primary_button(di.CtlID);
    let pressed = di.itemState & ODS_SELECTED != 0;
    let color = if primary {
        if pressed { p.accent_press } else { p.accent }
    } else if pressed {
        p.btn_press
    } else {
        p.btn
    };
    let fg = if primary { rgb(0xFF, 0xFF, 0xFF) } else { p.btn_text };
    let mut rc = di.rcItem;
    // Clear the whole button box first: the rounded corners must show the window
    // background, not the light system brush of the control.
    let base = CreateSolidBrush(p.bg);
    FillRect(di.hDC, &rc, base);
    DeleteObject(base as *mut _);
    let brush = CreateSolidBrush(color);
    let rgn = CreateRoundRectRgn(rc.left, rc.top, rc.right + 1, rc.bottom + 1, 10, 10);
    SelectClipRgn(di.hDC, rgn);
    FillRect(di.hDC, &rc, brush);
    SelectClipRgn(di.hDC, std::ptr::null_mut());
    DeleteObject(rgn as *mut _);
    DeleteObject(brush as *mut _);
    SetBkMode(di.hDC, TRANSPARENT as i32);
    SetTextColor(di.hDC, fg);
    SelectObject(di.hDC, if primary { a.font_bold } else { a.font } as *mut _);
    let text = get_text(di.hwndItem);
    let mut tw = wz(&text);
    DrawTextW(di.hDC, tw.as_mut_ptr(), -1, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
}

pub unsafe fn fill_bg(h: HWND, dc: HDC) {
    let a = app();
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let br = if a.bg_brush.is_null() { GetSysColorBrush(COLOR_BTNFACE) } else { a.bg_brush };
    FillRect(dc, &rc, br);
}

// One-pixel theme border around input fields and lists. The system client edge
// stays light even in the dark theme, so the controls are created flat and the
// border is painted by the parent.
static mut BORDER_LIST: Vec<HWND> = Vec::new();

unsafe extern "system" fn border_cb(h: HWND, _l: isize) -> i32 {
    let mut cls = [0u16; 64];
    let n = GetClassNameW(h, cls.as_mut_ptr(), 64);
    let name = String::from_utf16_lossy(&cls[..n as usize]);
    if IsWindowVisible(h) != 0
        && (name == "Edit" || name == "ListBox" || name == "ComboBox" || name == "SysListView32")
    {
        BORDER_LIST.push(h);
    }
    1
}

pub unsafe fn draw_child_borders(parent: HWND, dc: HDC) {
    BORDER_LIST.clear();
    EnumChildWindows(parent, Some(border_cb), 0);
    if BORDER_LIST.is_empty() {
        return;
    }
    let p = palette(app().dark);
    let pen = CreatePen(PS_SOLID as i32, 1, p.field);
    let old_pen = SelectObject(dc, pen as *mut _);
    let old_br = SelectObject(dc, GetStockObject(NULL_BRUSH));
    let list = BORDER_LIST.clone();
    for c in list {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(c, &mut r);
        let mut tl = POINT { x: r.left, y: r.top };
        let mut br = POINT { x: r.right, y: r.bottom };
        ScreenToClient(parent, &mut tl);
        ScreenToClient(parent, &mut br);
        Rectangle(dc, tl.x - 1, tl.y - 1, br.x + 1, br.y + 1);
    }
    SelectObject(dc, old_pen);
    SelectObject(dc, old_br);
    DeleteObject(pen as *mut _);
}

pub unsafe fn draw_cards(dc: HDC) {
    let a = app();
    let p = palette(a.dark);
    let titles = ["Данные, вводимые вручную (включая Имя ПК и Примечание)", "Все данные выбранного ПК"];
    let cards = [a.card1, a.card2];
    for (i, rc) in cards.iter().enumerate() {
        if rc.right <= rc.left || rc.bottom <= rc.top {
            continue;
        }
        let br = CreateSolidBrush(p.card);
        let pen = CreatePen(PS_SOLID as i32, 1, p.border);
        let old_br = SelectObject(dc, br as *mut _);
        let old_pen = SelectObject(dc, pen as *mut _);
        RoundRect(dc, rc.left, rc.top, rc.right, rc.bottom, 14, 14);
        SelectObject(dc, old_br);
        SelectObject(dc, old_pen);
        DeleteObject(br as *mut _);
        DeleteObject(pen as *mut _);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, p.text2);
        SelectObject(dc, a.font_bold as *mut _);
        let mut tr = *rc;
        tr.left += 16;
        tr.top += 9;
        tr.right -= 12;
        tr.bottom = tr.top + 18;
        let mut t = wz(titles[i]);
        DrawTextW(dc, t.as_mut_ptr(), -1, &mut tr, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
    }
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: HWND, attr: u32, value: *const core::ffi::c_void, size: u32) -> i32;
}

// The system paints a light title bar over the dark theme unless the window
// asks for the dark caption itself.
pub unsafe fn set_dark_title(h: HWND, dark: bool) {
    if h.is_null() {
        return;
    }
    let v: i32 = if dark { 1 } else { 0 };
    let p = &v as *const i32 as *const core::ffi::c_void;
    if DwmSetWindowAttribute(h, 20, p, 4) != 0 {
        DwmSetWindowAttribute(h, 19, p, 4);
    }
}

pub fn apply_theme() {
    unsafe {
        let a = app();
        a.dark = a.set.theme == 1;
        set_dark_title(a.main, a.dark);
        let p = palette(a.dark);
        if !a.bg_brush.is_null() {
            DeleteObject(a.bg_brush as *mut _);
        }
        if !a.edit_brush.is_null() {
            DeleteObject(a.edit_brush as *mut _);
        }
        a.bg_brush = CreateSolidBrush(p.bg);
        a.edit_brush = CreateSolidBrush(p.edit_bg);
        // Dark scroll bars and dark drop-down lists in the dark theme.
        let theme = wz(if a.dark { "DarkMode_Explorer" } else { "Explorer" });
        SetWindowTheme(a.list, theme.as_ptr(), std::ptr::null());
        SetWindowTheme(a.details, theme.as_ptr(), std::ptr::null());
        let flat = wz(" ");
        for c in a.filter.iter() {
            SetWindowTheme(*c, flat.as_ptr(), flat.as_ptr());
            // The drop-down list is a separate window with its own scroll bar.
            let mut cbi: COMBOBOXINFO = std::mem::zeroed();
            cbi.cbSize = std::mem::size_of::<COMBOBOXINFO>() as u32;
            if GetComboBoxInfo(*c, &mut cbi) != 0 && !cbi.hwndList.is_null() {
                SetWindowTheme(cbi.hwndList, theme.as_ptr(), std::ptr::null());
            }
        }
        SendMessageW(a.list, LVM_SETBKCOLOR, 0, p.list_bg as isize);
        SendMessageW(a.list, LVM_SETTEXTBKCOLOR, 0, p.list_bg as isize);
        SendMessageW(a.list, LVM_SETTEXTCOLOR, 0, p.list_text as isize);
        SendMessageW(a.progress, PBM_SETBKCOLOR, 0, p.border as isize);
        SendMessageW(a.progress, PBM_SETBARCOLOR, 0, p.accent as isize);
        let h = a.main;
        RedrawWindow(h, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW);
        let l = a.list;
        InvalidateRect(l, std::ptr::null(), 1);
    }
}

pub fn on_ctl_color(dc: HDC, h: HWND, msg: u32) -> HBRUSH {
    unsafe {
        let a = app();
        let p = palette(a.dark);
        if msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORLISTBOX {
            SetTextColor(dc, p.text);
            SetBkColor(dc, p.edit_bg);
            return a.edit_brush;
        }
        if msg == WM_CTLCOLORSTATIC && h == a.details {
            SetTextColor(dc, p.text);
            SetBkColor(dc, p.edit_bg);
            return a.edit_brush;
        }
        if msg == WM_CTLCOLORSTATIC {
            SetTextColor(dc, p.text2);
            SetBkColor(dc, p.bg);
            return a.bg_brush;
        }
        if msg == WM_CTLCOLORBTN {
            SetTextColor(dc, p.text);
            SetBkColor(dc, p.bg);
            return a.bg_brush;
        }
    }
    std::ptr::null_mut()
}

pub unsafe fn make_label(parent: HWND, id: i32, text: &str) -> HWND {
    let cls = wz("STATIC");
    let t = wz(text);
    let a = app();
    let h = CreateWindowExW(
        0,
        cls.as_ptr(),
        t.as_ptr(),
        WS_CHILD | WS_VISIBLE,
        0,
        0,
        10,
        10,
        parent,
        id as usize as *mut _,
        a.hinst,
        std::ptr::null(),
    );
    SendMessageW(h, WM_SETFONT, a.font as usize, 1);
    h
}

pub unsafe fn make_button(parent: HWND, id: i32, text: &str) -> HWND {
    let cls = wz("BUTTON");
    let t = wz(text);
    let a = app();
    let h = CreateWindowExW(
        0,
        cls.as_ptr(),
        t.as_ptr(),
        WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
        0,
        0,
        10,
        10,
        parent,
        id as usize as *mut _,
        a.hinst,
        std::ptr::null(),
    );
    SendMessageW(h, WM_SETFONT, a.font as usize, 1);
    h
}

pub unsafe fn make_edit(parent: HWND, id: i32, style: u32) -> HWND {
    let cls = wz("EDIT");
    let a = app();
    let h = CreateWindowExW(
        0,
        cls.as_ptr(),
        std::ptr::null(),
        WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32 | style,
        0,
        0,
        10,
        10,
        parent,
        id as usize as *mut _,
        a.hinst,
        std::ptr::null(),
    );
    SendMessageW(h, WM_SETFONT, a.font as usize, 1);
    h
}

pub fn dlg_item(h: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(h, id) }
}

pub fn show_message(text: &str, title: &str, flags: u32) {
    // Every message goes to pcbase.log too, so a problem on another PC can be read later.
    log_line(&format!("{}: {}", title, text));
    unsafe {
        let a = app();
        let t = wz(text);
        let c = wz(title);
        MessageBoxW(a.main, t.as_ptr(), c.as_ptr(), flags);
    }
}

pub fn fmt_or_empty(v: Option<String>) -> String {
    v.unwrap_or_default()
}

#[allow(dead_code)]
pub fn atomic_inc(v: &AtomicI32) -> i32 {
    v.fetch_add(1, Ordering::SeqCst) + 1
}
