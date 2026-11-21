use crate::mcp;
use crate::native_memory;
use crate::production::{ConnectionPermit, HttpControl};
use http::{header, request::Parts, Method, StatusCode};
use monoio::{
    io::{sink::SinkExt, stream::Stream},
    net::{ListenerOpts, TcpListener, TcpStream},
    time::{sleep, Duration},
};
use monoio_http::{
    common::{error::HttpError, request::Request, response::Response},
    h1::{
        codec::{decoder::FillPayload, ServerCodec},
        payload::{stream_payload_pair, FixedPayload, Payload},
    },
};
use rmcp::model::ProtocolVersion;
use serde_json::{json, Value};
use sqring_memory::{HotTierConfig, MemoryStoreConfig};
use sqring_shard::ShardedMemory;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    io,
    net::SocketAddr,
    num::NonZeroUsize,
    rc::Rc,
    time::Instant,
};
use tracing::Instrument;
use uuid::Uuid;

pub const MCP_ENDPOINT: &str = "/mcp";
pub const METRICS_ENDPOINT: &str = "/metrics";
pub const LIVENESS_ENDPOINT: &str = "/livez";
pub const READINESS_ENDPOINT: &str = "/readyz";
pub const MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024;
const SSE_STREAM_LIFETIME: Duration = Duration::from_millis(250);

type HttpResponse = Response<Payload<Vec<u8>>>;

#[cfg(feature = "code-mode-modern-http")]
#[path = "http_modern.rs"]
mod modern;

#[derive(Clone)]
struct ServerState {
    memory: ShardedMemory,
    native_tools: Rc<Vec<Value>>,
    sessions: Rc<RefCell<HashMap<String, String>>>,
    allowed_origins: Rc<HashSet<String>>,
    active_sse_streams: Rc<Cell<usize>>,
    #[cfg(feature = "code-mode-modern-http")]
    modern_fixture: bool,
}

impl ServerState {
    fn new(local_addr: SocketAddr, memory: ShardedMemory) -> Self {
        let port = local_addr.port();
        Self {
            memory,
            native_tools: Rc::new(sqring_gateway::memory_tools()),
            sessions: Rc::new(RefCell::new(HashMap::new())),
            allowed_origins: Rc::new(HashSet::from([
                format!("http://127.0.0.1:{port}"),
                format!("http://localhost:{port}"),
            ])),
            active_sse_streams: Rc::new(Cell::new(0)),
            #[cfg(feature = "code-mode-modern-http")]
            modern_fixture: false,
        }
    }

    fn create_session(&self, protocol_version: &str) -> String {
        let session_id = Uuid::new_v4().to_string();
        self.sessions
            .borrow_mut()
            .insert(session_id.clone(), protocol_version.to_owned());
        session_id
    }

    fn session_protocol(&self, session_id: &str) -> Option<String> {
        self.sessions.borrow().get(session_id).cloned()
    }

    fn delete_session(&self, session_id: &str) -> bool {
        self.sessions.borrow_mut().remove(session_id).is_some()
    }

    fn start_sse_stream(&self) -> SseStreamLease {
        self.active_sse_streams
            .set(self.active_sse_streams.get().saturating_add(1));
        SseStreamLease {
            active_sse_streams: self.active_sse_streams.clone(),
        }
    }

    #[cfg(test)]
    fn active_sse_stream_count(&self) -> usize {
        self.active_sse_streams.get()
    }
}

/// Owns one server-side SSE stream allocation until its bounded lifetime ends.
/// Its `Drop` implementation makes release independently observable in tests.
struct SseStreamLease {
    active_sse_streams: Rc<Cell<usize>>,
}

