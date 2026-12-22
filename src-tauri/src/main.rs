// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// comctl6 manifesti nedeniyle oluşan ld uyarısını sustur (bkz. lib.rs).
#![allow(linker_messages)]

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Tanılama: arayüz açmadan tüm motorları sınar (rapor: %TEMP%\ld_selftest_report.txt)
    if args.iter().any(|arg| arg == "--self-test") {
        std::process::exit(app_lib::selftest::run());
    }

    // Explorer sağ tık menüsünden gelen dönüştürme isteği (arayüz açılmaz)
    if args.iter().any(|arg| arg == "--convert") {
        std::process::exit(app_lib::cli::run(&args));
    }

    app_lib::run();
}
