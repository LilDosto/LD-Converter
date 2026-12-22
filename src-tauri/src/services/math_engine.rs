use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::error::{AppError, AppResult};
use crate::services::docx_writer::DocxWriter;
use crate::services::engine_resolver::EngineResolver;
use crate::services::image_engine::ImageEngine;
use crate::services::ocr_engine::OcrEngine;
use crate::services::omml::{escape_xml, latex_to_omml};
use crate::services::pdf_tools::PdfTools;

const WORD_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const MATH_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// PyInstaller tek-dosya paketi için **yazılabilir** geçici klasör sağlar.
///
/// Adaylar sırayla denenir ve gerçekten yazılabildiği bir deneme dosyasıyla
/// doğrulanır; böylece bozuk/erişilemeyen `%TEMP%` yüzünden PyInstaller'ın
/// "Could not create temporary directory!" hatası oluşmaz.
fn writable_temp_dir() -> Option<PathBuf> {
    // 1) Surec ortamindaki TEMP/TMP/TMPDIR (ornegin testlerin verdigi temp_out\mei)
    //    yazilabiliyorsa oncelikli; boylece PyInstaller ayni yeri kullanir.
    let mut candidates: Vec<PathBuf> = Vec::new();
    for key in ["TEMP", "TMP", "TMPDIR"] {
        if let Ok(value) = std::env::var(key) {
            let cleaned = value.trim().trim_end_matches(['\\', '/']).to_string();
            if !cleaned.is_empty() {
                candidates.push(PathBuf::from(cleaned));
            }
        }
    }
    // 2) Uygulama verisi, 3) uygulama dizini, 4) sistem gecici dizini.
    if let Some(local_app) = dirs::data_local_dir() {
        candidates.push(local_app.join("LDConverter").join("tmp"));
        candidates.push(local_app.join("LD Converter").join("tmp"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("tmp"));
        }
    }
    candidates.push(std::env::temp_dir());

    for dir in candidates {
        if std::fs::create_dir_all(&dir).is_err() {
            continue;
        }
        let probe = dir.join(format!(".ld-write-probe-{}", std::process::id()));
        if std::fs::write(&probe, b"ok").is_ok() {
            let _ = std::fs::remove_file(&probe);
            return Some(dir);
        }
    }
    None
}

/// Alt süreci konsol penceresi açmadan (CREATE_NO_WINDOW) UTF-8 ortamında çalıştırır.
/// Alt sureci iptal bayragini gozeterek calistirir (zombi surec birakmaz).
pub(crate) fn run_subprocess_cancellable(
    program: &str,
    args: &[&str],
    cwd: &Path,
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> std::io::Result<Output> {
    run_subprocess_with_timeout(program, args, cwd, cancel, None)
}

/// Zaman aşımı sınırlı sürüm: süre dolunca süreç ağacı öldürülür ve
/// `ErrorKind::TimedOut` döner (çağıran `AppError::Engine`'e çevirir).
pub(crate) fn run_subprocess_timeout(
    program: &str,
    args: &[&str],
    cwd: &Path,
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
    timeout: std::time::Duration,
) -> std::io::Result<Output> {
    run_subprocess_with_timeout(program, args, cwd, cancel, Some(timeout))
}

/// Alt süreci iptal bayrağı + isteğe bağlı zaman aşımıyla izler.
///
/// stdout/stderr **ayrı iş parçacıklarında** boşaltılır: çocuk 64 KB'tan fazla
/// yazdığında boru (pipe) tamponu dolar ve süreç kilitlenir; bu okuma modeli
/// kilitlenmeyi önler. Çıktı `join` ile toplanır.
fn run_subprocess_with_timeout(
    program: &str,
    args: &[&str],
    cwd: &Path,
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
    timeout: Option<std::time::Duration>,
) -> std::io::Result<Output> {
    use std::io::Read;
    use std::process::Stdio;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8");
    let temp = writable_temp_dir().unwrap_or_else(std::env::temp_dir);
    command.env("TEMP", &temp).env("TMP", &temp).env("TMPDIR", &temp);
    command.args(args);

    let mut child = command.spawn()?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stdout_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(pipe) = stdout_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut buffer);
        }
        buffer
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(pipe) = stderr_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut buffer);
        }
        buffer
    });

    let started = Instant::now();
    let status = loop {
        if let Some(flag) = cancel {
            if flag.load(Ordering::Relaxed) {
                kill_process_tree(&mut child);
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "islem iptal edildi",
                ));
            }
        }
        if let Some(limit) = timeout {
            if started.elapsed() >= limit {
                kill_process_tree(&mut child);
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("alt surec zaman asimina ugradi ({} s)", limit.as_secs()),
                ));
            }
        }
        match child.try_wait()? {
            Some(status) => break status,
            None => std::thread::sleep(Duration::from_millis(80)),
        }
    };

    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Süreci Windows'ta çocuklarıyla birlikte (yalnız bu PID ağacı) öldürür ve geri toplar.
fn kill_process_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let pid = child.id().to_string();
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", pid.as_str()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x08000000)
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// stdout/stderr icinden yalniz `[WARN]` satirlarini toplar (kirpilmis).
fn warn_lines(stdout: &[u8], stderr: &[u8]) -> Vec<String> {
    let stdout = String::from_utf8_lossy(stdout);
    let stderr = String::from_utf8_lossy(stderr);
    stdout
        .lines()
        .chain(stderr.lines())
        .filter(|line| line.contains("[WARN]"))
        .map(|line| line.trim().to_string())
        .collect()
}

