// SQLite storage: user data, PC data and reference databases.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use rusqlite::{params, Connection, OptionalExtension};

use crate::common::*;

pub const COL_NR: usize = 0;
pub const COL_DEPT: usize = 1;
pub const COL_FIO: usize = 2;
pub const COL_POS: usize = 3;
pub const COL_LOC: usize = 4;
pub const COL_PHONE: usize = 5;
pub const COL_INV: usize = 6;
pub const COL_SERIAL: usize = 7;
pub const COL_NOTE: usize = 8;
pub const COL_NAME: usize = 9;
pub const COL_PING: usize = 10;
pub const COL_IP: usize = 11;
pub const COL_UPTIME: usize = 12;
pub const COL_CPU: usize = 13;
pub const COL_SOCKET: usize = 14;
pub const COL_MB: usize = 15;
pub const COL_RAMTYPE: usize = 16;
pub const COL_RAMSIZE: usize = 17;
pub const COL_RAMFREQ: usize = 18;
pub const COL_RAMSLOTS: usize = 19;
pub const COL_DISKMODEL: usize = 20;
pub const COL_DISKTYPE: usize = 21;
pub const COL_DISKIF: usize = 22;
pub const COL_DISKSIZE: usize = 23;
pub const COL_DISKCNT: usize = 24;
pub const COL_GPU: usize = 25;
pub const COL_VRAM: usize = 26;
pub const COL_MONMODEL: usize = 27;
pub const COL_MONDIAG: usize = 28;
pub const COL_MONSN: usize = 29;
pub const COL_OS: usize = 30;
pub const COL_OSBUILD: usize = 31;
pub const COL_OSBIT: usize = 32;
pub const COL_DATE: usize = 33;
pub const COL_FILE: usize = 34;
pub const COL_COUNT: usize = 35;

pub struct ColDef {
    pub title: &'static str,
    pub width: i32,
    pub key: &'static str,
}

pub const COLS: [ColDef; COL_COUNT] = [
    ColDef { title: "№", width: 44, key: "nr" },
    ColDef { title: "Подразделение, код", width: 160, key: "dept" },
    ColDef { title: "ФИО", width: 180, key: "fio" },
    ColDef { title: "Должность", width: 150, key: "pos" },
    ColDef { title: "Местоположение", width: 160, key: "loc" },
    ColDef { title: "Телефон", width: 100, key: "phone" },
    ColDef { title: "Инв. №", width: 70, key: "inv" },
    ColDef { title: "Серийный №", width: 110, key: "serial" },
    ColDef { title: "Примечание", width: 140, key: "note" },
    ColDef { title: "Имя ПК", width: 110, key: "name" },
    ColDef { title: "Доступность", width: 100, key: "ping" },
    ColDef { title: "IP-адрес", width: 105, key: "ip" },
    ColDef { title: "Время работы ПК", width: 105, key: "uptime" },
    ColDef { title: "Процессор", width: 185, key: "cpu" },
    ColDef { title: "Сокет", width: 70, key: "socket" },
    ColDef { title: "Материнская плата", width: 175, key: "mb" },
    ColDef { title: "ОЗУ: тип", width: 70, key: "ramtype" },
    ColDef { title: "ОЗУ: объём", width: 75, key: "ramsize" },
    ColDef { title: "ОЗУ: частота", width: 80, key: "ramfreq" },
    ColDef { title: "ОЗУ: слоты", width: 75, key: "ramslots" },
    ColDef { title: "Диски: модель", width: 190, key: "diskmodel" },
    ColDef { title: "Диски: тип", width: 70, key: "disktype" },
    ColDef { title: "Диски: подключение", width: 90, key: "diskif" },
    ColDef { title: "Диски: объём", width: 90, key: "disksize" },
    ColDef { title: "Диски: количество", width: 55, key: "diskcnt" },
    ColDef { title: "Видеокарта: модель", width: 170, key: "gpu" },
    ColDef { title: "Видеокарта: объём", width: 80, key: "vram" },
    ColDef { title: "Монитор: модель", width: 140, key: "monmodel" },
    ColDef { title: "Монитор: диагональ", width: 80, key: "mondiag" },
    ColDef { title: "Монитор: серийный номер", width: 110, key: "monsn" },
    ColDef { title: "ОС", width: 165, key: "os" },
    ColDef { title: "ОС: версия и сборка", width: 150, key: "osbuild" },
    ColDef { title: "ОС: разрядность", width: 80, key: "osbit" },
    ColDef { title: "Дата репорта", width: 90, key: "date" },
    ColDef { title: "Файл репорта", width: 220, key: "file" },
];

