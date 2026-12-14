// Export and import of TXT, CSV, XLS and XLSX.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use crate::common::*;
use crate::db::*;

pub const FMT_TXT: i32 = 0;
pub const FMT_CSV: i32 = 1;
pub const FMT_XLS: i32 = 2;
pub const FMT_XLSX: i32 = 3;

fn xml_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            _ => o.push(c),
        }
    }
    o
}

fn xml_unescape(s: &str) -> String {
    let mut o = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '&' {
            o.push(chars[i]);
            i += 1;
            continue;
        }
        let mut sc = None;
        for j in i + 1..chars.len() {
            if chars[j] == ';' {
                sc = Some(j);
                break;
            }
        }
        let sc = match sc {
            Some(x) => x,
            None => {
                o.push('&');
                i += 1;
                continue;
            }
        };
        let ent: String = chars[i + 1..sc].iter().collect();
        match ent.as_str() {
            "amp" => o.push('&'),
            "lt" => o.push('<'),
            "gt" => o.push('>'),
            "quot" => o.push('"'),
            "apos" => o.push('\''),
            _ if ent.starts_with('#') => {
                let code = if ent.len() > 1 && (ent.as_bytes()[1] == b'x' || ent.as_bytes()[1] == b'X') {
                    i64::from_str_radix(&ent[2..], 16).unwrap_or(0)
                } else {
                    ent[1..].parse().unwrap_or(0)
                };
                if code > 0 {
                    if let Some(c) = char::from_u32(code as u32) {
                        o.push(c);
                    }
                }
            }
            _ => {
                o.push('&');
                o.push_str(&ent);
                o.push(';');
            }
        }
        i = sc + 1;
    }
    o
}

fn csv_quote(s: &str, sep: char) -> String {
    let need = s.contains(sep) || s.contains('"') || s.contains('\n') || s.contains('\r');
    if !need {
        return s.to_string();
    }
    format!("\"{}\"", replace_all(s, "\"", "\"\""))
}

fn parse_csv_line(line: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_q {
            if c == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    cur.push('"');
                    i += 1;
                } else {
                    in_q = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_q = true;
        } else if c == sep {
            out.push(cur.clone());
            cur.clear();
        } else {
            cur.push(c);
        }
        i += 1;
    }
    out.push(cur);
    out
}

// ---------------- ZIP (stored only) ----------------
fn crc_table() -> [u32; 256] {
    let mut tab = [0u32; 256];
    for (i, slot) in tab.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
        }
        *slot = c;
    }
    tab
}

