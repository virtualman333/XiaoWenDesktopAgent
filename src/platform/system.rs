//! Windows 系统能力：防休眠、锁屏保持唤醒、开机自启。

#[cfg(target_os = "windows")]
mod win {
    use windows::Win32::Foundation::WIN32_ERROR;
    use windows::Win32::System::Power::{
        ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY_CURRENT_USER,
        HKEY, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
    };
    use windows::core::PCWSTR;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APP_NAME: &str = "XiaoWenAssistant";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// preventSleep=true 时阻止系统休眠与熄屏，保障后台 Agent 任务持续执行。
    pub fn apply_power_state(prevent: bool) {
        unsafe {
            let flags = if prevent {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
            } else {
                ES_CONTINUOUS
            };
            let _ = SetThreadExecutionState(flags);
        }
    }

    /// 仅允许安装后的程序写开机自启，避免把构建目录路径写进 Run 键。
    pub fn is_installed_exe(path: &std::path::Path) -> bool {
        let s = path.to_string_lossy().to_ascii_lowercase();
        !(s.contains("\\target\\debug\\") || s.contains("\\target\\release\\")
            || s.contains("/target/debug/") || s.contains("/target/release/"))
    }

    pub fn set_auto_start(enabled: bool) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        if enabled && !is_installed_exe(&exe) {
            return Err("请先通过安装包启动，再开启开机自动启动".into());
        }
        let key_path = wide(RUN_KEY);
        let value_name = wide(APP_NAME);
        unsafe {
            let mut hkey = HKEY::default();
            let rc = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(key_path.as_ptr()),
                None,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                &mut hkey,
            );
            if rc != WIN32_ERROR(0) {
                return Err(format!("打开启动项失败（code {:?}）", rc));
            }
            let res = if enabled {
                let cmd = format!("\"{}\"", exe.to_string_lossy());
                let data = wide(&cmd);
                let bytes = std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2);
                let rc = RegSetValueExW(hkey, PCWSTR(value_name.as_ptr()), None, REG_SZ, Some(bytes));
                if rc != WIN32_ERROR(0) { Err(format!("写入启动项失败（code {:?}）", rc)) } else { Ok(()) }
            } else {
                let rc = RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()));
                if rc != WIN32_ERROR(0) && rc != WIN32_ERROR(2) { Err(format!("删除启动项失败（code {:?}）", rc)) } else { Ok(()) }
            };
            let _ = RegCloseKey(hkey);
            res
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win {
    pub fn apply_power_state(_prevent: bool) {}
    pub fn set_auto_start(_enabled: bool) -> Result<(), String> {
        Ok(())
    }
}

pub fn apply_power_state(prevent: bool) {
    win::apply_power_state(prevent)
}

pub fn set_auto_start(enabled: bool) -> Result<(), String> {
    win::set_auto_start(enabled)
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "windows")]
    #[test]
    fn rejects_build_dir_exe_for_autostart() {
        assert!(!super::win::is_installed_exe(std::path::Path::new(
            r"E:\agent\小问\XiaoWenRust\target\release\xiaowen-rust.exe"
        )));
        assert!(super::win::is_installed_exe(std::path::Path::new(
            r"C:\Users\virtualman\AppData\Local\Programs\小问助手\xiaowen-rust.exe"
        )));
    }
}
