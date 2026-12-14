#![windows_subsystem = "windows"]
#![allow(static_mut_refs)]

mod actions;
mod app;
mod common;
mod db;
mod dialogs;
mod io;
mod report;
mod sysinfo;
mod updatedb;

use std::sync::atomic::Ordering;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};

const SS_LEFT: u32 = 0;
const SS_CENTERIMAGE: u32 = 0x200;
const SS_ENDELLIPSIS: u32 = 0x4000;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use app::*;
use common::*;
use db::*;

static mut DISP_BUF: Vec<u16> = Vec::new();

fn icon_load(hinst: HINSTANCE) -> HICON {
    unsafe {
        let name = wz("APPICON");
        let h = LoadIconW(hinst, name.as_ptr());
        if h.is_null() {
            LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
        } else {
            h
        }
    }
}

// ---------- list view ----------
fn sub_item_from_point(item: i32, pt: POINT) -> i32 {
    unsafe {
        let a = app();
        let _ = item;
        let mut rc: RECT = std::mem::zeroed();
        SendMessageW(a.list, LVM_GETITEMRECT, 0, &mut rc as *mut _ as isize);
        let mut scroll_pos = 0;
        let mut si: SCROLLINFO = std::mem::zeroed();
        si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
        si.fMask = SIF_POS;
        if GetScrollInfo(a.list, SB_HORZ, &mut si) != 0 {
            scroll_pos = si.nPos;
        }
        let x = pt.x + scroll_pos;
        let mut acc = 0;
        for c in 0..COL_COUNT {
            let w = SendMessageW(a.list, LVM_GETCOLUMNWIDTH, c, 0) as i32;
            if w <= 0 {
                break;
            }
            if x >= acc && x < acc + w {
                return c as i32;
            }
            acc += w;
        }
        let mut hti: LVHITTESTINFO = std::mem::zeroed();
        hti.pt = pt;
        SendMessageW(a.list, LVM_SUBITEMHITTEST, 0, &mut hti as *mut _ as isize);
        if hti.iItem >= 0 && hti.iSubItem >= 0 && hti.iSubItem < COL_COUNT as i32 {
            return hti.iSubItem;
        }
        0
    }
}

