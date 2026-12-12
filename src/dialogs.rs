// Small modal dialogs: prompt, filter values, settings.
#![allow(dead_code)]

use std::collections::BTreeSet;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, ReleaseCapture, SetActiveWindow, SetCapture, SetFocus};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::*;
use crate::common::*;
use crate::db::*;

// Caption texts are painted by the dialog itself, so no STATIC control can paint
// a light system background over the dark theme.
static mut DIALOG_LABELS: Vec<(i32, i32, i32, String)> = Vec::new();

unsafe fn draw_dialog_labels(dc: HDC) {
    let a = app();
    let p = palette(a.dark);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, p.text);
    SelectObject(dc, a.font as *mut _);
    for (x, y, w, t) in DIALOG_LABELS.iter() {
        let mut rc = RECT { left: *x, top: *y, right: *x + *w, bottom: *y + 20 };
        let mut wt = wz(t);
        DrawTextW(dc, wt.as_mut_ptr(), -1, &mut rc, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    }
}

// Own state for the owner-draw check boxes and radio buttons: plain
// BS_OWNERDRAW buttons do not keep a check state themselves.
static mut CHK_LIGHT: bool = false;
static mut CHK_DARK: bool = false;
static mut CHK_CONSOLE: bool = false;
static mut CHK_AUTO: bool = false;

unsafe fn chk_get(id: u32) -> bool {
    match id {
        2021 => CHK_LIGHT,
        2022 => CHK_DARK,
        2023 => CHK_CONSOLE,
        2024 => CHK_AUTO,
        _ => false,
    }
}

unsafe fn chk_set(id: u32, on: bool) {
    match id {
        2021 => CHK_LIGHT = on,
        2022 => CHK_DARK = on,
        2023 => CHK_CONSOLE = on,
        2024 => CHK_AUTO = on,
        _ => {}
    }
    InvalidateRect(set_state().theme_light, std::ptr::null(), 1);
    InvalidateRect(set_state().theme_dark, std::ptr::null(), 1);
    InvalidateRect(set_state().console, std::ptr::null(), 1);
    InvalidateRect(set_state().auto_chk, std::ptr::null(), 1);
}

// Telegram style check box (2023, 2024) and radio button (2021, 2022).
unsafe fn draw_check(di: &DRAWITEMSTRUCT) {
    let a = app();
    let p = palette(a.dark);
    let radio = di.CtlID == 2021 || di.CtlID == 2022;
    let checked = chk_get(di.CtlID);
    let mut rc = di.rcItem;
    let base = CreateSolidBrush(p.bg);
    FillRect(di.hDC, &rc, base);
    DeleteObject(base as *mut _);
    SetBkMode(di.hDC, TRANSPARENT as i32);
    let sz = 16;
    let bx = rc.left + 1;
    let by = rc.top + (rc.bottom - rc.top - sz) / 2;
    let pen = CreatePen(PS_SOLID as i32, 1, if checked { p.accent } else { p.border });
    let old_pen = SelectObject(di.hDC, pen as *mut _);
    if radio {
        let br = CreateSolidBrush(p.edit_bg);
        let old_br = SelectObject(di.hDC, br as *mut _);
        Ellipse(di.hDC, bx, by, bx + sz, by + sz);
        SelectObject(di.hDC, old_br);
        DeleteObject(br as *mut _);
        if checked {
            let nb = CreateSolidBrush(p.accent);
            let ob = SelectObject(di.hDC, nb as *mut _);
            let old_null = SelectObject(di.hDC, GetStockObject(NULL_PEN));
            Ellipse(di.hDC, bx + 5, by + 5, bx + sz - 5, by + sz - 5);
            SelectObject(di.hDC, old_null);
            SelectObject(di.hDC, ob);
            DeleteObject(nb as *mut _);
        }
    } else {
        let br = CreateSolidBrush(if checked { p.accent } else { p.edit_bg });
        let old_br = SelectObject(di.hDC, br as *mut _);
        RoundRect(di.hDC, bx, by, bx + sz, by + sz, 6, 6);
        SelectObject(di.hDC, old_br);
        DeleteObject(br as *mut _);
        if checked {
            let cp = CreatePen(PS_SOLID as i32, 2, rgb(0xFF, 0xFF, 0xFF));
            let oc = SelectObject(di.hDC, cp as *mut _);
            let mut pts = [
                POINT { x: bx + 4, y: by + 8 },
                POINT { x: bx + 7, y: by + 11 },
                POINT { x: bx + 12, y: by + 5 },
            ];
            Polyline(di.hDC, pts.as_mut_ptr(), 3);
            SelectObject(di.hDC, oc);
            DeleteObject(cp as *mut _);
        }
    }
    SelectObject(di.hDC, old_pen);
    DeleteObject(pen as *mut _);
    SetTextColor(di.hDC, p.text);
    SelectObject(di.hDC, a.font as *mut _);
    rc.left = bx + sz + 8;
    let text = get_text(di.hwndItem);
    let mut tw = wz(&text);
    DrawTextW(di.hDC, tw.as_mut_ptr(), -1, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
}

// ---------------- prompt ----------------
struct PromptState {
    edit: HWND,
    ok: bool,
    value: String,
}

static mut PROMPT: Option<PromptState> = None;

#[allow(static_mut_refs)]
fn prompt_state() -> &'static mut PromptState {
    unsafe { PROMPT.as_mut().expect("prompt") }
}

