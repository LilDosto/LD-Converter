use std::env;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone, Default)]
struct CustomPaths {
    ffmpeg: Option<String>,
    pandoc: Option<String>,
    seven_zip: Option<String>,
}

static CUSTOM_PATHS: OnceLock<RwLock<CustomPaths>> = OnceLock::new();

fn custom_paths() -> &'static RwLock<CustomPaths> {
    CUSTOM_PATHS.get_or_init(|| RwLock::new(CustomPaths::default()))
}

/// Ayarlar ekranından girilen motor yollarını kaydeder (uygulama yeniden başlatmadan geçerli olur).
pub fn set_custom_paths(ffmpeg: &str, pandoc: &str, seven_zip: &str) {
    let mut guard = match custom_paths().write() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let clean = |value: &str| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    *guard = CustomPaths {
        ffmpeg: clean(ffmpeg),
        pandoc: clean(pandoc),
        seven_zip: clean(seven_zip),
    };
}

fn saved_path(pick: impl Fn(&CustomPaths) -> Option<String>) -> Option<String> {
    let guard = match custom_paths().read() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    pick(&guard).filter(|value| Path::new(value).exists())
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct EngineStatus {
    pub ffmpeg_path: Option<String>,
    pub pandoc_path: Option<String>,
    pub seven_zip_path: Option<String>,
    pub math_engine_path: Option<String>,
}

pub struct EngineResolver;

impl EngineResolver {
    pub fn resolve_all(
        custom_ffmpeg: Option<&str>,
        custom_pandoc: Option<&str>,
        custom_seven_zip: Option<&str>,
    ) -> EngineStatus {
        EngineStatus {
            ffmpeg_path: Self::resolve_ffmpeg(custom_ffmpeg),
            pandoc_path: Self::resolve_pandoc(custom_pandoc),
            seven_zip_path: Self::resolve_7zip(custom_seven_zip),
            math_engine_path: Self::resolve_math_engine(),
        }
    }

    pub fn resolve_ffmpeg(custom: Option<&str>) -> Option<String> {
        if let Some(value) = custom {
            if !value.trim().is_empty() && Path::new(value).exists() {
                return Some(value.to_string());
            }
        }
        if let Some(path) = saved_path(|c| c.ffmpeg.clone()) {
            return Some(path);
        }

        let local_app = dirs::data_local_dir();
        let mut candidates = Vec::new();
        if let Some(ref la) = local_app {
            candidates.push(la.join("LDConverter").join("tools").join("ffmpeg.exe"));
            candidates.push(la.join("ffmpeg").join("bin").join("ffmpeg.exe"));
        }
        candidates.push(PathBuf::from("tools/ffmpeg.exe"));
        candidates.push(PathBuf::from("ffmpeg.exe"));

        if let Ok(exe) = env::current_exe() {
            if let Some(parent) = exe.parent() {
                candidates.push(parent.join("tools").join("ffmpeg.exe"));
                candidates.push(parent.join("ffmpeg.exe"));
            }
        }

        for candidate in candidates {
            if candidate.exists() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
        Self::find_in_path("ffmpeg.exe")
    }

    /// pandoc aday yolları (uygulama içi güncelleyicinin kurduğu yol dahil).
    ///
    /// `EngineResolver::resolve_pandoc` bu listeyi sırayla dener; hiçbiri yoksa PATH'e düşer.
    /// Uygulama içi motor güncelleyici pandoc'u `%LOCALAPPDATA%\LDConverter\tools` altına kurar,
    /// bu yüzden bu yol listede ilk sıralarda olmalı (aksi halde paketli pandoc bulunamaz).
    pub(crate) fn pandoc_candidates(
        local_app: Option<&Path>,
        exe_dir: Option<&Path>,
    ) -> Vec<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(la) = local_app {
            candidates.push(la.join("LDConverter").join("tools").join("pandoc.exe"));
            candidates.push(la.join("LD Converter").join("tools").join("pandoc.exe"));
            candidates.push(la.join("Pandoc").join("pandoc.exe"));
            candidates.push(la.join("Programs").join("Pandoc").join("pandoc.exe"));
            candidates.push(la.join("Microsoft").join("WinGet").join("Links").join("pandoc.exe"));
        }
        candidates.push(PathBuf::from("C:\\Program Files\\Pandoc\\pandoc.exe"));
        candidates.push(PathBuf::from("C:\\Program Files (x86)\\Pandoc\\pandoc.exe"));
        candidates.push(PathBuf::from("tools").join("pandoc.exe"));
        if let Some(dir) = exe_dir {
            candidates.push(dir.join("tools").join("pandoc.exe"));
            candidates.push(dir.join("resources").join("tools").join("pandoc.exe"));
            candidates.push(dir.join("pandoc.exe"));
        }
        candidates
    }

    pub fn resolve_pandoc(custom: Option<&str>) -> Option<String> {
        if let Some(value) = custom {
            if !value.trim().is_empty() && Path::new(value).exists() {
                return Some(value.to_string());
            }
        }
        if let Some(path) = saved_path(|c| c.pandoc.clone()) {
            return Some(path);
        }

        let local_app = dirs::data_local_dir();
        let exe_dir = env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        for candidate in Self::pandoc_candidates(local_app.as_deref(), exe_dir.as_deref()) {
            if candidate.exists() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
        Self::find_in_path("pandoc.exe")
    }

    pub fn resolve_7zip(custom: Option<&str>) -> Option<String> {
        if let Some(value) = custom {
            if !value.trim().is_empty() && Path::new(value).exists() {
                return Some(value.to_string());
            }
        }
        if let Some(path) = saved_path(|c| c.seven_zip.clone()) {
            return Some(path);
        }

        let mut candidates = vec![
            PathBuf::from("C:\\Program Files\\7-Zip\\7z.exe"),
            PathBuf::from("C:\\Program Files (x86)\\7-Zip\\7z.exe"),
            PathBuf::from("tools/7z.exe"),
        ];
        if let Some(la) = dirs::data_local_dir() {
            candidates.push(la.join("LDConverter").join("tools").join("7z.exe"));
        }
        if let Ok(exe) = env::current_exe() {
            if let Some(parent) = exe.parent() {
                candidates.push(parent.join("tools").join("7z.exe"));
                candidates.push(parent.join("7z.exe"));
            }
        }

        for candidate in candidates {
            if candidate.exists() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
        Self::find_in_path("7z.exe")
    }

    /// Tesseract varsa OCR için tercih edilir; yoksa Windows yerleşik OCR kullanılır.
    pub fn resolve_tesseract() -> Option<String> {
        let mut candidates = vec![
            PathBuf::from("C:\\Program Files\\Tesseract-OCR\\tesseract.exe"),
            PathBuf::from("C:\\Program Files (x86)\\Tesseract-OCR\\tesseract.exe"),
        ];
        if let Some(la) = dirs::data_local_dir() {
            candidates.push(la.join("LDConverter").join("tools").join("tesseract").join("tesseract.exe"));
            candidates.push(la.join("Programs").join("Tesseract-OCR").join("tesseract.exe"));
        }
        if let Ok(exe) = env::current_exe() {
            if let Some(parent) = exe.parent() {
                candidates.push(parent.join("tools").join("tesseract").join("tesseract.exe"));
                candidates.push(parent.join("tesseract.exe"));
            }
        }

        for candidate in candidates {
            if candidate.exists() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
        Self::find_in_path("tesseract.exe")
    }

    /// FFmpeg build'inde JPEG XL kodlayıcı+kod çözücü (libjxl) var mı?
    /// Yoksa JXL seçenekleri kullanıcıya hiç gösterilmez.
    pub fn ffmpeg_supports_jxl() -> bool {
        static CACHE: OnceLock<bool> = OnceLock::new();
        *CACHE.get_or_init(|| {
            let Some(ffmpeg) = Self::resolve_ffmpeg(None) else {
                return false;
            };
            let mut has_encoder = false;
            let mut has_decoder = false;

            for (flag, target) in [("-encoders", &mut has_encoder), ("-decoders", &mut has_decoder)] {
                let mut cmd = std::process::Command::new(&ffmpeg);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                if let Ok(out) = cmd.arg("-hide_banner").arg(flag).output() {
                    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
                    if text.contains("jxl") || text.contains("jpegxl") {
                        *target = true;
                    }
                }
            }

            has_encoder && has_decoder
        })
    }

    /// JPEG XL ikililerini (cjxl.exe / djxl.exe) paket içinden veya PATH'ten bulur.
    fn resolve_jxl_tool(binary: &str) -> Option<String> {
        let mut candidates = vec![
            PathBuf::from("tools").join(binary),
            PathBuf::from("../tools").join(binary),
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("tools")
                .join(binary),
        ];
        if let Some(la) = dirs::data_local_dir() {
            candidates.push(la.join("LDConverter").join("tools").join(binary));
        }
        if let Ok(exe) = env::current_exe() {
            if let Some(parent) = exe.parent() {
                candidates.push(parent.join("tools").join(binary));
                candidates.push(parent.join("resources").join("tools").join(binary));
            }
        }

        candidates
            .into_iter()
            .find(|candidate| candidate.is_file())
            .map(|candidate| {
                candidate
                    .canonicalize()
                    .unwrap_or(candidate)
                    .to_string_lossy()
                    .to_string()
            })
            .or_else(|| Self::find_in_path(binary))
    }

    pub fn resolve_jxl_encoder() -> Option<String> {
        Self::resolve_jxl_tool("cjxl.exe")
    }

    pub fn resolve_jxl_decoder() -> Option<String> {
        Self::resolve_jxl_tool("djxl.exe")
    }

    /// JXL dönüşümü mümkün mü: gömülü cjxl/djxl ya da libjxl'li bir FFmpeg.
    pub fn jxl_available() -> bool {
        static CACHE: OnceLock<bool> = OnceLock::new();
        *CACHE.get_or_init(|| {
            (Self::resolve_jxl_encoder().is_some() && Self::resolve_jxl_decoder().is_some())
                || Self::ffmpeg_supports_jxl()
        })
    }

    fn clean_resolved_path(candidate: PathBuf) -> String {
        let resolved = candidate.canonicalize().unwrap_or(candidate);
        let s = resolved.to_string_lossy().to_string();
        s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
    }

    /// Sistemdeki Python 3 yürütücüsünü (önce `.venv`, sonra `%LOCALAPPDATA%\Programs\Python`, ardından PATH) bulur.
    pub fn resolve_python() -> Option<String> {
        let mut candidates = Vec::new();
        if let Ok(cur_dir) = env::current_dir() {
            candidates.push(cur_dir.join(".venv").join("Scripts").join("python.exe"));
            candidates.push(cur_dir.join("..").join(".venv").join("Scripts").join("python.exe"));
        }
        if let Some(la) = dirs::data_local_dir() {
            let py_root = la.join("Programs").join("Python");
            if let Ok(entries) = std::fs::read_dir(&py_root) {
                let mut py_dirs: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect();
                py_dirs.sort();
                py_dirs.reverse();
                for dir in py_dirs {
                    candidates.push(dir.join("python.exe"));
                }
            }
        }
        if let Some(found) = candidates.into_iter().find(|c| c.is_file()) {
            return Some(Self::clean_resolved_path(found));
        }
        Self::find_in_path("python.exe")
    }

    /// Gömülü `cli_math_engine.py` Python betiğinin yolunu çözer.
    pub fn resolve_math_script() -> Option<String> {
        let mut candidates = Vec::new();
        if let Ok(exe) = env::current_exe() {
            if let Some(parent) = exe.parent() {
                candidates.push(parent.join("tools").join("cli_math_engine.py"));
                candidates.push(parent.join("resources").join("tools").join("cli_math_engine.py"));
            }
        }
        candidates.push(PathBuf::from("tools").join("cli_math_engine.py"));
        candidates.push(PathBuf::from("dist").join("tools").join("cli_math_engine.py"));
        candidates.push(PathBuf::from("../tools").join("cli_math_engine.py"));
        candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("tools")
                .join("cli_math_engine.py"),
        );
        if let Some(la) = dirs::data_local_dir() {
            candidates.push(la.join("LD Converter").join("tools").join("cli_math_engine.py"));
            candidates.push(la.join("LDConverter").join("tools").join("cli_math_engine.py"));
        }

        candidates
            .into_iter()
            .find(|c| c.is_file())
            .map(Self::clean_resolved_path)
    }

    /// Paketlenmiş PyMuPDF + pdf2docx + OMML motorunu (`ld_pdf_math_engine.exe` veya `cli_math_engine.py`) bulur.
    pub fn resolve_math_engine() -> Option<String> {
        let mut candidates = Vec::new();
        if let Ok(exe) = env::current_exe() {
            if let Some(parent) = exe.parent() {
                candidates.push(parent.join("tools").join("ld_pdf_math_engine.exe"));
                candidates.push(parent.join("ld_pdf_math_engine.exe"));
                candidates.push(parent.join("resources").join("tools").join("ld_pdf_math_engine.exe"));
            }
        }
        candidates.push(PathBuf::from("tools").join("ld_pdf_math_engine.exe"));
        candidates.push(PathBuf::from("dist").join("ld_pdf_math_engine.exe"));
        candidates.push(PathBuf::from("../tools").join("ld_pdf_math_engine.exe"));
        candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("tools")
                .join("ld_pdf_math_engine.exe"),
        );
        if let Some(la) = dirs::data_local_dir() {
            candidates.push(la.join("LD Converter").join("tools").join("ld_pdf_math_engine.exe"));
            candidates.push(la.join("LDConverter").join("tools").join("ld_pdf_math_engine.exe"));
        }

        candidates
            .into_iter()
            .find(|c| c.is_file())
            .map(Self::clean_resolved_path)
            .or_else(Self::resolve_math_script)
    }

    pub(crate) fn find_in_path(binary: &str) -> Option<String> {
        if let Ok(path_var) = env::var("PATH") {
            for dir in env::split_paths(&path_var) {
                let candidate = dir.join(binary);
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().to_string());
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod pandoc_candidates_tests {
    use super::EngineResolver;
    use std::path::{Path, PathBuf};

    /// Uygulama içi güncelleyicinin kurduğu pandoc yolu aday listesinde ve PATH'ten önce olmalı.
    #[test]
    fn updater_and_bundled_pandoc_paths_are_candidates() {
        let local_app = Path::new(r"C:\Users\tester\AppData\Local");
        let exe_dir = Path::new(r"C:\Users\tester\AppData\Local\LD Converter");
        let candidates = EngineResolver::pandoc_candidates(Some(local_app), Some(exe_dir));
        let list: Vec<String> = candidates.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();

        let updater = local_app.join("LDConverter").join("tools").join("pandoc.exe");
        let bundled = exe_dir.join("tools").join("pandoc.exe");
        let resources = exe_dir.join("resources").join("tools").join("pandoc.exe");

        assert!(list.contains(&updater.to_string_lossy().to_lowercase()), "{list:?}");
        assert!(list.contains(&bundled.to_string_lossy().to_lowercase()), "{list:?}");
        assert!(list.contains(&resources.to_string_lossy().to_lowercase()), "{list:?}");
        assert_eq!(list.first(), Some(&updater.to_string_lossy().to_lowercase()), "updater yolu ilk aday olmali");
    }

    /// Tarama yolları verilmezse bile çökmeden makul bir liste üretilmeli.
    #[test]
    fn candidates_work_without_hints() {
        let candidates = EngineResolver::pandoc_candidates(None, None);
        assert!(candidates.iter().any(|p| p == &PathBuf::from("tools").join("pandoc.exe")));
    }
}
