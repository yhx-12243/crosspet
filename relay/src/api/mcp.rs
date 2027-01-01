use core::{
    clone::UseCloned,
    fmt,
    future::{Ready, ready},
    io,
    task::{Context, Poll},
};
use std::{
    sync::{Arc, OnceLock},
    time::SystemTime,
};

use axum::{body::Body, extract::Request, response::Response};
use bytes::Bytes;
use futures_util::{FutureExt, stream::Empty};
use http::{StatusCode, request::Parts};
use http_body_util::combinators::BoxBody;
use include_json::include_json;
use rmcp::{
    ServerHandler, handler::server::{common::FromContextPart, tool::{ToolCallContext, ToolRouter}, wrapper::Parameters}, model::{CallToolResult, ContentBlock, JsonObject}, tool, tool_handler, tool_router, transport::{
        StreamableHttpServerConfig, StreamableHttpService,
        streamable_http_server::{SessionManager, tower::ErrorResponse},
    },
};
use serde_json::{Map, Value};
use tokio::task::{JoinError, spawn_blocking};
use tower_service::Service;

use crate::libs::{error::serialize_err_value, never::Never, response::JkmxJsonResponse};

#[derive(Copy)]
#[derive_const(Clone)]
pub struct Dummy {}

#[allow(refining_impl_trait)]
impl SessionManager for Dummy {
    type Error = fmt::Error;
    type Transport = Never;

    fn create_session(
        &self,
    ) -> Ready<
        Result<(rmcp::transport::streamable_http_server::SessionId, Self::Transport), Self::Error>,
    > {
        ready(Err(fmt::Error))
    }

    fn initialize_session(
        &self,
        _id: &rmcp::transport::streamable_http_server::SessionId,
        _message: rmcp::model::ClientJsonRpcMessage,
    ) -> Ready<Result<rmcp::model::ServerJsonRpcMessage, Self::Error>> {
        ready(Err(fmt::Error))
    }

    fn has_session(
        &self,
        _id: &rmcp::transport::streamable_http_server::SessionId,
    ) -> Ready<Result<bool, Self::Error>> {
        ready(Err(fmt::Error))
    }

    fn close_session(
        &self,
        _id: &rmcp::transport::streamable_http_server::SessionId,
    ) -> Ready<Result<(), Self::Error>> {
        ready(Err(fmt::Error))
    }

    fn create_stream(
        &self,
        _id: &rmcp::transport::streamable_http_server::SessionId,
        _message: rmcp::model::ClientJsonRpcMessage,
    ) -> Ready<
        Result<Empty<rmcp::transport::common::server_side_http::ServerSseMessage>, Self::Error>,
    > {
        ready(Err(fmt::Error))
    }

    fn accept_message(
        &self,
        _id: &rmcp::transport::streamable_http_server::SessionId,
        _message: rmcp::model::ClientJsonRpcMessage,
    ) -> Ready<Result<(), Self::Error>> {
        ready(Err(fmt::Error))
    }

    fn create_standalone_stream(
        &self,
        _id: &rmcp::transport::streamable_http_server::SessionId,
    ) -> Ready<
        Result<Empty<rmcp::transport::common::server_side_http::ServerSseMessage>, Self::Error>,
    > {
        ready(Err(fmt::Error))
    }

    fn resume(
        &self,
        _id: &rmcp::transport::streamable_http_server::SessionId,
        _last_event_id: String,
    ) -> Ready<
        Result<Empty<rmcp::transport::common::server_side_http::ServerSseMessage>, Self::Error>,
    > {
        ready(Err(fmt::Error))
    }
}

struct Now(SystemTime);

impl<S> FromContextPart<ToolCallContext<'_, S>> for Now {
    fn from_context_part(ctx: &mut ToolCallContext<'_, S>) -> Result<Self, rmcp::ErrorData> {
        let Some(p) = ctx.request_context.extensions.get::<Parts>() else {
            return Err(rmcp::ErrorData::internal_error("internal error", None));
        };
        if let Some(&t) = p.extensions.get::<SystemTime>() {
            Ok(Self(t))
        } else {
            Err(rmcp::ErrorData::internal_error("internal error", None))
        }
    }
}

pub struct Crosspet {
    router: ToolRouter<Self>,
}