impl Drop for SseStreamLease {
    fn drop(&mut self) {
        self.active_sse_streams
            .set(self.active_sse_streams.get().saturating_sub(1));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DispatchResult {
    Accepted,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BodyReadError {
    Malformed,
    TooLarge,
}

/// Serves the Streamable HTTP endpoint on the current monoio runtime.
///
/// The listener is deliberately loopback-only by default; callers can opt into
/// another address explicitly, but the Origin policy remains local to this
/// goal's unauthenticated transport.
pub async fn serve(listen_addr: &str) -> io::Result<()> {
    let memory = standalone_memory()?;
    let listener = TcpListener::bind(listen_addr)?;
    let local_addr = listener.local_addr()?;
    let state = ServerState::new(local_addr, memory);
    #[cfg(feature = "code-mode-modern-http")]
    let state = ServerState {
        modern_fixture: local_addr.ip().is_loopback(),
        ..state
    };
    eprintln!("SQRing Streamable HTTP listening on http://{local_addr}{MCP_ENDPOINT}");

    loop {
        match listener.accept().await {
            Ok((stream, _peer_addr)) => {
                monoio::spawn(handle_connection(stream, state.clone()));
            }
            Err(error) => {
                eprintln!("HTTP accept failed: {error}");
            }
        }
    }
}

fn standalone_memory() -> io::Result<ShardedMemory> {
    ShardedMemory::for_available_cores(
        NonZeroUsize::new(1024).expect("positive queue capacity"),
        MemoryStoreConfig {
            max_records: 10_000,
            max_cache_entries: 10_000,
            max_vector_dimensions: 4096,
            max_retrieve_limit: 1000,
            hot_tier: Some(HotTierConfig {
                max_record_entries: 1024,
                max_tool_entries: 1024,
                time_to_live: Duration::from_secs(300),
            }),
        },
    )
    .map_err(io::Error::other)
}

/// Production server with bounded connection/request admission, health,
/// metrics, and a graceful stop signal. Closing or sending on `shutdown`
/// stops acceptance; accepted request tasks retain their RAII permits until
/// their responses have been flushed.
pub async fn serve_controlled(
    listen_addr: &str,
    backlog: i32,
    control: HttpControl,
    shutdown: flume::Receiver<()>,
    memory: ShardedMemory,
) -> io::Result<()> {
    let listener =
        TcpListener::bind_with_config(listen_addr, &ListenerOpts::new().backlog(backlog))?;
    let local_addr = listener.local_addr()?;
    let state = ServerState::new(local_addr, memory);
    eprintln!("SQRing production HTTP listening on http://{local_addr}{MCP_ENDPOINT}");

    loop {
        let accepted = monoio::select! {
            accepted = listener.accept() => Some(accepted),
            _ = shutdown.recv_async() => None,
        };
        let Some(accepted) = accepted else {
            return Ok(());
        };
        match accepted {
            Ok((stream, peer_addr)) => match control.admission.try_connection() {
                Some(permit) => {
                    monoio::spawn(handle_controlled_connection(
                        stream,
                        peer_addr,
                        state.clone(),
                        control.clone(),
                        permit,
                    ));
                }
                None => {
                    // Do not create one task per already-rejected socket: the
                    // kernel backlog, rather than heap task growth, is the
                    // final bound during a connection burst.
                    reject_overloaded_connection(stream).await;
                }
            },
            Err(error) => eprintln!("HTTP accept failed: {error}"),
        }
    }
}

async fn reject_overloaded_connection(stream: TcpStream) {
    let mut codec = ServerCodec::new(stream);
    let mut response = plain_response(
        StatusCode::SERVICE_UNAVAILABLE,
        Some(b"overloaded".to_vec()),
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, header::HeaderValue::from_static("1"));
    let _ = codec.send_and_flush(response).await;
}

async fn handle_controlled_connection(
    stream: TcpStream,
    peer_addr: SocketAddr,
    state: ServerState,
    control: HttpControl,
    _connection: ConnectionPermit,
) {
    let started = Instant::now();
    let mut codec = ServerCodec::new(stream);
    let request = match codec.next().await {
        Some(Ok(request)) => request,
        Some(Err(_)) | None => return,
    };
    let path = request.uri().path().to_owned();
    let method = request.method().as_str().to_owned();
    let correlation_id = request
        .headers()
        .get("x-sqring-correlation-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    // The peer-IP budget prevents client-selected agent IDs from bypassing
    // admission, while the separate agent bucket prevents two agents behind
    // one NAT from consuming each other's ordinary per-agent allowance.
    // SQRing currently has no bearer-token authenticator, so no unverified
    // Authorization value is treated as a principal.
    let rate_limit_peer = peer_addr.ip().to_string();
    let rate_limit_agent = request
        .headers()
        .get("x-sqring-agent-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty() && value.len() <= 256)
        .unwrap_or("anonymous")
        .to_owned();
    let span = tracing::info_span!(
        "sqring.http.request",
        correlation_id = %correlation_id,
        method = %method,
        path = %path,
    );
    async move {
        let mut response = if path == LIVENESS_ENDPOINT {
            plain_response(StatusCode::OK, Some(b"live".to_vec()))
        } else if path == READINESS_ENDPOINT {
            if control.ready() {
                plain_response(StatusCode::OK, Some(b"ready".to_vec()))
            } else {
                plain_response(StatusCode::SERVICE_UNAVAILABLE, Some(b"not ready".to_vec()))
            }
        } else if path == METRICS_ENDPOINT {
            // Refresh per-shard lifecycle and queue gauges at scrape time.
            let _ = control.ready();
            match control.metrics.encode() {
                Ok(body) => prometheus_response(body),
                Err(_) => plain_response(StatusCode::INTERNAL_SERVER_ERROR, None),
            }
        } else {
            match control
                .admission
                .run_admitted(async {
                    let decision = control.admission.rate_limit_request_at(
                        &rate_limit_peer,
                        &rate_limit_agent,
                        None,
                        control.elapsed(),
                    );
                    if !decision.allowed {
                        let mut response = plain_response(
                            StatusCode::TOO_MANY_REQUESTS,
                            Some(b"rate limited".to_vec()),
                        );
                        let seconds = decision.retry_after.as_secs().max(1).to_string();
                        if let Ok(value) = seconds.parse() {
                            response.headers_mut().insert(header::RETRY_AFTER, value);
                        }
                        response
                    } else {
                        handle_filled_request(&mut codec, request, &state).await
                    }
                })
                .await
            {
                Some(response) => response,
                None => {
                    let mut response = plain_response(
                        StatusCode::SERVICE_UNAVAILABLE,
                        Some(b"overloaded".to_vec()),
                    );
                    response
                        .headers_mut()
                        .insert(header::RETRY_AFTER, header::HeaderValue::from_static("1"));
                    response
                }
            }
        };
        if let Ok(value) = correlation_id.parse() {
            response
                .headers_mut()
                .insert("x-sqring-correlation-id", value);
        }
        control
            .metrics
            .request_latency
            .with_label_values(&["http", bounded_method_label(&method)])
            .observe(started.elapsed().as_secs_f64());
        let _ = codec.send_and_flush(response).await;
    }
    .instrument(span)
    .await;
}

async fn handle_filled_request(
    codec: &mut ServerCodec<TcpStream>,
    request: Request,
    state: &ServerState,
) -> HttpResponse {
    let oversized = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok())
        .is_some_and(|length| length > MAX_REQUEST_BODY_BYTES);
    if oversized {
        return plain_response(StatusCode::PAYLOAD_TOO_LARGE, None);
    }
    if codec.fill_payload().await.is_err() {
        return json_rpc_error_response(StatusCode::BAD_REQUEST, "Malformed HTTP request body");
    }
    handle_request(request, state).await
}

fn bounded_method_label(method: &str) -> &str {
    match method {
        "GET" => "GET",
        "POST" => "POST",
        "DELETE" => "DELETE",
        _ => "other",
    }
}

fn prometheus_response(body: String) -> HttpResponse {
    let mut response = Response::new(Payload::Fixed(FixedPayload::new(body.into_bytes())));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
    );
    response
}

async fn handle_connection(stream: TcpStream, state: ServerState) {
    let mut codec = ServerCodec::new(stream);
    let request = match codec.next().await {
        Some(Ok(request)) => request,
        Some(Err(_)) | None => return,
    };

    let oversized = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok())
        .is_some_and(|length| length > MAX_REQUEST_BODY_BYTES);

    let response = if oversized {
        plain_response(StatusCode::PAYLOAD_TOO_LARGE, None)
    } else if codec.fill_payload().await.is_err() {
        json_rpc_error_response(StatusCode::BAD_REQUEST, "Malformed HTTP request body")
    } else {
        handle_request(request, &state).await
    };

    let _ = codec.send_and_flush(response).await;
}

async fn handle_request(request: Request, state: &ServerState) -> HttpResponse {
    let (parts, payload) = request.into_parts();

    if parts.uri.path() != MCP_ENDPOINT {
        return plain_response(StatusCode::NOT_FOUND, None);
    }
    if !origin_is_allowed(&parts, state) {
        return plain_response(StatusCode::FORBIDDEN, None);
    }

    match parts.method.clone() {
        Method::POST => handle_post(parts, payload, state).await,
        Method::GET => handle_get(parts, state),
        Method::DELETE => handle_delete(parts, state),
        _ => plain_response(StatusCode::METHOD_NOT_ALLOWED, None),
    }
}

async fn handle_post(parts: Parts, payload: Payload, state: &ServerState) -> HttpResponse {
    if !accepts(&parts, "application/json") || !accepts(&parts, "text/event-stream") {
        return plain_response(StatusCode::NOT_ACCEPTABLE, None);
    }
    if !is_json_content_type(&parts) {
        return plain_response(StatusCode::UNSUPPORTED_MEDIA_TYPE, None);
    }

    let body = match collect_body(payload).await {
        Ok(body) => body,
        Err(BodyReadError::Malformed) => {
            return json_rpc_error_response(StatusCode::BAD_REQUEST, "Malformed HTTP request body")
        }
        Err(BodyReadError::TooLarge) => return plain_response(StatusCode::PAYLOAD_TOO_LARGE, None),
    };
    let message = match parse_json_rpc(&body) {
        Ok(message) => message,
        Err(error) => return json_rpc_error_response(StatusCode::BAD_REQUEST, error),
    };

    #[cfg(feature = "code-mode-modern-http")]
    if state.modern_fixture && modern::is_candidate(&parts.headers, &message) {
        return modern::handle(&parts.headers, &message, state).await;
    }

    if contains_initialize(&message) {
        if parts.headers.contains_key("mcp-session-id") {
            return plain_response(StatusCode::BAD_REQUEST, None);
        }
        let Some(protocol_version) =
            initialization_http_protocol_version(&message).map(str::to_owned)
        else {
            return json_rpc_error_response(
                StatusCode::BAD_REQUEST,
                "Streamable HTTP requires a supported protocolVersion",
            );
        };

        let mut response = match dispatch_json_rpc(message, &protocol_version, state).await {
            (DispatchResult::Json, response) => json_response(response),
            (DispatchResult::Accepted, _) => {
                return json_rpc_error_response(StatusCode::BAD_REQUEST, "Initialize needs an id")
            }
        };
        let session_id = state.create_session(&protocol_version);
        response.headers_mut().insert(
            "mcp-session-id",
            session_id
                .parse()
                .expect("UUIDs are valid HTTP header values"),
        );
        return response;
    }

    let protocol_version = match required_session(&parts, state) {
        Ok(protocol_version) => protocol_version,
        Err(status) => return plain_response(status, None),
    };

    match dispatch_json_rpc(message, &protocol_version, state).await {
        (DispatchResult::Accepted, _) => plain_response(StatusCode::ACCEPTED, None),
        (DispatchResult::Json, response) => json_response(response),
    }
}

fn handle_get(parts: Parts, state: &ServerState) -> HttpResponse {
    if !accepts(&parts, "text/event-stream") {
        return plain_response(StatusCode::NOT_ACCEPTABLE, None);
    }
    if let Err(response) = required_session(&parts, state) {
        return plain_response(response, None);
    }
    sse_response(state)
}

fn handle_delete(parts: Parts, state: &ServerState) -> HttpResponse {
    if let Err(status) = required_session(&parts, state) {
        return plain_response(status, None);
    }
    let session_id = match required_session_id(&parts, state) {
        Ok(session_id) => session_id,
        Err(status) => return plain_response(status, None),
    };
    if state.delete_session(session_id) {
        plain_response(StatusCode::NO_CONTENT, None)
    } else {
        plain_response(StatusCode::NOT_FOUND, None)
    }
}

fn origin_is_allowed(parts: &Parts, state: &ServerState) -> bool {
    parts
        .headers
        .get(header::ORIGIN)
        .map(|origin| {
            origin
                .to_str()
                .is_ok_and(|origin| state.allowed_origins.contains(origin))
        })
        .unwrap_or(true)
}

fn accepts(parts: &Parts, expected: &str) -> bool {
    parts
        .headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .map(|value| value.trim().split(';').next().unwrap_or_default())
                .any(|value| value.eq_ignore_ascii_case(expected))
        })
}