fn copy_cell() {
    unsafe {
        let a = app();
        let idx = SendMessageW(a.list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
        if idx < 0 {
            return;
        }
        let r = a.view[idx as usize];
        let mut col = a.last_sub_item as usize;
        if col >= COL_COUNT {
            col = 0;
        }
        copy_to_clipboard(&cell_text(&a.rows[r], col, idx as usize));
        status(&format!("Ячейка скопирована: {}", COLS[col].title));
    }
}

fn copy_row() {
    unsafe {
        let a = app();
        let idx = SendMessageW(a.list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
        if idx < 0 {
            return;
        }
        let r = a.view[idx as usize];
        let mut text = String::new();
        for c in 0..COL_COUNT {
            if c > 0 {
                text.push('\t');
            }
            text.push_str(&cell_text(&a.rows[r], c, idx as usize));
        }
        copy_to_clipboard(&text);
        status("Строка скопирована");
    }
}

fn selected_display_index() -> i32 {
    unsafe {
        let a = app();
        SendMessageW(a.list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize) as i32
    }
}

fn select_display_index(idx: usize) {
    unsafe {
        let a = app();
        if a.view.is_empty() {
            return;
        }
        let i = idx.min(a.view.len() - 1);
        let clear = LVITEMW {
            mask: LVIF_STATE,
            iItem: -1,
            state: 0,
            stateMask: LVIS_SELECTED as u32,
            ..std::mem::zeroed()
        };
        SendMessageW(a.list, LVM_SETITEMSTATE, usize::MAX, &clear as *const _ as isize);
        let item = LVITEMW {
            mask: LVIF_STATE,
            iItem: i as i32,
            state: (LVIS_SELECTED | LVIS_FOCUSED) as u32,
            stateMask: (LVIS_SELECTED | LVIS_FOCUSED) as u32,
            ..std::mem::zeroed()
        };
        SendMessageW(a.list, LVM_SETITEMSTATE, i, &item as *const _ as isize);
        SendMessageW(a.list, LVM_ENSUREVISIBLE, i, 0);
    }
}

fn page_rows() -> usize {
    unsafe {
        let a = app();
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(a.list, &mut rc);
        let mut ir: RECT = std::mem::zeroed();
        if SendMessageW(a.list, LVM_GETITEMRECT, 0, &mut ir as *mut _ as isize) == 0 || ir.bottom <= ir.top {
            return 10;
        }
        let row_h = (ir.bottom - ir.top).max(1);
        (((rc.bottom - rc.top).max(1) / row_h).max(1)) as usize
    }
}

// Fields and controls in the Tab order. The controls have no WS_TABSTOP and
// the window is not a dialog, so the order is kept here.
fn tab_controls() -> Vec<HWND> {
    unsafe {
        let a = app();
        let mut v: Vec<HWND> = Vec::new();
        for h in [a.search, a.filter[0], a.filter[1], a.filter[2], a.filter_btn[0], a.filter_btn[1], a.filter_btn[2], a.list]
            .iter()
            .copied()
        {
            if !h.is_null() {
                v.push(h);
            }
        }
        for e in a.edits.iter() {
            if !e.is_null() {
                v.push(*e);
            }
        }
        for id in [IDC_SAVE, IDC_ADD, IDC_DEL, IDC_SETS, IDC_RESET, IDC_SETTINGS] {
            let h = GetDlgItem(a.main, id);
            if !h.is_null() {
                v.push(h);
            }
        }
        v
    }
}

fn focus_next(back: bool) {
    unsafe {
        let v = tab_controls();
        let n = v.len();
        if n == 0 {
            return;
        }
        let focus = GetFocus();
        let start = match v.iter().position(|&x| x == focus) {
            Some(i) => i,
            None => {
                SetFocus(v[0]);
                return;
            }
        };
        for k in 1..=n {
            let j = if back { (start + n - k) % n } else { (start + k) % n };
            let cand = v[j];
            if cand == focus {
                continue;
            }
            if IsWindowVisible(cand) != 0 && IsWindowEnabled(cand) != 0 {
                SetFocus(cand);
                return;
            }
        }
    }
}

// Keys of the table. Works when the list has the focus and when the main
// window itself has it. Returns true when the key is used.
fn table_key(vk: usize, shift: bool, ctrl: bool) -> bool {
    unsafe {
        if ctrl && (vk == 'C' as usize || vk == 'c' as usize) {
            if shift {
                copy_row();
            } else {
                copy_cell();
            }
            return true;
        }
        if ctrl && (vk == 'A' as usize || vk == 'a' as usize) {
            let a = app();
            for i in 0..a.view.len() {
                let item = LVITEMW {
                    mask: LVIF_STATE,
                    iItem: i as i32,
                    state: LVIS_SELECTED as u32,
                    stateMask: LVIS_SELECTED as u32,
                    ..std::mem::zeroed()
                };
                SendMessageW(a.list, LVM_SETITEMSTATE, i, &item as *const _ as isize);
            }
            return true;
        }
        if vk == VK_DELETE as usize {
            SendMessageW(app().main, WM_COMMAND, IDC_DEL as usize, 0);
            return true;
        }
        if vk == VK_F5 as usize {
            reload_all();
            return true;
        }
        if vk == VK_RETURN as usize {
            SendMessageW(app().main, WM_COMMAND, IDC_OPEN_REPORT as usize, 0);
            return true;
        }
        if vk == VK_HOME as usize {
            select_display_index(0);
            return true;
        }
        if vk == VK_END as usize {
            let n = app().view.len();
            select_display_index(n.saturating_sub(1));
            return true;
        }
        if vk == VK_PRIOR as usize || vk == VK_NEXT as usize {
            let cur = selected_display_index().max(0) as usize;
            let per = page_rows();
            if vk == VK_PRIOR as usize {
                select_display_index(cur.saturating_sub(per));
            } else {
                select_display_index(cur + per);
            }
            return true;
        }
        if vk == VK_TAB as usize {
            focus_next(shift);
            return true;
        }
        false
    }
}

unsafe extern "system" fn list_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            SetFocus(h);
        }
        WM_MOUSEMOVE => {
            let x = (l as u32 & 0xFFFF) as i16 as i32;
            let y = ((l as u32 >> 16) & 0xFFFF) as i16 as i32;
            let pt = POINT { x, y };
            let mut hti: LVHITTESTINFO = std::mem::zeroed();
            hti.pt = pt;
            let hit = SendMessageW(h, LVM_SUBITEMHITTEST, 0, &mut hti as *mut _ as isize);
            if hit >= 0 && hti.iSubItem >= 0 && hti.iSubItem < COL_COUNT as i32 {
                app().last_sub_item = hti.iSubItem;
            } else {
                let sub = sub_item_from_point(if hit >= 0 { hit as i32 } else { 0 }, pt);
                if sub >= 0 && sub < COL_COUNT as i32 {
                    app().last_sub_item = sub;
                }
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let ctrl = (GetKeyState(VK_CONTROL as i32) as u16) & 0x8000 != 0;
            let shift = (GetKeyState(VK_SHIFT as i32) as u16) & 0x8000 != 0;
            if table_key(w, shift, ctrl) {
                return 0;
            }
        }
        WM_CONTEXTMENU => {
            let a = app();
            let mut pt = POINT {
                x: (l as u32 & 0xFFFF) as i16 as i32,
                y: ((l as u32 >> 16) & 0xFFFF) as i16 as i32,
            };
            if pt.x != -1 {
                let mut cpt = pt;
                ScreenToClient(a.list, &mut cpt);
                let mut hti: LVHITTESTINFO = std::mem::zeroed();
                hti.pt = cpt;
                let mut hit = SendMessageW(a.list, LVM_SUBITEMHITTEST, 0, &mut hti as *mut _ as isize);
                if hit < 0 {
                    let mut hti2: LVHITTESTINFO = std::mem::zeroed();
                    hti2.pt = cpt;
                    hit = SendMessageW(a.list, LVM_HITTEST, 0, &mut hti2 as *mut _ as isize);
                }
                if hit < 0 {
                    let mut rc0: RECT = std::mem::zeroed();
                    if SendMessageW(a.list, LVM_GETITEMRECT, 0, &mut rc0 as *mut _ as isize) != 0 {
                        let item_h = rc0.bottom - rc0.top;
                        if item_h > 0 {
                            let top_idx = SendMessageW(a.list, LVM_GETTOPINDEX, 0, 0) as i32;
                            let idx = (cpt.y - rc0.top) / item_h + top_idx;
                            if idx >= 0 && (idx as usize) < a.view.len() {
                                hit = idx as isize;
                            }
                        }
                    }
                }
                if hit >= 0 {
                    let sub = sub_item_from_point(hit as i32, cpt);
                    a.last_sub_item = if sub >= 0 && sub < COL_COUNT as i32 { sub } else { 0 };
                    let item = LVITEMW {
                        mask: LVIF_STATE,
                        iItem: hit as i32,
                        state: (LVIS_SELECTED | LVIS_FOCUSED) as u32,
                        stateMask: (LVIS_SELECTED | LVIS_FOCUSED) as u32,
                        ..std::mem::zeroed()
                    };
                    SendMessageW(a.list, LVM_SETITEMSTATE, hit as usize, &item as *const _ as isize);
                } else {
                    status("ПКМ: позиция вне строк");
                }
            }
            let item = SendMessageW(a.list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
            if item < 0 {
                return 0;
            }
            if pt.x == -1 {
                let mut rc: RECT = std::mem::zeroed();
                SendMessageW(a.list, LVM_GETITEMRECT, item as usize, &mut rc as *mut _ as isize);
                pt = POINT { x: rc.left + 10, y: rc.bottom };
                ClientToScreen(a.list, &mut pt);
            }
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING, 4001, wz("Копировать ячейку").as_ptr());
            AppendMenuW(menu, MF_STRING, 4002, wz("Копировать строку").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(menu, MF_STRING, 4003, wz("Открыть выбранный репорт").as_ptr());
            AppendMenuW(menu, MF_STRING, 4004, wz("Показать репорт в Total Commander").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(menu, MF_STRING, 4005, wz("Удалить из базы").as_ptr());
            let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, h, std::ptr::null());
            DestroyMenu(menu);
            match cmd {
                4001 => copy_cell(),
                4002 => copy_row(),
                4003 => {
                    SendMessageW(a.main, WM_COMMAND, IDC_OPEN_REPORT as usize, 0);
                }
                4004 => {
                    SendMessageW(a.main, WM_COMMAND, IDC_SHOW_REPORT as usize, 0);
                }
                4005 => {
                    SendMessageW(a.main, WM_COMMAND, IDC_DEL as usize, 0);
                }
                _ => {}
            }
            return 0;
        }
        _ => {}
    }
    let old = GetWindowLongPtrW(h, GWLP_USERDATA) as usize;
    if old != 0 {
        let proc_: WNDPROC = std::mem::transmute(old);
        if let Some(f) = proc_ {
            return f(h, m, w, l);
        }
    }
    DefWindowProcW(h, m, w, l)
}

// The classic combo box paints its arrow button with the light system colours.
// Paint that part in the theme colours after the control has drawn itself.
unsafe fn draw_combo_arrow(h: HWND) {
    let a = app();
    let p = palette(a.dark);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    if rc.right <= 24 {
        return;
    }
    let dc = GetDC(h);
    let wpx = 20;
    let left = rc.right - wpx;
    let bg = CreateSolidBrush(p.btn);
    let area = RECT { left, top: 0, right: rc.right, bottom: rc.bottom };
    FillRect(dc, &area, bg);
    DeleteObject(bg as *mut _);
    let sep = CreateSolidBrush(p.border);
    let line = RECT { left, top: 1, right: left + 1, bottom: rc.bottom - 1 };
    FillRect(dc, &line, sep);
    DeleteObject(sep as *mut _);
    let cx = left + wpx / 2;
    let cy = rc.bottom / 2;
    let mut pts = [
        POINT { x: cx - 4, y: cy - 2 },
        POINT { x: cx + 4, y: cy - 2 },
        POINT { x: cx, y: cy + 3 },
    ];
    let arrow = CreateSolidBrush(p.btn_text);
    let old = SelectObject(dc, arrow as *mut _);
    Polygon(dc, pts.as_mut_ptr(), 3);
    SelectObject(dc, old);
    DeleteObject(arrow as *mut _);
    // Replace the grey system frame of the classic combo box.
    let frame = CreateSolidBrush(p.field);
    let e = 2;
    let top = RECT { left: 0, top: 0, right: rc.right, bottom: e };
    let bottom = RECT { left: 0, top: rc.bottom - e, right: rc.right, bottom: rc.bottom };
    let left_line = RECT { left: 0, top: 0, right: e, bottom: rc.bottom };
    let right_line = RECT { left: rc.right - e, top: 0, right: rc.right, bottom: rc.bottom };
    FillRect(dc, &top, frame);
    FillRect(dc, &bottom, frame);
    FillRect(dc, &left_line, frame);
    FillRect(dc, &right_line, frame);
    DeleteObject(frame as *mut _);
    ReleaseDC(h, dc);
}

unsafe extern "system" fn combo_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    let old = GetWindowLongPtrW(h, GWLP_USERDATA) as usize;
    if m == WM_PAINT {
        if old != 0 {
            if let Some(f) = std::mem::transmute::<usize, WNDPROC>(old) {
                f(h, m, w, l);
            }
        }
        draw_combo_arrow(h);
        return 0;
    }
    if old != 0 {
        if let Some(f) = std::mem::transmute::<usize, WNDPROC>(old) {
            return f(h, m, w, l);
        }
    }
    DefWindowProcW(h, m, w, l)
}