/// `--auto` modunun sectigi yolu (`[INFO] auto: ...`) ve motor ozetini gunluge tasir.
fn info_lines(stdout: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stdout)
        .lines()
        .filter(|line| line.contains("[INFO] smart:") || line.contains("[INFO] auto:") || line.contains("[INFO] OCR:"))
        .map(|line| line.trim().to_string())
        .collect()
}

/// Motor basarili olsa da `[WARN]` satirlarini ve auto/OCR ozetlerini uygulama loguna tasir.
fn forward_engine_warnings(output: &Output) {
    for line in warn_lines(&output.stdout, &output.stderr) {
        crate::logging::warn(&line);
    }
    for line in info_lines(&output.stdout) {
        crate::logging::info(&line);
    }
}

fn format_err_tail(output: &Output) -> String {
    let raw = if !output.stderr.is_empty() {
        String::from_utf8_lossy(&output.stderr)
    } else {
        String::from_utf8_lossy(&output.stdout)
    };
    raw.chars()
        .rev()
        .take(400)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>()
        .replace('\n', " ")
}

/// PDF -> DOCX profilini motorun CLI bayragina cevirir (None/bilinmeyen -> `--auto`).
fn pdf_mode_flag(mode: Option<&str>) -> &'static str {
    match mode.map(|m| m.trim().to_ascii_lowercase()).as_deref() {
        Some("math") => "--math",
        Some("layout") => "--layout",
        _ => "--auto",
    }
}

/// Motorun basarili calismasindan kalan ozet (serit bilgisi icin stdout/stderr).
struct EngineReport {
    stdout: String,
    stderr: String,
}