fn is_json_content_type(parts: &Parts) -> bool {
    parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
        })
}

fn required_session(parts: &Parts, state: &ServerState) -> Result<String, StatusCode> {
    let session_id = required_session_id(parts, state)?;
    let protocol_version = state
        .session_protocol(session_id)
        .ok_or(StatusCode::NOT_FOUND)?;
    if [
        ProtocolVersion::V_2025_06_18.as_str(),
        ProtocolVersion::V_2025_11_25.as_str(),
    ]
    .contains(&protocol_version.as_str())
        && parts
            .headers
            .get("mcp-protocol-version")
            .and_then(|value| value.to_str().ok())
            != Some(protocol_version.as_str())
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(protocol_version)
}

fn required_session_id<'a>(parts: &'a Parts, state: &ServerState) -> Result<&'a str, StatusCode> {
    let Some(session_id) = parts
        .headers
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
    else {
        return Err(StatusCode::BAD_REQUEST);
    };
    if state.session_protocol(session_id).is_some() {
        Ok(session_id)
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}

async fn collect_body(payload: Payload) -> Result<Vec<u8>, BodyReadError> {
    let mut result = Vec::new();
    match payload {
        Payload::None => {}
        Payload::Fixed(mut payload) => match payload.next().await {
            Some(Ok(bytes)) => append_body_chunk(&mut result, bytes.as_ref())?,
            Some(Err(_)) | None => return Err(BodyReadError::Malformed),
        },
        Payload::Stream(mut payload) => {
            while let Some(chunk) = payload.next().await {
                match chunk {
                    Ok(bytes) => append_body_chunk(&mut result, bytes.as_ref())?,
                    Err(_) => return Err(BodyReadError::Malformed),
                }
            }
        }
    }
    Ok(result)
}

