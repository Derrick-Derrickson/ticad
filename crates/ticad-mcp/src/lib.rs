//! ticad's native MCP server. Every command of the registry is served as a tool generated from its
//! spec and dispatched through `Registry::invoke`; `exec` (a tl script) and the board resources are
//! served here.

use base64::Engine as _;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ErrorData, ServerHandler, ServiceExt};
use schemars::JsonSchema;
use serde::Deserialize;
pub mod generated;

use std::sync::{Arc, Mutex};
use ticad_engine::{Engine, Reply};

pub const INSTRUCTIONS: &str = include_str!("instructions.md");

#[derive(Clone)]
pub struct TicadServer {
    pub engine: Arc<Mutex<Engine>>,
    tool_router: rmcp::handler::server::router::tool::ToolRouter<Self>,
    /// The commands served as generated tools.
    registry: Option<Arc<ticad_edit::Registry>>,
}

pub(crate) fn to_result(r: Result<Reply, ticad_engine::EngineError>) -> Result<CallToolResult, ErrorData> {
    Ok(match r {
        Ok(rep) => {
            // Terse route steps carry only an image: no empty text block.
            let mut c = if rep.text.is_empty() && rep.png.is_some() { Vec::new() } else { vec![ContentBlock::text(rep.text)] };
            if let Some(png) = rep.png {
                c.push(ContentBlock::image(base64::engine::general_purpose::STANDARD.encode(png), "image/png"));
            }
            if rep.is_error { CallToolResult::error(c) } else { CallToolResult::success(c) }
        }
        Err(e) => CallToolResult::error(vec![ContentBlock::text(e.0)]),
    })
}

// ---------------------------------------------------------------- params
#[derive(Deserialize, JsonSchema)]
pub struct ExecArg {
    /// Script in the ticad layout language (see server instructions). One command per line.
    pub script: String,
}

impl TicadServer {
    /// A server over a new engine, serving every registry command.
    pub fn new(engine: Engine) -> Self {
        Self::shared(Arc::new(Mutex::new(engine)))
    }
    /// A server over an engine shared with other connections (HTTP: one server per session).
    pub fn shared(engine: Arc<Mutex<Engine>>) -> Self {
        // Over MCP, accepted route steps answer with a tiny image only (route_options terse=false
        // restores the full text and the larger image).
        engine.lock().unwrap_or_else(|p| p.into_inner()).route_image.terse = true;
        TicadServer { engine, tool_router: Self::tool_router(), registry: Some(Arc::new(ticad_edit::commands::registry())) }
    }
    /// Serve the commands of `registry` (in place of the default registry) as tools.
    pub fn with_registry(mut self, registry: Arc<ticad_edit::Registry>) -> Self {
        self.registry = Some(registry);
        self
    }
    /// All tools, generated from the registry and `exec`, sorted by name with unique names.
    pub fn tool_list(&self) -> Vec<rmcp::model::Tool> {
        let mut tools = self.tool_router.list_all();
        if let Some(r) = &self.registry {
            tools.extend(generated::tools(r).into_iter().filter(|t| self.tool_router.get(&t.name).is_none()));
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools
    }
    /// Call a generated tool: `Some(result)` when `name` is a registry-generated tool.
    pub fn call_generated(&self, name: &str, args: Option<&rmcp::model::JsonObject>) -> Option<CallToolResult> {
        if self.tool_router.get(name).is_some() {
            return None;
        }
        let reg = self.registry.as_ref()?;
        let mut e = self.e();
        generated::call(reg, &mut e, name, args)
    }
    fn e(&self) -> std::sync::MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(|p| p.into_inner())
    }
}

#[tool_router]
impl TicadServer {
    #[tool(description = "Run a script in tl, ticad's compact layout language (one command per line; see the server instructions). Stops at the first error/rejection. Far fewer tokens than individual tool calls.")]
    async fn exec(&self, Parameters(a): Parameters<ExecArg>) -> Result<CallToolResult, ErrorData> {
        let mut e = self.e();
        let res = ticad_dsl::exec_script(&mut e, &a.script, false);
        let text = ticad_dsl::summarize(&res);
        let png = res.iter().rev().find_map(|r| r.reply.png.clone());
        let is_error = res.last().is_some_and(|r| r.reply.is_error);
        to_result(Ok(Reply { text, png, is_error }))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for TicadServer {
    async fn list_tools(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListToolsResult, ErrorData> {
        Ok(rmcp::model::ListToolsResult { result_type: Some(rmcp::model::ResultType::COMPLETE), tools: self.tool_list(), meta: None, next_cursor: None, ttl_ms: None, cache_scope: None })
    }

    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, ErrorData> {
        if let Some(r) = self.call_generated(&request.name, request.arguments.as_ref()) {
            return Ok(r.into());
        }
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        self.tool_router.call(tcc).await
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_resources().build())
            .with_server_info(Implementation::new("ticad", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_resources(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListResourcesResult, ErrorData> {
        let r = |uri: &str, name: &str, d: &str| rmcp::model::Resource::new(uri, name).with_description(d).with_mime_type("text/plain");
        Ok(rmcp::model::ListResourcesResult::with_all_items(vec![
            r("ticad://board/summary", "Board summary", "Outline, copper stack, counts, rules and unrouted count of the open board."),
            r("ticad://board/rules", "Design rules", "Board minimums, netclasses, net-to-class map and custom .kicad_dru rules."),
            r("ticad://board/netlist", "Netlist", "Every net with its pads (REF.PAD)."),
        ]))
    }

    async fn read_resource(
        &self,
        request: rmcp::model::ReadResourceRequestParams,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ReadResourceResponse, ErrorData> {
        let e = self.e();
        let r = match request.uri.as_str() {
            "ticad://board/summary" => e.info(),
            "ticad://board/rules" => e.rules_text(),
            "ticad://board/netlist" => e.netlist_text(),
            other => return Err(ErrorData::resource_not_found(format!("no resource {other}"), None)),
        };
        let text = r.map_err(|err| ErrorData::invalid_params(err.0, None))?;
        Ok(rmcp::model::ReadResourceResult::new(vec![rmcp::model::ResourceContents::text(text, request.uri.clone())]).into())
    }
}

/// Serve MCP over stdio until the client disconnects.
pub async fn serve_stdio(engine: Engine) -> Result<(), Box<dyn std::error::Error>> {
    let server = TicadServer::new(engine);
    let running = server.serve(rmcp::transport::stdio()).await?;
    running.waiting().await?;
    Ok(())
}

/// Serve MCP over streamable HTTP at `http://ADDR/mcp` until Ctrl-C. Every client session
/// drives the same board. Only loopback hosts are accepted by default.
pub async fn serve_http(engine: Engine, addr: &str) -> Result<(), Box<dyn std::error::Error>> {
    use rmcp::transport::streamable_http_server::{session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService};
    let shared = Arc::new(Mutex::new(engine));
    let service = StreamableHttpService::new(move || Ok(TicadServer::shared(shared.clone())), LocalSessionManager::default().into(), StreamableHttpServerConfig::default());
    let router = axum::Router::new().nest_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("ticad mcp: http://{}/mcp", listener.local_addr()?);
    axum::serve(listener, router).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}
