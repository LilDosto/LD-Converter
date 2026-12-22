pub mod catalog;
pub mod cli;
pub mod commands;
pub mod error;
pub mod logging;
pub mod models;
pub mod selftest;
pub mod services;
pub mod state;
pub mod utils;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};

/// Aynı anda yalnızca tek örneğin çalışmasını sağlar; ikinci örnek açılırsa
/// mevcut pencereyi öne getirip kendini kapatır.
#[cfg(windows)]
fn acquire_single_instance() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let wide = |value: &str| -> Vec<u16> { value.encode_utf16().chain(std::iter::once(0)).collect() };

    let mutex_name = wide("Local\\LDConverterSingleInstance");
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
    if handle.is_null() {
        logging::warn("Tek örnek kilidi oluşturulamadı; normal başlatmaya devam ediliyor.");
        return true;
    }

    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if !already_running {
        // Kilit süreç boyunca açık kalmalı: tanıtıcıyı kapatmıyoruz, süreç bitince OS serbest bırakır.
        let _keep_alive = handle;
        return true;
    }

    let title = wide("LD Converter");
    let existing = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
    if !existing.is_null() {
        unsafe {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
        }
        logging::info("İkinci örnek başlatıldı; mevcut pencere öne getirildi.");
    } else {
        logging::warn("İkinci örnek başlatıldı ancak mevcut pencere bulunamadı.");
    }
    false
}

/// Başlatma hatalarını (özellikle WebView2 Runtime sorunlarını) sessiz çökmek yerine
/// kullanıcıya anlaşılır bir pencere ile bildirir ve günlüğe yazar.
#[cfg(windows)]
fn install_startup_error_dialog() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let detail = info.to_string();
        logging::error(&format!("PANIK: {}", detail));

        let is_webview2 = detail.to_lowercase().contains("webview2");
        let (title, guidance) = if is_webview2 {
            (
                "LD Converter - Başlatma Hatası",
                "Bu hata genellikle Microsoft Edge WebView2 Runtime bileşeninin eksik veya bozuk olmasından kaynaklanır.\n\
                 https://go.microsoft.com/fwlink/p/?LinkId=2124703 adresinden WebView2 Runtime kurulumunu yapıp uygulamayı yeniden başlatın.",
            )
        } else {
            (
                "LD Converter - Beklenmeyen Hata",
                "Uygulama çalışırken beklenmeyen bir sistem hatası meydana geldi.",
            )
        };

        let message = format!(
            "LD Converter bir sorunla karşılaştı.\n\n{}\n\n{}\n\nAyrıntılar günlük dosyasında: %LOCALAPPDATA%\\LDConverter\\logs\\ld-converter.log",
            detail, guidance
        );
        show_message_box(title, &message);
        default_hook(info);
    }));
}

#[cfg(windows)]
fn show_message_box(title: &str, text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    let wide = |value: &str| -> Vec<u16> { value.encode_utf16().chain(std::iter::once(0)).collect() };
    let text_wide = wide(text);
    let title_wide = wide(title);
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text_wide.as_ptr(),
            title_wide.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "show", "Pencereyi Göster", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Çıkış", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

    let mut builder = TrayIconBuilder::with_id("ld-converter-tray")
        .tooltip("LD Converter")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    logging::info(&format!(
        "LD Converter {} başlatılıyor",
        env!("CARGO_PKG_VERSION")
    ));

    #[cfg(windows)]
    {
        install_startup_error_dialog();
        if !acquire_single_instance() {
            std::process::exit(0);
        }
    }

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let state = state::AppState::new();
            let start_with_windows = tauri::async_runtime::block_on(state.preferences.read()).start_with_windows;
            app.manage(state);
            services::autostart::set_enabled(start_with_windows);

            // `--tray` ile başlatıldıysa pencere gizli kalır (otomatik başlatma).
            if std::env::args().any(|arg| arg == "--tray") {
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.hide();
                }
            }

            // Ana pencere kapanınca uygulama tepsiden çalışmaya devam eder.
            if let Some(main) = app.get_webview_window("main") {
                let main_for_event = main.clone();
                main.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = main_for_event.hide();
                        logging::info("Pencere gizlendi; uygulama tepside çalışıyor.");
                    }
                });
            }

            build_tray(app.handle())?;

            services::engine_updater::start(app.handle().clone());

            // Explorer sağ tık menüsü (HKCU, yönetici gerekmez)
            if let Ok(exe) = std::env::current_exe() {
                let exe = exe.to_string_lossy().to_string();
                std::thread::spawn(move || services::shell_menu::install(&exe));
            }
            logging::info("Uygulama hazır (tepsi etkin)");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_choices_for_files,
            commands::get_default_choices,
            commands::execute_conversion,
            commands::cancel_conversion,
            commands::get_preferences,
            commands::save_preferences,
            commands::get_history,
            commands::clear_history,
            commands::resolve_tools_status,
            commands::open_folder,
            commands::read_qr,
            commands::log_directory,
            commands::file_sizes,
            commands::minimize_window,
            commands::maximize_window,
            commands::close_window,
        ]);

    if let Err(e) = builder.run(tauri::generate_context!()) {
        logging::error(&format!("Tauri uygulaması başlatılamadı: {}", e));
        eprintln!("Tauri uygulaması başlatılırken hata oluştu: {}", e);
    }
}