pub type Row = [String; COL_COUNT];

pub fn new_row() -> Row {
    std::array::from_fn(|_| String::new())
}

struct Db {
    users: Connection,
    pc: Connection,
    mon: Connection,
    sock: Connection,
    drive: Connection,
}

thread_local! {
    static DB: RefCell<Option<Db>> = RefCell::new(None);
}

fn db_path(name: &str) -> PathBuf {
    join_path(&exe_dir(), name)
}

fn exec(db: &Connection, sql: &str) -> bool {
    db.execute_batch(sql).is_ok()
}

fn table_cols(db: &Connection, table: &str) -> Vec<String> {
    let mut out = Vec::new();
    let sql = format!("PRAGMA table_info({})", table);
    if let Ok(mut st) = db.prepare(&sql) {
        if let Ok(mut rows) = st.query([]) {
            while let Ok(Some(r)) = rows.next() {
                if let Ok(name) = r.get::<_, String>(1) {
                    out.push(name);
                }
            }
        }
    }
    out
}

fn table_exists(db: &Connection, table: &str) -> bool {
    db.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?",
        params![table],
        |_| Ok(true),
    )
    .optional()
    .unwrap_or(None)
    .unwrap_or(false)
}

fn ensure_table(db: &Connection, table: &str, create_sql: &str, cols: &[&str]) -> Result<(), String> {
    let exists = table_exists(db, table);
    let have = if exists { table_cols(db, table) } else { Vec::new() };
    let mut rebuild = !exists || have.len() != cols.len();
    if !rebuild {
        for (i, c) in cols.iter().enumerate() {
            if have[i] != *c {
                rebuild = true;
                break;
            }
        }
    }
    if !rebuild {
        return Ok(());
    }
    let new_name = format!("{}_new", table);
    let _ = db.execute_batch(&format!("DROP TABLE IF EXISTS {}", new_name));
    if let Err(e) = db.execute_batch(create_sql) {
        return Err(format!("создание {}: {}", new_name, e));
    }
    if exists && !have.is_empty() {
        let mut common_names: Vec<String> = Vec::new();
        for c in cols {
            if have.iter().any(|h| h == c) {
                common_names.push((*c).to_string());
            }
        }
        if !common_names.is_empty() {
            let list = common_names.iter().map(|c| format!("\"{}\"", c)).collect::<Vec<_>>().join(",");
            let sql = format!("INSERT INTO {} ({}) SELECT {} FROM {}", new_name, list, list, table);
            if let Err(e) = db.execute_batch(&sql) {
                return Err(format!("копирование данных {}: {}", table, e));
            }
        }
        if let Err(e) = db.execute_batch(&format!("DROP TABLE {}", table)) {
            return Err(format!("удаление старой таблицы {}: {}", table, e));
        }
    }
    if let Err(e) = db.execute_batch(&format!("ALTER TABLE {} RENAME TO {}", new_name, table)) {
        return Err(format!("переименование {}: {}", new_name, e));
    }
    Ok(())
}

