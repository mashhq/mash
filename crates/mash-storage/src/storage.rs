//! Canonical history response types shared by the service, search and clients.
use serde::{Deserialize, Serialize};

pub mod coverage;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Counts {
    pub chats: u64,
    pub messages: u64,
    pub searchable_messages: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searchable_user_messages: Option<u64>,
    pub embeddings: u64,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SearchHit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lookup: Option<crate::search_results::lookup::Lookup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lexical_match: Option<crate::views::matching::Evidence>,
    pub id: String,
    pub chat_id: String,
    pub provider: crate::provider::Provider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub role: crate::role::Role,
    /// Message position in its chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<i64>,
    pub content: String,
    #[serde(default)]
    pub created_at: Option<i64>,
    #[serde(default)]
    pub metadata: crate::search_results::ChatMetadata,
    /// The chapter the message falls in, when the service still held its
    /// chat's chapters from a recent read; search never finds them itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter: Option<crate::search_results::MatchChapter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<crate::search_results::MessageReference>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lexical_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_score: Option<f32>,
    pub fusion_score: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rerank_score: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
}

impl SearchHit {
    /// Masks credentials in what the hit says about its chat.
    pub fn redact_facts(&mut self, policy: crate::redaction::Policy) {
        self.metadata.redact(policy);
        if let Some(chapter) = &mut self.chapter {
            chapter.redact(policy);
        }
    }
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct Message {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<mash_model::provenance::MessageSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::attachments::Metadata>,
    pub id: String,
    pub ordinal: i64,
    pub role: crate::role::Role,
    pub content: String,
    /// The dialogue in `content`, when the entry holds more than that. Absent:
    /// all of `content` is dialogue. Empty: none of it is; the entry is context
    /// such as injected instructions, thinking or tool traffic. Otherwise what
    /// the person typed, with the context an agent wrapped around it removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue: Option<String>,
    pub created_at: Option<i64>,
    /// A native entry's structured tool calls and results.
    #[serde(default, skip_serializing_if = "crate::tools::Activity::is_empty")]
    pub tools: crate::tools::Activity,
}

impl Message {
    /// `dialogue` for an entry read in full. An assistant entry that mixes a
    /// reply with thinking or tool blocks states nothing: its parts are told
    /// apart by `tools` and would only repeat the reply here.
    pub fn dialogue_of(
        role: &crate::role::Role,
        content: &str,
        projection: &str,
    ) -> Option<String> {
        (projection != content && (projection.is_empty() || *role == crate::role::Role::User))
            .then(|| projection.to_owned())
    }

    /// Apply output masking to every text an entry shows.
    pub fn mask_text(&mut self, mask: impl Fn(&str) -> String) {
        if let Some(source) = &mut self.source {
            source.map_strings(&mask);
        }
        self.content = mask(&self.content);
        if let Some(dialogue) = &mut self.dialogue {
            *dialogue = mask(dialogue);
        }
    }
}

/// Where a view's messages sit in their chat, so a short window is not
/// mistaken for the whole conversation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ChatWindow {
    /// The chat the viewed message belongs to.
    pub chat_id: String,
    /// Every message the chat retains, including other branches.
    pub message_count: u64,
    /// Messages earlier than the first returned message.
    pub omitted_before: u64,
    /// Messages later than the last returned message.
    pub omitted_after: u64,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MessageContent {
    #[default]
    Canonical,
    SearchProjection,
}

impl MessageContent {
    // serde's skip_serializing_if callback takes a reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn is_canonical(&self) -> bool {
        matches!(self, Self::Canonical)
    }
}

#[cfg(test)]
mod message_tests {
    use super::Message;
    use crate::role::Role;

    #[test]
    fn dialogue_is_stated_only_where_content_holds_more() {
        // All of it is dialogue: nothing to state.
        assert_eq!(Message::dialogue_of(&Role::User, "hello", "hello"), None);
        // Context only, for any role.
        for role in [Role::User, Role::Assistant, Role::System] {
            assert_eq!(
                Message::dialogue_of(&role, "<system-reminder>x</system-reminder>", ""),
                Some(String::new())
            );
        }
        // What the person typed inside what the agent wrapped around it.
        assert_eq!(
            Message::dialogue_of(
                &Role::User,
                "<system-reminder>x</system-reminder>fix it",
                "fix it"
            ),
            Some("fix it".into())
        );
        // A reply stored with its tool blocks: `tools` tells them apart.
        assert_eq!(
            Message::dialogue_of(&Role::Assistant, "Done.\nTool shell: ls", "Done."),
            None
        );
    }

    #[test]
    fn masking_covers_the_dialogue_as_well_as_the_content() {
        let mut message = Message {
            source: None,
            attachments: Vec::new(),
            id: "m".into(),
            ordinal: 0,
            role: Role::User,
            content: "<system-reminder>x</system-reminder>token abc".into(),
            dialogue: Some("token abc".into()),
            created_at: None,
            tools: crate::tools::Activity::default(),
        };
        message.mask_text(|text| text.replace("abc", "[masked]"));
        assert!(message.content.ends_with("token [masked]"));
        assert_eq!(message.dialogue.as_deref(), Some("token [masked]"));
    }
}