unsafe extern "system" fn prompt_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_ERASEBKGND => {
            fill_bg(h, w as HDC);
            return 1;
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            fill_bg(h, dc);
            draw_dialog_labels(dc);
            draw_child_borders(h, dc);
            EndPaint(h, &ps);
            return 0;
        }
        WM_DRAWITEM => {
            let di = &*(l as *const DRAWITEMSTRUCT);
            draw_owner_button(di);
            return 1;
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let b = on_ctl_color(w as HDC, l as HWND, m);
            if !b.is_null() {
                return b as isize;
            }
            DefWindowProcW(h, m, w, l)
        }

        WM_COMMAND => {
            let id = loword(w) as i32;
            if id == IDOK {
                prompt_state().value = get_text(prompt_state().edit);
                prompt_state().ok = true;
                DestroyWindow(h);
                return 0;
            }
            if id == IDCANCEL {
                DestroyWindow(h);
                return 0;
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

fn register_class(name: &str, proc_: WNDPROC) {
    unsafe {
        let cls = wz(name);
        let a = app();
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = proc_;
        wc.hInstance = a.hinst;
        wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        wc.hbrBackground = std::ptr::null_mut();
        wc.lpszClassName = cls.as_ptr();
        RegisterClassW(&wc);
    }
}

unsafe fn modal_loop(h: HWND) -> bool {
    let mut quit = false;
    loop {
        if IsWindow(h) == 0 {
            break;
        }
        let mut msg: MSG = std::mem::zeroed();
        let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
        if r <= 0 {
            if r == 0 {
                quit = true;
            }
            break;
        }
        if IsDialogMessageW(h, &msg) == 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    quit
}

pub unsafe fn prompt_text(title: &str, label: &str, value: &mut String) -> bool {
    register_class("PcPrompt", Some(prompt_proc));
    let cls = wz("PcPrompt");
    let t = wz(title);
    let a = app();
    let mut rc = RECT { left: 0, top: 0, right: 410, bottom: 145 };
    AdjustWindowRect(&mut rc, WS_CAPTION | WS_SYSMENU, 0);
    let h = CreateWindowExW(
        WS_EX_DLGMODALFRAME,
        cls.as_ptr(),
        t.as_ptr(),
        WS_POPUP | WS_CAPTION | WS_SYSMENU,
        0,
        0,
        rc.right - rc.left,
        rc.bottom - rc.top,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        a.hinst,
        std::ptr::null(),
    );
    if h.is_null() {
        return false;
    }
    set_dark_title(h, a.dark);
    DIALOG_LABELS = vec![(14, 14, 380, label.to_string())];
    let edit = CreateWindowExW(
        0,
        wz("EDIT").as_ptr(),
        wz(value).as_ptr(),
        WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
        14,
        40,
        380,
        24,
        h,
        4001usize as *mut _,
        a.hinst,
        std::ptr::null(),
    );
    SendMessageW(edit, WM_SETFONT, a.font as usize, 1);
    for (id, text, x) in [(IDOK, "OK", 220), (IDCANCEL, "Отмена", 310)] {
        let b = CreateWindowExW(
            0,
            wz("BUTTON").as_ptr(),
            wz(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
            x,
            78,
            80,
            26,
            h,
            id as usize as *mut _,
            a.hinst,
            std::ptr::null(),
        );
        SendMessageW(b, WM_SETFONT, a.font as usize, 1);
    }
    PROMPT = Some(PromptState { edit, ok: false, value: String::new() });
    let mut mr: RECT = std::mem::zeroed();
    GetWindowRect(a.main, &mut mr);
    SetWindowPos(
        h,
        std::ptr::null_mut(),
        (mr.left + mr.right) / 2 - (rc.right - rc.left) / 2,
        (mr.top + mr.bottom) / 2 - (rc.bottom - rc.top) / 2,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER,
    );
    EnableWindow(a.main, 0);
    ShowWindow(h, SW_SHOW);
    SetFocus(edit);
    let quit = modal_loop(h);
    EnableWindow(a.main, 1);
    SetActiveWindow(a.main);
    if quit {
        PostQuitMessage(0);
    }
    let ok = PROMPT.as_ref().map(|s| s.ok).unwrap_or(false);
    if ok {
        *value = prompt_state().value.clone();
    }
    ok
}

// ---------------- filter values ----------------
const ROW_H: i32 = 22;
static mut BAR_DRAG: bool = false;

unsafe fn list_visible(h: HWND) -> (i32, i32, i32) {
    let total = SendMessageW(h, LB_GETCOUNT, 0, 0) as i32;
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let visible = ((rc.bottom - rc.top) / ROW_H).max(1);
    (total, visible, rc.bottom)
}

unsafe fn scroll_list_to(h: HWND, top: i32) {
    let (total, visible, _) = list_visible(h);
    let max_top = (total - visible).max(0);
    SendMessageW(h, LB_SETTOPINDEX, top.clamp(0, max_top) as usize, 0);
    InvalidateRect(h, std::ptr::null(), 0);
}

unsafe fn bar_geometry(h: HWND) -> Option<(i32, i32, i32, i32, i32)> {
    let (total, visible, bottom) = list_visible(h);
    if total <= visible {
        return None;
    }
    let track_top = 3;
    let track_h = (bottom - 6).max(1);
    let thumb_h = (track_h * visible / total).clamp(20, track_h);
    let max_top = (total - visible).max(1);
    let span = track_h - thumb_h;
    let top = SendMessageW(h, LB_GETTOPINDEX, 0, 0) as i32;
    let y = track_top + span * top.clamp(0, max_top) / max_top;
    Some((track_top, track_h, thumb_h, y, bottom))
}

unsafe fn bar_jump(h: HWND, y: i32) {
    let (total, visible, bottom) = list_visible(h);
    let max_top = (total - visible).max(0);
    if max_top == 0 {
        return;
    }
    let track_top = 3;
    let track_h = (bottom - 6).max(1);
    let thumb_h = (track_h * visible / total).clamp(20, track_h);
    let span = (track_h - thumb_h).max(1);
    let pos = (y - track_top - thumb_h / 2).clamp(0, span);
    scroll_list_to(h, pos * max_top / span);
}

unsafe fn draw_list_bar(h: HWND) {
    let geom = bar_geometry(h);
    let Some((_track_top, _track_h, thumb_h, y, bottom)) = geom else {
        return;
    };
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let dc = GetDC(h);
    let p = palette(app().dark);
    let br = CreateSolidBrush(p.text2);
    let old_br = SelectObject(dc, br as *mut _);
    let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
    RoundRect(dc, rc.right - 9, y, rc.right - 3, (y + thumb_h).min(bottom - 2), 6, 6);
    SelectObject(dc, old_br);
    SelectObject(dc, old_pen);
    DeleteObject(br as *mut _);
    ReleaseDC(h, dc);
}

unsafe extern "system" fn filter_list_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    let old = GetWindowLongPtrW(h, GWLP_USERDATA) as usize;
    if m == WM_ERASEBKGND {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(h, &mut rc);
        let br = CreateSolidBrush(palette(app().dark).edit_bg);
        FillRect(w as HDC, &rc, br);
        DeleteObject(br as *mut _);
        return 1;
    }
    if m == WM_PAINT {
        if old != 0 {
            if let Some(f) = std::mem::transmute::<usize, WNDPROC>(old) {
                f(h, m, w, l);
            }
        }
        draw_list_bar(h);
        return 0;
    }
    if m == WM_MOUSEWHEEL {
        let delta = (((w >> 16) & 0xFFFF) as i16) as i32;
        let top = SendMessageW(h, LB_GETTOPINDEX, 0, 0) as i32;
        scroll_list_to(h, top - delta / 120 * 3);
        return 0;
    }
    if m == WM_LBUTTONDOWN {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(h, &mut rc);
        if ((l as u32 & 0xFFFF) as i16 as i32) >= rc.right - 12 {
            BAR_DRAG = true;
            SetCapture(h);
            bar_jump(h, ((l as u32 >> 16) & 0xFFFF) as i16 as i32);
            return 0;
        }
    }
    if m == WM_MOUSEMOVE && BAR_DRAG {
        bar_jump(h, ((l as u32 >> 16) & 0xFFFF) as i16 as i32);
        return 0;
    }
    if m == WM_LBUTTONUP && BAR_DRAG {
        BAR_DRAG = false;
        ReleaseCapture();
        return 0;
    }
    if m == WM_CAPTURECHANGED {
        BAR_DRAG = false;
    }
    if old != 0 {
        if let Some(f) = std::mem::transmute::<usize, WNDPROC>(old) {
            return f(h, m, w, l);
        }
    }
    DefWindowProcW(h, m, w, l)
}

struct FilterState {
    slot: usize,
    values: Vec<String>,
    list: HWND,
    ok: bool,
}

static mut FILTERS: Option<FilterState> = None;

#[allow(static_mut_refs)]
fn filter_state() -> &'static mut FilterState {
    unsafe { FILTERS.as_mut().expect("filter") }
}

unsafe extern "system" fn filter_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_ERASEBKGND => {
            fill_bg(h, w as HDC);
            return 1;
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            fill_bg(h, dc);
            draw_dialog_labels(dc);
            draw_child_borders(h, dc);
            EndPaint(h, &ps);
            return 0;
        }
        WM_MOUSEWHEEL => {
            let list = filter_state().list;
            let delta = (((w >> 16) & 0xFFFF) as i16) as i32;
            let top = SendMessageW(list, LB_GETTOPINDEX, 0, 0) as i32;
            scroll_list_to(list, top - delta / 120 * 3);
            return 0;
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let b = on_ctl_color(w as HDC, l as HWND, m);
            if !b.is_null() {
                return b as isize;
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_DRAWITEM => {
            let di = &mut *(l as *mut DRAWITEMSTRUCT);
            if di.CtlID != 4001 {
                draw_owner_button(di);
                return 1;
            }
            if di.itemID == u32::MAX {
                return 1;
            }
            let checked = SendMessageW(di.hwndItem, LB_GETSEL, di.itemID as usize, 0) > 0;
            let mut text = [0u16; 512];
            SendMessageW(di.hwndItem, LB_GETTEXT, di.itemID as usize, text.as_mut_ptr() as isize);
            let len = text.iter().position(|c| *c == 0).unwrap_or(0);
            let st = String::from_utf16_lossy(&text[..len]);
            let pp = palette(app().dark);
            let bg = if di.itemState & ODS_SELECTED != 0 { pp.sel } else { pp.edit_bg };
            let fg = if di.itemState & ODS_SELECTED != 0 { pp.sel_text } else { pp.text };
            let br = CreateSolidBrush(bg);
            FillRect(di.hDC, &di.rcItem, br);
            DeleteObject(br as *mut _);
            SetBkMode(di.hDC, TRANSPARENT as i32);
            SetTextColor(di.hDC, fg);
            SelectObject(di.hDC, app().font as *mut _);
            let mut rc = di.rcItem;
            rc.left += 4;
            let s = if checked { format!("\u{2611} {}", st) } else { format!("\u{2610} {}", st) };
            let mut sw = wz(&s);
            DrawTextW(di.hDC, sw.as_mut_ptr(), -1, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            1
        }
        WM_MEASUREITEM => {
            let mi = &mut *(l as *mut MEASUREITEMSTRUCT);
            if mi.CtlID == 4001 {
                mi.itemHeight = 22;
                return 1;
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_COMMAND => {
            let id = loword(w) as i32;
            match id {
                4002 => {
                    SendMessageW(filter_state().list, LB_SETSEL, 1, -1);
                    InvalidateRect(filter_state().list, std::ptr::null(), 1);
                    0
                }
                4003 => {
                    SendMessageW(filter_state().list, LB_SETSEL, 0, -1);
                    InvalidateRect(filter_state().list, std::ptr::null(), 1);
                    0
                }
                IDOK => {
                    let mut vals = BTreeSet::new();
                    let fs = filter_state();
                    let n = SendMessageW(fs.list, LB_GETCOUNT, 0, 0) as usize;
                    for i in 0..n.min(fs.values.len()) {
                        if SendMessageW(fs.list, LB_GETSEL, i, 0) > 0 {
                            vals.insert(fs.values[i].clone());
                        }
                    }
                    let slot = fs.slot;
                    app().filter_vals[slot] = vals;
                    fs.ok = true;
                    DestroyWindow(h);
                    0
                }
                IDCANCEL => {
                    DestroyWindow(h);
                    0
                }
                4001 => {
                    if hiword(w) == LBN_SELCHANGE as u16 {
                        InvalidateRect(filter_state().list, std::ptr::null(), 1);
                        return 0;
                    }
                    DefWindowProcW(h, m, w, l)
                }
                _ => DefWindowProcW(h, m, w, l),
            }
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

pub unsafe fn filter_pick_values(slot: usize) {
    register_class("PcFilterVals", Some(filter_proc));
    let a = app();
    let col = a.filter_col[slot];
    if col < 0 || col >= COL_COUNT as i32 {
        return;
    }
    let mut vals = BTreeSet::new();
    for r in &a.rows {
        if !r[col as usize].is_empty() {
            vals.insert(r[col as usize].clone());
        }
    }
    FILTERS = Some(FilterState {
        slot,
        values: vals.into_iter().collect(),
        list: std::ptr::null_mut(),
        ok: false,
    });
    let mut rc = RECT { left: 0, top: 0, right: 424, bottom: 380 };
    AdjustWindowRect(&mut rc, WS_CAPTION | WS_SYSMENU, 0);
    let title = format!("Фильтр: {}", COLS[col as usize].title);
    let cls = wz("PcFilterVals");
    let t = wz(&title);
    let h = CreateWindowExW(
        WS_EX_DLGMODALFRAME,
        cls.as_ptr(),
        t.as_ptr(),
        WS_POPUP | WS_CAPTION | WS_SYSMENU,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        rc.right - rc.left,
        rc.bottom - rc.top,
        a.main,
        std::ptr::null_mut(),
        a.hinst,
        std::ptr::null(),
    );
    if h.is_null() {
        return;
    }
    set_dark_title(h, a.dark);
    DIALOG_LABELS = vec![(12, 10, 400, "Отметьте значения (клик по строке включает или выключает её):".to_string())];
    let list = CreateWindowExW(
        0,
        wz("LISTBOX").as_ptr(),
        std::ptr::null(),
        WS_CHILD
            | WS_VISIBLE
            | LBS_MULTIPLESEL as u32
            | LBS_NOINTEGRALHEIGHT as u32
            | LBS_OWNERDRAWFIXED as u32
            | LBS_HASSTRINGS as u32,
        12,
        34,
        400,
        300,
        h,
        4001usize as *mut _,
        a.hinst,
        std::ptr::null(),
    );
    SendMessageW(list, WM_SETFONT, a.font as usize, 1);
    let old_list = SetWindowLongPtrW(list, GWLP_WNDPROC, filter_list_proc as *const () as isize);
    SetWindowLongPtrW(list, GWLP_USERDATA, old_list);
    filter_state().list = list;
    let values = filter_state().values.clone();
    for v in &values {
        SendMessageW(list, LB_ADDSTRING, 0, wz(v).as_ptr() as isize);
    }
    for (id, text, x, wd) in [
        (4002, "Все", 12, 80),
        (4003, "Ничего", 98, 80),
        (IDOK, "OK", 246, 80),
        (IDCANCEL, "Отмена", 332, 80),
    ] {
        let b = CreateWindowExW(
            0,
            wz("BUTTON").as_ptr(),
            wz(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
            x,
            344,
            wd,
            26,
            h,
            id as usize as *mut _,
            a.hinst,
            std::ptr::null(),
        );
        SendMessageW(b, WM_SETFONT, a.font as usize, 1);
    }
    let mut mr: RECT = std::mem::zeroed();
    GetWindowRect(a.main, &mut mr);
    SetWindowPos(
        h,
        std::ptr::null_mut(),
        (mr.left + mr.right) / 2 - (rc.right - rc.left) / 2,
        (mr.top + mr.bottom) / 2 - (rc.bottom - rc.top) / 2,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER,
    );
    let n = SendMessageW(list, LB_GETCOUNT, 0, 0) as usize;
    for i in 0..n.min(values.len()) {
        if a.filter_vals[slot].contains(&values[i]) {
            SendMessageW(list, LB_SETSEL, 1, i as isize);
        }
    }
    EnableWindow(a.main, 0);
    ShowWindow(h, SW_SHOW);
    SetFocus(list);
    let quit = modal_loop(h);
    EnableWindow(a.main, 1);
    SetActiveWindow(a.main);
    if quit {
        PostQuitMessage(0);
    }
    if FILTERS.as_ref().map(|s| s.ok).unwrap_or(false) {
        crate::actions::update_filter_buttons();
        crate::actions::apply_filter();
    }
}

// ---------------- settings dialog ----------------
struct SettingsState {
    rep: HWND,
    script: HWND,
    ad: HWND,
    tc: HWND,
    theme_light: HWND,
    theme_dark: HWND,
    console: HWND,
    auto_chk: HWND,
    ok: bool,
}

static mut SETTINGS: Option<SettingsState> = None;

#[allow(static_mut_refs)]
fn set_state() -> &'static mut SettingsState {
    unsafe { SETTINGS.as_mut().expect("settings") }
}

unsafe fn settings_browse(owner: HWND, edit: HWND, folder: bool) {
    let mut buf = [0u16; 2048];
    GetWindowTextW(edit, buf.as_mut_ptr(), 2048);
    if folder {
        let mut bi: BROWSEINFOW = std::mem::zeroed();
        bi.hwndOwner = owner;
        let title = wz("Выберите папку с репортами");
        bi.lpszTitle = title.as_ptr();
        bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
        let idl = SHBrowseForFolderW(&bi);
        if !idl.is_null() {
            if SHGetPathFromIDListW(idl, buf.as_mut_ptr()) != 0 {
                SetWindowTextW(edit, buf.as_ptr());
            }
            CoTaskMemFree(idl as *mut _);
        }
    } else {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        let filter = wz("Все файлы (*.*)\0*.*\0");
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = 2048;
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
        if GetOpenFileNameW(&mut ofn) != 0 {
            SetWindowTextW(edit, buf.as_ptr());
        }
    }
}

unsafe extern "system" fn settings_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_ERASEBKGND => {
            fill_bg(h, w as HDC);
            return 1;
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            fill_bg(h, dc);
            draw_dialog_labels(dc);
            draw_child_borders(h, dc);
            EndPaint(h, &ps);
            return 0;
        }
        WM_DRAWITEM => {
            let di = &*(l as *const DRAWITEMSTRUCT);
            if (2021..=2024).contains(&di.CtlID) {
                draw_check(di);
            } else {
                draw_owner_button(di);
            }
            return 1;
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let b = on_ctl_color(w as HDC, l as HWND, m);
            if !b.is_null() {
                return b as isize;
            }
            DefWindowProcW(h, m, w, l)
        }

        WM_COMMAND => {
            let id = loword(w) as i32;
            match id {
                2021 => {
                    chk_set(2021, true);
                    chk_set(2022, false);
                    0
                }
                2022 => {
                    chk_set(2021, false);
                    chk_set(2022, true);
                    0
                }
                2023 => {
                    let on = CHK_CONSOLE;
                    chk_set(2023, !on);
                    0
                }
                2024 => {
                    let on = CHK_AUTO;
                    chk_set(2024, !on);
                    0
                }
                2011 => {
                    settings_browse(h, set_state().rep, true);
                    0
                }
                2012 => {
                    settings_browse(h, set_state().script, false);
                    0
                }
                2013 => {
                    settings_browse(h, set_state().ad, false);
                    0
                }
                2014 => {
                    settings_browse(h, set_state().tc, false);
                    0
                }
                2030 => {
                    about_dialog(h);
                    0
                }
                IDOK => {
                    let a = app();
                    let mut set = a.set.clone();
                    set.report_dir = get_text(set_state().rep);
                    set.script_path = get_text(set_state().script);
                    set.ad_script = get_text(set_state().ad);
                    set.tc_path = get_text(set_state().tc);
                    set.theme = if CHK_DARK { 1 } else { 0 };
                    set.show_console = CHK_CONSOLE;
                    set.auto_check = CHK_AUTO;
                    if set.auto_check {
                        a.auto_last_hour = -1;
                    }
                    a.set = set;
                    set_state().ok = true;
                    DestroyWindow(h);
                    0
                }
                IDCANCEL => {
                    DestroyWindow(h);
                    0
                }
                _ => DefWindowProcW(h, m, w, l),
            }
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

// ---------- about window ----------

unsafe extern "system" fn about_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_ERASEBKGND => {
            fill_bg(h, w as HDC);
            return 1;
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            fill_bg(h, dc);
            let a = app();
            let p = palette(a.dark);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            SetBkMode(dc, TRANSPARENT as i32);
            let lines = [
                (a.font_bold, p.text, 30, 32),
                (a.font, p.text2, 78, 20),
                (a.font, p.text2, 108, 20),
            ];
            for (i, (font, color, top, height)) in lines.iter().enumerate() {
                SelectObject(dc, *font as *mut _);
                SetTextColor(dc, *color);
                let text = match i {
                    0 => "База компьютеров (AIDA64)".to_string(),
                    1 => format!("Версия {}", env!("CARGO_PKG_VERSION")),
                    _ => "©evgen116rus".to_string(),
                };
                let mut wt = wz(&text);
                let mut r = RECT { left: 16, top: *top, right: rc.right - 16, bottom: *top + *height };
                DrawTextW(dc, wt.as_mut_ptr(), -1, &mut r, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            }
            EndPaint(h, &ps);
            return 0;
        }
        WM_DRAWITEM => {
            let di = &*(l as *const DRAWITEMSTRUCT);
            draw_owner_button(di);
            return 1;
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT => {
            let b = on_ctl_color(w as HDC, l as HWND, m);
            if !b.is_null() {
                return b as isize;
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_COMMAND => {
            let id = loword(w) as i32;
            if id == IDOK || id == IDCANCEL {
                DestroyWindow(h);
                return 0;
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

pub unsafe fn about_dialog(owner: HWND) {
    register_class("PcAbout", Some(about_proc));
    let a = app();
    let mut rc = RECT { left: 0, top: 0, right: 380, bottom: 220 };
    AdjustWindowRect(&mut rc, WS_CAPTION | WS_SYSMENU, 0);
    let ww = rc.right - rc.left;
    let wh = rc.bottom - rc.top;
    let h = CreateWindowExW(
        WS_EX_DLGMODALFRAME,
        wz("PcAbout").as_ptr(),
        wz("О программе").as_ptr(),
        WS_POPUP | WS_CAPTION | WS_SYSMENU,
        0,
        0,
        ww,
        wh,
        owner,
        std::ptr::null_mut(),
        a.hinst,
        std::ptr::null(),
    );
    if h.is_null() {
        return;
    }
    set_dark_title(h, a.dark);
    let bw = wz("OK");
    let ok = CreateWindowExW(
        0,
        wz("BUTTON").as_ptr(),
        bw.as_ptr(),
        WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
        150,
        160,
        80,
        30,
        h,
        IDOK as usize as *mut _,
        a.hinst,
        std::ptr::null(),
    );
    SendMessageW(ok, WM_SETFONT, a.font as usize, 1);
    let mut orc: RECT = std::mem::zeroed();
    GetWindowRect(owner, &mut orc);
    SetWindowPos(
        h,
        std::ptr::null_mut(),
        (orc.left + orc.right) / 2 - ww / 2,
        (orc.top + orc.bottom) / 2 - wh / 2,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER,
    );
    EnableWindow(owner, 0);
    ShowWindow(h, SW_SHOW);
    SetFocus(ok);
    let quit = modal_loop(h);
    EnableWindow(owner, 1);
    SetActiveWindow(owner);
    if quit {
        PostQuitMessage(0);
    }
}

pub unsafe fn settings_dialog() {
    register_class("PcSettings", Some(settings_proc));
    let a = app();
    let mut rc = RECT { left: 0, top: 0, right: 680, bottom: 360 };
    AdjustWindowRect(&mut rc, WS_CAPTION | WS_SYSMENU, 0);
    let cls = wz("PcSettings");
    let t = wz("Настройки");
    let h = CreateWindowExW(
        WS_EX_DLGMODALFRAME,
        cls.as_ptr(),
        t.as_ptr(),
        WS_POPUP | WS_CAPTION | WS_SYSMENU,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        rc.right - rc.left,
        rc.bottom - rc.top,
        a.main,
        std::ptr::null_mut(),
        a.hinst,
        std::ptr::null(),
    );
    if h.is_null() {
        return;
    }
    set_dark_title(h, a.dark);
    DIALOG_LABELS = vec![
        (14, 18, 150, "Папка репортов:".to_string()),
        (14, 52, 150, "Скрипт report2.cmd:".to_string()),
        (14, 86, 150, "Скрипт ad_lookup.ps1:".to_string()),
        (14, 120, 150, "Total Commander:".to_string()),
        (14, 158, 150, "Тема программы:".to_string()),
    ];
    let mut y = 14;
    let mut edits: Vec<HWND> = Vec::new();
    for (idx, (val, id_browse)) in [
        (&a.set.report_dir, 2011),
        (&a.set.script_path, 2012),
        (&a.set.ad_script, 2013),
        (&a.set.tc_path, 2014),
    ]
    .into_iter()
    .enumerate()
    {
        let vw = wz(val);
        let e = CreateWindowExW(0, wz("EDIT").as_ptr(), vw.as_ptr(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, 170, y, 380, 24, h, (2001 + idx) as usize as *mut _, a.hinst, std::ptr::null());
        SendMessageW(e, WM_SETFONT, a.font as usize, 1);
        edits.push(e);
        let bw = wz("Обзор...");
        let b = CreateWindowExW(0, wz("BUTTON").as_ptr(), bw.as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, 560, y, 90, 24, h, id_browse as usize as *mut _, a.hinst, std::ptr::null());
        SendMessageW(b, WM_SETFONT, a.font as usize, 1);
        y += 34;
    }
    let light = CreateWindowExW(0, wz("BUTTON").as_ptr(), wz("Светлая").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32 | WS_GROUP, 170, y, 100, 22, h, 2021usize as *mut _, a.hinst, std::ptr::null());
    let darkb = CreateWindowExW(0, wz("BUTTON").as_ptr(), wz("Тёмная").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, 280, y, 100, 22, h, 2022usize as *mut _, a.hinst, std::ptr::null());
    SendMessageW(light, WM_SETFONT, a.font as usize, 1);
    SendMessageW(darkb, WM_SETFONT, a.font as usize, 1);
    CHK_DARK = a.set.theme == 1;
    CHK_LIGHT = !CHK_DARK;
    y += 34;
    let cons = CreateWindowExW(0, wz("BUTTON").as_ptr(), wz("Показывать окно консоли при запуске скриптов").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, 170, y, 380, 22, h, 2023usize as *mut _, a.hinst, std::ptr::null());
    SendMessageW(cons, WM_SETFONT, a.font as usize, 1);
    CHK_CONSOLE = a.set.show_console;
    y += 30;
    let autob = CreateWindowExW(0, wz("BUTTON").as_ptr(), wz("Каждый час с 7:00 до 17:00 проверять пинг и время работы всех ПК").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, 170, y, 460, 22, h, 2024usize as *mut _, a.hinst, std::ptr::null());
    SendMessageW(autob, WM_SETFONT, a.font as usize, 1);
    CHK_AUTO = a.set.auto_check;
    y += 40;
    for (id, text, x, bw) in [(IDOK, "OK", 480, 80), (IDCANCEL, "Отмена", 570, 80), (2030, "О программе", 170, 140)] {
        let b = CreateWindowExW(0, wz("BUTTON").as_ptr(), wz(text).as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, x, y, bw, 28, h, id as usize as *mut _, a.hinst, std::ptr::null());
        SendMessageW(b, WM_SETFONT, a.font as usize, 1);
    }
    SETTINGS = Some(SettingsState {
        rep: edits[0],
        script: edits[1],
        ad: edits[2],
        tc: edits[3],
        theme_light: light,
        theme_dark: darkb,
        console: cons,
        auto_chk: autob,
        ok: false,
    });
    let mut mr: RECT = std::mem::zeroed();
    GetWindowRect(a.main, &mut mr);
    SetWindowPos(
        h,
        std::ptr::null_mut(),
        (mr.left + mr.right) / 2 - (rc.right - rc.left) / 2,
        (mr.top + mr.bottom) / 2 - (rc.bottom - rc.top) / 2,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER,
    );
    EnableWindow(a.main, 0);
    ShowWindow(h, SW_SHOW);
    let quit = modal_loop(h);
    EnableWindow(a.main, 1);
    SetActiveWindow(a.main);
    if quit {
        PostQuitMessage(0);
    }
    if SETTINGS.as_ref().map(|s| s.ok).unwrap_or(false) {
        if app().set.ad_script.is_empty() {
            app().set.ad_script = join_path(&exe_dir(), "ad_lookup.ps1").to_string_lossy().into_owned();
        }
        apply_theme();
        app().set.save();
    }
}