fn crc32buf(data: &[u8]) -> u32 {
    let tab = crc_table();
    let mut c = 0xFFFFFFFFu32;
    for b in data {
        c = tab[((c ^ (*b as u32)) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFFFFFF
}

fn put16(s: &mut Vec<u8>, v: u16) {
    s.extend_from_slice(&v.to_le_bytes());
}
fn put32(s: &mut Vec<u8>, v: u32) {
    s.extend_from_slice(&v.to_le_bytes());
}
fn get16(s: &[u8], p: usize) -> u16 {
    if p + 1 >= s.len() {
        return 0;
    }
    u16::from_le_bytes([s[p], s[p + 1]])
}
fn get32(s: &[u8], p: usize) -> u32 {
    if p + 3 >= s.len() {
        return 0;
    }
    u32::from_le_bytes([s[p], s[p + 1], s[p + 2], s[p + 3]])
}

fn make_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let crc = crc32buf(data);
        let off = out.len() as u32;
        put32(&mut out, 0x04034b50);
        put16(&mut out, 20);
        put16(&mut out, 0);
        put16(&mut out, 0);
        put16(&mut out, 0);
        put16(&mut out, 0);
        put32(&mut out, crc);
        put32(&mut out, data.len() as u32);
        put32(&mut out, data.len() as u32);
        put16(&mut out, name.len() as u16);
        put16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        put32(&mut central, 0x02014b50);
        put16(&mut central, 20);
        put16(&mut central, 20);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put32(&mut central, crc);
        put32(&mut central, data.len() as u32);
        put32(&mut central, data.len() as u32);
        put16(&mut central, name.len() as u16);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put32(&mut central, 0);
        put32(&mut central, off);
        central.extend_from_slice(name.as_bytes());
    }
    let cd_off = out.len() as u32;
    out.extend_from_slice(&central);
    put32(&mut out, 0x06054b50);
    put16(&mut out, 0);
    put16(&mut out, 0);
    put16(&mut out, entries.len() as u16);
    put16(&mut out, entries.len() as u16);
    put32(&mut out, central.len() as u32);
    put32(&mut out, cd_off);
    put16(&mut out, 0);
    out
}

fn zip_read_stored(zip: &[u8]) -> Option<BTreeMap<String, Vec<u8>>> {
    let mut eocd = None;
    let start = if zip.len() >= 22 { zip.len() - 22 } else { 0 };
    let mut i = start as isize;
    while i >= 0 {
        if get32(zip, i as usize) == 0x06054b50 {
            eocd = Some(i as usize);
            break;
        }
        i -= 1;
    }
    let eocd = eocd?;
    let count = get16(zip, eocd + 10);
    let cd_off = get32(zip, eocd + 16) as usize;
    let mut p = cd_off;
    let mut out = BTreeMap::new();
    for _ in 0..count {
        if get32(zip, p) != 0x02014b50 {
            return None;
        }
        let method = get16(zip, p + 10);
        let csize = get32(zip, p + 20) as usize;
        let nlen = get16(zip, p + 28) as usize;
        let elen = get16(zip, p + 30) as usize;
        let clen = get16(zip, p + 32) as usize;
        let local_off = get32(zip, p + 42) as usize;
        let name = String::from_utf8_lossy(zip.get(p + 46..p + 46 + nlen)?).into_owned();
        if local_off + 30 <= zip.len() {
            let lnlen = get16(zip, local_off + 26) as usize;
            let lelen = get16(zip, local_off + 28) as usize;
            let data_off = local_off + 30 + lnlen + lelen;
            if data_off + csize <= zip.len() {
                let compressed = &zip[data_off..data_off + csize];
                let decompressed = match method {
                    0 => compressed.to_vec(),
                    8 => {
                        let mut dec = flate2::read::DeflateDecoder::new(compressed);
                        let mut buf = Vec::new();
                        if dec.read_to_end(&mut buf).is_ok() { buf } else { p += 46 + nlen + elen + clen; continue; }
                    }
                    _ => { p += 46 + nlen + elen + clen; continue; }
                };
                out.insert(name, decompressed);
            }
        }
        p += 46 + nlen + elen + clen;
    }
    Some(out)
}

// ---------------- export ----------------
pub fn export_format_ext(f: i32) -> &'static str {
    match f {
        FMT_TXT => "txt",
        FMT_CSV => "csv",
        FMT_XLS => "xls",
        _ => "xlsx",
    }
}

fn joined_delimited(rows: &[Row], sep: char, quote: bool) -> String {
    let mut out = String::new();
    for (c, col) in COLS.iter().enumerate() {
        if c > 0 {
            out.push(sep);
        }
        let q = if quote { csv_quote(col.title, sep) } else { col.title.to_string() };
        out.push_str(&q);
    }
    out.push('\n');
    for r in rows {
        for (c, v) in r.iter().enumerate() {
            if c > 0 {
                out.push(sep);
            }
            let q = if quote { csv_quote(v, sep) } else { v.clone() };
            out.push_str(&q);
        }
        out.push('\n');
    }
    out
}

fn col_letters(mut c: i32) -> String {
    let mut s = String::new();
    c += 1;
    while c > 0 {
        let m = (c - 1) % 26;
        s.insert(0, (b'A' + m as u8) as char);
        c = (c - 1) / 26;
    }
    s
}

fn make_xlsx(rows: &[Row]) -> Vec<u8> {
    let mut sheet = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>",
    );
    let add_row = |sheet: &mut String, rn: i32, vals: &[String]| {
        sheet.push_str(&format!("<row r=\"{}\">", rn));
        for (c, v) in vals.iter().enumerate() {
            if v.is_empty() {
                continue;
            }
            sheet.push_str(&format!(
                "<c r=\"{}{}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                col_letters(c as i32),
                rn,
                xml_escape(v)
            ));
        }
        sheet.push_str("</row>");
    };
    let header: Vec<String> = COLS.iter().map(|c| c.title.to_string()).collect();
    add_row(&mut sheet, 1, &header);
    let mut rn = 2;
    for r in rows {
        add_row(&mut sheet, rn, r);
        rn += 1;
    }
    sheet.push_str("</sheetData></worksheet>");

    let ct = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
        <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
        <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
        </Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>\
        </Relationships>";
    let wb = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
        xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
        <sheets><sheet name=\"PC\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>";
    let wbrels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
        </Relationships>";
    let entries = vec![
        ("[Content_Types].xml".to_string(), ct.as_bytes().to_vec()),
        ("_rels/.rels".to_string(), rels.as_bytes().to_vec()),
        ("xl/workbook.xml".to_string(), wb.as_bytes().to_vec()),
        ("xl/_rels/workbook.xml.rels".to_string(), wbrels.as_bytes().to_vec()),
        ("xl/worksheets/sheet1.xml".to_string(), sheet.as_bytes().to_vec()),
    ];
    make_zip(&entries)
}