fn append_body_chunk(result: &mut Vec<u8>, chunk: &[u8]) -> Result<(), BodyReadError> {
    if result.len().saturating_add(chunk.len()) > MAX_REQUEST_BODY_BYTES {
        return Err(BodyReadError::TooLarge);
    }
    result.extend_from_slice(chunk);
    Ok(())
}

fn is_initialize(message: &Value) -> bool {
    message
        .as_object()
        .and_then(|message| message.get("method"))
        .and_then(Value::as_str)
        == Some("initialize")
}

fn contains_initialize(message: &Value) -> bool {
    match message {
        Value::Array(messages) => messages.iter().any(is_initialize),
        _ => is_initialize(message),
    }
}

fn initialization_http_protocol_version(message: &Value) -> Option<&str> {
    match message {
        Value::Array(messages) => {
            let mut versions = messages
                .iter()
                .filter(|message| is_initialize(message))
                .map(initialization_version);
            let first = versions.next()??;
            versions
                .all(|version| version == Some(first))
                .then_some(first)
        }
        _ => initialization_version(message),
    }
}

fn initialization_version(message: &Value) -> Option<&str> {
    let version = message
        .pointer("/params/protocolVersion")
        .and_then(Value::as_str)?;
    [
        ProtocolVersion::V_2025_03_26.as_str(),
        ProtocolVersion::V_2025_06_18.as_str(),
        ProtocolVersion::V_2025_11_25.as_str(),
    ]
    .contains(&version)
    .then_some(version)
}

