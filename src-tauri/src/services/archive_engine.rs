use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::error::{AppError, AppResult};
use crate::services::engine_resolver::EngineResolver;

pub struct ArchiveEngine;

/// Zip bomb koruması: toplam açılmış boyut ve sıkıştırma oranı sınırı.
/// ZIP ve 7Z çıkarma yollarının ikisi de bu sınırları kullanır.
pub const MAX_TOTAL_BYTES: u64 = 10 * 1024 * 1024 * 1024; // 10 GiB
pub const MAX_RATIO: u64 = 200;
pub const RATIO_MIN_COMPRESSED: u64 = 1024;

impl ArchiveEngine {
    /// ZIP64 gerekli mi? Boyut bilinmiyorsa güvenli taraf (etkin) seçilir.
    pub fn zip_needs_large_file(size: Option<u64>) -> bool {
        const ZIP64_LIMIT: u64 = u32::MAX as u64;
        size.map(|s| s > ZIP64_LIMIT).unwrap_or(true)
    }

    /// Tek girdinin sıkıştırma oranı sınırı aşıyor mu?
    pub fn zip_bomb_ratio_exceeded(entry_size: u64, compressed_size: u64) -> bool {
        compressed_size >= RATIO_MIN_COMPRESSED
            && entry_size / compressed_size.max(1) > MAX_RATIO
    }

    /// Girdi eklenirse toplam boyut/oran sınırı aşılır mı?
    pub fn archive_limit_exceeded(
        total_before: u64,
        entry_size: u64,
        compressed_size: u64,
    ) -> bool {
        total_before.saturating_add(entry_size) > MAX_TOTAL_BYTES
            || Self::zip_bomb_ratio_exceeded(entry_size, compressed_size)
    }

    /// Çıkarılmış toplam boyut arşiv boyutuna göre sınırı aşıyor mu?
    pub fn extracted_size_limit_exceeded(total: u64, archive_size: u64) -> bool {
        total > MAX_TOTAL_BYTES
            || (archive_size >= RATIO_MIN_COMPRESSED && total / archive_size.max(1) > MAX_RATIO)
    }

    pub fn create_zip(
        input_paths: &[String],
        output_zip: &Path,
    ) -> AppResult<PathBuf> {
        let file = File::create(output_zip)?;
        let mut zip = ZipWriter::new(BufWriter::new(file));
        let base_options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o755);

        Self::visit_archive_inputs(input_paths, output_zip, |entry_path, archive_name, is_dir| {
            if is_dir {
                zip.add_directory(format!("{}/", archive_name), base_options)
                    .map_err(|e| AppError::Archive(format!("Klasör eklenemedi: {}", e)))?;
            } else {
                // 4 GiB üstü girdilerde ZIP64 zorunlu; boyut bilinmiyorsa etkinleştir.
                let size = fs::metadata(entry_path).ok().map(|m| m.len());
                let options =
                    base_options.large_file(Self::zip_needs_large_file(size));
                zip.start_file(archive_name, options)
                    .map_err(|e| AppError::Archive(format!("ZIP girdisi açılamadı: {}", e)))?;
                let mut f = File::open(entry_path)?;
                std::io::copy(&mut f, &mut zip)?;
            }
            Ok(())
        })?;

        zip.finish()
            .map_err(|e| AppError::Archive(format!("ZIP tamamlanamadı: {}", e)))?;