fn to_call_tool_result(res: Result<JkmxJsonResponse, JoinError>) -> CallToolResult {
    let res = match res {
        Ok(res) => res,
        Err(e) => JkmxJsonResponse::Error(StatusCode::INTERNAL_SERVER_ERROR, e.into()),
    };
    let mut ret = CallToolResult::default();
    let mut prompt = "error";
    let (is_error, code, content) = match res {
        JkmxJsonResponse::Response(c, b) => {
            let content = serde_json::from_slice(&b).unwrap_or_default();
            ret.content = vec![ContentBlock::text(unsafe { String::from_utf8_unchecked(b.into()) })];
            (if c == StatusCode::OK { prompt = "result"; false } else { true }, c, content)
        }
        JkmxJsonResponse::Error(c, e) => (
            true, c,
            Value::Array(
                serialize_err_value(&*e)
                    .map(|(k, v)| Value::Array(vec![Value::String(k), Value::String(v)]))
                    .collect(),
            ),
        ),
    };
    ret.is_error = Some(is_error);
    let mut value = Map::with_capacity(2);
    value.insert("code".to_owned(), Value::Number(code.as_u16().into()));
    value.insert(prompt.to_owned(), content);
    ret.structured_content = Some(Value::Object(value));
    ret
}

struct OutputSchemas {
    null: Arc<JsonObject>,
    model: Arc<JsonObject>,
    turn_gate: Arc<JsonObject>,
    turn_tools: Arc<JsonObject>,
    prev: Arc<JsonObject>,
}

static OUTPUT_SCHEMAS: OnceLock<OutputSchemas> = OnceLock::new();

#[tool_router]
impl Crosspet {
    #[tool(
        description = include_str!("mcp/write.md"),
        output_schema = unsafe { OUTPUT_SCHEMAS.get_unchecked() }.null.clone(),
    )]
    fn write(
        Parameters(req): Parameters<super::write::WriteRequest>,
    ) -> impl Future<Output = CallToolResult> {
        spawn_blocking(move || super::write::main(req)).map(to_call_tool_result)
    }

    #[tool(
        description = include_str!("mcp/deepseek_update.md"),
        output_schema = unsafe { OUTPUT_SCHEMAS.get_unchecked() }.null.clone(),
    )]
    fn deepseek_update(
        Now(now): Now,
        Parameters(req): Parameters<super::deepseek::DeepseekUpdateRequest>,
    ) -> impl Future<Output = CallToolResult> {
        spawn_blocking(move || super::deepseek::main(req, now)).map(to_call_tool_result)
    }

    #[tool(
        description = include_str!("mcp/ledger.md"),
        output_schema = unsafe { OUTPUT_SCHEMAS.get_unchecked() }.null.clone(),
    )]
    fn ledger(
        Now(now): Now,
        Parameters(req): Parameters<super::ledger::LedgerRequest>,
    ) -> impl Future<Output = CallToolResult> {
        spawn_blocking(move || super::ledger::main(req, now)).map(to_call_tool_result)
    }

    #[tool(
        description = include_str!("mcp/session_update.md"),
        output_schema = unsafe { OUTPUT_SCHEMAS.get_unchecked() }.null.clone(),
    )]
    fn session_update(
        Parameters(req): Parameters<super::session::SessionUpdateRequest>,
    ) -> impl Future<Output = CallToolResult> {
        spawn_blocking(move || super::session::update(req)).map(to_call_tool_result)
    }

    #[tool(
        description = include_str!("mcp/session_drop.md"),
        output_schema = unsafe { OUTPUT_SCHEMAS.get_unchecked() }.null.clone(),
    )]
    fn session_drop(
        Parameters(req): Parameters<super::session::SessionDropRequest>,
    ) -> impl Future<Output = CallToolResult> {
        spawn_blocking(move || super::session::𝑑𝑟𝑜𝑝(req)).map(to_call_tool_result)
    }

    #[tool(
        description = include_str!("mcp/model.md"),
        output_schema = unsafe { OUTPUT_SCHEMAS.get_unchecked() }.model.clone(),
    )]
    fn model(
        Now(now): Now,
        Parameters(req): Parameters<super::model::ModelRequest>,
    ) -> impl Future<Output = CallToolResult> {
        spawn_blocking(move || super::model::main(req, now)).map(to_call_tool_result)
    }

    #[tool(
        description = include_str!("mcp/turn_gate.md"),
        output_schema = unsafe { OUTPUT_SCHEMAS.get_unchecked() }.turn_gate.clone(),
    )]
    fn turn_gate(
        Now(now): Now,
        Parameters(req): Parameters<super::turn::TurnGateRequest>,
    ) -> impl Future<Output = CallToolResult> {
        spawn_blocking(move || super::turn::gate(req, now)).map(to_call_tool_result)
    }

    #[tool(
        description = include_str!("mcp/turn_tools.md"),
        output_schema = unsafe { OUTPUT_SCHEMAS.get_unchecked() }.turn_tools.clone(),
    )]
    fn turn_tools(
        Now(now): Now,
        Parameters(req): Parameters<super::turn::TurnToolsRequest>,
    ) -> impl Future<Output = CallToolResult> {
        spawn_blocking(move || super::turn::tools(req, now)).map(to_call_tool_result)
    }

    #[tool(
        description = include_str!("mcp/prev.md"),
        output_schema = unsafe { OUTPUT_SCHEMAS.get_unchecked() }.prev.clone(),
    )]
    fn prev(
        Parameters(req): Parameters<super::prev::PrevRequest>,
    ) -> impl Future<Output = CallToolResult> {
        spawn_blocking(move || super::prev::main(req)).map(to_call_tool_result)
    }
}

