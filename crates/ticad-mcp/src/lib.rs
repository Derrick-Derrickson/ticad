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

use std::sync::Arc;
use ticad_edit::Registry;
use ticad_engine::command::Dispatch;
use ticad_engine::handle::EngineHandle;
use ticad_engine::{Engine, EngineError, Reply};

pub const INSTRUCTIONS: &str = include_str!("instructions.md");

/// Run blocking work (a wait for the commit thread) off the async runtime.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ErrorData> {
    tokio::task::spawn_blocking(f).await.map_err(|e| ErrorData::internal_error(e.to_string(), None))
}

/// Prepare `engine` for serving and move it onto its commit thread. Over MCP accepted route steps
/// answer with a tiny image only (route_options terse=false restores the full text and the larger
/// image). An engine without a dispatcher gets the standard registry with this user's plugins.
pub fn spawn_engine(mut engine: Engine) -> Arc<EngineHandle> {
    engine.route_image.terse = true;
    if engine.dispatcher().is_none() {
        let plugins = ticad_edit::commands::script::PluginState::from_environment();
        engine.set_dispatch(Arc::new(ticad_edit::commands::registry_with(plugins)));
    }
    Arc::new(EngineHandle::spawn(engine))
}

#[derive(Clone)]
pub struct TicadServer {
    /// The board's commit thread. The server never locks the engine.
    pub handle: Arc<EngineHandle>,
    /// The registry the engine dispatches to: the tools are its commands.
    registry: Option<Arc<dyn Dispatch>>,
    tool_router: rmcp::handler::server::router::tool::ToolRouter<Self>,
}

pub(crate) fn to_result(r: Result<Reply, ticad_engine::EngineError>) -> Result<CallToolResult, ErrorData> {
    Ok(match r {
        Ok(rep) => {
            // Terse route steps carry only an image: no empty text block.
            let mut c = if rep.text.is_empty() && rep.png.is_some() { Vec::new() } else { vec![ContentBlock::text(rep.text)] };
            if let Some(png) = rep.png {
                c.push(ContentBlock::image(base64::engine::general_purpose::STANDARD.encode(png), "image/png"));
            }
            if let Some(w) = rep.warning {
                c.push(ContentBlock::text(w));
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
        Self::shared(spawn_engine(engine))
    }
    /// A server over a board on its commit thread, shared with other connections (HTTP: one server
    /// per session). The registry is the one the engine dispatches to.
    pub fn shared(handle: Arc<EngineHandle>) -> Self {
        let registry = handle.dispatcher();
        TicadServer { handle, registry, tool_router: Self::tool_router() }
    }
    /// All tools, generated from the registry and `exec`, sorted by name with unique names.
    pub fn tool_list(&self) -> Vec<rmcp::model::Tool> {
        let mut tools = self.tool_router.list_all();
        if let Some(d) = &self.registry {
            if let Some(r) = d.as_any().downcast_ref::<Registry>() {
                tools.extend(generated::tools(r).into_iter().filter(|t| self.tool_router.get(&t.name).is_none()));
            }
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools
    }
    /// Call a generated tool: `Some(result)` when `name` is a registry-generated tool. Waits for
    /// the reply, which a foreground job sends when it finishes.
    pub fn call_generated(&self, name: &str, args: Option<&rmcp::model::JsonObject>) -> Option<CallToolResult> {
        if self.tool_router.get(name).is_some() {
            return None;
        }
        let d = self.registry.as_ref()?;
        let reg = d.as_any().downcast_ref::<Registry>()?;
        generated::call(reg, &self.handle, name, args)
    }
}

#[tool_router]
impl TicadServer {
    #[tool(description = "Run a script in tl, ticad's compact layout language (one command per line; see the server instructions). Stops at the first error/rejection. Far fewer tokens than individual tool calls.")]
    async fn exec(&self, Parameters(a): Parameters<ExecArg>) -> Result<CallToolResult, ErrorData> {
        let handle = self.handle.clone();
        let (text, png, is_error) = blocking(move || {
            let mut h: &EngineHandle = &handle;
            let res = ticad_dsl::exec_script(&mut h, &a.script, false);
            let text = ticad_dsl::summarize(&res);
            let png = res.iter().rev().find_map(|r| r.reply.png.clone());
            (text, png, res.last().is_some_and(|r| r.reply.is_error))
        })
        .await?;
        to_result(Ok(Reply { text, png, warning: None, is_error }))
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
        let this = self.clone();
        let name = request.name.to_string();
        let args = request.arguments.clone();
        if let Some(r) = blocking(move || this.call_generated(&name, args.as_ref())).await? {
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
        let uri = request.uri.clone();
        let known = matches!(uri.as_str(), "ticad://board/summary" | "ticad://board/rules" | "ticad://board/netlist");
        if !known {
            return Err(ErrorData::resource_not_found(format!("no resource {uri}"), None));
        }
        let handle = self.handle.clone();
        // Read on the commit thread, so the text is the board after the commands queued before it.
        let read: Option<Result<String, EngineError>> = blocking(move || match uri.as_str() {
            "ticad://board/summary" => handle.query(|e| e.info()),
            "ticad://board/rules" => handle.query(|e| e.rules_text()),
            _ => handle.query(|e| e.netlist_text()),
        })
        .await?;
        let text = match read {
            Some(r) => r.map_err(|err| ErrorData::invalid_params(err.0, None))?,
            None => return Err(ErrorData::internal_error("commit thread stopped", None)),
        };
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
    let shared = spawn_engine(engine);
    let service = StreamableHttpService::new(move || Ok(TicadServer::shared(shared.clone())), LocalSessionManager::default().into(), StreamableHttpServerConfig::default());
    let router = axum::Router::new().nest_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("ticad mcp: http://{}/mcp", listener.local_addr()?);
    axum::serve(listener, router).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}