/// Parses and validates the JSON-RPC envelope before it reaches the shared
/// dispatcher. This function is deliberately synchronous so random byte input
/// can be property-tested without entering an async runtime.
pub(crate) fn parse_json_rpc(body: &[u8]) -> Result<Value, &'static str> {
    let message: Value = serde_json::from_slice(body).map_err(|_| mcp::MALFORMED_JSON)?;
    match &message {
        Value::Object(_) if mcp::is_valid_json_rpc_message(&message) => Ok(message),
        Value::Array(messages)
            if !messages.is_empty() && messages.iter().all(mcp::is_valid_json_rpc_message) =>
        {
            Ok(message)
        }
        _ => Err(mcp::INVALID_JSON_RPC_REQUEST),
    }
}

async fn dispatch_json_rpc(
    message: Value,
    protocol_version: &str,
    state: &ServerState,
) -> (DispatchResult, Value) {
    match message {
        Value::Array(messages) => {
            let mut responses = Vec::new();
            for message in messages {
                if let Some(response) =
                    dispatch_single_json_rpc(message, protocol_version, state).await
                {
                    responses.push(response);
                }
            }
            if responses.is_empty() {
                (DispatchResult::Accepted, Value::Null)
            } else {
                (DispatchResult::Json, Value::Array(responses))
            }
        }
        message => match dispatch_single_json_rpc(message, protocol_version, state).await {
            Some(response) => (DispatchResult::Json, response),
            None => (DispatchResult::Accepted, Value::Null),
        },
    }
}

