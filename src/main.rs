#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(e) = xiaowen_rust_lib::run() {
        eprintln!("[xiaowen] {e}");
    }
}
