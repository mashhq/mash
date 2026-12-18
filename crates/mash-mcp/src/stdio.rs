//! The MCP server on standard input and output: `mash mcp` as a front for
//! the installed program, which serves the tools as its back end.
use super::{AppError, Mash, OFFERED, Offered, Paths};
use futures_util::{FutureExt, future::BoxFuture};
use rmcp::ServiceExt;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, Implementation, ListResourcesResult,
    ListToolsResult, PaginatedRequestParams, ProtocolVersion, ReadResourceRequestParams,
    ReadResourceResponse, ServerCapabilities, ServerConfig,
};
use rmcp::service::{MaybeSendFuture, RequestContext};
use rmcp::{ErrorData, RoleServer};
use std::sync::Arc;

/// Serves the tools on standard input and output until the front, or an
/// agent that started the back end itself, disconnects. Started as
/// `mash mcp`, fronts for the installed program instead ([`crate::front`]).
///
/// The future is boxed here so that it is compiled in this crate, once. An
/// `async fn` is compiled where it is first polled, which for this one is the
/// executables' package: that package is rebuilt for every commit and would
/// compile the whole server again each time.
pub fn run(paths: Paths, offered: Offered) -> BoxFuture<'static, Result<(), AppError>> {
    if !crate::front::is_back_end() {
        return crate::front::run(&paths, offered);
    }
    serve(paths, offered).boxed()
}

async fn serve(paths: Paths, offered: Offered) -> Result<(), AppError> {
    // Set before the server exists; nothing has read it yet.
    let _ = OFFERED.set(offered);
    let registered_paths = paths.clone();
    let lease = crate::blocking(move || {
        crate::runtime::Lease::register(&registered_paths, crate::runtime::Kind::Mcp)
    })
    .await?;
    let server = Mash {
        paths: Arc::new(paths),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
        runtime: Some(Arc::new(lease)),
    };
    let service = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|_| AppError::internal("MCP initialization failed"))?;
    service
        .waiting()
        .await
        .map(|_| ())
        .map_err(|_| AppError::internal("MCP session failed"))
}

#[rmcp::tool_handler(router = Self::served())]
impl rmcp::ServerHandler for Mash {
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        crate::usage::recorded(
            self.paths.as_ref(),
            request,
            context,
            |request, context| async move {
                let call =
                    rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
                Self::served().call(call).await
            },
        )
        .await
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + MaybeSendFuture + '_ {
        let mut tools = Self::served().list_all();
        let apps = crate::insights_app::supported(&context);
        if apps {
            crate::insights_app::link(&mut tools);
        }
        let mut result = ListToolsResult::with_all_items(tools);
        if context
            .protocol_version()
            .is_some_and(|version| version >= ProtocolVersion::V_2026_07_28)
        {
            result.ttl_ms = Some(0);
            result.cache_scope = Some(if apps {
                CacheScope::Private
            } else {
                CacheScope::Public
            });
        }
        std::future::ready(Ok(result))
    }

    fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourcesResult, ErrorData>> + MaybeSendFuture + '_ {
        let resources = if crate::insights_app::supported(&context) {
            vec![crate::insights_app::resource()]
        } else {
            Vec::new()
        };
        std::future::ready(Ok(ListResourcesResult::with_all_items(resources)))
    }

    fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ReadResourceResponse, ErrorData>> + MaybeSendFuture + '_ {
        let result = if crate::insights_app::supported(&context) {
            crate::insights_app::read(&request.uri)
        } else {
            Err(ErrorData::resource_not_found("Resource not found", None))
        };
        std::future::ready(result)
    }

    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        let capabilities = ServerCapabilities::builder().enable_tools();
        info.capabilities = if crate::insights_app::available()
            && OFFERED.get().copied().unwrap_or_default() == Offered::All
        {
            capabilities.enable_resources().build()
        } else {
            capabilities.build()
        };
        info.server_info = Implementation::new("mash", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(crate::guidance::instructions());
        info
    }
}