fn make_xml_spreadsheet(rows: &[Row]) -> String {
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <?mso-application progid=\"Excel.Sheet\"?>\n\
         <Workbook xmlns=\"urn:schemas-microsoft-com:office:spreadsheet\" \
         xmlns:ss=\"urn:schemas-microsoft-com:office:spreadsheet\">\
         <Worksheet ss:Name=\"PC\"><Table>",
    );
    let cell = |s: &mut String, v: &str| {
        s.push_str(&format!("<Cell><Data ss:Type=\"String\">{}</Data></Cell>", xml_escape(v)));
    };
    s.push_str("<Row>");
    for c in COLS.iter() {
        cell(&mut s, c.title);
    }
    s.push_str("</Row>");
    for r in rows {
        s.push_str("<Row>");
        for v in r.iter() {
            cell(&mut s, v);
        }
        s.push_str("</Row>");
    }
    s.push_str("</Table></Worksheet></Workbook>");
    s
}

pub fn export_rows(path: &Path, fmt: i32, rows: &[Row]) -> Result<(), String> {
    if fmt == FMT_XLSX {
        let data = make_xlsx(rows);
        if data.is_empty() {
            return Err("Нет данных для экспорта".into());
        }
        if !write_file_bytes(path, &data) {
            return Err("Не удалось записать файл".into());
        }
        return Ok(());
    }
    let (data, bom) = match fmt {
        FMT_TXT => (joined_delimited(rows, '\t', false), true),
        FMT_CSV => (joined_delimited(rows, ';', true), true),
        FMT_XLS => (make_xml_spreadsheet(rows), false),
        _ => (String::new(), false),
    };
    if data.is_empty() {
        return Err("Нет данных для экспорта".into());
    }
    if !write_file_bytes_bom(path, &data, bom, fmt == FMT_TXT || fmt == FMT_CSV) {
        return Err("Не удалось записать файл".into());
    }
    Ok(())
}

// ---------------- import ----------------
fn col_by_title(title: &str) -> Option<usize> {
    let t = lower_ascii(&trim(title));
    if t.is_empty() {
        return None;
    }
    for (c, col) in COLS.iter().enumerate() {
        if lower_ascii(col.title) == t {
            return Some(c);
        }
    }
    let alt: &[(&str, usize)] = &[
        ("№", COL_NR), ("п/п", COL_NR), ("номер", COL_NR),
        ("подразделение", COL_DEPT), ("код подразделения", COL_DEPT),
        ("фио", COL_FIO), ("должность", COL_POS), ("местоположение", COL_LOC),
        ("телефон", COL_PHONE), ("инвентарный номер", COL_INV), ("инв. номер", COL_INV),
        ("серийный номер", COL_SERIAL), ("примечание", COL_NOTE), ("имя пк", COL_NAME),
        ("имя компьютера", COL_NAME), ("ip", COL_IP), ("ip-адрес", COL_IP),
        ("процессор", COL_CPU), ("сокет", COL_SOCKET), ("материнская плата", COL_MB),
        ("ос", COL_OS), ("версия ос", COL_OSBUILD), ("разрядность", COL_OSBIT),
        ("дата репорта", COL_DATE), ("файл репорта", COL_FILE),
    ];
    for (k, v) in alt {
        if *k == t {
            return Some(*v);
        }
    }
    for (c, col) in COLS.iter().enumerate() {
        let gt = lower_ascii(col.title);
        if t.contains(&gt) || gt.contains(&t) {
            return Some(c);
        }
    }
    None
}

