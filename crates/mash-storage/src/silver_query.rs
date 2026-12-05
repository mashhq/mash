//! Typed, parameterized requests over canonical history.
/// A typed, declarative query over canonical agent history. Every value is bound as a
/// parameter and every identifier comes from an enum, so callers cannot name a
/// table, column or SQL fragment.
#[derive(Clone, Debug, schemars::JsonSchema, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub target: Target,
    #[serde(default)]
    pub filter: Filter,
    #[serde(default)]
    pub group_by: Option<GroupBy>,
    #[serde(default)]
    pub order: Option<Order>,
    #[serde(default)]
    pub descending: bool,
    #[serde(default = "default_request_limit")]
    pub limit: usize,
}

fn default_request_limit() -> usize {
    200
}

#[derive(Clone, Copy, Debug, schemars::JsonSchema, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Messages,
    Chats,
    Turns,
}

#[derive(Clone, Copy, Debug, schemars::JsonSchema, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupBy {
    Provider,
    Role,
    Chat,
}

#[derive(Clone, Copy, Debug, schemars::JsonSchema, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    CreatedAt,
    UpdatedAt,
    Id,
}

#[derive(Clone, Debug, Default, schemars::JsonSchema, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Filter {
    pub provider: Option<crate::provider::Provider>,
    pub chat: Option<String>,
    pub role: Option<crate::role::Role>,
    /// Inclusive lower bound in Unix milliseconds.
    pub since: Option<i64>,
    /// Exclusive upper bound in Unix milliseconds.
    pub until: Option<i64>,
    /// Case-insensitive substring over the target's text column.
    pub text: Option<String>,
}