impl EngineReport {
    fn from_output(out: &Output) -> Self {
        Self {
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    /// `[INFO] router: lane=math|layout|scanned ...` satirindaki serit adi.
    fn lane(&self) -> Option<&str> {
        for line in self.stdout.lines().chain(self.stderr.lines()) {
            if let Some(rest) = line.split("lane=").nth(1) {
                let lane = rest.split_whitespace().next().unwrap_or("");
                if !lane.is_empty() {
                    return Some(lane);
                }
            }
        }
        None
    }
}

/// Motor çağrıları için üst sınır: asılı kalan alt süreç uygulamayı kilitlemesin.
const ENGINE_TIMEOUT: Duration = Duration::from_secs(180);

/// Önce paketlenmiş `ld_pdf_math_engine.exe` ikilisini, başarısızsa Python + `cli_math_engine.py` betiğini çalıştırır.
fn run_pdf_engine(
    args: &[&str],
    expected_output: &Path,
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> AppResult<EngineReport> {
    let mut last_error = String::new();

    if let Some(engine_path) = EngineResolver::resolve_math_engine() {
        if engine_path.to_ascii_lowercase().ends_with(".exe") {
            let cwd = Path::new(&engine_path)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            match run_subprocess_timeout(&engine_path, args, &cwd, cancel, ENGINE_TIMEOUT) {
                Ok(out) if out.status.success() && expected_output.exists() => {
                    forward_engine_warnings(&out);
                    return Ok(EngineReport::from_output(&out));
                }
                Ok(out) => {
                    let msg = format!(
                        "ld_pdf_math_engine.exe başarısız (kod {:?}): {}",
                        out.status.code(),
                        format_err_tail(&out)
                    );
                    crate::logging::warn(&msg);
                    last_error = msg;
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {
                    return Err(AppError::Cancelled);
                }
                Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {
                    return Err(AppError::Engine(format!(
                        "motor zaman aşımına uğradı ({} s)",
                        ENGINE_TIMEOUT.as_secs()
                    )));
                }
                Err(err) => {
                    let msg = format!("ld_pdf_math_engine.exe çalıştırılamadı: {}", err);
                    crate::logging::warn(&msg);
                    last_error = msg;
                }
            }
        }
    }

    if let (Some(script), Some(python)) = (
        EngineResolver::resolve_math_script(),
        EngineResolver::resolve_python(),
    ) {
        let cwd = Path::new(&script)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let mut py_args = Vec::with_capacity(args.len() + 3);
        py_args.push("-X");
        py_args.push("utf8");
        py_args.push(script.as_str());
        py_args.extend_from_slice(args);

        match run_subprocess_timeout(&python, &py_args, &cwd, cancel, ENGINE_TIMEOUT) {
            Ok(out) if out.status.success() && expected_output.exists() => {
                forward_engine_warnings(&out);
                return Ok(EngineReport::from_output(&out));
            }
            Ok(out) => {
                let msg = format!(
                    "cli_math_engine.py başarısız (kod {:?}): {}",
                    out.status.code(),
                    format_err_tail(&out)
                );
                crate::logging::warn(&msg);
                last_error = msg;
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {
                return Err(AppError::Cancelled);
            }
            Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {
                return Err(AppError::Engine(format!(
                    "motor zaman aşımına uğradı ({} s)",
                    ENGINE_TIMEOUT.as_secs()
                )));
            }
            Err(err) => {
                let msg = format!("cli_math_engine.py çalıştırılamadı: {}", err);
                crate::logging::warn(&msg);
                last_error = msg;
            }
        }
    }

    if last_error.is_empty() {
        last_error =
            "PDF motoru bulunamadı (tools/ld_pdf_math_engine.exe veya Python cli_math_engine.py eksik)."
                .to_string();
    }
    Err(AppError::Engine(last_error))
}

/// Geçici çıktıyı nihai (benzersiz) ada taşır.
fn finalize(temp: &Path, final_path: &Path) -> AppResult<PathBuf> {
    if temp == final_path {
        return Ok(temp.to_path_buf());
    }
    if final_path.exists() {
        let _ = std::fs::remove_file(final_path);
    }
    std::fs::rename(temp, final_path)?;
    Ok(final_path.to_path_buf())
}

pub struct MathEngine;

impl MathEngine {
    /// PDF -> Word (.docx) tam sayfa düzeni dönüşümü (`pdf2docx` + PyMuPDF).
    ///
    /// `pdf_mode`: auto | math | layout (None -> auto). Motor `lane=scanned` derse ve
    /// Tesseract yoksa WinRT OCR yedegi devreye girer; basarisiz olursa motorun
    /// goruntulu ciktisi korunur.
    pub fn convert_pdf_layout_to_docx(
        input_path: &str,
        output_path: &Path,
        pdf_mode: Option<&str>,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> AppResult<PathBuf> {
        let parent = output_path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let temp_out = parent.join(format!(".ld_layout_{}.docx", uuid::Uuid::new_v4()));
        let _ = std::fs::remove_file(&temp_out);

        let temp_s = temp_out.to_string_lossy().to_string();
        let pandoc_hint = EngineResolver::resolve_pandoc(None).unwrap_or_default();
        let flag = pdf_mode_flag(pdf_mode);
        let report = match run_pdf_engine(&[flag, input_path, &temp_s, &pandoc_hint], &temp_out, cancel)
        {
            Ok(report) => report,
            Err(err) => {
                let _ = std::fs::remove_file(&temp_out);
                return Err(err);
            }
        };

        // Taranmis PDF + Tesseract yok: WinRT OCR ile metinli DOCX dene; olmazsa motor ciktisi kalir.
        if report.lane() == Some("scanned") && EngineResolver::resolve_tesseract().is_none() {
            match Self::ocr_scanned_pdf_to_docx(input_path, output_path, cancel) {
                Ok(path) => {
                    let _ = std::fs::remove_file(&temp_out);
                    return Ok(path);
                }
                Err(AppError::Cancelled) => {
                    let _ = std::fs::remove_file(&temp_out);
                    return Err(AppError::Cancelled);
                }
                Err(err) => crate::logging::warn(&format!(
                    "PDF -> DOCX: WinRT OCR yedegi uygulanamadi, motorun goruntulu ciktisi korunuyor: {}",
                    err
                )),
            }
        }

        finalize(&temp_out, output_path)
    }

    /// Taranmis sayfalari WinRT (`PdfTools::render_pages`) ile PNG'ye cevirip OCR'lar
    /// ve sayfa sirasini koruyan duz metin DOCX uretir.
    fn ocr_scanned_pdf_to_docx(
        input_path: &str,
        output_path: &Path,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> AppResult<PathBuf> {
        use std::sync::atomic::Ordering;

        if !PdfTools::available() {
            return Err(AppError::Engine(
                "WinRT PDF rasterlestirme bu sistemde yok.".to_string(),
            ));
        }

        let temp_dir =
            std::env::temp_dir().join(format!("ld_pdf_ocr_docx_{}", uuid::Uuid::new_v4()));
        let rendered = PdfTools::render_pages(input_path, None, &temp_dir, 300, "png");
        let paths = match rendered {
            Ok(paths) => paths,
            Err(err) => {
                let _ = std::fs::remove_dir_all(&temp_dir);
                return Err(err);
            }
        };

        let mut pages: Vec<String> = Vec::with_capacity(paths.len());
        for path in &paths {
            if cancel.map(|flag| flag.load(Ordering::Relaxed)).unwrap_or(false) {
                let _ = std::fs::remove_dir_all(&temp_dir);
                return Err(AppError::Cancelled);
            }
            if let Ok(text) = OcrEngine::recognize_image(&path.to_string_lossy()) {
                if !text.trim().is_empty() {
                    pages.push(text);
                }
            }
        }
        let _ = std::fs::remove_dir_all(&temp_dir);

        if pages.is_empty() {
            return Err(AppError::Engine(
                "WinRT OCR hicbir sayfadan metin cikaramadi.".to_string(),
            ));
        }

        let parent = output_path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let temp_docx = parent.join(format!(".ld_ocr_{}.docx", uuid::Uuid::new_v4()));
        let _ = std::fs::remove_file(&temp_docx);
        DocxWriter::create_from_pages(&temp_docx, &pages)?;
        finalize(&temp_docx, output_path)
    }

    /// PDF -> Denklem Korumalı Word (.docx) dönüşümü (PyMuPDF + LaTeX -> OMML).
    pub fn convert_pdf_math_to_docx(
        input_path: &str,
        output_path: &Path,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> AppResult<PathBuf> {
        let parent = output_path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let temp_out = parent.join(format!(".ld_math_pdf_{}.docx", uuid::Uuid::new_v4()));
        let _ = std::fs::remove_file(&temp_out);

        let temp_s = temp_out.to_string_lossy().to_string();
        let pandoc_hint = EngineResolver::resolve_pandoc(None).unwrap_or_default();
        let res = run_pdf_engine(&[input_path, &temp_s, &pandoc_hint], &temp_out, cancel);
        if let Err(err) = res {
            let _ = std::fs::remove_file(&temp_out);
            return Err(err);
        }
        finalize(&temp_out, output_path)
    }

    /// PyMuPDF kullanarak PDF sayfalarının saf metinlerini (`Vec<String>`) çıkarır.
    pub fn extract_pdf_pages_text(
        input_path: &str,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> AppResult<Vec<String>> {
        let temp_json =
            std::env::temp_dir().join(format!("ld_pdf_pages_{}.json", uuid::Uuid::new_v4()));
        let _ = std::fs::remove_file(&temp_json);
        let json_s = temp_json.to_string_lossy().to_string();

        let res = run_pdf_engine(&["--extract-pages", input_path, &json_s], &temp_json, cancel);
        if let Err(err) = res {
            let _ = std::fs::remove_file(&temp_json);
            return Err(err);
        }
        let raw = std::fs::read_to_string(&temp_json)?;
        let _ = std::fs::remove_file(&temp_json);
        let pages: Vec<String> = serde_json::from_str(&raw)
            .map_err(|e| AppError::Pdf(format!("PDF sayfa metni JSON çözülemedi: {}", e)))?;
        Ok(pages)
    }

    /// PyMuPDF matematik motoruyla PDF'ten yapılandırılmış Markdown/LaTeX çıkarır.
    pub fn extract_pdf_structured_markdown(
        input_path: &str,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> AppResult<String> {
        let temp_md = std::env::temp_dir().join(format!("ld_pdf_md_{}.md", uuid::Uuid::new_v4()));
        let _ = std::fs::remove_file(&temp_md);
        let md_s = temp_md.to_string_lossy().to_string();

        let res = run_pdf_engine(&[input_path, &md_s], &temp_md, cancel);
        if let Err(err) = res {
            let _ = std::fs::remove_file(&temp_md);
            return Err(err);
        }
        let content = std::fs::read_to_string(&temp_md)?;
        let _ = std::fs::remove_file(&temp_md);
        Ok(content)
    }

    /// Markdown, TXT veya PDF belgesini gerçek Word OMML
    /// (`<m:oMath>` / `<m:oMathPara>`) denklemleri içeren `.docx` dosyasına dönüştürür.
    pub fn convert_to_math_docx(
        input_path: &str,
        output_dir: &Path,
        overwrite: bool,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> AppResult<PathBuf> {
        let input_p = Path::new(input_path);
        let base_name = input_p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("document");

        let final_path =
            ImageEngine::get_unique_path(&output_dir.join(format!("{}.docx", base_name)), overwrite);
        let output_path = output_dir.join(format!(".ld_math_{}.docx", uuid::Uuid::new_v4()));
        let _ = std::fs::remove_file(&output_path);

        let ext = input_p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        if matches!(ext.as_str(), "md" | "markdown" | "txt") {
            let bytes = std::fs::read(input_p)?;
            let raw_text = String::from_utf8(bytes.clone())
                .unwrap_or_else(|_| String::from_utf8_lossy(&bytes).into_owned());
            if let Err(err) = convert_markdown_to_omml_docx(&raw_text, &output_path) {
                let _ = std::fs::remove_file(&output_path);
                return Err(err);
            }
            if output_path.exists() {
                return finalize(&output_path, &final_path);
            }
        } else if ext == "pdf" {
            return Self::convert_pdf_math_to_docx(input_path, &final_path, cancel);
        } else {
            let _ = std::fs::remove_file(&output_path);
            return Err(AppError::Engine(format!(
                "Denklem DOCX dönüşümü '.{}' biçimini desteklemiyor (MD, TXT veya PDF gerekir).",
                ext
            )));
        }

        let _ = std::fs::remove_file(&output_path);
        Err(AppError::Engine(
            "Denklem DOCX dönüşümü tamamlanamadı: girdi metin/denklem içermiyor olabilir."
                .to_string(),
        ))
    }
}

/// Markdown + LaTeX (`$...$`, `$$...$$`, `\(...\)`, `\[...\]`) içeriğini doğrudan saf Rust'ta
/// geçerli Word OMML (`<m:oMath>`, `<m:oMathPara>`) içeren `.docx` dosyasına dönüştürür.
pub fn convert_markdown_to_omml_docx(markdown: &str, output_path: &Path) -> AppResult<()> {
    let cleaned = markdown.trim_start_matches('\u{FEFF}').replace("\r\n", "\n");
    let lines: Vec<&str> = cleaned.split('\n').collect();
    let mut body = String::new();
    let mut i = 0usize;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // 1) Fenced kod bloğu (```)
        if trimmed.starts_with("```") {
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            for cl in code_lines {
                body.push_str(&format!(
                    "<w:p><w:pPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F1F5F9\"/><w:ind w:left=\"280\"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/><w:sz w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                    escape_xml(cl)
                ));
            }
            continue;
        }

        // 2) Yatay ayraç (--- / *** / ___)
        if is_horizontal_rule(trimmed) {
            body.push_str("<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"CBD5E1\"/></w:pBdr></w:pPr></w:p>");
            i += 1;
            continue;
        }

        // 3) Görüntülenen (display) denklem bloğu: $$ ... $$ veya \[ ... \]
        if let Some((latex, next_idx)) = try_consume_display_math(&lines, i) {
            body.push_str(&build_display_math_paragraph(&latex));
            i = next_idx;
            continue;
        }

        // 4) Başlık (# .. ######)
        if let Some((level, title)) = parse_heading_line(trimmed) {
            let style = match level {
                1 => "Heading1",
                2 => "Heading2",
                _ => "Heading3",
            };
            body.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"{}\"/></w:pPr>{}</w:p>",
                style,
                render_inline_markdown(title)
            ));
            i += 1;
            continue;
        }

        // 5) Alıntı (> ...)
        if let Some(quoted) = trimmed.strip_prefix('>') {
            body.push_str(&format!(
                "<w:p><w:pPr><w:ind w:left=\"420\"/><w:pBdr><w:left w:val=\"single\" w:sz=\"12\" w:space=\"8\" w:color=\"94A3B8\"/></w:pBdr></w:pPr>{}</w:p>",
                render_inline_markdown(quoted.trim())
            ));
            i += 1;
            continue;
        }

        // 6) Markdown tablo (| a | b |)
        if trimmed.starts_with('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1].trim())
        {
            let mut tbl_lines = vec![trimmed];
            i += 2;
            while i < lines.len() && lines[i].trim().starts_with('|') {
                tbl_lines.push(lines[i].trim());
                i += 1;
            }
            body.push_str(&render_markdown_table(&tbl_lines));
            continue;
        }

        // 7) Liste öğeleri (- / * / • / 1.)
        if let Some((marker, item_text)) = parse_list_item(trimmed) {
            let mut full = item_text.to_string();
            i += 1;
            while i < lines.len() {
                let next_tr = lines[i].trim();
                if next_tr.is_empty()
                    || next_tr.starts_with('#')
                    || next_tr.starts_with("$$")
                    || next_tr.starts_with("\\[")
                    || next_tr.starts_with("```")
                    || parse_list_item(next_tr).is_some()
                {
                    break;
                }
                full.push(' ');
                full.push_str(next_tr);
                i += 1;
            }
            body.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:ind w:left=\"420\" w:hanging=\"220\"/></w:pPr><w:r><w:t xml:space=\"preserve\">{} </w:t></w:r>{}</w:p>",
                escape_xml(&marker),
                render_inline_markdown(full.trim())
            ));
            continue;
        }

        // 8) Standart paragraf
        let mut para_lines = vec![trimmed];
        i += 1;
        while i < lines.len() {
            let next_tr = lines[i].trim();
            if next_tr.is_empty()
                || next_tr.starts_with('#')
                || next_tr.starts_with("$$")
                || next_tr.starts_with("\\[")
                || next_tr.starts_with("```")
                || next_tr.starts_with('>')
                || is_horizontal_rule(next_tr)
                || parse_list_item(next_tr).is_some()
                || (next_tr.starts_with('|')
                    && i + 1 < lines.len()
                    && is_table_separator(lines[i + 1].trim()))
            {
                break;
            }
            para_lines.push(next_tr);
            i += 1;
        }
        let joined = para_lines.join(" ");
        body.push_str(&render_paragraph_with_embedded_display_math(&joined));
    }

    if body.is_empty() {
        body.push_str("<w:p/>");
    }

    write_omml_docx_package(output_path, &body)
}

fn try_consume_display_math(lines: &[&str], start: usize) -> Option<(String, usize)> {
    let trimmed = lines[start].trim();
    if let Some(after_open) = trimmed.strip_prefix("$$") {
        if let Some(end_pos) = after_open.rfind("$$") {
            // Tek satırda: $$ ... $$
            let content = after_open[..end_pos].trim();
            if !content.is_empty() {
                return Some((content.to_string(), start + 1));
            }
        }
        let mut buf = Vec::new();
        if !after_open.trim().is_empty() {
            buf.push(after_open.trim().to_string());
        }
        let mut idx = start + 1;
        while idx < lines.len() {
            let t = lines[idx].trim();
            if let Some(before_close) = t.strip_suffix("$$") {
                if !before_close.trim().is_empty() {
                    buf.push(before_close.trim().to_string());
                }
                return Some((buf.join("\n"), idx + 1));
            }
            if t == "$$" {
                return Some((buf.join("\n"), idx + 1));
            }
            buf.push(lines[idx].to_string());
            idx += 1;
        }
        if !buf.is_empty() {
            return Some((buf.join("\n"), idx));
        }
    } else if let Some(after_open) = trimmed.strip_prefix("\\[") {
        if let Some(end_pos) = after_open.rfind("\\]") {
            let content = after_open[..end_pos].trim();
            if !content.is_empty() {
                return Some((content.to_string(), start + 1));
            }
        }
        let mut buf = Vec::new();
        if !after_open.trim().is_empty() {
            buf.push(after_open.trim().to_string());
        }
        let mut idx = start + 1;
        while idx < lines.len() {
            let t = lines[idx].trim();
            if let Some(before_close) = t.strip_suffix("\\]") {
                if !before_close.trim().is_empty() {
                    buf.push(before_close.trim().to_string());
                }
                return Some((buf.join("\n"), idx + 1));
            }
            buf.push(lines[idx].to_string());
            idx += 1;
        }
        if !buf.is_empty() {
            return Some((buf.join("\n"), idx));
        }
    }
    None
}

fn build_display_math_paragraph(latex: &str) -> String {
    match latex_to_omml(latex, true) {
        Ok(omml) => format!("<w:p>{}</w:p>", omml),
        Err(_) => format!(
            "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            escape_xml(latex)
        ),
    }
}

fn render_paragraph_with_embedded_display_math(text: &str) -> String {
    if !text.contains("$$") && !text.contains("\\[") {
        return format!("<w:p>{}</w:p>", render_inline_markdown(text));
    }

    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let next_dollar = rest.find("$$").map(|i| (i, true));
        let next_bracket = rest.find("\\[").map(|i| (i, false));
        let chosen = match (next_dollar, next_bracket) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some((pos, is_dollar)) = chosen else {
            if !rest.trim().is_empty() {
                out.push_str(&format!("<w:p>{}</w:p>", render_inline_markdown(rest.trim())));
            }
            break;
        };

        let before = rest[..pos].trim();
        if !before.is_empty() {
            out.push_str(&format!("<w:p>{}</w:p>", render_inline_markdown(before)));
        }

        let after_open = &rest[pos + 2..];
        let close_tok = if is_dollar { "$$" } else { "\\]" };
        if let Some(end_pos) = after_open.find(close_tok) {
            let tex = after_open[..end_pos].trim();
            if !tex.is_empty() {
                out.push_str(&build_display_math_paragraph(tex));
            }
            rest = after_open[end_pos + 2..].trim_start();
        } else {
            out.push_str(&format!(
                "<w:p>{}</w:p>",
                render_inline_markdown(rest[pos..].trim())
            ));
            break;
        }
    }

    if out.is_empty() {
        "<w:p/>".to_string()
    } else {
        out
    }
}

fn render_inline_markdown(text: &str) -> String {
    let mut out = String::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut plain_buf = String::new();

    let flush_plain = |buf: &mut String, dest: &mut String| {
        if !buf.is_empty() {
            dest.push_str(&format!(
                "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                escape_xml(buf)
            ));
            buf.clear();
        }
    };

    while i < bytes.len() {
        // Kaçışlı karakter (\$, \*, \\)
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            if next == b'(' {
                // \( ... \) satır içi LaTeX
                if let Some(rel_end) = text[i + 2..].find("\\)") {
                    let latex = text[i + 2..i + 2 + rel_end].trim();
                    flush_plain(&mut plain_buf, &mut out);
                    push_inline_omml_or_text(&mut out, latex);
                    i = i + 2 + rel_end + 2;
                    continue;
                }
            }
            if matches!(next, b'$' | b'*' | b'_' | b'`' | b'\\') {
                plain_buf.push(next as char);
                i += 2;
                continue;
            }
        }

        // Satır içi LaTeX ($...$)
        if bytes[i] == b'$' && !text[i..].starts_with("$$") {
            if let Some(end_rel) = find_closing_inline_dollar(&text[i + 1..]) {
                let latex = text[i + 1..i + 1 + end_rel].trim();
                if !latex.is_empty() {
                    flush_plain(&mut plain_buf, &mut out);
                    push_inline_omml_or_text(&mut out, latex);
                    i = i + 1 + end_rel + 1;
                    continue;
                }
            }
        }

        // Satır içi kod (`...`)
        if bytes[i] == b'`' {
            if let Some(end_rel) = text[i + 1..].find('`') {
                let code = &text[i + 1..i + 1 + end_rel];
                flush_plain(&mut plain_buf, &mut out);
                out.push_str(&format!(
                    "<w:r><w:rPr><w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F1F5F9\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    escape_xml(code)
                ));
                i = i + 1 + end_rel + 1;
                continue;
            }
        }

        // Kalın (**...**)
        if text[i..].starts_with("**") {
            if let Some(end_rel) = text[i + 2..].find("**") {
                if end_rel > 0 {
                    let bold_text = &text[i + 2..i + 2 + end_rel];
                    flush_plain(&mut plain_buf, &mut out);
                    out.push_str(&format!(
                        "<w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                        escape_xml(bold_text)
                    ));
                    i = i + 2 + end_rel + 2;
                    continue;
                }
            }
        }

        // İtalik (*...*)
        if bytes[i] == b'*' && !text[i..].starts_with("**") {
            if let Some(end_rel) = text[i + 1..].find('*') {
                let candidate = &text[i + 1..i + 1 + end_rel];
                if !candidate.is_empty()
                    && !candidate.starts_with(' ')
                    && !candidate.ends_with(' ')
                {
                    flush_plain(&mut plain_buf, &mut out);
                    out.push_str(&format!(
                        "<w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                        escape_xml(candidate)
                    ));
                    i = i + 1 + end_rel + 1;
                    continue;
                }
            }
        }

        if let Some(ch) = text[i..].chars().next() {
            plain_buf.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    flush_plain(&mut plain_buf, &mut out);
    if out.is_empty() {
        "<w:r><w:t xml:space=\"preserve\"></w:t></w:r>".to_string()
    } else {
        out
    }
}

fn find_closing_inline_dollar(after_open: &str) -> Option<usize> {
    let bytes = after_open.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'$' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'$' {
                return None;
            }
            let inner = &after_open[..i];
            // Para birimi ($100 ve $200) yanlış eşleşmesini önle
            let padded = inner.starts_with(' ') && inner.ends_with(' ');
            let looks_like_math = inner.contains('\\')
                || inner.contains('^')
                || inner.contains('_')
                || inner.contains('{')
                || inner.contains('=')
                || inner.contains('+')
                || inner.contains('/');
            if !padded || looks_like_math {
                return Some(i);
            }
            return None;
        }
        i += 1;
    }
    None
}

fn push_inline_omml_or_text(out: &mut String, latex: &str) {
    match latex_to_omml(latex, false) {
        Ok(omml) => out.push_str(&omml),
        Err(_) => out.push_str(&format!(
            "<w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
            escape_xml(latex)
        )),
    }
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let stripped: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    stripped.len() >= 3
        && (stripped.chars().all(|c| c == '-')
            || stripped.chars().all(|c| c == '*')
            || stripped.chars().all(|c| c == '_'))
}

fn parse_heading_line(trimmed: &str) -> Option<(usize, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            return Some((hashes, rest.trim()));
        }
    }
    None
}

fn parse_list_item(trimmed: &str) -> Option<(String, &str)> {
    for prefix in ["- ", "* ", "+ ", "• "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return Some(("•".to_string(), rest.trim()));
        }
    }
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && digits <= 4 {
        let after = &trimmed[digits..];
        if let Some(rest) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") ")) {
            return Some((format!("{}.", &trimmed[..digits]), rest.trim()));
        }
    }
    None
}