        Ok(output_zip.to_path_buf())
    }

    pub fn create_7z(input_paths: &[String], output_7z: &Path) -> AppResult<PathBuf> {
        match Self::create_7z_pure_rust(input_paths, output_7z) {
            Ok(path) => Ok(path),
            Err(err) => {
                if EngineResolver::resolve_7zip(None).is_some() {
                    Self::create_7z_via_7zip(input_paths, output_7z)
                } else {
                    Err(err)
                }
            }
        }
    }

    fn create_7z_pure_rust(input_paths: &[String], output_7z: &Path) -> AppResult<PathBuf> {
        if let Some(parent) = output_7z.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut writer = ArchiveWriter::create(output_7z)
            .map_err(|e| AppError::Archive(format!("7Z yazıcısı başlatılamadı: {}", e)))?;

        Self::visit_archive_inputs(input_paths, output_7z, |entry_path, archive_name, is_dir| {
            let entry = ArchiveEntry::from_path(entry_path, archive_name);
            if is_dir {
                writer
                    .push_archive_entry::<File>(entry, None)
                    .map_err(|e| AppError::Archive(format!("7Z klasör girdisi eklenemedi: {}", e)))?;
            } else {
                let file = File::open(entry_path)?;
                writer
                    .push_archive_entry(entry, Some(file))
                    .map_err(|e| AppError::Archive(format!("7Z dosya girdisi eklenemedi: {}", e)))?;
            }
            Ok(())
        })?;

        writer
            .finish()
            .map_err(|e| AppError::Archive(format!("7Z arşivi tamamlanamadı: {}", e)))?;

        Ok(output_7z.to_path_buf())
    }

    fn create_7z_via_7zip(input_paths: &[String], output_7z: &Path) -> AppResult<PathBuf> {
        let seven_zip = EngineResolver::resolve_7zip(None).ok_or_else(|| {
            AppError::Archive(
                "7Z arşivi oluşturmak için sistemde 7-Zip kurulu olmalıdır.".to_string(),
            )
        })?;

        let mut cmd = Command::new(seven_zip);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.arg("a")
            .arg("-t7z")
            .arg("-mx=9")
            .arg("-y")
            .arg(output_7z);

        for item in input_paths {
            if Path::new(item).exists() && !Self::same_file(Path::new(item), output_7z) {
                cmd.arg(item);
            }
        }

        let status = cmd
            .status()
            .map_err(|e| AppError::Archive(format!("7-Zip çalıştırılamadı: {}", e)))?;

        if status.success() && output_7z.exists() {
            Ok(output_7z.to_path_buf())
        } else {
            Err(AppError::Archive("7Z arşivi oluşturulamadı.".to_string()))
        }
    }

    fn visit_archive_inputs<F>(
        input_paths: &[String],
        output_archive: &Path,
        mut on_entry: F,
    ) -> AppResult<()>
    where
        F: FnMut(&Path, String, bool) -> AppResult<()>,
    {
        for item in input_paths {
            let path = Path::new(item);
            if !path.exists() {
                continue;
            }
            if path.is_file() {
                if Self::same_file(path, output_archive) {
                    continue;
                }
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_string();
                on_entry(path, name, false)?;
            } else if path.is_dir() {
                let prefix = path.parent().unwrap_or(path);
                for entry in WalkDir::new(path).into_iter().flatten() {
                    let entry_path = entry.path();
                    if Self::same_file(entry_path, output_archive) {
                        continue;
                    }
                    let rel_path = entry_path
                        .strip_prefix(prefix)
                        .unwrap_or(entry_path)
                        .to_string_lossy()
                        .replace('\\', "/");

                    if entry_path.is_file() {
                        on_entry(entry_path, rel_path, false)?;
                    } else if entry_path.is_dir() && !rel_path.is_empty() {
                        on_entry(entry_path, rel_path, true)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn create_tar_gz(input_paths: &[String], output_path: &Path) -> AppResult<PathBuf> {
        if let Ok(path) = Self::create_tar_gz_pure_rust(input_paths, output_path) {
            return Ok(path);
        }

        let temp_tar = std::env::temp_dir().join(format!("ld_tar_{}.tar", uuid::Uuid::new_v4()));

        // 1) TAR oluştur (7-Zip varsa), 2) GZIP'e sıkıştır
        if let Some(seven_zip) = EngineResolver::resolve_7zip(None) {
            let mut cmd = Command::new(&seven_zip);
            #[cfg(windows)]
            cmd.creation_flags(0x08000000);
            cmd.arg("a").arg("-ttar").arg("-y").arg(&temp_tar);
            for item in input_paths {
                if Path::new(item).exists() {
                    cmd.arg(item);
                }
            }
            let status = cmd
                .status()
                .map_err(|e| AppError::Archive(format!("7-Zip çalıştırılamadı: {}", e)))?;
            if !status.success() || !temp_tar.exists() {
                let _ = fs::remove_file(&temp_tar);
                return Err(AppError::Archive("TAR paketi oluşturulamadı.".to_string()));
            }

            let mut gz = Command::new(&seven_zip);
            #[cfg(windows)]
            gz.creation_flags(0x08000000);
            let status = gz
                .arg("a")
                .arg("-tgzip")
                .arg("-y")
                .arg(output_path)
                .arg(&temp_tar)
                .status()
                .map_err(|e| AppError::Archive(format!("7-Zip çalıştırılamadı: {}", e)))?;
            let _ = fs::remove_file(&temp_tar);

            if status.success() && output_path.exists() {
                return Ok(output_path.to_path_buf());
            }
            return Err(AppError::Archive("TAR.GZ arşivi oluşturulamadı.".to_string()));
        }

        // 7-Zip yoksa Windows'un yerleşik bsdtar aracını kullan
        let mut cmd = Command::new("tar");
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.arg("-czf").arg(output_path);
        for item in input_paths {
            let p = Path::new(item);
            if p.exists() {
                cmd.arg("-C")
                    .arg(p.parent().unwrap_or_else(|| Path::new(".")))
                    .arg(p.file_name().unwrap_or_default());
            }
        }
        let status = cmd
            .status()
            .map_err(|e| AppError::Archive(format!("tar çalıştırılamadı: {}", e)))?;
        if status.success() && output_path.exists() {
            Ok(output_path.to_path_buf())
        } else {
            Err(AppError::Archive(
                "TAR.GZ oluşturmak için 7-Zip veya tar gereklidir.".to_string(),
            ))
        }
    }

    fn create_tar_gz_pure_rust(input_paths: &[String], output_path: &Path) -> AppResult<PathBuf> {
        let out_file = File::create(output_path)?;
        let gz = flate2::write::GzEncoder::new(
            BufWriter::new(out_file),
            flate2::Compression::default(),
        );
        let mut tar_writer = BufWriter::new(gz);

        Self::visit_archive_inputs(input_paths, output_path, |entry_path, archive_name, is_dir| {
            let clean_name = archive_name.replace('\\', "/");
            let entry_name = if is_dir && !clean_name.ends_with('/') {
                format!("{}/", clean_name)
            } else {
                clean_name
            };
            let size = if is_dir {
                0u64
            } else {
                fs::metadata(entry_path).map(|m| m.len()).unwrap_or(0)
            };
            let mtime = fs::metadata(entry_path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);

            write_ustar_header(&mut tar_writer, &entry_name, size, mtime, is_dir)?;
            if !is_dir && size > 0 {
                let mut reader = BufReader::new(File::open(entry_path)?);
                let copied = std::io::copy(&mut reader, &mut tar_writer)?;
                let rem = (512 - (copied % 512)) % 512;
                if rem > 0 {
                    let pad = [0u8; 512];
                    tar_writer.write_all(&pad[..rem as usize])?;
                }
            }
            Ok(())
        })?;

        // İki 512 baytlık sıfır blok TAR sonu işaretçisidir.
        tar_writer.write_all(&[0u8; 1024])?;
        let gz = tar_writer
            .into_inner()
            .map_err(|e| AppError::Archive(format!("TAR tamponu boşaltılamadı: {}", e)))?;
        gz.finish()?;

        if output_path.exists() {
            Ok(output_path.to_path_buf())
        } else {
            Err(AppError::Archive("TAR.GZ oluşturulamadı.".to_string()))
        }
    }

    /// Seçili dosya/klasörleri yeni bir alt klasöre kopyalar.
    pub fn copy_to_folder(input_paths: &[String], destination_dir: &Path) -> AppResult<PathBuf> {
        fs::create_dir_all(destination_dir)?;
        let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let mut target = destination_dir.join(format!("LD_Klasor_{}", stamp));
        let mut counter = 1;
        while target.exists() {
            target = destination_dir.join(format!("LD_Klasor_{} ({})", stamp, counter));
            counter += 1;
        }
        fs::create_dir_all(&target)?;

        for item in input_paths {
            let src = Path::new(item);
            if !src.exists() {
                continue;
            }
            let name = src
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("dosya");
            let dest = target.join(name);
            if src.is_dir() {
                Self::copy_dir_recursive(src, &dest)?;
            } else {
                fs::copy(src, &dest)?;
            }
        }

        Ok(target)
    }

    fn copy_dir_recursive(src: &Path, dest: &Path) -> AppResult<()> {
        fs::create_dir_all(dest)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let path = entry.path();
            let child = dest.join(entry.file_name());
            if path.is_dir() {
                Self::copy_dir_recursive(&path, &child)?;
            } else {
                fs::copy(&path, &child)?;
            }
        }
        Ok(())
    }

    fn same_file(a: &Path, b: &Path) -> bool {
        match (a.canonicalize(), b.canonicalize()) {
            (Ok(ca), Ok(cb)) => ca == cb,
            _ => false,
        }
    }

    pub fn extract_archive(
        archive_path: &str,
        destination_dir: &Path,
        password: Option<&str>,
    ) -> AppResult<PathBuf> {
        let path = Path::new(archive_path);
        if !path.exists() {
            return Err(AppError::NotFound(archive_path.to_string()));
        }

        fs::create_dir_all(destination_dir)?;
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();

        let has_password = password.map(|p| !p.is_empty()).unwrap_or(false);

        if ext == "zip" {
            // Şifreli ZIP'ler saf Rust çözücüyle açılamaz; 7-Zip'e devret
            if has_password && EngineResolver::resolve_7zip(None).is_some() {
                return Self::extract_via_7zip(path, destination_dir, password);
            }
            match Self::extract_zip_pure_rust(path, destination_dir) {
                Ok(result) => Ok(result),
                Err(err) => {
                    if EngineResolver::resolve_7zip(None).is_some() {
                        Self::extract_via_7zip(path, destination_dir, password)
                    } else {
                        Err(err)
                    }
                }
            }
        } else if ext == "7z" {
            if has_password {
                return Self::extract_via_7zip(path, destination_dir, password);
            }
            match Self::extract_7z_pure_rust(path, destination_dir) {
                Ok(result) => Ok(result),
                Err(err) => {
                    if EngineResolver::resolve_7zip(None).is_some() {
                        Self::extract_via_7zip(path, destination_dir, password)
                    } else {
                        Err(err)
                    }
                }
            }
        } else {
            Self::extract_via_7zip(path, destination_dir, password)
        }
    }

    fn safe_extract_target(
        destination_dir: &Path,
        canonical_dest: &Path,
        entry_name: &str,
    ) -> AppResult<Option<PathBuf>> {
        let normalized = entry_name.replace('\\', "/");
        let mut clean_rel = PathBuf::new();
        for comp in Path::new(&normalized).components() {
            match comp {
                Component::Normal(part) => clean_rel.push(part),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(AppError::Archive(
                        "Güvenlik Uyarısı: Zip-Slip tespit edildi.".to_string(),
                    ));
                }
            }
        }
        if clean_rel.as_os_str().is_empty() {
            return Ok(None);
        }

        let outpath = destination_dir.join(clean_rel);
        if let Some(parent) = outpath.parent() {
            fs::create_dir_all(parent)?;
            let canonical_parent = parent.canonicalize()?;
            if !canonical_parent.starts_with(canonical_dest) {
                return Err(AppError::Archive(
                    "Güvenlik Uyarısı: Zip-Slip tespit edildi.".to_string(),
                ));
            }
        }

        Ok(Some(outpath))
    }

    fn extract_7z_pure_rust(
        archive_path: &Path,
        destination_dir: &Path,
    ) -> AppResult<PathBuf> {
        Self::ensure_7z_entry_limits(archive_path)?;
        let canonical_dest = destination_dir.canonicalize()?;
        let mut recorded_err: Option<AppError> = None;

        let res = sevenz_rust2::decompress_file_with_extract_fn(
            archive_path,
            destination_dir,
            |entry, reader, _dest| {
                if entry.is_anti_item {
                    return Ok(true);
                }
                let outpath = match Self::safe_extract_target(
                    destination_dir,
                    &canonical_dest,
                    entry.name(),
                ) {
                    Ok(Some(p)) => p,
                    Ok(None) => return Ok(true),
                    Err(e) => {
                        let msg = e.to_string();
                        recorded_err = Some(e);
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            msg,
                        )
                        .into());
                    }
                };

                if entry.is_directory() {
                    fs::create_dir_all(&outpath)?;
                } else {
                    if let Some(parent) = outpath.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let mut outfile = File::create(&outpath)?;
                    std::io::copy(reader, &mut outfile)?;
                }
                Ok(true)
            },
        );

        if let Some(err) = recorded_err {
            return Err(err);
        }
        res.map_err(|e| AppError::Archive(format!("7Z arşivi okunamadı: {}", e)))?;
        Ok(destination_dir.to_path_buf())
    }

    /// 7Z girdileri çıkarmadan önce toplam boyut/oran sınırına karşı taranır.
    fn ensure_7z_entry_limits(archive_path: &Path) -> AppResult<()> {
        let archive = sevenz_rust2::Archive::open(archive_path)
            .map_err(|e| AppError::Archive(format!("7Z arşivi okunamadı: {}", e)))?;
        let mut total: u64 = 0;
        for entry in &archive.files {
            if entry.is_directory {
                continue;
            }
            if Self::archive_limit_exceeded(total, entry.size, entry.compressed_size) {
                return Err(AppError::Archive(
                    "Guvenlik Uyarisi: Arsiv olagan disi buyuk (zip bomb).".to_string(),
                ));
            }
            total = total.saturating_add(entry.size);
        }
        Ok(())
    }

    fn dir_total_size(root: &Path) -> u64 {
        WalkDir::new(root)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .filter_map(|e| e.metadata().ok())
            .fold(0u64, |acc, m| acc.saturating_add(m.len()))
    }

    /// Yalnız 7z.exe'nin bu çalıştırmada eklediği girdileri siler (önceden var
    /// olan dosyalara dokunmaz).
    fn remove_new_entries(root: &Path, before: &HashSet<PathBuf>) {
        for entry in WalkDir::new(root).contents_first(true).into_iter().flatten() {
            let path = entry.path();
            if before.contains(path) {
                continue;
            }
            if entry.file_type().is_dir() {
                let _ = fs::remove_dir(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
    }

    fn collect_paths(root: &Path) -> HashSet<PathBuf> {
        WalkDir::new(root)
            .into_iter()
            .flatten()
            .map(|e| e.into_path())
            .collect()
    }

    fn extract_zip_pure_rust(
        archive_path: &Path,
        destination_dir: &Path,
    ) -> AppResult<PathBuf> {
        let file = File::open(archive_path)?;
        let mut archive = ZipArchive::new(BufReader::new(file))
            .map_err(|e| AppError::Archive(format!("ZIP arşivi okunamadı: {}", e)))?;

        let canonical_dest = destination_dir.canonicalize()?;

        // Zip bomb korumasi: toplam acilmis boyut ve sikistirma orani sinirlanir.
        let mut total_uncompressed: u64 = 0;

        for i in 0..archive.len() {
            let mut file = archive
                .by_index(i)
                .map_err(|e| AppError::Archive(format!("Arşiv dosyası açılamadı: {}", e)))?;

            let enclosed = match file.enclosed_name() {
                Some(p) => p.to_owned(),
                None => continue,
            };

            let outpath = destination_dir.join(enclosed);

            // Zip Slip Security Protection
            if let Some(parent) = outpath.parent() {
                fs::create_dir_all(parent)?;
                let canonical_parent = parent.canonicalize()?;
                if !canonical_parent.starts_with(&canonical_dest) {
                    return Err(AppError::Archive(
                        "Güvenlik Uyarısı: Zip-Slip tespit edildi.".to_string(),
                    ));
                }
            }

            let entry_size = file.size();
            let compressed_size = file.compressed_size();
            if Self::archive_limit_exceeded(total_uncompressed, entry_size, compressed_size) {
                return Err(AppError::Archive(
                    "Guvenlik Uyarisi: Arsiv olagan disi buyuk (zip bomb).".to_string(),
                ));
            }
            total_uncompressed = total_uncompressed.saturating_add(entry_size);

            if file.is_dir() {
                fs::create_dir_all(&outpath)?;
            } else {
                let mut outfile = File::create(&outpath)?;
                std::io::copy(&mut file, &mut outfile)?;
            }
        }

        Ok(destination_dir.to_path_buf())
    }

    fn extract_via_7zip(
        archive_path: &Path,
        destination_dir: &Path,
        password: Option<&str>,
    ) -> AppResult<PathBuf> {
        let seven_zip = EngineResolver::resolve_7zip(None).ok_or_else(|| {
            AppError::Archive(
                "Bu arşivi (7Z/RAR) çıkarmak için sistemde 7-Zip kurulu olmalıdır.".to_string(),
            )
        })?;

        // 7z.exe toplam boyutu önceden bildirmez: çıkarma sonrası sınır kontrolü
        // için önceden var olan girdiler kaydedilir.
        let pre_existing = Self::collect_paths(destination_dir);

        let mut cmd = Command::new(seven_zip);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.arg("x")
            .arg(archive_path)
            .arg(format!("-o{}", destination_dir.display()))
            .arg("-y");

        if let Some(pwd) = password {
            if !pwd.is_empty() {
                cmd.arg(format!("-p{}", pwd));
            }
        }

        let status = cmd
            .status()
            .map_err(|e| AppError::Archive(format!("7-Zip çalıştırılamadı: {}", e)))?;

        if !status.success() {
            return Err(AppError::Archive(
                "7-Zip arşiv çıkarma işlemi başarısız oldu (Hatalı şifre veya bozuk arşiv)."
                    .to_string(),
            ));
        }

        // Zip bomb korumasi: çıkarılan toplam boyut ve arşive göre oran.
        let total = Self::dir_total_size(destination_dir);
        let archive_size = fs::metadata(archive_path).map(|m| m.len()).unwrap_or(0);
        if Self::extracted_size_limit_exceeded(total, archive_size) {
            Self::remove_new_entries(destination_dir, &pre_existing);
            return Err(AppError::Archive(
                "Guvenlik Uyarisi: Arsiv olagan disi buyuk (zip bomb).".to_string(),
            ));
        }

        Ok(destination_dir.to_path_buf())
    }
}

fn write_ustar_header<W: Write>(
    writer: &mut W,
    name: &str,
    size: u64,
    mtime: u64,
    is_dir: bool,
) -> AppResult<()> {
    let mut header = [0u8; 512];
    let bytes = name.as_bytes();
    let (prefix_bytes, name_bytes) = if bytes.len() <= 100 {
        (&[][..], bytes)
    } else if let Some(split) = bytes.iter().rposition(|&b| b == b'/') {
        let (p, n) = (&bytes[..split], &bytes[split + 1..]);
        if p.len() <= 155 && n.len() <= 100 {
            (p, n)
        } else {
            (&[][..], &bytes[..100.min(bytes.len())])
        }
    } else {
        (&[][..], &bytes[..100.min(bytes.len())])
    };

    header[..name_bytes.len()].copy_from_slice(name_bytes);
    if !prefix_bytes.is_empty() {
        header[345..345 + prefix_bytes.len()].copy_from_slice(prefix_bytes);
    }

    let mode = if is_dir { b"0000755\0" } else { b"0000644\0" };
    header[100..108].copy_from_slice(mode);
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");

    let size_str = format!("{:011o}\0", size);
    header[124..136].copy_from_slice(size_str.as_bytes());
    let mtime_str = format!("{:011o}\0", mtime & 0o77777777777);
    header[136..148].copy_from_slice(mtime_str.as_bytes());

    header[148..156].copy_from_slice(b"        ");
    header[156] = if is_dir { b'5' } else { b'0' };
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");

    let checksum: u32 = header.iter().map(|&b| b as u32).sum();
    let cksum_str = format!("{:06o}\0 ", checksum);
    header[148..156].copy_from_slice(cksum_str.as_bytes());

    writer.write_all(&header)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_rust_7z_roundtrip_and_tar_gz_creation() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("ld_arc_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;

        let src = dir.join("merhaba.txt");
        let payload = b"LD Converter 3.5.0 saf Rust arsiv testi";
        std::fs::write(&src, payload)?;
        let src_str = src.to_string_lossy().to_string();

        let archive_7z = dir.join("paket.7z");
        ArchiveEngine::create_7z_pure_rust(std::slice::from_ref(&src_str), &archive_7z)?;
        assert!(archive_7z.exists());

        let extract_dir = dir.join("extracted");
        ArchiveEngine::extract_archive(&archive_7z.to_string_lossy(), &extract_dir, None)?;
        let extracted_bytes = std::fs::read(extract_dir.join("merhaba.txt"))?;
        assert_eq!(extracted_bytes, payload);

        let archive_tgz = dir.join("paket.tar.gz");
        ArchiveEngine::create_tar_gz_pure_rust(&[src_str], &archive_tgz)?;
        let tgz_bytes = std::fs::read(&archive_tgz)?;
        assert!(tgz_bytes.len() > 10);
        assert_eq!(&tgz_bytes[..2], &[0x1f, 0x8b]);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

#[cfg(test)]
mod zipbomb_tests {
    use super::*;
    use std::io::Write;

    /// 1 MiB sifir yazip cok kucuk sikisan girdi: oran > 200 -> reddedilmeli.
    #[test]
    fn rejects_high_compression_ratio() {
        let dir = std::env::temp_dir().join(format!("ld_zipbomb_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("bomb.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("zeros.bin", opts).unwrap();
            zw.write_all(&vec![0u8; 1024 * 1024]).unwrap();
            zw.finish().unwrap();
        }
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let result = ArchiveEngine::extract_zip_pure_rust(&zip_path, &out);
        assert!(result.is_err(), "zip bomb reddedilmeliydi");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod limit_tests {
    use super::*;

    #[test]
    fn zip_large_file_decision_scales_with_size() {
        assert!(!ArchiveEngine::zip_needs_large_file(Some(1024 * 1024)));
        assert!(!ArchiveEngine::zip_needs_large_file(Some(u32::MAX as u64)));
        assert!(ArchiveEngine::zip_needs_large_file(Some(u32::MAX as u64 + 1)));
        assert!(ArchiveEngine::zip_needs_large_file(None));
    }

    #[test]
    fn archive_limits_block_bombs_not_normal_entries() {
        assert!(!ArchiveEngine::archive_limit_exceeded(0, 4096, 4096));
        assert!(!ArchiveEngine::zip_bomb_ratio_exceeded(100_000, 999));
        assert!(ArchiveEngine::zip_bomb_ratio_exceeded(1_000_000, 1024));
        assert!(ArchiveEngine::archive_limit_exceeded(MAX_TOTAL_BYTES, 1, 4096));
        assert!(ArchiveEngine::archive_limit_exceeded(0, 1_000_000, 1024));
    }

    #[test]
    fn extracted_limits_use_archive_size_ratio() {
        assert!(!ArchiveEngine::extracted_size_limit_exceeded(10_000, 500));
        assert!(ArchiveEngine::extracted_size_limit_exceeded(1_000_000, 1024));
        assert!(ArchiveEngine::extracted_size_limit_exceeded(MAX_TOTAL_BYTES + 1, 0));
    }
}
