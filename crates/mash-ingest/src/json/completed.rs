//! Codex completed dialogue item shapes.
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "type")]
pub enum CompletedItem {
    UserMessage {
        id: String,
        content: Vec<UserText>,
    },
    AgentMessage {
        id: String,
        content: Vec<AgentText>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
pub enum UserText {
    #[serde(rename = "text")]
    Text { text: String },
    #[serde(rename = "image")]
    Image { image_url: Option<String> },
    #[serde(rename = "local_image")]
    LocalImage { path: std::path::PathBuf },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
pub enum AgentText {
    Text {
        text: String,
    },
    #[serde(other)]
    Other,
}