fn is_table_separator(trimmed: &str) -> bool {
    trimmed.starts_with('|')
        && trimmed.contains('-')
        && trimmed
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn render_markdown_table(rows: &[&str]) -> String {
    let mut xml = String::from(
        "<w:tbl><w:tblPr><w:tblW w:w=\"9000\" w:type=\"dxa\"/><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"CBD5E1\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"CBD5E1\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"CBD5E1\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"CBD5E1\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E2E8F0\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E2E8F0\"/></w:tblBorders></w:tblPr>",
    );
    for (row_idx, row_line) in rows.iter().enumerate() {
        xml.push_str("<w:tr>");
        let trimmed = row_line.trim().trim_matches('|');
        for cell in trimmed.split('|') {
            let shade = if row_idx == 0 {
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F1F5F9\"/>"
            } else {
                ""
            };
            let cell_runs = render_inline_markdown(cell.trim());
            xml.push_str(&format!(
                "<w:tc><w:tcPr>{}</w:tcPr><w:p>{}</w:p></w:tc>",
                shade, cell_runs
            ));
        }
        xml.push_str("</w:tr>");
    }
    xml.push_str("</w:tbl>");
    xml
}

fn write_omml_docx_package(output_path: &Path, body: &str) -> AppResult<()> {
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let document_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{w}\" xmlns:m=\"{m}\" xmlns:r=\"{r}\">\
         <w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\"/></w:sectPr></w:body></w:document>",
        w = WORD_NS,
        m = MATH_NS,
        r = REL_NS,
        body = body
    );

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/></Types>"#;

    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

    let document_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/></Relationships>"#;

    let styles_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:styles xmlns:w=\"{w}\">\
         <w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:before=\"240\" w:after=\"80\"/><w:keepNext/></w:pPr><w:rPr><w:b/><w:color w:val=\"0F172A\"/><w:sz w:val=\"36\"/><w:szCs w:val=\"36\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Heading2\"><w:name w:val=\"heading 2\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:before=\"200\" w:after=\"60\"/><w:keepNext/></w:pPr><w:rPr><w:b/><w:color w:val=\"1E293B\"/><w:sz w:val=\"30\"/><w:szCs w:val=\"30\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Heading3\"><w:name w:val=\"heading 3\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:before=\"160\" w:after=\"40\"/><w:keepNext/></w:pPr><w:rPr><w:b/><w:color w:val=\"334155\"/><w:sz w:val=\"26\"/><w:szCs w:val=\"26\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:contextualSpacing/></w:pPr></w:style>\
         </w:styles>",
        w = WORD_NS
    );

    let settings_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:settings xmlns:w=\"{w}\" xmlns:m=\"{m}\">\
         <m:mathPr><m:mathFont m:val=\"Cambria Math\"/><m:brkBin m:val=\"before\"/><m:brkBinSub m:val=\"--\"/><m:smallFrac m:val=\"0\"/><m:dispDef/><m:lMargin m:val=\"0\"/><m:rMargin m:val=\"0\"/><m:defJc m:val=\"centerGroup\"/><m:wrapIndent m:val=\"1440\"/><m:intLim m:val=\"subSup\"/><m:naryLim m:val=\"undOvr\"/></m:mathPr>\
         </w:settings>",
        w = WORD_NS,
        m = MATH_NS
    );

    let file = File::create(output_path)?;
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let options =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    for (name, content) in [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", rels),
        ("word/_rels/document.xml.rels", document_rels),
        ("word/styles.xml", styles_xml.as_str()),
        ("word/settings.xml", settings_xml.as_str()),
        ("word/document.xml", document_xml.as_str()),
    ] {
        zip.start_file(name, options)
            .map_err(|e| AppError::Generic(format!("DOCX paketleme hatası ({}): {}", name, e)))?;
        zip.write_all(content.as_bytes())?;
    }

    zip.finish()
        .map_err(|e| AppError::Generic(format!("DOCX arşiv kapatılamadı: {}", e)))?;
    Ok(())
}