// ---------- layout ----------
fn layout(h: HWND) {
    unsafe {
        let a = app();
        if a.list.is_null() || IsIconic(h) != 0 {
            return;
        }
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(h, &mut rc);
        let width = rc.right;
        let height = rc.bottom;
        if width < 200 || height < 200 {
            return;
        }
        let pad = 8;
        let mut y = 8;
        let place = |w: HWND, x: i32, yy: i32, cw: i32, ch: i32| {
            if !w.is_null() {
                SetWindowPos(w, std::ptr::null_mut(), x, yy, cw, ch, SWP_NOZORDER);
            }
        };
        let b1 = [IDC_REP_SEL, IDC_REP_ALL, IDC_IMP_SEL_REPORT, IDC_IMP_REPORTS, IDC_PING_SEL, IDC_PING_ALL, IDC_UPTIME, IDC_AD];
        let avail = width - pad * 2 - 200;
        let bw = (avail - 7 * 4) / 8;
        for (i, id) in b1.iter().enumerate() {
            place(GetDlgItem(h, *id), pad + i as i32 * (bw + 4), y, bw, 26);
        }
        place(GetDlgItem(h, IDC_SETTINGS), width - pad - 192, y, 192, 26);
        y += 30;
        let b2 = [IDC_IMPORT, IDC_EXPORT, IDC_REF_SOCK, IDC_REF_DRIVE, IDC_REF_MON, IDC_OPEN_REPORT, IDC_SHOW_REPORT];
        let bw2 = (width - pad * 2 - 6 * 4) / 7;
        for (i, id) in b2.iter().enumerate() {
            place(GetDlgItem(h, *id), pad + i as i32 * (bw2 + 4), y, bw2, 26);
        }
        y += 32;
        place(GetDlgItem(h, 3001), pad, y + 3, 52, 20);
        place(a.search, pad + 54, y, 210, 24);
        let fx = pad + 54 + 210 + 8;
        let slot_w = (width - pad * 2 - (fx - pad) - 90 - 8 - 96) / 3;
        for i in 0..3 {
            let x = fx + i as i32 * (slot_w + 4);
            place(a.filter[i], x, y, slot_w - 34, 24);
            place(a.filter_btn[i], x + slot_w - 32, y, 32, 24);
        }
        place(GetDlgItem(h, IDC_RESET), width - pad - 80, y, 80, 24);
        place(GetDlgItem(h, IDC_SETS), width - pad - 80 - 96, y, 90, 24);
        y += 30;

        let status_h = 28;
        let bottom_h = 202;
        let mut list_h = height - y - bottom_h - status_h - pad * 2 - 6;
        if list_h < 100 {
            list_h = 100;
        }
        place(a.list, pad, y, width - pad * 2, list_h);
        y += list_h + 6;

        let left_w = (width - pad * 3) / 2;
        a.card1 = RECT { left: pad, top: y, right: pad + left_w, bottom: y + bottom_h };
        a.card2 = RECT { left: pad * 2 + left_w, top: y, right: width - pad, bottom: y + bottom_h };

        let bx = pad + 10;
        let by = y + 32;
        let label_w = 112;
        let mut edit_w = (left_w - 20 - 2 * label_w - 10) / 2;
        if edit_w < 90 {
            edit_w = 90;
        }
        let edit_x2 = bx + label_w + edit_w + 10;
        let l1 = [IDC_E_DEPT, IDC_E_FIO, IDC_E_POS, IDC_E_LOC, IDC_E_NAME];
        for (i, id) in l1.iter().enumerate() {
            SetWindowPos(GetDlgItem(h, 3002 + i as i32), std::ptr::null_mut(), bx, by + i as i32 * 24 + 4, label_w, 20, SWP_NOZORDER);
            place(GetDlgItem(h, *id), bx + label_w, by + i as i32 * 24, edit_w, 23);
        }
        let l2 = [IDC_E_PHONE, IDC_E_INV, IDC_E_SERIAL];
        for (i, id) in l2.iter().enumerate() {
            SetWindowPos(GetDlgItem(h, 3007 + i as i32), std::ptr::null_mut(), edit_x2, by + i as i32 * 24 + 4, label_w, 20, SWP_NOZORDER);
            place(GetDlgItem(h, *id), edit_x2 + label_w, by + i as i32 * 24, edit_w, 23);
        }
        // The note field starts at the "Местоположение:" row and ends at the
        // "Имя ПК:" row.
        SetWindowPos(GetDlgItem(h, 3010), std::ptr::null_mut(), edit_x2, by + 3 * 24 + 4, label_w, 20, SWP_NOZORDER);
        place(a.edits[8], edit_x2 + label_w, by + 3 * 24, edit_w, 23 + 24);

        let btn_y = y + bottom_h - 34;
        place(GetDlgItem(h, IDC_SAVE), bx, btn_y, 92, 26);
        place(GetDlgItem(h, IDC_ADD), bx + 98, btn_y, 108, 26);
        place(GetDlgItem(h, IDC_DEL), bx + 212, btn_y, 92, 26);
        place(a.details, pad * 2 + left_w + 8, by, width - pad * 3 - left_w - 16, bottom_h - 40);
        let prog_w = 300;
        place(a.progress, width - pad - prog_w, height - status_h + 4, prog_w, status_h - 10);
        place(a.status, pad, height - status_h, width - pad * 2 - prog_w - 8, status_h - 4);
        RedrawWindow(h, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW | RDW_ALLCHILDREN);
    }
}

