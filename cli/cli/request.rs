//! Turn parsed command-line arguments into the typed core request.
use super::{
    AppError, Cli, Command, IndexRequest, InsightsCommand, ModelsCommand, Operation, Paths,
    Request, ServicesCommand,
};
use crate::provider::Provider;

impl SearchArguments {
    pub(crate) fn into_selection(self) -> Result<crate::search_filter::Selection, AppError> {
        let filter = self
            .filter
            .map(|json| {
                if json.len() > 65536 {
                    return Err(AppError::usage("search filter exceeds 64 KiB"));
                }
                serde_json::from_str(&json)
                    .map_err(|_| AppError::usage("invalid structured search filter"))
            })
            .transpose()?;
        Ok(crate::search_filter::Selection {
            agents: None,
            match_mode: self.match_mode,
            sort: self.sort,
            provider: self.provider,
            exporter: self.exporter,
            days: self.days,
            node: self.node,
            role: self.role,
            chat: self.chat,
            project: self.project,
            repository: self.repository,
            after: self
                .after
                .as_deref()
                .map(crate::search_filter::timestamp)
                .transpose()?,
            before: self
                .before
                .as_deref()
                .map(crate::search_filter::timestamp)
                .transpose()?,
            filter,
            include_subagents: self.include_subagents,
        })
    }
}

impl Cli {
    pub(super) fn paths(&self) -> Paths {
        Paths {
            config: self.config.clone(),
            models_dir: self.models_dir.clone(),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Keep the mechanical CLI-to-core command mapping together."
    )]
    pub(super) fn into_request(self) -> Result<Request, AppError> {
        let paths = self.paths();
        let operation = match self.command {
            Command::Init {
                force,
                no_agents,
                no_index,
                no_services,
                backfill_memory,
                marketplace,
                join,
                yes: _,
            } => {
                let join = join
                    .map(|text| crate::shared::join::Join::decode(&text))
                    .transpose()?;
                Operation::Init(crate::core::InitRequest {
                    force,
                    agents: !no_agents,
                    index: !no_index,
                    local_service: if no_services {
                        crate::core::LocalService::Leave
                    } else {
                        crate::core::LocalService::Start
                    },
                    marketplace,
                    plan: join
                        .as_ref()
                        .map(|join| crate::core::join_plan(&paths, join))
                        .transpose()?,
                    join,
                    selected_agents: None,
                    backfill_memory,
                    agent_path: None,
                })
            }
            Command::ListChats {
                input,
                local,
                shared: _,
                diagnostics,
            } => {
                input.validate()?;
                let mut input = input;
                if local {
                    let config = crate::config::load(paths.config.as_deref())?;
                    let server = config.shared.ok_or_else(|| {
                        AppError::configuration("configure a Mash service in [server]")
                    })?;
                    input.node = vec![server.node_id];
                }
                Operation::ListChats { input, diagnostics }
            }
            Command::Memory(arguments) => Operation::Records(arguments.into_list()?),
            Command::Index {
                full,
                provider,
                since_days,
                all_history,
                reread,
                ..
            } => Operation::Index(IndexRequest {
                full,
                provider,
                since_days,
                all_history,
                reading: if reread {
                    crate::core::Reading::Everything
                } else {
                    crate::core::Reading::Changed
                },
            }),
            Command::Search {
                query,
                limit,
                filters,
                live: true,
                ..
            } => Operation::LiveSearch {
                query,
                limit,
                filters: Box::new(filters.into_selection()?),
            },
            Command::Search {
                query,
                intent,
                limit,
                offset,
                unit,
                fusion_rank_constant,
                lexical_weight,
                semantic_weight,
                recency_weight,
                ranking,
                vector_search,
                hnsw_ef,
                diagnostics,
                filters,
                shared,
                local,
                ..
            } => {
                let mut selection = filters.into_selection()?;
                if local {
                    let config = crate::config::load(paths.config.as_deref())?;
                    let server = config.shared.ok_or_else(|| {
                        AppError::configuration("configure a Mash service in [server]")
                    })?;
                    selection.node = vec![server.node_id];
                }
                let _ = shared;
                Operation::Search {
                    ranking,
                    vector_search: vector_search
                        .map(|policy| policy.request(hnsw_ef))
                        .transpose()?,
                    query,
                    intent,
                    limit,
                    offset,
                    unit,
                    diagnostics,
                    fusion: crate::views::config::FusionOverrides {
                        rank_constant: fusion_rank_constant,
                        lexical_weight,
                        semantic_weight,
                        recency_weight,
                    },
                    filters: Box::new(selection),
                }
            }
            Command::View {
                id,
                context,
                shared,
            } => Operation::View {
                id,
                context,
                node: shared,
            },
            Command::Status {
                installation,
                agent,
                probe,
                shared: _,
                coverage,
                scope,
            } => {
                if installation {
                    Operation::Installation {
                        agents: agent,
                        probe: if probe {
                            Some(crate::mcp::guidance::fingerprint().map_err(|_| {
                                AppError::internal("cannot encode this CLI's MCP contract")
                            })?)
                        } else {
                            None
                        },
                    }
                } else {
                    Operation::status(coverage.then_some(*scope))
                }
            }
            Command::Doctor => Operation::Doctor,
            Command::Forget { id } => Operation::Forget { id },
            Command::Query(super::analytics::Query {
                sql,
                insights_request,
                request,
                limit,
                node,
                timeout_seconds,
            }) => {
                if insights_request {
                    Operation::Analytics(super::analytics::input()?)
                } else if let Some(request) = request {
                    Operation::Query {
                        request: serde_json::from_str(&request).map_err(|error| {
                            AppError::usage(format!("invalid query request: {error}"))
                        })?,
                        node,
                    }
                } else {
                    Operation::Analytics(crate::core::insights::Request::Query(Box::new(
                        crate::core::insights::Query {
                            nodes: node.map(|node| vec![node]),
                            selection: None,
                            sql: sql.unwrap_or_default(),
                            parameters: std::collections::BTreeMap::default(),
                            limits: crate::core::insights::Limits {
                                max_rows: limit.unwrap_or(200),
                                timeout_ms: timeout_seconds * 1000,
                                ..Default::default()
                            },
                            chart: None,
                        },
                    )))
                }
            }
            Command::Export { directory } => Operation::ExportHistory { directory },
            Command::Import { directory } => Operation::ImportHistory { directory },
            Command::Models {
                command: ModelsCommand::Install,
            } => Operation::ModelsInstall,
            Command::Services {
                command: ServicesCommand::Start { runtime },
            } => Operation::ServiceStart { runtime },
            Command::Services {
                command: ServicesCommand::Stop,
            } => Operation::ServiceStop,
            Command::Insights {
                command: InsightsCommand::Install,
            } => Operation::InsightsInstall,
            Command::Insights {
                command: InsightsCommand::Uninstall,
            } => Operation::InsightsUninstall,
            Command::Uninstall { yes } => {
                Operation::Uninstall(crate::core::uninstall::Request { apply: yes })
            }
            Command::Mcp { .. } | Command::Dash { .. } | Command::Usage { .. } => {
                return Err(AppError::usage(
                    "server and usage commands must run as process commands",
                ));
            }
        };
        Ok(Request { paths, operation })
    }
}

