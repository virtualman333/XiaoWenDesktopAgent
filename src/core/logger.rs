//! 轻量文件日志：按 UTC 日期滚动，保留最近 7 天，发布版也能排查静默失败。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
const KEEP_DAYS: i64 = 7;

fn today_name() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let sod = secs.rem_euclid(86400) as u64;
    let (y, m, d, hh, mm, ss) = crate::core::config::civil_from_days(days, sod);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
}

fn date_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d, _, _, _) = crate::core::config::civil_from_days(secs.div_euclid(86400), 0);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn init() {
    let dir = crate::core::config::app_data_dir().join("logs");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    cleanup_old(&dir);
    let path = dir.join(format!("{}.log", date_stamp()));
    *LOG_PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
    info("小问助手启动");
}

fn cleanup_old(dir: &std::path::Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(".log") {
            files.push((name, e.path()));
        }
    }
    files.sort();
    if files.len() > KEEP_DAYS as usize {
        for (_, p) in files.iter().take(files.len() - KEEP_DAYS as usize) {
            let _ = fs::remove_file(p);
        }
    }
}

pub fn write(level: &str, msg: &str) {
    let line = format!("[{}] [{level}] {msg}\n", today_name());
    let guard = LOG_PATH.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(path) = guard.as_ref()
        && let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = f.write_all(line.as_bytes());
    }
    eprintln!("[xiaowen] [{level}] {msg}");
}

pub fn info(msg: impl AsRef<str>) {
    write("INFO", msg.as_ref());
}

pub fn warn(msg: impl AsRef<str>) {
    write("WARN", msg.as_ref());
}

pub fn error(msg: impl AsRef<str>) {
    write("ERROR", msg.as_ref());
}