// Custom drawn list header in Telegram colors.
unsafe extern "system" fn header_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    if m == WM_ERASEBKGND {
        return 1;
    }
    if m == WM_PAINT {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(h, &mut ps);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(h, &mut rc);
        let a = app();
        let p = palette(a.dark);
        let bg = CreateSolidBrush(p.header);
        FillRect(dc, &rc, bg);
        DeleteObject(bg as *mut _);
        SetBkMode(dc, TRANSPARENT as i32);
        SelectObject(dc, a.font_bold as *mut _);
        let count = SendMessageW(h, HDM_GETITEMCOUNT, 0, 0) as i32;
        for c in 0..count {
            let mut ir: RECT = std::mem::zeroed();
            SendMessageW(h, HDM_GETITEMRECT, c as usize, &mut ir as *mut _ as isize);
            if ir.right <= ir.left {
                continue;
            }
            let sep = RECT { left: ir.right - 1, top: ir.top + 6, right: ir.right, bottom: ir.bottom - 6 };
            let sb = CreateSolidBrush(p.border);
            FillRect(dc, &sep, sb);
            DeleteObject(sb as *mut _);
            let mut tr = ir;
            tr.left += 10;
            tr.right -= 16;
            SetTextColor(dc, p.header_text);
            let mut text = wz(COLS[c as usize].title);
            DrawTextW(dc, text.as_mut_ptr(), -1, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            if a.sort_col == c {
                let cx = ir.right - 12;
                let cy = (ir.top + ir.bottom) / 2;
                let mut pts = if a.sort_asc {
                    [POINT { x: cx - 5, y: cy + 3 }, POINT { x: cx + 5, y: cy + 3 }, POINT { x: cx, y: cy - 4 }]
                } else {
                    [POINT { x: cx - 5, y: cy - 3 }, POINT { x: cx + 5, y: cy - 3 }, POINT { x: cx, y: cy + 4 }]
                };
                let ab = CreateSolidBrush(p.accent);
                let old = SelectObject(dc, ab as *mut _);
                Polygon(dc, pts.as_mut_ptr(), 3);
                SelectObject(dc, old);
                DeleteObject(ab as *mut _);
            }
        }
        EndPaint(h, &ps);
        return 0;
    }
    let old = GetWindowLongPtrW(h, GWLP_USERDATA) as usize;
    if old != 0 {
        let proc_: WNDPROC = std::mem::transmute(old);
        if let Some(f) = proc_ {
            return f(h, m, w, l);
        }
    }
    DefWindowProcW(h, m, w, l)
}

// Theme coloured progress bar: the system control ignores its colours.
unsafe extern "system" fn progress_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    if m == WM_ERASEBKGND {
        return 1;
    }
    if m == WM_PAINT {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(h, &mut ps);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(h, &mut rc);
        let a = app();
        let p = palette(a.dark);
        let height = if rc.bottom > 0 { rc.bottom } else { 1 };
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        let track = CreateSolidBrush(p.border);
        let old_br = SelectObject(dc, track as *mut _);
        RoundRect(dc, 0, 0, rc.right, rc.bottom, height, height);
        let pos = a.prog_pos as i64;
        let high = a.prog_total as i64;
        if high > 0 && pos > 0 {
            let wpx = ((rc.right as i64 * pos / high).max(height as i64)) as i32;
            let bar = CreateSolidBrush(p.accent);
            SelectObject(dc, bar as *mut _);
            RoundRect(dc, 0, 0, wpx.min(rc.right), rc.bottom, height, height);
            DeleteObject(bar as *mut _);
        }
        SelectObject(dc, old_br);
        SelectObject(dc, old_pen);
        DeleteObject(track as *mut _);
        EndPaint(h, &ps);
        return 0;
    }
    let old = GetWindowLongPtrW(h, GWLP_USERDATA) as usize;
    if old != 0 {
        let proc_: WNDPROC = std::mem::transmute(old);
        if let Some(f) = proc_ {
            return f(h, m, w, l);
        }
    }
    DefWindowProcW(h, m, w, l)
}

