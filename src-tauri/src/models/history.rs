use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    pub format_summary: String,
    pub input_files: Vec<String>,
    pub output_files: Vec<String>,
    pub original_size_bytes: u64,
    pub output_size_bytes: u64,
    pub timestamp: DateTime<Utc>,
    pub success: bool,
    pub error_message: Option<String>,
}