fn ensure_schema(db: &Db) -> Result<(), String> {
    let users_create =
        "CREATE TABLE pc_user_new (         nr INTEGER PRIMARY KEY AUTOINCREMENT,         pc_name TEXT NOT NULL DEFAULT '' COLLATE NOCASE UNIQUE,         dept TEXT NOT NULL DEFAULT '',         fio TEXT NOT NULL DEFAULT '',         pos TEXT NOT NULL DEFAULT '',         loc TEXT NOT NULL DEFAULT '',         phone TEXT NOT NULL DEFAULT '',         inv TEXT NOT NULL DEFAULT '',         serial TEXT NOT NULL DEFAULT '',         note TEXT NOT NULL DEFAULT '')";
    let ucols = ["nr", "pc_name", "dept", "fio", "pos", "loc", "phone", "inv", "serial", "note"];
    if let Err(e) = ensure_table(&db.users, "pc_user", users_create, &ucols) {
        return Err(format!("users.sqlite3: не удалось создать таблицу: {}", e));
    }

    let pc_create =
        "CREATE TABLE pc_new (         name TEXT NOT NULL DEFAULT '' PRIMARY KEY COLLATE NOCASE,         ping TEXT NOT NULL DEFAULT '',         ip TEXT NOT NULL DEFAULT '',         uptime TEXT NOT NULL DEFAULT '',         cpu TEXT NOT NULL DEFAULT '',         socket TEXT NOT NULL DEFAULT '',         mb TEXT NOT NULL DEFAULT '',         ramtype TEXT NOT NULL DEFAULT '',         ramsize TEXT NOT NULL DEFAULT '',         ramfreq TEXT NOT NULL DEFAULT '',         ramslots TEXT NOT NULL DEFAULT '',         diskmodel TEXT NOT NULL DEFAULT '',         disktype TEXT NOT NULL DEFAULT '',         diskif TEXT NOT NULL DEFAULT '',         disksize TEXT NOT NULL DEFAULT '',         diskcnt TEXT NOT NULL DEFAULT '',         gpu TEXT NOT NULL DEFAULT '',         vram TEXT NOT NULL DEFAULT '',         monmodel TEXT NOT NULL DEFAULT '',         mondiag TEXT NOT NULL DEFAULT '',         monsn TEXT NOT NULL DEFAULT '',         os TEXT NOT NULL DEFAULT '',         osbuild TEXT NOT NULL DEFAULT '',         osbit TEXT NOT NULL DEFAULT '',         date TEXT NOT NULL DEFAULT '',         file TEXT NOT NULL DEFAULT '',         inv TEXT NOT NULL DEFAULT '',         serial TEXT NOT NULL DEFAULT '',         note TEXT NOT NULL DEFAULT '')";
    let pcols = [
        "name", "ping", "ip", "uptime", "cpu", "socket", "mb", "ramtype", "ramsize", "ramfreq",
        "ramslots", "diskmodel", "disktype", "diskif", "disksize", "diskcnt", "gpu", "vram",
        "monmodel", "mondiag", "monsn", "os", "osbuild", "osbit", "date", "file", "inv", "serial", "note",
    ];
    if let Err(e) = ensure_table(&db.pc, "pc", pc_create, &pcols) {
        return Err(format!("pcbase.sqlite3: не удалось создать таблицу: {}", e));
    }
    Ok(())
}

pub fn db_open_all() -> Result<(), String> {
    let dir = exe_dir();
    let open = |name: &str| -> Result<Connection, String> {
        let path = join_path(&dir, name);
        let c = Connection::open(&path).map_err(|e| format!("Не удалось открыть {}: {}", name, e))?;
        let _ = c.busy_timeout(std::time::Duration::from_millis(3000));
        let _ = c.execute_batch("PRAGMA encoding='UTF-8'");
        Ok(c)
    };
    let users = open("users.sqlite3")?;
    let pc = open("pcbase.sqlite3")?;
    let mon = open("monitors.sqlite3")?;
    let sock = open("sockets.sqlite3")?;
    let drive = open("hddssd.sqlite3")?;
    let db = Db { users, pc, mon, sock, drive };
    ensure_schema(&db)?;

    let pc_path = db_path("pcbase.sqlite3").to_string_lossy().replace('\'', "''");
    let _ = exec(&db.users, &format!("ATTACH DATABASE '{}' AS pc", pc_path));
    let _ = exec(
        &db.users,
        "UPDATE pc_user SET inv=(SELECT p.inv FROM pc.pc p WHERE p.name=pc_user.pc_name) \
         WHERE inv='' AND EXISTS(SELECT 1 FROM pc.pc p WHERE p.name=pc_user.pc_name AND p.inv<>'')",
    );
    let _ = exec(
        &db.users,
        "UPDATE pc_user SET serial=(SELECT p.serial FROM pc.pc p WHERE p.name=pc_user.pc_name) \
         WHERE serial='' AND EXISTS(SELECT 1 FROM pc.pc p WHERE p.name=pc_user.pc_name AND p.serial<>'')",
    );
    let _ = exec(&db.users, "DETACH DATABASE pc");

    DB.with(|d| *d.borrow_mut() = Some(db));
    Ok(())
}

