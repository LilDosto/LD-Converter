use tauri::{AppHandle, Emitter};

use crate::models::ProgressEvent;

/// İlerleme olaylarını yayınlar. Testlerde `None` ile sessiz çalışır.
#[derive(Clone)]
pub struct ProgressEmitter(pub Option<AppHandle>);

impl ProgressEmitter {
    pub fn emit(&self, event: ProgressEvent) {
        if let Some(handle) = &self.0 {
            let _ = handle.emit("conversion-progress", event);
        }
    }

    pub fn silent() -> Self {
        Self(None)
    }
}
