//! Ofis belgelerini **gerçek render** ile PDF'e çevirir (denklem, görsel, mizanpaj korunur).
//!
//! Katman sırası (ilk başarılı katman kazanır):
//! 1. Microsoft Office COM (Word/Excel/PowerPoint) — birebir Office çıktısı,
//! 2. LibreOffice `soffice --convert-to pdf`,
//! 3. Edge headless + pandoc HTML/MathML (OMML → MathML, görseller base64),
//! 4. printpdf (son çare; yalnız metin).
//!
//! COM katmanı ayrı bir STA iş parçacığında çalışır ve sonucu kanal ile bildirir;
//! ana iş parçacığı `recv_timeout` ile bekler. Zaman aşımında süreç **öldürülmez**
//! (kullanıcının açık Word'ü kapanmasın diye); iş parçacığı kendi `Close`/`Quit`
//! temizliğini yapıp sessizce çıkar.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(windows)]
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::error::{AppError, AppResult};
use crate::logging;
use crate::services::engine_resolver::EngineResolver;
use crate::services::html_pdf;
use crate::services::image_engine::ImageEngine;
use crate::services::office_engine::to_html;
use crate::services::office_model::read_document;
use crate::services::pdf_writer;

/// COM dönüşümü için üst sınır.
#[cfg(windows)]
const COM_TIMEOUT: Duration = Duration::from_secs(90);
/// `soffice` / `pandoc` alt süreçleri için üst sınır.
const TOOL_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficeBackend {
    MsOfficeCom,
    LibreOffice,
    EdgeHtml,
    PrintpdfFallback,
}

impl OfficeBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            OfficeBackend::MsOfficeCom => "ms_office_com",
            OfficeBackend::LibreOffice => "libreoffice",
            OfficeBackend::EdgeHtml => "edge_html",
            OfficeBackend::PrintpdfFallback => "printpdf_fallback",
        }
    }
}

/// Uzantının Office COM uygulaması (ProgID). Kapsam dışı uzantılarda `None`.
pub fn com_prog_id(ext: &str) -> Option<&'static str> {
    match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "doc" | "docx" | "rtf" => Some("Word.Application"),
        "xls" | "xlsx" => Some("Excel.Application"),
        "ppt" | "pptx" => Some("PowerPoint.Application"),
        _ => None,
    }
}

/// Saf seçim fonksiyonu: hangi katmanlar, hangi sırada denenecek.
///
/// Sıra daima `MsOfficeCom (varsa) → LibreOffice (varsa) → EdgeHtml (varsa) → PrintpdfFallback`.
pub fn backend_order(
    ext: &str,
    has_office: bool,
    has_libreoffice: bool,
    has_edge: bool,
) -> Vec<OfficeBackend> {
    let mut order = Vec::with_capacity(4);
    if has_office && com_prog_id(ext).is_some() {
        order.push(OfficeBackend::MsOfficeCom);
    }
    if has_libreoffice {
        order.push(OfficeBackend::LibreOffice);
    }
    if has_edge {
        order.push(OfficeBackend::EdgeHtml);
    }
    order.push(OfficeBackend::PrintpdfFallback);
    order
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("belge")
        .to_string()
}