pub fn db_close_all() {
    DB.with(|d| *d.borrow_mut() = None);
}

fn with_db<R>(f: impl FnOnce(&Db) -> R) -> Option<R> {
    DB.with(|d| d.borrow().as_ref().map(f))
}

pub fn normalize_model(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_uppercase() {
            out.push(c.to_ascii_lowercase());
        } else if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        }
    }
    out
}

fn cols_text(st: &rusqlite::Row<'_>, i: usize) -> String {
    st.get::<_, Option<String>>(i).ok().flatten().unwrap_or_default()
}

pub fn db_load_all() -> Vec<Row> {
    with_db(|db| {
        let mut by_name: BTreeMap<String, Row> = BTreeMap::new();
        if let Ok(mut st) = db.pc.prepare(
            "SELECT name,ping,ip,uptime,cpu,socket,mb,ramtype,ramsize,ramfreq,ramslots,\
             diskmodel,disktype,diskif,disksize,diskcnt,gpu,vram,monmodel,mondiag,monsn,\
             os,osbuild,osbit,date,file,inv,serial,note FROM pc",
        ) {
            if let Ok(mut rows) = st.query([]) {
                while let Ok(Some(r)) = rows.next() {
                    let mut row = new_row();
                    row[COL_NAME] = cols_text(&r, 0);
                    for i in COL_PING..=COL_FILE {
                        row[i] = cols_text(&r, i - COL_PING + 1);
                    }
                    by_name.insert(lower_ascii(&row[COL_NAME]), row);
                }
            }
        }
        if let Ok(mut st) = db
            .users
            .prepare("SELECT nr,pc_name,dept,fio,pos,loc,phone,inv,serial,note FROM pc_user")
        {
            if let Ok(mut rows) = st.query([]) {
                while let Ok(Some(r)) = rows.next() {
                    let nr: i64 = r.get(0).unwrap_or(0);
                    let name = cols_text(&r, 1);
                    let row = by_name.entry(lower_ascii(&name)).or_insert_with(new_row);
                    row[COL_NAME] = name;
                    row[COL_NR] = if nr > 0 { nr.to_string() } else { String::new() };
                    row[COL_DEPT] = cols_text(&r, 2);
                    row[COL_FIO] = cols_text(&r, 3);
                    row[COL_POS] = cols_text(&r, 4);
                    row[COL_LOC] = cols_text(&r, 5);
                    row[COL_PHONE] = cols_text(&r, 6);
                    let inv = cols_text(&r, 7);
                    let serial = cols_text(&r, 8);
                    let note = cols_text(&r, 9);
                    if !inv.is_empty() {
                        row[COL_INV] = inv;
                    }
                    if !serial.is_empty() {
                        row[COL_SERIAL] = serial;
                    }
                    if !note.is_empty() {
                        row[COL_NOTE] = note;
                    }
                }
            }
        }
        by_name.into_values().collect()
    })
    .unwrap_or_default()
}

pub fn db_next_number() -> i32 {
    with_db(|db| {
        db.users
            .query_row("SELECT COALESCE(MAX(nr),0)+1 FROM pc_user", [], |r| r.get::<_, i64>(0))
            .unwrap_or(1) as i32
    })
    .unwrap_or(1)
        .max(1)
}