fn apply_grid(grid: &[Vec<String>], out: &mut Vec<Row>) {
    if grid.is_empty() {
        return;
    }
    let mut header_row: Option<usize> = None;
    let mut map: Vec<Option<usize>> = Vec::new();
    for (r, row) in grid.iter().enumerate().take(5) {
        let mut m = Vec::new();
        let mut matched = 0;
        for cell in row {
            let c = col_by_title(cell);
            if c.is_some() {
                matched += 1;
            }
            m.push(c);
        }
        if matched >= 3 || (matched >= 1 && m.iter().any(|c| *c == Some(COL_NAME))) {
            header_row = Some(r);
            map = m;
            break;
        }
    }
    let start = match header_row {
        Some(h) => {
            if map.is_empty() {
                map = (0..COL_COUNT).map(Some).collect();
            }
            h + 1
        }
        None => {
            map = (0..COL_COUNT).map(Some).collect();
            0
        }
    };
    for row in grid.iter().skip(start) {
        let mut r = new_row();
        let mut any = false;
        for (c, cell) in row.iter().enumerate() {
            if c >= map.len() {
                break;
            }
            let idx = match map[c] {
                Some(i) => i,
                None => continue,
            };
            r[idx] = trim(cell);
            if !r[idx].is_empty() {
                any = true;
            }
        }
        if !any || r[COL_NAME].is_empty() {
            continue;
        }
        out.push(r);
    }
}