/// List the decisions, preferences and notes Mash remembers, newest first.
#[derive(Debug, Clone, clap::Args)]
pub(super) struct MemoryArguments {
    /// Literal text the record must contain.
    #[arg(long)]
    query: Option<String>,
    /// Only this kind of record.
    #[arg(long, value_parser = ["decision", "preference", "note"])]
    kind: Option<String>,
    /// Also list records that were superseded or withdrawn.
    #[arg(long)]
    include_inactive: bool,
    /// Records per page, from 1 to 100.
    #[arg(long)]
    limit: Option<usize>,
    #[arg(long, default_value_t = 0)]
    offset: usize,
    /// Include records from every authorized machine, a machine at a time.
    #[arg(long = "all-machines", alias = "shared")]
    shared: bool,
    /// With --all-machines, continue from the previous page's `next_cursor`.
    #[arg(long, requires = "shared", conflicts_with = "offset")]
    cursor: Option<String>,
}

impl MemoryArguments {
    fn into_list(self) -> Result<crate::records::List, AppError> {
        Ok(crate::records::List {
            query: self.query,
            kind: self
                .kind
                .map(|kind| serde_json::from_value(serde_json::Value::String(kind)))
                .transpose()
                .map_err(|_| AppError::usage("unknown record kind"))?,
            include_inactive: self.include_inactive,
            limit: self.limit,
            offset: self.offset,
            shared: self.shared,
            cursor: self.cursor.as_deref().map(cursor).transpose()?,
            ..crate::records::List::default()
        })
    }
}

/// A shared records cursor from `NODE:OFFSET`. Node IDs may hold colons, so
/// the offset is what follows the last one.
fn cursor(text: &str) -> Result<crate::records::Cursor, AppError> {
    let invalid =
        || AppError::usage("--cursor takes NODE:OFFSET, as a page's next_cursor names them");
    let (node, offset) = text.rsplit_once(':').ok_or_else(invalid)?;
    if node.is_empty() {
        return Err(invalid());
    }
    Ok(crate::records::Cursor {
        node_id: node.to_owned(),
        offset: offset.parse().map_err(|_| invalid())?,
    })
}

/// The filters `mash search` takes, shared by full and live search.
#[derive(Debug, Clone, Default, clap::Args)]
pub(super) struct SearchArguments {
    /// Lexical matching: flexible (prefixes and typos), strict, prefix, or typo.
    #[arg(long, value_enum, default_value = "flexible")]
    match_mode: crate::views::matching::Mode,
    /// Order qualifying results by relevance (default) or recent (newest first).
    #[arg(long, value_enum, default_value = "relevance")]
    sort: crate::search_filter::Sort,
    #[arg(long)]
    provider: Vec<Provider>,
    /// Only messages from a custom exporter (repeatable).
    #[arg(long)]
    exporter: Vec<String>,
    #[arg(long)]
    days: Option<u32>,
    #[arg(long)]
    pub(super) node: Vec<String>,
    #[arg(long)]
    role: Vec<crate::role::Role>,
    #[arg(long = "chat")]
    chat: Vec<String>,
    /// A project, by its repository address (owner/name), its name, or
    /// `machine:/folder`, with every address and folder it is known by; an
    /// absolute folder is exactly that working directory. Repeat for
    /// alternatives.
    #[arg(long)]
    project: Vec<String>,
    /// Exact Git origin URL; repeat for alternatives.
    #[arg(long)]
    repository: Vec<String>,
    /// Inclusive date or RFC3339 timestamp.
    #[arg(long)]
    after: Option<String>,
    /// Exclusive date or RFC3339 timestamp.
    #[arg(long)]
    before: Option<String>,
    /// JSON Boolean expression using all/any/not and metadata predicates.
    #[arg(long)]
    filter: Option<String>,
    /// Also search chats agents started as subagents for their own subtasks.
    #[arg(long)]
    include_subagents: bool,
}