#[tool_handler(router = self.router)]
impl ServerHandler for Crosspet {}

pub struct CrosspetBuilder;

impl FnOnce<()> for CrosspetBuilder {
    type Output = io::Result<Crosspet>;

    #[inline]
    extern "rust-call" fn call_once(self, (): ()) -> Self::Output { self.call(()) }
}

impl FnMut<()> for CrosspetBuilder {
    #[inline]
    extern "rust-call" fn call_mut(&mut self, (): ()) -> Self::Output { self.call(()) }
}

impl Fn<()> for CrosspetBuilder {
    #[inline]
    extern "rust-call" fn call(&self, (): ()) -> Self::Output {
        Ok(Crosspet {
            router: Crosspet::tool_router(),
        })
    }
}

#[derive(Clone)]
pub struct CrosspetService {
    inner: Arc<StreamableHttpService<Crosspet, Dummy>>,
}

impl UseCloned for CrosspetService {}

impl Service<Request> for CrosspetService {
    type Response = Response;
    type Error = !;
    type Future = impl Future<Output = Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, req: Request) -> Self::Future {
        #[allow(clippy::unnecessary_wraps)]
        fn __convert_inner__(
            res: Result<Response<BoxBody<Bytes, !>>, ErrorResponse>,
        ) -> Result<Response, !> {
            Ok(match res {
                Ok(res) => res,
                Err(err) => *err.0,
            }.map(Body::new))
        }

        let this = &raw const *self.inner;
        StreamableHttpService::handle_post(unsafe { &*this }, req).map(__convert_inner__)
    }
}

pub fn router() -> CrosspetService {
    fn mk(result: Value, error: Value) -> Arc<JsonObject> {
        let mut code = JsonObject::new();
        code.insert("const".to_owned(), Value::Number(200u64.into()));
        let mut properties = JsonObject::new();
        properties.insert("code".to_owned(), Value::Object(code));
        properties.insert("result".to_owned(), result);
        let mut inner = JsonObject::new();
        inner.insert("properties".to_owned(), Value::Object(properties));
        inner.insert("required".to_owned(), Value::Array(vec![Value::String("code".to_owned()), Value::String("result".to_owned())]));
        inner.insert("type".to_owned(), "object".into());
        let mut res = JsonObject::new();
        res.insert("$schema".to_owned(), "https://json-schema.org/draft/2020-12/schema".into());
        res.insert("oneOf".to_owned(), Value::Array(vec![Value::Object(inner), error]));
        Arc::new(res)
    }

    let error = include_json!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api/mcp/error.json"));
    let output_schemas = OutputSchemas {
        null: mk(include_json!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api/mcp/null.json")), error.clone()),
        model: mk(include_json!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api/mcp/model.json")), error.clone()),
        turn_gate: mk(include_json!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api/mcp/turn_gate.json")), error.clone()),
        turn_tools: mk(include_json!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api/mcp/turn_tools.json")), error.clone()),
        prev: mk(include_json!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api/mcp/prev.json")), error),
    };
    OUTPUT_SCHEMAS.get_or_init(|| output_schemas);

    let config = StreamableHttpServerConfig::default()
        .disable_allowed_hosts()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(usize::MAX);

    CrosspetService {
        inner: Arc::new(StreamableHttpService::new(CrosspetBuilder {}, Arc::new(Dummy {}), config))
    }
}
