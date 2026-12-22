use serde::Serialize;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum AppError {
    #[error("Dosya veya dizin bulunamadı: {0}")]
    NotFound(String),

    #[error("G/Ç (I/O) Hatası: {0}")]
    Io(#[from] std::io::Error),

    #[error("Görsel İşleme Hatası: {0}")]
    Image(#[from] image::ImageError),

    #[error("PDF İşleme Hatası: {0}")]
    Pdf(String),

    #[error("Arşivleme Hatası: {0}")]
    Archive(String),

    #[error("Dönüştürme Motoru Hatası: {0}")]
    Engine(String),

    #[error("İşlem kullanıcı tarafından iptal edildi")]
    Cancelled,

    #[error("Desteklenmeyen veya geçersiz format: {0}")]
    UnsupportedFormat(String),

    #[error("JSON Serileştirme Hatası: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("İşlem Hatası: {0}")]
    Generic(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