// ---------- main window ----------
unsafe extern "system" fn main_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_TIMER => {
            if w == IDT_AUTO {
                actions::auto_tick();
                return 0;
            }
            if w == IDT_PROG {
                actions::job_tick();
                return 0;
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_KEYDOWN => {
            let ctrl = (GetKeyState(VK_CONTROL as i32) as u16) & 0x8000 != 0;
            let shift = (GetKeyState(VK_SHIFT as i32) as u16) & 0x8000 != 0;
            if table_key(w, shift, ctrl) {
                return 0;
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_SIZE => {
            if !app().list.is_null() && w != SIZE_MINIMIZED as usize {
                RedrawWindow(h, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ERASE);
                layout(h);
            }
            return 0;
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(l as *mut MINMAXINFO);
            mmi.ptMinTrackSize.x = 1000;
            mmi.ptMinTrackSize.y = 600;
            return 0;
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            let b = on_ctl_color(w as HDC, l as HWND, m);
            if !b.is_null() {
                return b as isize;
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_ERASEBKGND => {
            let dc = w as HDC;
            fill_bg(h, dc);
            draw_cards(dc);
            return 1;
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            fill_bg(h, dc);
            draw_cards(dc);
            draw_child_borders(h, dc);
            EndPaint(h, &ps);
            return 0;
        }
        WM_NOTIFY => {
            let nm = &*(l as *const NMHDR);
            if nm.idFrom == IDC_LIST as usize {
                if nm.code == LVN_GETDISPINFOW {
                    let di = &mut *(l as *mut NMLVDISPINFOW);
                    if di.item.iSubItem < 0 || di.item.iSubItem >= COL_COUNT as i32 {
                        return 0;
                    }
                    if di.item.iItem < 0 || di.item.iItem as usize >= app().view.len() {
                        return 0;
                    }
                    let a = app();
                    let r = a.view[di.item.iItem as usize];
                    let text = cell_text(&a.rows[r], di.item.iSubItem as usize, di.item.iItem as usize);
                    DISP_BUF = wz(&text);
                    di.item.pszText = DISP_BUF.as_mut_ptr();
                    return 0;
                }
                if nm.code == LVN_ITEMCHANGED {
                    actions::on_selection_changed();
                    return 0;
                }
                if nm.code == NM_CLICK || nm.code == NM_RCLICK {
                    let nmc = &*(l as *const NMITEMACTIVATE);
                    if nmc.iItem >= 0 {
                        let sub = sub_item_from_point(nmc.iItem, nmc.ptAction);
                        if sub >= 0 && sub < COL_COUNT as i32 {
                            app().last_sub_item = sub;
                        }
                    }
                    return 0;
                }
                if nm.code == LVN_COLUMNCLICK {
                    let nmlv = &*(l as *const NMLISTVIEW);
                    let col = nmlv.iSubItem;
                    let a = app();
                    if a.sort_col == col {
                        a.sort_asc = !a.sort_asc;
                    } else {
                        a.sort_col = col;
                        a.sort_asc = true;
                    }
                    actions::sort_view();
                    return 0;
                }
                if nm.code == NM_CUSTOMDRAW {
                    let cd = &mut *(l as *mut NMLVCUSTOMDRAW);
                    if cd.nmcd.dwDrawStage == CDDS_PREPAINT {
                        return CDRF_NOTIFYITEMDRAW as isize;
                    }
                    if cd.nmcd.dwDrawStage == CDDS_ITEMPREPAINT {
                        return (CDRF_NOTIFYSUBITEMDRAW | CDRF_NOTIFYPOSTPAINT) as isize;
                    }
                    if cd.nmcd.dwDrawStage == (CDDS_ITEMPREPAINT | CDDS_SUBITEM) {
                        let row = cd.nmcd.dwItemSpec as usize;
                        let a = app();
                        let p = palette(a.dark);
                        let sel = SendMessageW(a.list, LVM_GETITEMSTATE, cd.nmcd.dwItemSpec, LVIS_SELECTED as isize) & LVIS_SELECTED as isize != 0;
                        if row < a.view.len() && cd.iSubItem == COL_PING as i32 && !sel {
                            let v = lower_ascii(&a.rows[a.view[row]][COL_PING]);
                            if !v.is_empty() {
                                if v.contains("недоступ") {
                                    cd.clrText = p.red;
                                } else if v.contains("доступ") {
                                    cd.clrText = p.green;
                                }
                            }
                        }
                        return CDRF_DODEFAULT as isize;
                    }
                    if cd.nmcd.dwDrawStage == CDDS_ITEMPOSTPAINT {
                        // Telegram style row separator instead of grid lines.
                        let a = app();
                        let p = palette(a.dark);
                        let mut rc: RECT = std::mem::zeroed();
                        rc.left = LVIR_BOUNDS as i32;
                        if SendMessageW(a.list, LVM_GETITEMRECT, cd.nmcd.dwItemSpec, &mut rc as *mut _ as isize) != 0 {
                            rc.top = rc.bottom - 1;
                            let br = CreateSolidBrush(p.border);
                            FillRect(cd.nmcd.hdc, &rc, br);
                            DeleteObject(br as *mut _);
                        }
                        return CDRF_DODEFAULT as isize;
                    }
                    return CDRF_DODEFAULT as isize;
                }
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_DRAWITEM => {
            let di = &*(l as *const DRAWITEMSTRUCT);
            draw_owner_button(di);
            return 1;
        }
        WM_COMMAND => {
            if app().busy {
                return 0;
            }
            let id = loword(w) as i32;
            match id {
                IDC_SETTINGS => {
                    dialogs::settings_dialog();
                    return 0;
                }
                IDC_REP_SEL => {
                    actions::run_reports(false);
                    return 0;
                }
                IDC_REP_ALL => {
                    actions::run_reports(true);
                    return 0;
                }
                IDC_IMP_SEL_REPORT => {
                    actions::import_selected_report();
                    return 0;
                }
                IDC_IMP_REPORTS => {
                    actions::import_reports_from_dir();
                    return 0;
                }
                IDC_PING_SEL => {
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
                        show_message("Выберите ПК", "Пинг", MB_ICONINFORMATION);
                        return 0;
                    }
                    actions::ping_rows(&rows);
                    return 0;
                }
                IDC_PING_ALL => {
                    let a = app();
                    let rows: Vec<usize> = (0..a.rows.len()).collect();
                    actions::ping_rows(&rows);
                    return 0;
                }
                IDC_UPTIME => {
                    actions::uptime_selected();
                    return 0;
                }
                IDC_AD => {
                    actions::request_ad();
                    return 0;
                }
                IDC_IMPORT => {
                    actions::do_import();
                    return 0;
                }
                IDC_EXPORT => {
                    actions::do_export();
                    return 0;
                }
                IDC_REF_SOCK => {
                    actions::refresh_reference(0, "Обновить сокеты");
                    return 0;
                }
                IDC_REF_DRIVE => {
                    actions::refresh_reference(2, "Обновить базу HDD/SSD");
                    return 0;
                }
                IDC_REF_MON => {
                    actions::refresh_reference(1, "Обновить мониторы");
                    return 0;
                }
                IDC_OPEN_REPORT => {
                    actions::open_selected_report();
                    return 0;
                }
                IDC_SHOW_REPORT => {
                    actions::show_report_in_total_commander();
                    return 0;
                }
                IDC_SAVE => {
                    actions::save_fields();
                    return 0;
                }
                IDC_ADD => {
                    actions::add_pc();
                    return 0;
                }
                IDC_DEL => {
                    actions::delete_selected();
                    return 0;
                }
                IDC_SETS => {
                    actions::filter_sets_menu();
                    return 0;
                }
                IDC_RESET => {
                    let a = app();
                    set_text(a.search, "");
                    for i in 0..3 {
                        a.filter_vals[i].clear();
                        a.filter_col[i] = -1;
                        SendMessageW(a.filter[i], CB_SETCURSEL, 0, 0);
                    }
                    actions::update_filter_buttons();
                    actions::apply_filter();
                    return 0;
                }
                IDC_SEARCH => {
                    if hiword(w) as u32 == EN_CHANGE {
                        actions::apply_filter();
                        return 0;
                    }
                }
                IDC_FILTER1 | IDC_FILTER2 | IDC_FILTER3 => {
                    if hiword(w) as u32 == CBN_SELCHANGE {
                        let slot = (id - IDC_FILTER1) as usize;
                        let a = app();
                        let sel = SendMessageW(a.filter[slot], CB_GETCURSEL, 0, 0) as i32;
                        a.filter_col[slot] = sel - 1;
                        a.filter_vals[slot].clear();
                        actions::update_filter_buttons();
                        actions::apply_filter();
                        return 0;
                    }
                }
                IDC_FVAL1 | IDC_FVAL2 | IDC_FVAL3 => {
                    dialogs::filter_pick_values((id - IDC_FVAL1) as usize);
                    return 0;
                }
                _ => {}
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_APP_REF => {
            let res = updatedb::REF_RESULT.lock().ok().and_then(|mut g| g.take());
            if let Some((which, data)) = res {
                let title = updatedb::title_of(which);
                status(&format!("{}: запись базы…", title));
                match data.and_then(|d| updatedb::apply_reference(which, &d)) {
                    Ok((_rows, changed)) => {
                        db_reference_clear_cache();
                        let info = db_reference_info(which);
                        status(&format!("{}: {}", title, info));
                        let msg = format!("{}\nЗаписей: {}\nИзменено: {}", title, info, changed);
                        show_message(&msg, title, MB_ICONINFORMATION);
                    }
                    Err(e) => {
                        log_error(title, &e);
                        show_message(&format!("{}\n{}", title, e), title, MB_ICONWARNING);
                    }
                }
                actions::end_busy();
            }
            0
        }
        WM_APP_UPDATE => {
            let tag = UPDATE_TAG.lock().ok().and_then(|g| g.clone());
            if let Some(tag) = tag {
                let remote = tag.trim_start_matches('v').to_string();
                if version_newer(&remote, env!("CARGO_PKG_VERSION")) {
                    status(&format!("Доступна новая версия {}", remote));
                }
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            KillTimer(h, IDT_AUTO);
            let a = app();
            a.set.has_rect = true;
            let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
            wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            GetWindowPlacement(h, &mut wp);
            a.set.win_rect = (wp.rcNormalPosition.left, wp.rcNormalPosition.top, wp.rcNormalPosition.right, wp.rcNormalPosition.bottom);
            a.set.cols.clear();
            for c in 0..COL_COUNT {
                a.set.cols.push(SendMessageW(a.list, LVM_GETCOLUMNWIDTH, c, 0) as i32);
            }
            a.set.save();
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

fn create_controls(h: HWND) {
    unsafe {
        let a = app();
        let inst = a.hinst;
        make_button(h, IDC_SETTINGS, "Настройки");
        make_button(h, IDC_SETS, "Наборы");

        let b1 = [IDC_REP_SEL, IDC_REP_ALL, IDC_IMP_SEL_REPORT, IDC_IMP_REPORTS, IDC_PING_SEL, IDC_PING_ALL, IDC_UPTIME, IDC_AD];
        let t1 = [
            "Репорт для выбранных",
            "Репорт для всех",
            "Импорт репорта выбранного ПК",
            "Импорт всех репортов",
            "Пинг выбранных",
            "Пинг всех",
            "Время работы ПК",
            "Запросить данные из AD",
        ];
        for (i, id) in b1.iter().enumerate() {
            make_button(h, *id, t1[i]);
        }
        let b2 = [IDC_IMPORT, IDC_EXPORT, IDC_REF_SOCK, IDC_REF_DRIVE, IDC_REF_MON, IDC_OPEN_REPORT, IDC_SHOW_REPORT];
        let t2 = [
            "Импорт (xls/xlsx/csv/txt)...",
            "Экспорт...",
            "Обновить сокеты",
            "Обновить базу HDD/SSD",
            "Обновить мониторы",
            "Открыть репорт",
            "Показать в Total Commander",
        ];
        for (i, id) in b2.iter().enumerate() {
            make_button(h, *id, t2[i]);
        }

        make_label(h, 3001, "Поиск:");
        a.search = CreateWindowExW(
            0,
            wz("EDIT").as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
            0,
            0,
            10,
            10,
            h,
            IDC_SEARCH as usize as *mut _,
            inst,
            std::ptr::null(),
        );
        SendMessageW(a.search, WM_SETFONT, a.font as usize, 1);
        for i in 0..3 {
            a.filter[i] = CreateWindowExW(
                0,
                wz("COMBOBOX").as_ptr(),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
                0,
                0,
                10,
                400,
                h,
                (IDC_FILTER1 + i as i32) as usize as *mut _,
                inst,
                std::ptr::null(),
            );
            SendMessageW(a.filter[i], WM_SETFONT, a.font as usize, 1);
            let no_theme = wz(" ");
            SetWindowTheme(a.filter[i], no_theme.as_ptr(), no_theme.as_ptr());
            let old_combo = SetWindowLongPtrW(a.filter[i], GWLP_WNDPROC, combo_proc as *const () as isize);
            SetWindowLongPtrW(a.filter[i], GWLP_USERDATA, old_combo);
            a.filter_btn[i] = make_button(h, IDC_FVAL1 + i as i32, "\u{25BE}");
        }
        make_button(h, IDC_RESET, "Сброс");

        a.list = CreateWindowExW(
            0,
            WC_LISTVIEWW,
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | LVS_REPORT as u32 | LVS_OWNERDATA as u32 | LVS_SHOWSELALWAYS as u32,
            0,
            0,
            10,
            10,
            h,
            IDC_LIST as usize as *mut _,
            inst,
            std::ptr::null(),
        );
        SendMessageW(a.list, WM_SETFONT, a.font as usize, 1);
        let ex = (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP) as isize;
        SendMessageW(a.list, LVM_SETEXTENDEDLISTVIEWSTYLE, ex as usize, ex);
        let theme = wz("Explorer");
        SetWindowTheme(a.list, theme.as_ptr(), std::ptr::null());

        for c in 0..COL_COUNT {
            let title = wz(COLS[c].title);
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM;
            col.pszText = title.as_ptr() as *mut u16;
            col.cx = if c < a.set.cols.len() && a.set.cols[c] > 20 { a.set.cols[c] } else { COLS[c].width };
            col.iSubItem = c as i32;
            SendMessageW(a.list, LVM_INSERTCOLUMNW, c, &mut col as *mut _ as isize);
        }
        let old = SetWindowLongPtrW(a.list, GWLP_WNDPROC, list_proc as *const () as isize);
        SetWindowLongPtrW(a.list, GWLP_USERDATA, old);
        let header = SendMessageW(a.list, LVM_GETHEADER, 0, 0) as HWND;
        if !header.is_null() {
            SendMessageW(header, WM_SETFONT, a.font as usize, 1);
            let old_header = SetWindowLongPtrW(header, GWLP_WNDPROC, header_proc as *const () as isize);
            SetWindowLongPtrW(header, GWLP_USERDATA, old_header);
        }

        let lbl_left = ["Подразделение, код", "ФИО:", "Должность:", "Местоположение:", "Имя ПК:"];
        for (i, t) in lbl_left.iter().enumerate() {
            make_label(h, 3002 + i as i32, t);
        }
        let lbl_right = ["Телефон:", "Инвентарный №:", "Серийный №:"];
        for (i, t) in lbl_right.iter().enumerate() {
            make_label(h, 3007 + i as i32, t);
        }
        make_label(h, 3010, "Примечание:");

        let ids = [IDC_E_DEPT, IDC_E_FIO, IDC_E_POS, IDC_E_LOC, IDC_E_NAME, IDC_E_PHONE, IDC_E_INV, IDC_E_SERIAL, IDC_E_NOTE];
        for (i, id) in ids.iter().enumerate() {
            a.edits[i] = make_edit(h, *id, 0);
        }

        make_button(h, IDC_SAVE, "Сохранить");
        make_button(h, IDC_ADD, "Добавить ПК...");
        make_button(h, IDC_DEL, "Удалить");

        a.details = CreateWindowExW(
            0,
            wz("EDIT").as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | ES_MULTILINE as u32 | ES_READONLY as u32 | WS_VSCROLL | ES_AUTOVSCROLL as u32,
            0,
            0,
            10,
            10,
            h,
            IDC_DETAILS as usize as *mut _,
            inst,
            std::ptr::null(),
        );
        SendMessageW(a.details, WM_SETFONT, a.font as usize, 1);

        a.status = CreateWindowExW(
            0,
            wz("STATIC").as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | SS_LEFT as u32 | SS_CENTERIMAGE as u32 | SS_ENDELLIPSIS as u32,
            0,
            0,
            10,
            10,
            h,
            IDC_STATUS as usize as *mut _,
            inst,
            std::ptr::null(),
        );
        SendMessageW(a.status, WM_SETFONT, a.font as usize, 1);

        a.progress = CreateWindowExW(
            0,
            PROGRESS_CLASSW,
            std::ptr::null(),
            WS_CHILD | PBS_SMOOTH as u32,
            0,
            0,
            10,
            16,
            h,
            IDC_PROGRESS as usize as *mut _,
            inst,
            std::ptr::null(),
        );
        SendMessageW(a.progress, PBM_SETRANGE32, 0, 1);
        let dense = wz(" ");
        SetWindowTheme(a.progress, dense.as_ptr(), dense.as_ptr());
        let old_prog = SetWindowLongPtrW(a.progress, GWLP_WNDPROC, progress_proc as *const () as isize);
        SetWindowLongPtrW(a.progress, GWLP_USERDATA, old_prog);
    }
}

// Lets the system theme draw dark scroll bars for controls that use
// "DarkMode_Explorer". The call is an undocumented uxtheme export (ordinal 135),
// so a missing export is not an error.
unsafe fn enable_dark_app_mode() {
    let name = wz("uxtheme.dll");
    let lib = LoadLibraryW(name.as_ptr());
    if lib.is_null() {
        return;
    }
    if let Some(addr) = GetProcAddress(lib, 135 as *const u8) {
        let set: extern "system" fn(i32) -> i32 = std::mem::transmute(addr);
        set(2);
    }
}

fn main() {
    // A crash writes the reason to pcbase.log, so a problem on another PC can be read later.
    std::panic::set_hook(Box::new(|info| {
        log_error("panic", &info.to_string());
    }));
    log_line(&format!("Запуск pcbase {} ({})", env!("CARGO_PKG_VERSION"), exe_dir().to_string_lossy()));
    unsafe {
        UI_THREAD_ID.store(GetCurrentThreadId(), Ordering::SeqCst);
        let hinst = GetModuleHandleW(std::ptr::null());
        let mut icc: INITCOMMONCONTROLSEX = std::mem::zeroed();
        icc.dwSize = std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32;
        icc.dwICC = ICC_LISTVIEW_CLASSES | ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS;
        InitCommonControlsEx(&icc);
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        enable_dark_app_mode();

        let mut set = Settings::default();
        set.load();
        if set.report_dir.is_empty() {
            set.report_dir = default_report_dir().to_string_lossy().into_owned();
        }
        if set.script_path.is_empty() {
            let p = join_path(&exe_dir(), "report2.cmd");
            if file_exists(&p) {
                set.script_path = p.to_string_lossy().into_owned();
            }
        }
        if set.ad_script.is_empty() {
            set.ad_script = join_path(&exe_dir(), "ad_lookup.ps1").to_string_lossy().into_owned();
        }

        if let Err(err) = db_open_all() {
            let t = wz(&err);
            let c = wz("База данных");
            MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_ICONERROR);
            return;
        }
        let rows = db_load_all();

        let mut ncm: NONCLIENTMETRICSW = std::mem::zeroed();
        ncm.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
        SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, ncm.cbSize, &mut ncm as *mut _ as *mut _, 0);
        // Telegram style: Segoe UI, 13 px, ClearType. Headers use semibold.
        let mut lf = ncm.lfMessageFont;
        lf.lfHeight = -13;
        lf.lfWeight = 400;
        lf.lfQuality = CLEARTYPE_QUALITY as u8;
        let face = wz("Segoe UI");
        lf.lfFaceName = [0; 32];
        for (i, ch) in face.iter().take(31).enumerate() {
            lf.lfFaceName[i] = *ch;
        }
        let font = CreateFontIndirectW(&lf);
        let mut lfb = lf;
        lfb.lfWeight = 600;
        let font_bold = CreateFontIndirectW(&lfb);

        APP = Some(App {
            hinst,
            main: std::ptr::null_mut(),
            list: std::ptr::null_mut(),
            status: std::ptr::null_mut(),
            details: std::ptr::null_mut(),
            progress: std::ptr::null_mut(),
            prog_pos: 0,
            prog_total: 0,
            edits: [std::ptr::null_mut(); 9],
            filter: [std::ptr::null_mut(); 3],
            filter_btn: [std::ptr::null_mut(); 3],
            search: std::ptr::null_mut(),
            filter_col: [-1, -1, -1],
            filter_vals: [Default::default(), Default::default(), Default::default()],
            set,
            rows,
            view: Vec::new(),
            last_sub_item: 0,
            sort_col: -1,
            sort_asc: true,
            dark: false,
            bg_brush: std::ptr::null_mut(),
            edit_brush: std::ptr::null_mut(),
            font,
            font_bold,
            job: None,
            auto_last_hour: -1,
            busy: false,
            old_font: std::ptr::null_mut(),
            card1: std::mem::zeroed(),
            card2: std::mem::zeroed(),
        });

        let cls_name = wz("PcBaseMain");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(main_proc);
        wc.hInstance = hinst;
        wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        wc.hbrBackground = std::ptr::null_mut();
        wc.lpszClassName = cls_name.as_ptr();
        wc.hIcon = icon_load(hinst);
        RegisterClassW(&wc);

        let a = app();
        let mut width = 1400;
        let mut height = 860;
        let mut x = CW_USEDEFAULT;
        let mut y = CW_USEDEFAULT;
        if a.set.has_rect {
            x = a.set.win_rect.0;
            y = a.set.win_rect.1;
            width = a.set.win_rect.2;
            height = a.set.win_rect.3;
        }
        let title = wz("База компьютеров (AIDA64)");
        let main = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            width,
            height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if main.is_null() {
            return;
        }
        app().main = main;

        let icon_name = wz("APPICON");
        let big = LoadImageW(hinst, icon_name.as_ptr(), IMAGE_ICON, GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON), 0);
        let small = LoadImageW(hinst, icon_name.as_ptr(), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), 0);
        if !big.is_null() {
            SendMessageW(main, WM_SETICON, ICON_BIG as usize, big as isize);
        }
        if !small.is_null() {
            SendMessageW(main, WM_SETICON, ICON_SMALL as usize, small as isize);
        }

        let mut st: SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        app().auto_last_hour = st.wHour as i32;
        SetTimer(main, IDT_AUTO, 30000, None);

        create_controls(main);
        apply_theme();
        layout(main);
        actions::fill_filter_combos();
        actions::apply_filter();
        if !app().view.is_empty() {
            let item = LVITEMW {
                mask: LVIF_STATE,
                iItem: 0,
                state: (LVIS_SELECTED | LVIS_FOCUSED) as u32,
                stateMask: (LVIS_SELECTED | LVIS_FOCUSED) as u32,
                ..std::mem::zeroed()
            };
            SendMessageW(app().list, LVM_SETITEMSTATE, 0, &item as *const _ as isize);
            actions::on_selection_changed();
            SetFocus(app().list);
        }

        ShowWindow(main, SW_SHOWMAXIMIZED);
        UpdateWindow(main);

        if app().set.startup_check {
            actions::start_auto_check();
        }

        // The update check talks to GitHub on a worker thread and reports back
        // with WM_APP_UPDATE, so a slow network cannot hold up the window.
        let main_ptr = main as usize;
        std::thread::spawn(move || match latest_release_tag() {
            Some(tag) => {
                log_line(&format!("Обновление: последний релиз {}", tag));
                if let Ok(mut g) = UPDATE_TAG.lock() {
                    *g = Some(tag);
                }
                PostMessageW(main_ptr as HWND, WM_APP_UPDATE, 0, 0);
            }
            None => log_line("Обновление: нет ответа от GitHub"),
        });

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            // The window is not a dialog, so Tab is handled here: it works from
            // every control, not only from the list.
            if msg.message == WM_KEYDOWN && msg.wParam == VK_TAB as usize {
                let shift = (GetKeyState(VK_SHIFT as i32) as u16) & 0x8000 != 0;
                focus_next(shift);
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        db_close_all();
        CoUninitialize();
    }
}
