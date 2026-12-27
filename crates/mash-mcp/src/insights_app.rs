//! A bounded, read-only view over the same masked results as other Insights callers.
use crate::{
    AppError, Mash, OFFERED, Offered, Operation,
    core::{self, insights},
};
use rmcp::model::{
    CallToolResult, ErrorData, MetaObject, ReadResourceResponse, ReadResourceResult, Resource,
    ResourceContents, Tool,
};
use rmcp::{RoleServer, handler::server::wrapper::Parameters, schemars, service::RequestContext};
use serde::Deserialize;
use serde_json::{Value, json};

const TOOL: &str = "insights_activity_chart";
const URI: &str = "ui://mash/insights-activity.html";
const MIME: &str = "text/html;profile=mcp-app";
// The MCP App page was built by the dashboard frontend, which the product
// no longer ships; the tool below answers without it, and the resource is
// simply not offered (the same state as a build made without the page).
const HTML: &str = "";
const DAY_MS: i64 = 86_400_000;

pub(super) fn available() -> bool {
    !HTML.is_empty()
}

pub(super) fn supported(context: &RequestContext<RoleServer>) -> bool {
    available()
        && OFFERED.get().copied().unwrap_or_default() == Offered::All
        && context.peer.peer_info().is_some_and(|peer| {
            peer.capabilities
                .extensions
                .as_ref()
                .and_then(|extensions| extensions.get("io.modelcontextprotocol/ui"))
                .and_then(|extension| extension.get("mimeTypes"))
                .and_then(Value::as_array)
                .is_some_and(|types| types.iter().any(|mime| mime.as_str() == Some(MIME)))
        })
}

pub(super) fn link(tools: &mut [Tool]) {
    if let Some(tool) = tools.iter_mut().find(|tool| tool.name == TOOL) {
        tool.meta
            .get_or_insert_with(MetaObject::new)
            .0
            .insert("ui".to_owned(), json!({"resourceUri": URI}));
    }
}

fn resource_meta() -> MetaObject {
    MetaObject(serde_json::Map::from_iter([(
        "ui".to_owned(),
        json!({"csp": {"connectDomains": [], "resourceDomains": [], "frameDomains": [], "baseUriDomains": []}}),
    )]))
}

pub(super) fn resource() -> Resource {
    Resource::new(URI, "Mash Insights activity")
        .with_mime_type(MIME)
        .with_size(HTML.len() as u64)
        .with_meta(resource_meta())
}

pub(super) fn read(uri: &str) -> Result<ReadResourceResponse, ErrorData> {
    if uri != URI || !available() {
        return Err(ErrorData::resource_not_found("Resource not found", None));
    }
    let contents = ResourceContents::text(HTML, URI)
        .with_mime_type(MIME)
        .with_meta(resource_meta());
    Ok(ReadResourceResult::new(vec![contents]).into())
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Activity {
    /// Inclusive UTC epoch milliseconds, at or after 1970.
    start: i64,
    /// Exclusive UTC epoch milliseconds, at most 30 days after start.
    end: i64,
    /// Up to 16 authorized machines. Omit for all authorized machines.
    nodes: Option<Vec<String>>,
    /// List up to 32 chats from a range of at most 24 hours.
    #[serde(default)]
    detail: bool,
}

const STARTS: &str = "
    FROM chats
    WHERE started_at >= to_timestamp($start::bigint::double precision / 1000)
      AND started_at < to_timestamp($end::bigint::double precision / 1000)";

impl Activity {
    fn query(self) -> Result<insights::Query, AppError> {
        let days = if self.detail { 1 } else { 30 };
        if self.start < 0
            || self.end > 253_402_300_800_000 // 10000-01-01 UTC
            || !self.end.checked_sub(self.start).is_some_and(|span| (1..=days * DAY_MS).contains(&span))
        {
            return Err(AppError::usage(format!(
                "choose a positive range of at most {days} days in UTC epoch milliseconds"
            )));
        }
        if self
            .nodes
            .as_ref()
            .is_some_and(|nodes| nodes.is_empty() || nodes.len() > 16)
        {
            return Err(AppError::usage("choose 1–16 machines or omit nodes"));
        }
        let (sql, chart) = if self.detail {
            (
                format!(
                    "SELECT title, agent, id, node {STARTS} ORDER BY started_at, node, source_id, id"
                ),
                None,
            )
        } else {
            (
                format!(
                    "SELECT (started_at AT TIME ZONE 'UTC')::date AS day, count(*) AS chats {STARTS} GROUP BY 1 ORDER BY 1"
                ),
                Some(insights::Chart {
                    kind: insights::ChartKind::Bar,
                    x: "day".to_owned(),
                    y: Some("chats".to_owned()),
                    title: Some("Chats started by day".to_owned()),
                    x_title: Some("Day (UTC)".to_owned()),
                    y_title: Some("Chats started".to_owned()),
                    x_end: None,
                    color: None,
                    color_domain: None,
                    facet: None,
                    layout: None,
                    orientation: None,
                    tooltip: None,
                    bins: None,
                    overflow: None,
                    normalize: None,
                }),
            )
        };
        Ok(insights::Query {
            nodes: self.nodes,
            selection: Some(mash_app::analytics::QueryScope {
                start: Some(self.start),
                end: Some(self.end),
                exclude_subagents: true,
                ..Default::default()
            }),
            sql,
            parameters: [
                ("start".to_owned(), insights::Scalar::Integer(self.start)),
                ("end".to_owned(), insights::Scalar::Integer(self.end)),
            ]
            .into(),
            limits: insights::Limits {
                max_rows: 32, // 30 days can touch 31 calendar dates.
                max_bytes: 64 * 1024,
                ..Default::default()
            },
            chart,
        })
    }
}

#[rmcp::tool_router(router = insights_app_router, vis = "pub(super)")]
impl Mash {
    #[rmcp::tool(
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        ),
        title = "Mash Insights activity",
        description = "Count the chats started each day over a period of up to 30 days, excluding subagents. Supply start (inclusive) and end (exclusive) as UTC epoch milliseconds. Render the interactive Mash Insights chart when the host supports MCP Apps. Set detail to true for a bounded list of chats over a range of up to 24 hours. Results include rows, coverage and warnings."
    )]
    async fn insights_activity_chart(
        &self,
        Parameters(input): Parameters<Activity>,
    ) -> CallToolResult {
        crate::tool_result(self.activity_result(input).await)
    }
}

impl Mash {
    async fn activity_result(&self, input: Activity) -> Result<core::Response, AppError> {
        let mut query = input.query()?;
        // The fixed chart needs only ChartSpec validation. Keep the SQL read
        // available on services that do not have the numerical runtime installed.
        let chart = query.chart.take();
        let mut response = self
            .perform_response(Operation::Analytics(insights::Request::Query(Box::new(
                query,
            ))))
            .await?;
        if let Some(chart) = chart {
            let core::Response::Analytics(insights::Response::Query(result)) = &mut response else {
                return Err(AppError::internal("unexpected Insights activity response"));
            };
            chart.validate_rows(&result.columns, &result.rows)?;
            result.visualization = Some(chart);
        }
        Ok(response)
    }
}
