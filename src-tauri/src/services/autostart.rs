//! Windows oturum açılışında otomatik başlatma (tepside sessiz).
//!
//! Uygulamanın oturum açılışında `--tray` ile (pencere göstermeden) başlamasını yönetir.

use std::process::{Command, Stdio};

use crate::logging;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_APPROVED_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE_NAME: &str = "LDConverter";

fn reg_command(args: &[&str]) -> Command {
    let mut command = Command::new("reg.exe");
    command.args(args).stdin(Stdio::null()).stdout(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

fn exe_path() -> Option<String> {
    std::env::current_exe()
        .ok()
        .map(|path| path.to_string_lossy().to_string())
}

/// Oturum açılışında başlatmayı açar/kapatır (HKCU Run kaydı).
pub fn set_enabled(enabled: bool) {
    let Some(exe) = exe_path() else { return };

    if enabled {
        let value = format!("\"{}\" --tray", exe);
        let mut command = reg_command(&[
            "add",
            RUN_KEY,
            "/v",
            VALUE_NAME,
            "/t",
            "REG_SZ",
            "/d",
            &value,
            "/f",
        ]);
        command.stderr(Stdio::null());
        if command.status().map(|status| status.success()).unwrap_or(false) {
            // Görev Yöneticisi tarafından önceden devre dışı bırakılmış bir onay kaydı varsa temizle
            let mut clear_approved =
                reg_command(&["delete", STARTUP_APPROVED_KEY, "/v", VALUE_NAME, "/f"]);
            clear_approved.stderr(Stdio::null());
            let _ = clear_approved.status();
            logging::info("Otomatik başlatma açıldı (HKCU Run)");
        } else {
            logging::warn("Otomatik başlatma yazılamadı");
        }
    } else {
        let mut command = reg_command(&["delete", RUN_KEY, "/v", VALUE_NAME, "/f"]);
        command.stderr(Stdio::null());
        let _ = command.status();
        logging::info("Otomatik başlatma kapatıldı");
    }
}

/// Kayıt defterindeki değer bu exe'ye mi işaret ediyor?
pub fn is_installed_for_current_exe() -> bool {
    let Some(exe) = exe_path() else { return false };
    let mut command = reg_command(&["query", RUN_KEY, "/v", VALUE_NAME]);
    command.stderr(Stdio::null());
    match command.output() {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).contains(&exe)
        }
        _ => false,
    }
}