/// Mutlak yol: COM/görev süreçleri göreli yolu kendi dizinlerine göre çözer.
fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    std::env::current_dir()
        .map(|dir| dir.join(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

fn temp_dir() -> PathBuf {
    let dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("LDConverter")
        .join("tmp");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn has_edge() -> bool {
    html_pdf::edge_path().is_some()
}

/// LibreOffice `soffice.exe` adayları: PATH + standart kurulum dizinleri.
pub fn libreoffice_path() -> Option<PathBuf> {
    if let Some(found) = EngineResolver::find_in_path("soffice.exe") {
        return Some(PathBuf::from(found));
    }
    let mut candidates = vec![
        PathBuf::from(r"C:\Program Files\LibreOffice\program\soffice.exe"),
        PathBuf::from(r"C:\Program Files (x86)\LibreOffice\program\soffice.exe"),
    ];
    if let Some(local_app) = dirs::data_local_dir() {
        candidates.push(local_app.join("Programs").join("LibreOffice").join("program").join("soffice.exe"));
    }
    candidates.into_iter().find(|path| path.exists())
}

pub fn has_libreoffice() -> bool {
    libreoffice_path().is_some()
}

/// Office kurulu mu: yalnız kayıt defterindeki ProgID'ye bakar (uygulama başlatmaz).
pub fn has_office(ext: &str) -> bool {
    let Some(prog_id) = com_prog_id(ext) else {
        return false;
    };
    #[cfg(windows)]
    {
        com::prog_id_registered(prog_id)
    }
    #[cfg(not(windows))]
    {
        let _ = prog_id;
        false
    }
}

/// Belgeyi PDF'e çevirir; kullanılan katmanı da döner.
pub fn convert_to_pdf(input: &Path, output_dir: &Path) -> AppResult<(PathBuf, OfficeBackend)> {
    let ext = extension(input);
    let final_path = ImageEngine::get_unique_path(
        &output_dir.join(format!("{}.pdf", file_stem(input))),
        false,
    );

    let order = backend_order(&ext, has_office(&ext), has_libreoffice(), has_edge());
    let mut last_error = String::from("kullanılabilir PDF katmanı yok");

    for backend in order {
        let attempt = match backend {
            OfficeBackend::MsOfficeCom => com_convert(&ext, input, &final_path),
            OfficeBackend::LibreOffice => libreoffice_convert(input, &final_path),
            OfficeBackend::EdgeHtml => edge_html_convert(input, &final_path),
            OfficeBackend::PrintpdfFallback => printpdf_convert(input, &final_path),
        };
        match attempt {
            Ok(()) => {
                logging::info(&format!("office_to_pdf: backend={}", backend.as_str()));
                return Ok((final_path, backend));
            }
            Err(message) => {
                logging::warn(&format!(
                    "office_to_pdf: {} basarisiz: {}",
                    backend.as_str(),
                    message
                ));
                last_error = message;
                let _ = std::fs::remove_file(&final_path);
            }
        }
    }

    Err(AppError::Engine(format!(
        "PDF üretilemedi (tüm katmanlar başarısız): {}",
        last_error
    )))
}

// ---------------------------------------------------------------- katman 4: printpdf

fn printpdf_convert(input: &Path, output: &Path) -> Result<(), String> {
    let document = read_document(input).map_err(|error| error.to_string())?;
    if document.is_empty() {
        return Err("Belge boş.".to_string());
    }
    pdf_writer::write_pdf(&document, output)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

// ---------------------------------------------------------------- katman 3: Edge + HTML

fn edge_html_convert(input: &Path, output: &Path) -> Result<(), String> {
    if !has_edge() {
        return Err("Edge bulunamadı".to_string());
    }
    let html = pandoc_html(input)
        .or_else(|| model_html(input))
        .ok_or_else(|| "HTML üretilemedi".to_string())?;
    html_pdf::html_to_pdf(&html, &file_stem(input), output)
        .map(|_| ())
        .ok_or_else(|| "Edge PrintToPdf başarısız".to_string())
}

/// pandoc ile HTML5 + MathML (OMML → MathML, görseller base64 gömülü).
fn pandoc_html(input: &Path) -> Option<String> {
    let pandoc = EngineResolver::resolve_pandoc(None)?;
    // pandoc yalnız DOCX okur; XLSX/PPTX için model okuyucusu kullanılır.
    if !matches!(extension(input).as_str(), "docx" | "doc") {
        return None;
    }
    let work = temp_dir().join(format!("ld_pandoc_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&work).ok()?;
    let html_path = work.join("belge.html");
    let source = absolute(input);
    let html_arg = html_path.to_string_lossy().to_string();
    let source_arg = source.to_string_lossy().to_string();
    let arguments = [
        source_arg.as_str(),
        "-f",
        "docx",
        "-t",
        "html5",
        "--mathml",
        "--embed-resources",
        "--standalone",
        "-o",
        html_arg.as_str(),
    ];
    let outcome = run_tool(&pandoc, &arguments, &work);
    let html = match outcome {
        Ok(()) => std::fs::read_to_string(&html_path).ok(),
        Err(message) => {
            logging::warn(&format!("office_to_pdf: pandoc basarisiz: {}", message));
            None
        }
    };
    let _ = std::fs::remove_dir_all(&work);
    html.filter(|text| text.contains("<body"))
}

/// pandoc yoksa/başarısızsa: mevcut belge modelinden HTML (başlık, tablo, gömülü görsel).
fn model_html(input: &Path) -> Option<String> {
    let document = read_document(input).ok()?;
    if document.is_empty() {
        return None;
    }
    Some(to_html(&document))
}

// ---------------------------------------------------------------- katman 2: LibreOffice

fn libreoffice_convert(input: &Path, output: &Path) -> Result<(), String> {
    let soffice = libreoffice_path().ok_or_else(|| "soffice bulunamadı".to_string())?;
    let work = temp_dir().join(format!("ld_lo_{}", uuid::Uuid::new_v4()));
    let outdir = work.join("out");
    std::fs::create_dir_all(&outdir).map_err(|error| format!("geçici dizin: {}", error))?;

    let profile = format!(
        "-env:UserInstallation={}",
        html_pdf::file_url(&work.join("profile"))
    );
    let outdir_arg = outdir.to_string_lossy().to_string();
    let source_arg = absolute(input).to_string_lossy().to_string();
    let arguments = [
        "--headless",
        "--norestore",
        profile.as_str(),
        "--convert-to",
        "pdf",
        "--outdir",
        outdir_arg.as_str(),
        source_arg.as_str(),
    ];

    if let Err(message) = run_tool(soffice.to_string_lossy().as_ref(), &arguments, &work) {
        let _ = std::fs::remove_dir_all(&work);
        return Err(message);
    }

    let produced = std::fs::read_dir(&outdir).ok().and_then(|entries| {
        entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .find(|path| extension(path) == "pdf")
    });
    let Some(produced) = produced else {
        let _ = std::fs::remove_dir_all(&work);
        return Err("soffice PDF üretmedi".to_string());
    };

    let copied = std::fs::copy(&produced, output)
        .map_err(|error| format!("çıktı kopyalanamadı: {}", error));
    let _ = std::fs::remove_dir_all(&work);
    copied.map(|_| ())
}

// ---------------------------------------------------------------- katman 1: Office COM

/// Alt süreci iptal bayrağı + zaman aşımı gözetimiyle çalıştırır; ölü süreç bırakmaz.
fn run_tool(program: &str, arguments: &[&str], workdir: &Path) -> Result<(), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let watchdog = {
        let flag = Arc::clone(&cancel);
        std::thread::spawn(move || {
            let started = Instant::now();
            while started.elapsed() < TOOL_TIMEOUT {
                if flag.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            flag.store(true, Ordering::Relaxed);
        })
    };

    let outcome = crate::services::math_engine::run_subprocess_cancellable(
        program,
        arguments,
        workdir,
        Some(&cancel),
    );
    cancel.store(true, Ordering::Relaxed);
    let _ = watchdog.join();

    match outcome {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(format!(
            "çıkış kodu {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).lines().next().unwrap_or("")
        )),
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
            Err(format!("zaman aşımı ({} s)", TOOL_TIMEOUT.as_secs()))
        }
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(windows)]
fn com_convert(ext: &str, input: &Path, output: &Path) -> Result<(), String> {
    let prog_id = com_prog_id(ext).ok_or_else(|| format!("{} için COM uygulaması yok", ext))?;
    let temp = temp_dir().join(format!("ld_com_{}.pdf", uuid::Uuid::new_v4()));
    let source = absolute(input);
    let target = temp.clone();

    let (sender, receiver) = mpsc::channel::<Result<(), String>>();
    let aborted = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&aborted);

    std::thread::spawn(move || {
        let result = com::convert(prog_id, &source, &target, &flag);
        // Ana iş parçacığı zaman aşımına düştüyse sonuç sahipsiz: geçici dosyayı sil.
        if sender.send(result).is_err() {
            let _ = std::fs::remove_file(&target);
        }
    });

    match receiver.recv_timeout(COM_TIMEOUT) {
        Ok(Ok(())) => {
            let bytes = std::fs::read(&temp).map_err(|error| format!("çıktı okunamadı: {}", error))?;
            if !bytes.starts_with(b"%PDF") {
                let _ = std::fs::remove_file(&temp);
                return Err("çıktı PDF değil".to_string());
            }
            let placed = std::fs::rename(&temp, output).or_else(|_| {
                std::fs::copy(&temp, output).map(|_| {
                    let _ = std::fs::remove_file(&temp);
                })
            });
            placed.map_err(|error| format!("çıktı taşınamadı: {}", error))
        }
        Ok(Err(message)) => {
            let _ = std::fs::remove_file(&temp);
            Err(message)
        }
        Err(_) => {
            // İş parçacığı kendi Close/Quit temizliğini yapana kadar bekler; süreç öldürülmez.
            aborted.store(true, Ordering::Relaxed);
            logging::warn("office_to_pdf: com timeout");
            Err(format!("COM zaman aşımı ({} s)", COM_TIMEOUT.as_secs()))
        }
    }
}

#[cfg(not(windows))]
fn com_convert(_ext: &str, _input: &Path, _output: &Path) -> Result<(), String> {
    Err("Office COM yalnız Windows'ta kullanılabilir".to_string())
}

// ---------------------------------------------------------------- COM ayrıntıları

#[cfg(windows)]
mod com {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};
    use windows::Win32::System::Com::{
        CLSIDFromProgID, CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, CLSCTX_LOCAL_SERVER,
        COINIT_APARTMENTTHREADED, DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET,
        DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO,
    };
    use windows::Win32::System::Variant::{
        VariantClear, VARIANT, VARIANT_0_0, VT_BOOL, VT_BSTR, VT_DISPATCH, VT_EMPTY, VT_I4,
    };

    use windows::core::BSTR;

    const LCID: u32 = 0x0400; // LOCALE_USER_DEFAULT
    const DISPID_PROPERTYPUT: i32 = -3;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// ProgID kayıtlı mı (uygulamayı başlatmadan).
    pub fn prog_id_registered(prog_id: &str) -> bool {
        let name = wide(prog_id);
        unsafe { CLSIDFromProgID(PCWSTR(name.as_ptr())).is_ok() }
    }

    struct InitGuard;

    impl Drop for InitGuard {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    /// Her hata yolunda `app.Quit()` çağrılmasını garanti eder.
    struct AppGuard {
        app: IDispatch,
    }

    impl Drop for AppGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = call(&self.app, "Quit", Vec::new());
            }
        }
    }

    /// Her hata yolunda `Close(...)` çağrılmasını garanti eder.
    struct CloseGuard {
        object: IDispatch,
        arguments: Vec<VARIANT>,
    }

    impl CloseGuard {
        fn new(object: IDispatch, arguments: Vec<VARIANT>) -> Self {
            Self { object, arguments }
        }

        fn object(&self) -> &IDispatch {
            &self.object
        }
    }

    impl Drop for CloseGuard {
        fn drop(&mut self) {
            let arguments = std::mem::take(&mut self.arguments);
            unsafe {
                let _ = call(&self.object, "Close", arguments);
            }
        }
    }

    /// Çağrı sonucunu tutan VARIANT; düşerken kaynaklarını serbest bırakır.
    struct Value(VARIANT);

    impl Value {
        unsafe fn into_dispatch(mut self) -> Result<IDispatch, String> {
            let vt = self.0.Anonymous.Anonymous.vt;
            if vt != VT_DISPATCH {
                return Err(format!("IDispatch beklendi, vt={}", vt.0));
            }
            let slot = &mut self.0.Anonymous.Anonymous;
            let taken = std::mem::replace(&mut slot.Anonymous.pdispVal, std::mem::ManuallyDrop::new(None));
            slot.vt = VT_EMPTY;
            std::mem::ManuallyDrop::into_inner(taken).ok_or_else(|| "IDispatch boş".to_string())
        }
    }

    impl Drop for Value {
        fn drop(&mut self) {
            unsafe {
                let _ = VariantClear(&mut self.0);
            }
        }
    }

    fn variant_i4(value: i32) -> VARIANT {
        let mut variant = VARIANT::default();
        unsafe {
            let slot: &mut VARIANT_0_0 = &mut variant.Anonymous.Anonymous;
            slot.vt = VT_I4;
            slot.Anonymous.lVal = value;
        }
        variant
    }

    fn variant_bool(value: bool) -> VARIANT {
        let mut variant = VARIANT::default();
        unsafe {
            let slot: &mut VARIANT_0_0 = &mut variant.Anonymous.Anonymous;
            slot.vt = VT_BOOL;
            slot.Anonymous.boolVal = if value { VARIANT_TRUE } else { VARIANT_FALSE };
        }
        variant
    }

    fn variant_bstr(value: &str) -> VARIANT {
        let mut variant = VARIANT::default();
        unsafe {
            let slot: &mut VARIANT_0_0 = &mut variant.Anonymous.Anonymous;
            slot.vt = VT_BSTR;
            slot.Anonymous.bstrVal = std::mem::ManuallyDrop::new(BSTR::from(value));
        }
        variant
    }

    fn as_bstr(path: &Path) -> VARIANT {
        variant_bstr(&path.to_string_lossy())
    }

    fn ensure_not_aborted(aborted: &AtomicBool) -> Result<(), String> {
        if aborted.load(Ordering::Relaxed) {
            return Err("iptal edildi".to_string());
        }
        Ok(())
    }

    unsafe fn dispid_of(object: &IDispatch, name: &str) -> Result<i32, String> {
        let name = wide(name);
        let names = [PCWSTR(name.as_ptr())];
        let mut dispid = 0i32;
        object
            .GetIDsOfNames(&GUID::zeroed(), names.as_ptr(), 1, LCID, &mut dispid)
            .map_err(|error| format!("0x{:08x}", error.code().0))?;
        Ok(dispid)
    }

    unsafe fn invoke(
        object: &IDispatch,
        name: &str,
        flags: DISPATCH_FLAGS,
        mut arguments: Vec<VARIANT>,
        named_put: bool,
    ) -> Result<Value, String> {
        let dispid = dispid_of(object, name).map_err(|error| format!("{name}: {error}"))?;
        // DISPPARAMS argümanları ters sırada bekler.
        arguments.reverse();
        let mut named_id = DISPID_PROPERTYPUT;
        let params = DISPPARAMS {
            rgvarg: arguments.as_mut_ptr(),
            rgdispidNamedArgs: if named_put {
                &mut named_id
            } else {
                std::ptr::null_mut()
            },
            cArgs: arguments.len() as u32,
            cNamedArgs: u32::from(named_put),
        };

        let mut result = VARIANT::default();
        let mut exception = EXCEPINFO::default();
        let mut argument_error = 0u32;
        let status = object.Invoke(
            dispid,
            &GUID::zeroed(),
            LCID,
            flags,
            &params,
            Some(&mut result),
            Some(&mut exception),
            Some(&mut argument_error),
        );

        for argument in arguments.iter_mut() {
            let _ = VariantClear(argument);
        }
        status.map_err(|error| format!("{name}: 0x{:08x}", error.code().0))?;
        Ok(Value(result))
    }

    unsafe fn call(object: &IDispatch, name: &str, arguments: Vec<VARIANT>) -> Result<Value, String> {
        invoke(object, name, DISPATCH_METHOD, arguments, false)
    }

    unsafe fn get(object: &IDispatch, name: &str) -> Result<Value, String> {
        invoke(object, name, DISPATCH_PROPERTYGET, Vec::new(), false)
    }

    unsafe fn put(object: &IDispatch, name: &str, value: VARIANT) -> Result<(), String> {
        invoke(object, name, DISPATCH_PROPERTYPUT, vec![value], true).map(|_| ())
    }

    unsafe fn create(prog_id: &str) -> Result<IDispatch, String> {
        let name = wide(prog_id);
        let clsid = CLSIDFromProgID(PCWSTR(name.as_ptr()))
            .map_err(|error| format!("{prog_id} kayıtlı değil: 0x{:08x}", error.code().0))?;
        CoCreateInstance::<_, IDispatch>(&clsid, None::<&windows::core::IUnknown>, CLSCTX_LOCAL_SERVER)
            .map_err(|error| format!("{prog_id} başlatılamadı: 0x{:08x}", error.code().0))
    }

    /// STA iş parçacığında çalışır: `CoInitializeEx` → belge aç → PDF'e ver → `Close`/`Quit`.
    pub fn convert(
        prog_id: &str,
        input: &Path,
        output: &Path,
        aborted: &AtomicBool,
    ) -> Result<(), String> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|error| format!("CoInitializeEx: 0x{:08x}", error.code().0))?;
            let _init = InitGuard;

            let app = create(prog_id)?;
            let _app = AppGuard { app: app.clone() };

            match prog_id {
                "Word.Application" => word(&app, input, output, aborted),
                "Excel.Application" => excel(&app, input, output, aborted),
                "PowerPoint.Application" => powerpoint(&app, input, output, aborted),
                other => Err(format!("bilinmeyen ProgID: {other}")),
            }
        }
    }

    unsafe fn word(
        app: &IDispatch,
        input: &Path,
        output: &Path,
        aborted: &AtomicBool,
    ) -> Result<(), String> {
        put(app, "Visible", variant_bool(false))?;
        put(app, "DisplayAlerts", variant_i4(0))?;
        // Makrolar sessizce çalışmasın (msoAutomationSecurityForceDisable).
        put(app, "AutomationSecurity", variant_i4(3))?;
        ensure_not_aborted(aborted)?;

        let documents = get(app, "Documents")?.into_dispatch()?;
        let document = call(
            &documents,
            "Open",
            vec![as_bstr(input), variant_bool(false), variant_bool(true)],
        )?
        .into_dispatch()?;
        let document = CloseGuard::new(document, vec![variant_i4(0)]);
        ensure_not_aborted(aborted)?;

        // wdExportFormatPDF = 17
        call(
            document.object(),
            "ExportAsFixedFormat",
            vec![as_bstr(output), variant_i4(17)],
        )
        .map(|_| ())
    }

    unsafe fn excel(
        app: &IDispatch,
        input: &Path,
        output: &Path,
        aborted: &AtomicBool,
    ) -> Result<(), String> {
        put(app, "Visible", variant_bool(false))?;
        put(app, "DisplayAlerts", variant_bool(false))?;
        ensure_not_aborted(aborted)?;

        let workbooks = get(app, "Workbooks")?.into_dispatch()?;
        let workbook = call(
            &workbooks,
            "Open",
            vec![as_bstr(input), variant_i4(0), variant_bool(true)],
        )?
        .into_dispatch()?;
        let workbook = CloseGuard::new(workbook, vec![variant_bool(false)]);
        ensure_not_aborted(aborted)?;

        // xlTypePDF = 0
        call(
            workbook.object(),
            "ExportAsFixedFormat",
            vec![variant_i4(0), as_bstr(output)],
        )
        .map(|_| ())
    }

    unsafe fn powerpoint(
        app: &IDispatch,
        input: &Path,
        output: &Path,
        aborted: &AtomicBool,
    ) -> Result<(), String> {
        ensure_not_aborted(aborted)?;
        let presentations = get(app, "Presentations")?.into_dispatch()?;
        let presentation = call(
            &presentations,
            "Open",
            vec![
                as_bstr(input),
                variant_bool(false), // ReadOnly
                variant_bool(false), // Untitled
                variant_bool(false), // WithWindow
            ],
        )?
        .into_dispatch()?;
        let presentation = CloseGuard::new(presentation, Vec::new());
        ensure_not_aborted(aborted)?;

        // ppSaveAsPDF = 32
        call(
            presentation.object(),
            "SaveAs",
            vec![as_bstr(output), variant_i4(32)],
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uzanti_eslemesi_dogru_uygulamayi_secer() {
        assert_eq!(com_prog_id("docx"), Some("Word.Application"));
        assert_eq!(com_prog_id("DOC"), Some("Word.Application"));
        assert_eq!(com_prog_id("rtf"), Some("Word.Application"));
        assert_eq!(com_prog_id("xlsx"), Some("Excel.Application"));
        assert_eq!(com_prog_id("xls"), Some("Excel.Application"));
        assert_eq!(com_prog_id("pptx"), Some("PowerPoint.Application"));
        assert_eq!(com_prog_id("ppt"), Some("PowerPoint.Application"));
        assert_eq!(com_prog_id("odt"), None);
        assert_eq!(com_prog_id(""), None);
    }

    #[test]
    fn katman_sirasi_com_libreoffice_edge_printpdf() {
        let full = backend_order("docx", true, true, true);
        assert_eq!(
            full,
            vec![
                OfficeBackend::MsOfficeCom,
                OfficeBackend::LibreOffice,
                OfficeBackend::EdgeHtml,
                OfficeBackend::PrintpdfFallback,
            ]
        );
        assert_eq!(
            backend_order("xlsx", false, true, true),
            vec![
                OfficeBackend::LibreOffice,
                OfficeBackend::EdgeHtml,
                OfficeBackend::PrintpdfFallback,
            ]
        );
        assert_eq!(
            backend_order("pptx", true, false, false),
            vec![OfficeBackend::MsOfficeCom, OfficeBackend::PrintpdfFallback]
        );
        // Office kurulu ama uzantı COM uygulamasına eşlenmiyorsa COM atlanır.
        assert_eq!(
            backend_order("odt", true, false, true),
            vec![OfficeBackend::EdgeHtml, OfficeBackend::PrintpdfFallback]
        );
    }

    #[test]
    fn katman_yoksa_printpdf_duser() {
        assert_eq!(
            backend_order("docx", false, false, false),
            vec![OfficeBackend::PrintpdfFallback]
        );
        assert_eq!(
            backend_order("bilinmeyen", false, false, false),
            vec![OfficeBackend::PrintpdfFallback]
        );
        assert_eq!(OfficeBackend::PrintpdfFallback.as_str(), "printpdf_fallback");
        assert_eq!(OfficeBackend::MsOfficeCom.as_str(), "ms_office_com");
        assert_eq!(OfficeBackend::LibreOffice.as_str(), "libreoffice");
        assert_eq!(OfficeBackend::EdgeHtml.as_str(), "edge_html");
    }
}