fn xml_row_cells(row_xml: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut p = 0;
    while let Some(rel) = row_xml[p..].find("<Cell") {
        let cell_pos = p + rel;
        let cell_end = row_xml[cell_pos..].find("</Cell>").map(|x| cell_pos + x);
        let self_end = row_xml[cell_pos..].find("/>").map(|x| cell_pos + x);
        if let Some(se) = self_end {
            if cell_end.map(|ce| se < ce).unwrap_or(true) {
                let tag = &row_xml[cell_pos..se];
                if let Some(ip) = tag.find("ss:Index=\"") {
                    let idx: i32 = tag[ip + 10..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(-1);
                    if idx > 0 {
                        while cells.len() < (idx - 1) as usize {
                            cells.push(String::new());
                        }
                        cells.push(String::new());
                    }
                }
                p = se + 2;
                continue;
            }
        }
        let ce = match cell_end {
            Some(x) => x,
            None => break,
        };
        let body = &row_xml[cell_pos..ce];
        let mut idx: i32 = -1;
        if let Some(ip) = body.find("ss:Index=\"") {
            idx = body[ip + 10..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(-1);
        }
        let mut text = String::new();
        if let Some(d) = body.find("<Data") {
            if let Some(gt_rel) = body[d..].find('>') {
                let gt = d + gt_rel;
                if let Some(de_rel) = body[gt..].find("</Data>") {
                    let de = gt + de_rel;
                    text = xml_unescape(&body[gt + 1..de]);
                }
            }
        }
        if idx > 0 {
            while cells.len() < (idx - 1) as usize {
                cells.push(String::new());
            }
            cells.push(text);
        } else {
            cells.push(text);
        }
        p = ce + 7;
    }
    cells
}

pub fn import_rows(path: &Path) -> Result<Vec<Row>, String> {
    let name = lower_ascii(&file_name_of(path));
    let ext = match name.rfind('.') {
        Some(d) => &name[d + 1..],
        None => "",
    };
    let raw = match read_file_bytes(path) {
        Some(r) => r,
        None => return Err("Не удалось открыть файл".into()),
    };
    let mut rows_out: Vec<Row> = Vec::new();

    if ext == "xlsx" {
        let files = match zip_read_stored(&raw) {
            Some(f) => f,
            None => {
                return Err("Формат xlsx не поддерживается для чтения (сохраните файл как CSV или используйте файл, созданный этой программой)".into())
            }
        };
        let sheet = match files.get("xl/worksheets/sheet1.xml") {
            Some(s) => s,
            None => {
                return Err("Формат xlsx не поддерживается для чтения (сохраните файл как CSV или используйте файл, созданный этой программой)".into())
            }
        };
        let sheet = String::from_utf8_lossy(sheet).into_owned();
        let mut shared: Vec<String> = Vec::new();
        if let Some(ss) = files.get("xl/sharedStrings.xml") {
            let ss = String::from_utf8_lossy(ss).into_owned();
            let mut p = 0;
            while let Some(rel) = ss[p..].find("<si>") {
                let s0 = p + rel;
                let e = match ss[s0..].find("</si>") {
                    Some(x) => s0 + x,
                    None => break,
                };
                let body = &ss[s0..e];
                let mut v = String::new();
                if let Some(t) = body.find("<t") {
                    if let Some(gt_rel) = body[t..].find('>') {
                        let gt = t + gt_rel;
                        if let Some(te_rel) = body[gt..].find("</t>") {
                            let te = gt + te_rel;
                            v = xml_unescape(&body[gt + 1..te]);
                        }
                    }
                }
                shared.push(v);
                p = e + 5;
            }
        }
        let mut grid: Vec<Vec<String>> = Vec::new();
        let mut p = 0;
        while let Some(rel) = sheet[p..].find("<row") {
            let s0 = p + rel;
            let e = match sheet[s0..].find("</row>") {
                Some(x) => s0 + x,
                None => break,
            };
            let row_xml = &sheet[s0..e];
            let mut cells = Vec::new();
            let mut q = 0;
            while let Some(relq) = row_xml[q..].find("<c ") {
                let c0 = q + relq;
                let ce = row_xml[c0..].find("</c>").map(|x| c0 + x);
                let self_end = row_xml[c0..].find("/>").map(|x| c0 + x);
                if let Some(se) = self_end {
                    if ce.map(|x| se < x).unwrap_or(true) {
                        cells.push(String::new());
                        q = se + 2;
                        continue;
                    }
                }
                let ce = match ce {
                    Some(x) => x,
                    None => break,
                };
                let body = &row_xml[c0..ce];
                let mut cell_index: i32 = -1;
                if let Some(rp) = body.find(" r=\"") {
                    let mut i = rp + 4;
                    let b = body.as_bytes();
                    let mut idx = 0i32;
                    while i < b.len() && b[i].is_ascii_uppercase() {
                        idx = idx * 26 + (b[i] - b'A' + 1) as i32;
                        i += 1;
                    }
                    cell_index = idx - 1;
                }
                let mut val = String::new();
                if let Some(ip) = body.find("<is>") {
                    if let Some(t) = body[ip..].find("<t") {
                        let t = ip + t;
                        if let Some(gt_rel) = body[t..].find('>') {
                            let gt = t + gt_rel;
                            if let Some(te_rel) = body[gt..].find("</t>") {
                                val = xml_unescape(&body[gt + 1..gt + te_rel]);
                            }
                        }
                    }
                } else if let Some(vp) = body.find("<v>") {
                    if let Some(ve_rel) = body[vp..].find("</v>") {
                        let ve = vp + ve_rel;
                        let mut rawv = body[vp + 3..ve].to_string();
                        if body.contains("t=\"s\"") {
                            let idx: usize = rawv.parse().unwrap_or(usize::MAX);
                            if idx < shared.len() {
                                rawv = shared[idx].clone();
                            }
                        }
                        val = rawv;
                    }
                }
                if cell_index >= 0 {
                    while cells.len() < cell_index as usize {
                        cells.push(String::new());
                    }
                    if cells.len() == cell_index as usize {
                        cells.push(val);
                    } else {
                        cells[cell_index as usize] = val;
                    }
                } else {
                    cells.push(val);
                }
                q = ce + 4;
            }
            grid.push(cells);
            p = e + 6;
        }
        apply_grid(&grid, &mut rows_out);
        if rows_out.is_empty() {
            return Err("В файле нет строк с именем ПК".into());
        }
        return Ok(rows_out);
    }

    let text = read_text_file(path);
    if text.is_empty() {
        return Err("Файл пуст".into());
    }

    if ext == "xls" {
        let mut grid: Vec<Vec<String>> = Vec::new();
        let mut p = 0;
        while let Some(rel) = text[p..].find("<Row") {
            let s0 = p + rel;
            let e = match text[s0..].find("</Row>") {
                Some(x) => s0 + x,
                None => break,
            };
            grid.push(xml_row_cells(&text[s0..e]));
            p = e + 6;
        }
        if grid.is_empty() {
            return Err("Не удалось прочитать xls (поддерживается XML-формат этой программы)".into());
        }
        apply_grid(&grid, &mut rows_out);
        if rows_out.is_empty() {
            return Err("В файле нет строк с именем ПК".into());
        }
        return Ok(rows_out);
    }

    // txt / csv
    let mut sep = '\t';
    let first_line = text.split('\n').next().unwrap_or("");
    if ext == "csv" {
        sep = ';';
        if !first_line.contains(';') && first_line.contains(',') {
            sep = ',';
        }
    } else if !first_line.contains('\t') {
        sep = if first_line.contains(';') { ';' } else { ',' };
    }
    let mut grid: Vec<Vec<String>> = Vec::new();
    for line in split_lines(&text) {
        if trim(&line).is_empty() {
            continue;
        }
        grid.push(if sep == '\t' { split_str(&line, '\t', true) } else { parse_csv_line(&line, sep) });
    }
    apply_grid(&grid, &mut rows_out);
    if rows_out.is_empty() {
        return Err("В файле нет строк с именем ПК".into());
    }
    Ok(rows_out)
}
