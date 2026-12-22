use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolChoice {
    pub id: String,
    pub display_name: String,
    pub category: String,
    pub icon_name: String,
    pub description: String,
}

impl ToolChoice {
    pub fn new(
        id: impl Into<String>,
        display_name: impl Into<String>,
        category: impl Into<String>,
        icon_name: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            display_name: display_name.into(),
            category: category.into(),
            icon_name: icon_name.into(),
            description: description.into(),
        }
    }
}