pub fn db_save_user(r: &Row) -> bool {
    if r[COL_NAME].is_empty() {
        return false;
    }
    with_db(|db| {
        let nr = r[COL_NR].parse::<i32>().unwrap_or(0);
        let nr = if nr <= 0 { 0 } else { nr };
        let sql = "INSERT INTO pc_user (nr,pc_name,dept,fio,pos,loc,phone,inv,serial,note) VALUES (?,?,?,?,?,?,?,?,?,?) \
                   ON CONFLICT(pc_name) DO UPDATE SET dept=excluded.dept,fio=excluded.fio,pos=excluded.pos,\
                   loc=excluded.loc,phone=excluded.phone,inv=excluded.inv,serial=excluded.serial,note=excluded.note";
        let value_nr: rusqlite::types::Value = if nr > 0 {
            rusqlite::types::Value::Integer(nr as i64)
        } else {
            rusqlite::types::Value::Null
        };
        db.users
            .execute(
                sql,
                params![
                    value_nr,
                    r[COL_NAME],
                    r[COL_DEPT],
                    r[COL_FIO],
                    r[COL_POS],
                    r[COL_LOC],
                    r[COL_PHONE],
                    r[COL_INV],
                    r[COL_SERIAL],
                    r[COL_NOTE]
                ],
            )
            .is_ok()
    })
    .unwrap_or(false)
}

pub fn db_save_pc(r: &Row) -> bool {
    if r[COL_NAME].is_empty() {
        return false;
    }
    with_db(|db| {
        let sql = "INSERT INTO pc (name,ping,ip,uptime,cpu,socket,mb,ramtype,ramsize,ramfreq,ramslots,\
                   diskmodel,disktype,diskif,disksize,diskcnt,gpu,vram,monmodel,mondiag,monsn,os,osbuild,osbit,\
                   date,file,inv,serial,note) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) \
                   ON CONFLICT(name) DO UPDATE SET ping=excluded.ping,ip=excluded.ip,uptime=excluded.uptime,\
                   cpu=excluded.cpu,socket=excluded.socket,mb=excluded.mb,ramtype=excluded.ramtype,\
                   ramsize=excluded.ramsize,ramfreq=excluded.ramfreq,ramslots=excluded.ramslots,\
                   diskmodel=excluded.diskmodel,disktype=excluded.disktype,diskif=excluded.diskif,\
                   disksize=excluded.disksize,diskcnt=excluded.diskcnt,gpu=excluded.gpu,vram=excluded.vram,\
                   monmodel=excluded.monmodel,mondiag=excluded.mondiag,monsn=excluded.monsn,os=excluded.os,\
                   osbuild=excluded.osbuild,osbit=excluded.osbit,date=excluded.date,file=excluded.file,\
                   inv=excluded.inv,serial=excluded.serial,note=excluded.note";
        let keys = [
            COL_NAME, COL_PING, COL_IP, COL_UPTIME, COL_CPU, COL_SOCKET, COL_MB, COL_RAMTYPE,
            COL_RAMSIZE, COL_RAMFREQ, COL_RAMSLOTS, COL_DISKMODEL, COL_DISKTYPE, COL_DISKIF,
            COL_DISKSIZE, COL_DISKCNT, COL_GPU, COL_VRAM, COL_MONMODEL, COL_MONDIAG, COL_MONSN,
            COL_OS, COL_OSBUILD, COL_OSBIT, COL_DATE, COL_FILE, COL_INV, COL_SERIAL, COL_NOTE,
        ];
        let values: Vec<&str> = keys.iter().map(|k| r[*k].as_str()).collect();
        db.pc.execute(sql, rusqlite::params_from_iter(values)).is_ok()
    })
    .unwrap_or(false)
}

pub fn db_save_row(r: &Row) -> bool {
    let u = db_save_user(r);
    let p = db_save_pc(r);
    u && p
}

pub fn db_delete_pc(name: &str) -> bool {
    with_db(|db| {
        let a = db.pc.execute("DELETE FROM pc WHERE name=?", params![name]).is_ok();
        let b = db.users.execute("DELETE FROM pc_user WHERE pc_name=?", params![name]).is_ok();
        a && b
    })
    .unwrap_or(false)
}