async fn dispatch_single_json_rpc(
    message: Value,
    protocol_version: &str,
    state: &ServerState,
) -> Option<Value> {
    if is_json_rpc_response(&message) {
        return None;
    }
    let is_notification = message.get("id").is_none();
    if message.get("method").and_then(Value::as_str) == Some("tools/call") {
        if let Some(name) = message.pointer("/params/name").and_then(Value::as_str) {
            if native_memory::is_native_tool(name) {
                let arguments = message
                    .pointer("/params/arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let result = native_memory::execute(&state.memory, name, &arguments).await;
                return (!is_notification)
                    .then(|| json!({"jsonrpc":"2.0", "id":message["id"], "result":result}));
            }
        }
    }
    let serialized = serde_json::to_string(&message).expect("JSON values serialize");
    let mut response = mcp::handle_request_with_protocol(&serialized, protocol_version).await;
    if message.get("method").and_then(Value::as_str) == Some("tools/list") {
        if let Some(tools) = response
            .as_mut()
            .and_then(|response| response.pointer_mut("/result/tools"))
            .and_then(Value::as_array_mut)
        {
            tools.extend(state.native_tools.iter().cloned());
        }
    }
    if is_notification {
        return None;
    }
    match response {
        Some(response) => Some(response),
        None => Some(json!({
            "jsonrpc": "2.0",
            "id": message.get("id").cloned().unwrap_or(Value::Null),
            "error": {
                "code": -32600,
                "message": "Invalid Request"
            }
        })),
    }
}

fn is_json_rpc_response(message: &Value) -> bool {
    message.get("method").is_none()
        && message.get("id").is_some()
        && (message.get("result").is_some() || message.get("error").is_some())
}

fn json_response(body: Value) -> HttpResponse {
    json_response_with_status(StatusCode::OK, body)
}

fn json_response_with_status(status: StatusCode, body: Value) -> HttpResponse {
    let serialized = serde_json::to_vec(&body).expect("JSON values serialize");
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONNECTION, "close")
        .body(Payload::Fixed(FixedPayload::new(serialized)))
        .expect("static HTTP response is valid")
}

fn json_rpc_error_response(status: StatusCode, message: &'static str) -> HttpResponse {
    let serialized =
        serde_json::to_vec(&mcp::json_rpc_input_error(message)).expect("JSON values serialize");
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONNECTION, "close")
        .body(Payload::Fixed(FixedPayload::new(serialized)))
        .expect("static HTTP response is valid")
}

fn plain_response(status: StatusCode, body: Option<Vec<u8>>) -> HttpResponse {
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONNECTION, "close");
    if let Some(body) = body {
        builder = builder.header(header::CONTENT_TYPE, "text/plain; charset=utf-8");
        builder
            .body(Payload::Fixed(FixedPayload::new(body)))
            .expect("static HTTP response is valid")
    } else {
        builder
            .body(Payload::None)
            .expect("static HTTP response is valid")
    }
}