#[cfg(test)]
mod cancel_tests {
    use super::*;
    use std::sync::atomic::Ordering;

    /// Uzun surecli bir alt surec iptal bayragi ile oldurulmeli.
    #[test]
    fn run_subprocess_cancellable_kills_child_on_cancel() {
        let flag = Arc::new(AtomicBool::new(false));
        let flag_clone = flag.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            flag_clone.store(true, Ordering::Relaxed);
        });

        let started = std::time::Instant::now();
        let outcome = run_subprocess_cancellable(
            "cmd.exe",
            &["/c", "ping", "-n", "30", "127.0.0.1"],
            &std::env::temp_dir(),
            Some(&flag),
        );
        let elapsed = started.elapsed();
        assert!(
            outcome.is_err(),
            "iptal edilen surec hata dondurmeliydi"
        );
        assert_eq!(
            outcome.unwrap_err().kind(),
            std::io::ErrorKind::Interrupted
        );
        assert!(
            elapsed < std::time::Duration::from_secs(10),
            "iptal cok gec uygulandi: {elapsed:?}"
        );
    }

    /// Cocuk 64 KB'tan fazla yazsa da boru dolup kilitlenmemeli; cikti eksiksiz toplanmali.
    #[test]
    fn run_subprocess_does_not_deadlock_on_large_output() {
        let started = std::time::Instant::now();
        let outcome = run_subprocess_cancellable(
            "cmd.exe",
            &[
                "/c",
                "for /L %i in (1,1,10000) do @echo 0123456789012345678901234567890123456789",
            ],
            &std::env::temp_dir(),
            None,
        )
        .expect("cikti ureten surec calismali");
        let elapsed = started.elapsed();
        assert!(outcome.status.success(), "cikis kodu: {:?}", outcome.status);
        assert!(
            outcome.stdout.len() > 100_000,
            "cikti eksik toplandi: {} bayt",
            outcome.stdout.len()
        );
        assert!(
            elapsed < std::time::Duration::from_secs(10),
            "kilitlenme suphesi: {elapsed:?}"
        );
    }

    /// Zaman asimi: surec oldurulmeli, hata `TimedOut` olarak donmeli, cagri kisa surmeli.
    #[test]
    fn run_subprocess_timeout_kills_child() {
        let started = std::time::Instant::now();
        let outcome = run_subprocess_timeout(
            "cmd.exe",
            &["/c", "ping", "-n", "30", "127.0.0.1"],
            &std::env::temp_dir(),
            None,
            std::time::Duration::from_secs(1),
        );
        let elapsed = started.elapsed();
        let error = outcome.expect_err("zaman asimina ugrayan surec hata dondurmeliydi");
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut, "{error:?}");
        assert!(
            elapsed < std::time::Duration::from_secs(10),
            "zaman asimi cok gec uygulandi: {elapsed:?}"
        );
    }

    /// Motor basarili olsa da `[WARN]` satirlari ayiklanmali; INFO/ERROR karismamali.
    #[test]
    fn warn_lines_keeps_only_warnings_from_both_streams() {
        let stdout = b"[INFO] OCR: 2/2 taranmis sayfa metne cevrildi\n\
                       [WARN] OCR: 1 taranmis sayfa var ama tesseract bulunamadi\n";
        let stderr = b"[WARN] smart: denklem satiri bulunamadi\n\
                       [ERROR] motor hatasi\n";
        let lines = warn_lines(stdout, stderr);
        assert_eq!(lines.len(), 2, "sadece WARN satirlari toplanmali: {lines:?}");
        assert!(lines[0].contains("tesseract"), "{lines:?}");
        assert!(lines[1].contains("smart"), "{lines:?}");
    }

    /// Ayiklanan WARN satiri gercekten uygulama gunlugune yazilmali.
    #[test]
    fn forwarded_warning_reaches_log_file() {
        let marker = format!("[WARN] ld_warn_test_{}", std::process::id());
        let lines = warn_lines(marker.as_bytes(), b"[INFO] yok sayilir\n");
        assert_eq!(lines.len(), 1);
        for line in &lines {
            crate::logging::warn(line);
        }
        let path = crate::logging::log_path().expect("gunluk yolu bulunmali");
        let content = std::fs::read_to_string(&path).expect("gunluk okunmali");
        assert!(
            content.contains(marker.trim()),
            "WARN satiri gunluge yazilmadi: {}",
            path.display()
        );
    }

    /// Profil secimi motorun CLI bayragina dogru cevrilmeli (None -> --auto).
    #[test]
    fn pdf_mode_flag_maps_profiles_to_cli_flags() {
        assert_eq!(pdf_mode_flag(None), "--auto");
        assert_eq!(pdf_mode_flag(Some("auto")), "--auto");
        assert_eq!(pdf_mode_flag(Some("math")), "--math");
        assert_eq!(pdf_mode_flag(Some(" MATH ")), "--math");
        assert_eq!(pdf_mode_flag(Some("layout")), "--layout");
        assert_eq!(pdf_mode_flag(Some("bilinmeyen")), "--auto");
    }

    /// Motorun `lane=` ozeti okunmali; OCR yedegi bu bilgiye gore karar verir.
    #[test]
    fn engine_report_reads_lane_from_router_line() {
        let report = EngineReport {
            stdout: "[INFO] router: lane=scanned math_fonts=0 math_lines=0 scanned_pages=3/3\n\
                     [INFO] OCR: 0/3 taranmis sayfa metne cevrildi\n"
                .to_string(),
            stderr: String::new(),
        };
        assert_eq!(report.lane(), Some("scanned"));

        let layout = EngineReport {
            stdout: String::new(),
            stderr: "[INFO] router: lane=layout math_fonts=2 math_lines=5 scanned_pages=0/4\n"
                .to_string(),
        };
        assert_eq!(layout.lane(), Some("layout"));

        let empty = EngineReport {
            stdout: "[INFO] OCR: 1/1\n".to_string(),
            stderr: String::new(),
        };
        assert_eq!(empty.lane(), None);
    }

    /// Tesseract/WinRT OCR kullanilamazsa OCR yedegi hata doner ve mevcut
    /// (motorun goruntulu) DOCX ciktisina dokunmaz.
    #[test]
    fn ocr_fallback_failure_keeps_existing_docx() {
        let dir = std::env::temp_dir().join(format!("ld_ocr_fallback_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("gecici klasor olusmali");
        let out = dir.join("motor.docx");
        std::fs::write(&out, b"motor-ciktisi").expect("cikti yazilmali");
        let missing = dir.join("yok.pdf");

        let result = MathEngine::ocr_scanned_pdf_to_docx(&missing.to_string_lossy(), &out, None);

        assert!(result.is_err(), "OCR uygulanamazsa hata donmeli: {result:?}");
        assert_eq!(
            std::fs::read(&out).expect("cikti okunmali"),
            b"motor-ciktisi",
            "basarisiz OCR mevcut DOCX ciktisini bozmamali"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