pub fn db_update_pc(name: &str, field: &str, value: &str) -> bool {
    const ALLOWED: [&str; 28] = [
        "ping", "ip", "uptime", "cpu", "socket", "mb", "ramtype", "ramsize", "ramfreq", "ramslots",
        "diskmodel", "disktype", "diskif", "disksize", "diskcnt", "gpu", "vram", "monmodel", "mondiag",
        "monsn", "os", "osbuild", "osbit", "date", "file", "inv", "serial", "note",
    ];
    if !ALLOWED.contains(&field) {
        return false;
    }
    with_db(|db| {
        let sql = format!("UPDATE pc SET {}=? WHERE name=?", field);
        db.pc.execute(&sql, params![value, name]).is_ok()
    })
    .unwrap_or(false)
}

pub fn db_insert_pc_if_missing(name: &str) -> bool {
    with_db(|db| db.pc.execute("INSERT OR IGNORE INTO pc (name) VALUES (?)", params![name]).is_ok())
        .unwrap_or(false)
}

// ---------- reference databases ----------
pub struct RefRow {
    pub norm: String,
    pub value: String,
    pub value2: String,
}

fn load_ref(db: &Connection, sql: &str, cols: usize) -> Vec<RefRow> {
    let mut out = Vec::new();
    if let Ok(mut st) = db.prepare(sql) {
        if let Ok(mut rows) = st.query([]) {
            while let Ok(Some(r)) = rows.next() {
                let norm = cols_text(&r, 0);
                let value = if cols > 1 { cols_text(&r, 1) } else { String::new() };
                let value2 = if cols > 2 { cols_text(&r, 2) } else { String::new() };
                if !norm.is_empty() {
                    out.push(RefRow { norm, value, value2 });
                }
            }
        }
    }
    out
}

thread_local! {
    static SOCK_CACHE: RefCell<Option<Vec<RefRow>>> = RefCell::new(None);
    static MON_CACHE: RefCell<Option<Vec<RefRow>>> = RefCell::new(None);
    static DRIVE_CACHE: RefCell<Option<Vec<RefRow>>> = RefCell::new(None);
}

pub fn db_lookup_socket(cpu: &str) -> String {
    let norm = normalize_model(cpu);
    if norm.is_empty() {
        return String::new();
    }
    SOCK_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = Some(with_db(|db| load_ref(&db.sock, "SELECT cpu_norm,socket,cpu_model FROM cpu_sockets", 3)).unwrap_or_default());
        }
        let mut best = String::new();
        let mut best_len = 0;
        if let Some(cache) = c.as_ref() {
            for r in cache {
                if r.norm.len() > best_len && norm.contains(&r.norm) {
                    best = r.value.clone();
                    best_len = r.norm.len();
                }
            }
        }
        best
    })
}

pub fn db_lookup_monitor(model: &str) -> Option<(String, String)> {
    let norm = normalize_model(model);
    if norm.is_empty() {
        return None;
    }
    MON_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = Some(with_db(|db| load_ref(&db.mon, "SELECT code_norm,name,diag FROM monitor_models", 3)).unwrap_or_default());
        }
        let mut best_name = String::new();
        let mut best_diag = String::new();
        let mut best_len = 0usize;
        let mut best_has_digit = false;
        if let Some(cache) = c.as_ref() {
            for r in cache {
                if r.norm.len() < 3 {
                    continue;
                }
                if !norm.contains(&r.norm) {
                    continue;
                }
                let has_digit = r.norm.chars().any(|c| c.is_ascii_digit());
                // Prefer entries with digits (model-specific) over digit-free
                // entries (brand-only). Among same digit-class, prefer longer.
                let better = if has_digit == best_has_digit {
                    r.norm.len() > best_len
                } else {
                    has_digit && !best_has_digit
                };
                if better {
                    best_name = r.value.clone();
                    best_diag = r.value2.clone();
                    best_len = r.norm.len();
                    best_has_digit = has_digit;
                }
            }
        }
        if best_len == 0 {
            None
        } else {
            Some((best_name, best_diag))
        }
    })
}