fn sse_response(state: &ServerState) -> HttpResponse {
    let (payload, mut sender) = stream_payload_pair::<Vec<u8>, HttpError>();
    let lease = state.start_sse_stream();
    sender.feed_data(Some(b": keepalive\n\n".to_vec()));
    monoio::spawn(async move {
        sleep(SSE_STREAM_LIFETIME).await;
        sender.feed_data(None);
        drop(lease);
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::CONNECTION, "close")
        .body(Payload::Stream(payload))
        .expect("static HTTP response is valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::production::{AdmissionController, AppMetrics, DeploymentConfig, HttpControl};
    use futures_lite::future::block_on;
    use proptest::prelude::*;
    use sqring_memory::{MemoryStoreConfig, RecordInput};
    use sqring_shard::{ShardConfig, ShardError, ShardId, ShardedMemory};
    use std::{
        io::{Read, Write},
        net::{SocketAddr, TcpListener as StdTcpListener, TcpStream as StdTcpStream},
        num::NonZeroUsize,
        sync::Arc,
        thread,
        time::{Duration as StdDuration, Instant as StdInstant},
    };
    use time::OffsetDateTime;

    const NEAR_VALID_REQUEST: &[u8] =
        br#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;

    fn corrupt_near_valid_request(index: usize, replacement: u8) -> Vec<u8> {
        let mut bytes = NEAR_VALID_REQUEST.to_vec();
        bytes[index] = replacement;
        bytes
    }

    fn reserve_address() -> SocketAddr {
        StdTcpListener::bind("127.0.0.1:0")
            .expect("test address binds")
            .local_addr()
            .expect("test address is available")
    }

    fn readiness_status(address: SocketAddr) -> u16 {
        let deadline = StdInstant::now() + StdDuration::from_secs(5);
        loop {
            match StdTcpStream::connect_timeout(&address, StdDuration::from_millis(100)) {
                Ok(mut stream) => {
                    stream
                        .set_read_timeout(Some(StdDuration::from_secs(2)))
                        .expect("read timeout is configured");
                    write!(
                        stream,
                        "GET {READINESS_ENDPOINT} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
                    )
                    .expect("readiness request writes");
                    let mut response = String::new();
                    stream
                        .read_to_string(&mut response)
                        .expect("readiness response reads");
                    return response
                        .split_whitespace()
                        .nth(1)
                        .expect("readiness response has status")
                        .parse()
                        .expect("readiness status is numeric");
                }
                Err(_) if StdInstant::now() < deadline => thread::yield_now(),
                Err(error) => panic!("readiness endpoint did not accept: {error}"),
            }
        }
    }

    fn wait_for_admission_counts(
        admission: &AdmissionController,
        expected: (usize, usize),
        run: usize,
        phase: &str,
    ) {
        let deadline = StdInstant::now() + StdDuration::from_secs(2);
        while admission.counts() != expected {
            assert!(
                StdInstant::now() < deadline,
                "run {run}: {phase} counts stayed {:?}, expected {expected:?}",
                admission.counts()
            );
            thread::yield_now();
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn arbitrary_http_bodies_return_a_finite_parse_outcome(
            bytes in prop::collection::vec(any::<u8>(), 0..4096),
        ) {
            let result = parse_json_rpc(&bytes);
            prop_assert!(matches!(
                result,
                Ok(_) | Err(mcp::MALFORMED_JSON) | Err(mcp::INVALID_JSON_RPC_REQUEST)
            ));
        }

        #[test]
        fn corrupted_near_valid_http_envelopes_return_a_finite_parse_outcome(
            index in 0..NEAR_VALID_REQUEST.len(),
            replacement in any::<u8>(),
        ) {
            let bytes = corrupt_near_valid_request(index, replacement);
            let result = parse_json_rpc(&bytes);
            prop_assert!(matches!(
                result,
                Ok(_) | Err(mcp::MALFORMED_JSON) | Err(mcp::INVALID_JSON_RPC_REQUEST)
            ));
        }
    }

    #[test]
    fn json_rpc_parser_rejects_structurally_invalid_messages() {
        assert_eq!(
            parse_json_rpc(br#"{"jsonrpc":"2.0"}"#),
            Err(mcp::INVALID_JSON_RPC_REQUEST)
        );
        assert_eq!(parse_json_rpc(br#"[]"#), Err(mcp::INVALID_JSON_RPC_REQUEST));
        assert_eq!(parse_json_rpc(b"not-json"), Err(mcp::MALFORMED_JSON));
    }

    #[monoio::test_all(enable_timer = true)]
    async fn idle_sse_stream_releases_its_server_lease_after_the_bounded_lifetime() {
        let state = ServerState::new(
            "127.0.0.1:3000".parse().unwrap(),
            standalone_memory().unwrap(),
        );
        let _response = sse_response(&state);
        assert_eq!(state.active_sse_stream_count(), 1);

        sleep(SSE_STREAM_LIFETIME + Duration::from_millis(100)).await;
        assert_eq!(state.active_sse_stream_count(), 0);
    }

    #[test]
    fn shard_panic_releases_admission_and_readiness_tracks_100_restarts() {
        const RUNS: usize = 100;
        let address = reserve_address();
        let config: DeploymentConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "listen": address.to_string(),
            "max_connections": 8,
            "max_in_flight_requests": 1
        }))
        .expect("test deployment config is valid");
        config.validate().expect("test deployment config validates");
        let metrics = AppMetrics::new().expect("metrics register");
        let admission = AdmissionController::new(&config, metrics.clone());
        let shards = ShardedMemory::new(ShardConfig {
            shard_count: NonZeroUsize::new(1).unwrap(),
            queue_capacity: NonZeroUsize::new(8).unwrap(),
            capacity_limits: Default::default(),
            memory: MemoryStoreConfig {
                max_records: 8,
                max_cache_entries: 8,
                max_vector_dimensions: 8,
                max_retrieve_limit: 8,
                hot_tier: None,
            },
        })
        .expect("single test shard starts");
        let health_shards = shards.clone();
        let control = HttpControl::new(
            metrics.clone(),
            admission.clone(),
            Arc::new(move || {
                health_shards
                    .snapshot(ShardId(0))
                    .is_ok_and(|snapshot| snapshot.ready)
            }),
        );
        let (shutdown_tx, shutdown_rx) = flume::bounded(1);
        let (server_done_tx, server_done_rx) = std::sync::mpsc::sync_channel(1);
        let server_shards = shards.clone();
        let server = thread::spawn(move || {
            let mut runtime = monoio::RuntimeBuilder::<monoio::FusionDriver>::new()
                .build()
                .expect("HTTP test runtime builds");
            let result = runtime.block_on(serve_controlled(
                &address.to_string(),
                8,
                control,
                shutdown_rx,
                server_shards,
            ));
            let _ = server_done_tx.send(result);
        });
        assert_eq!(readiness_status(address), 200);
        wait_for_admission_counts(&admission, (0, 0), 0, "startup readiness");

        let mut passed = 0_usize;
        for run in 0..RUNS {
            assert_eq!(admission.counts(), (0, 0), "run {run}: dirty baseline");
            assert_eq!(metrics.in_flight.get(), 0, "run {run}: dirty gauge");
            let before = shards.snapshot(ShardId(0)).expect("victim exists");
            let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
            let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
            let (restart_entered_tx, restart_entered_rx) = std::sync::mpsc::sync_channel(1);
            let (restart_release_tx, restart_release_rx) = std::sync::mpsc::sync_channel(1);
            let (fault_done_tx, fault_done_rx) = std::sync::mpsc::sync_channel(1);
            let fault_shards = shards.clone();
            let fault_admission = admission.clone();
            let fault = thread::spawn(move || {
                let result = block_on(fault_admission.run_admitted(
                    fault_shards.record_then_panic_with_restart_pause(
                        RecordInput::new("chaos-agent", format!("run-{run}")),
                        OffsetDateTime::UNIX_EPOCH,
                        entered_tx,
                        release_rx,
                        restart_entered_tx,
                        restart_release_rx,
                    ),
                ));
                let _ = fault_done_tx.send(result);
            });

            let observed = entered_rx
                .recv_timeout(StdDuration::from_secs(5))
                .unwrap_or_else(|error| panic!("run {run}: fault did not enter: {error}"));
            assert_eq!(observed.generation, before.generation, "run {run}");
            assert_eq!(admission.counts(), (0, 1), "run {run}: permit absent");
            assert_eq!(metrics.in_flight.get(), 1, "run {run}: gauge absent");

            release_tx.send(()).expect("fault is released");
            restart_entered_rx
                .recv_timeout(StdDuration::from_secs(5))
                .unwrap_or_else(|error| panic!("run {run}: restart did not pause: {error}"));
            let result = fault_done_rx
                .recv_timeout(StdDuration::from_secs(5))
                .unwrap_or_else(|error| panic!("run {run}: caller did not finish: {error}"));
            assert_eq!(
                result,
                Some(Err(ShardError::ShardPanicked {
                    shard: ShardId(0),
                    generation: before.generation,
                })),
                "run {run}"
            );
            assert_eq!(admission.counts(), (0, 0), "run {run}: permit leaked");
            assert_eq!(metrics.in_flight.get(), 0, "run {run}: gauge leaked");
            assert_eq!(readiness_status(address), 503, "run {run}: false-ready");
            wait_for_admission_counts(&admission, (0, 0), run, "not-ready health");

            restart_release_tx.send(()).expect("restart is released");
            let after = shards
                .wait_for_generation_blocking(
                    ShardId(0),
                    before.generation + 1,
                    StdDuration::from_secs(5),
                )
                .unwrap_or_else(|error| panic!("run {run}: restart failed: {error}"));
            assert_eq!(after.generation, before.generation + 1, "run {run}");
            assert!(after.ready, "run {run}: replacement is not ready");
            assert_eq!(readiness_status(address), 200, "run {run}: no recovery");
            wait_for_admission_counts(&admission, (0, 0), run, "ready health");
            fault
                .join()
                .unwrap_or_else(|_| panic!("run {run}: caller thread panicked"));
            passed += 1;
        }
        eprintln!("GOAL8_SHARD_PANIC_ADMISSION {passed}/{RUNS} passed without retries");
        assert_eq!(passed, RUNS);

        shutdown_tx.send(()).expect("HTTP shutdown is delivered");
        server_done_rx
            .recv_timeout(StdDuration::from_secs(5))
            .expect("HTTP server stops before watchdog")
            .expect("HTTP server exits cleanly");
        server.join().expect("HTTP server thread joins");
    }
}