pub fn db_reference_clear_cache() {
    SOCK_CACHE.with(|c| *c.borrow_mut() = None);
    MON_CACHE.with(|c| *c.borrow_mut() = None);
    DRIVE_CACHE.with(|c| *c.borrow_mut() = None);
}

fn load_drives() -> Vec<RefRow> {
    with_db(|db| load_ref(&db.drive, "SELECT key,type,iface FROM drive_model ORDER BY prio", 3)).unwrap_or_default()
}

fn lookup_drive_field(model: &str, iface_field: bool) -> String {
    let norm = normalize_model(model);
    if norm.is_empty() {
        return String::new();
    }
    DRIVE_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = Some(load_drives());
        }
        let mut best = String::new();
        let mut best_len = 0;
        if let Some(cache) = c.as_ref() {
            for r in cache {
                if r.norm.len() < 4 {
                    continue;
                }
                let key = &r.norm;
                let mut matched = norm.contains(key);
                if !matched && norm.len() >= 5 {
                    matched = key.contains(&norm);
                }
                if matched && key.len() > best_len {
                    best = if iface_field { r.value2.clone() } else { r.value.clone() };
                    best_len = key.len();
                }
            }
        }
        best
    })
}

pub fn db_lookup_drive_type(model: &str) -> String {
    lookup_drive_field(model, false)
}

pub fn db_lookup_drive_iface(model: &str) -> String {
    lookup_drive_field(model, true)
}

fn now_stamp() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut tm: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe {
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut tm);
    }
    let _ = t;
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tm.wYear, tm.wMonth, tm.wDay, tm.wHour, tm.wMinute, tm.wSecond
    )
}

pub fn db_refresh_reference(which: i32) -> i32 {
    let stamp = now_stamp();
    with_db(|db| {
        let mut changed: i64 = 0;
        if which == 0 {
            let rows = load_ref(&db.sock, "SELECT cpu_norm,cpu_model,socket FROM cpu_sockets", 3);
            let _ = exec(&db.sock, "BEGIN");
            if let Ok(mut st) = db.sock.prepare("UPDATE cpu_sockets SET cpu_norm=? WHERE cpu_norm=?") {
                for r in rows {
                    let n = normalize_model(&r.value);
                    if n.is_empty() || n == r.norm {
                        continue;
                    }
                    if st.execute(params![n, r.norm]).is_ok() {
                        changed += db.sock.changes() as i64;
                    }
                }
            }
            let _ = exec(&db.sock, "COMMIT");
        } else if which == 1 {
            let _ = exec(&db.mon, "BEGIN");
            if exec(&db.mon, "UPDATE monitor_models SET code_norm=lower(replace(replace(code,' ',''),'-','')) WHERE code<>''") {
                changed = db.mon.changes() as i64;
            }
            let _ = exec(&db.mon, "COMMIT");
        } else {
            let _ = exec(&db.drive, "BEGIN");
            if let Ok(mut st) = db.drive.prepare("UPDATE drive_model SET updated=? WHERE updated<>?") {
                if st.execute(params![stamp, stamp]).is_ok() {
                    changed = db.drive.changes() as i64;
                }
            }
            let _ = exec(&db.drive, "COMMIT");
        }
        let target = if which == 0 { &db.sock } else if which == 1 { &db.mon } else { &db.drive };
        let _ = exec(target, "ANALYZE");
        changed as i32
    })
    .unwrap_or(-1)
}

pub fn db_reference_info(which: i32) -> String {
    let table = if which == 0 { "cpu_sockets" } else if which == 1 { "monitor_models" } else { "drive_model" };
    with_db(|db| {
        let target = if which == 0 { &db.sock } else if which == 1 { &db.mon } else { &db.drive };
        let n: i64 = target.query_row(&format!("SELECT COUNT(*) FROM {}", table), [], |r| r.get(0)).unwrap_or(0);
        format!("{} записей", n)
    })
    .unwrap_or_else(|| "нет базы".to_string())
}

#[allow(dead_code)]
fn _unused(_: HashSet<String>) {}
