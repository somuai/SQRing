use crate::mcp;
use http::{header, request::Parts, Method, StatusCode};
use monoio::{
    io::{sink::SinkExt, stream::Stream},
    net::{TcpListener, TcpStream},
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
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    io,
    net::SocketAddr,
    rc::Rc,
};
use uuid::Uuid;

pub const MCP_ENDPOINT: &str = "/mcp";
pub const MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024;
const SSE_STREAM_LIFETIME: Duration = Duration::from_millis(250);

type HttpResponse = Response<Payload<Vec<u8>>>;

#[derive(Clone)]
struct ServerState {
    sessions: Rc<RefCell<HashSet<String>>>,
    allowed_origins: Rc<HashSet<String>>,
    active_sse_streams: Rc<Cell<usize>>,
}

impl ServerState {
    fn new(local_addr: SocketAddr) -> Self {
        let port = local_addr.port();
        Self {
            sessions: Rc::new(RefCell::new(HashSet::new())),
            allowed_origins: Rc::new(HashSet::from([
                format!("http://127.0.0.1:{port}"),
                format!("http://localhost:{port}"),
            ])),
            active_sse_streams: Rc::new(Cell::new(0)),
        }
    }

    fn create_session(&self) -> String {
        let session_id = Uuid::new_v4().to_string();
        self.sessions.borrow_mut().insert(session_id.clone());
        session_id
    }

    fn contains_session(&self, session_id: &str) -> bool {
        self.sessions.borrow().contains(session_id)
    }

    fn delete_session(&self, session_id: &str) -> bool {
        self.sessions.borrow_mut().remove(session_id)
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

/// Serves the Streamable HTTP endpoint on the current monoio runtime.
///
/// The listener is deliberately loopback-only by default; callers can opt into
/// another address explicitly, but the Origin policy remains local to this
/// goal's unauthenticated transport.
pub async fn serve(listen_addr: &str) -> io::Result<()> {
    let listener = TcpListener::bind(listen_addr)?;
    let local_addr = listener.local_addr()?;
    let state = ServerState::new(local_addr);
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
        Err(response) => return response,
    };
    let message = match parse_json_rpc(&body) {
        Ok(message) => message,
        Err(error) => return json_rpc_error_response(StatusCode::BAD_REQUEST, error),
    };

    if contains_initialize(&message) {
        if parts.headers.contains_key("mcp-session-id") {
            return plain_response(StatusCode::BAD_REQUEST, None);
        }
        if !initializations_use_http_protocol_version(&message) {
            return json_rpc_error_response(
                StatusCode::BAD_REQUEST,
                "Streamable HTTP requires protocolVersion 2025-03-26",
            );
        }

        let mut response = match dispatch_json_rpc(message).await {
            (DispatchResult::Json, response) => json_response(response),
            (DispatchResult::Accepted, _) => {
                return json_rpc_error_response(StatusCode::BAD_REQUEST, "Initialize needs an id")
            }
        };
        let session_id = state.create_session();
        response.headers_mut().insert(
            "mcp-session-id",
            session_id
                .parse()
                .expect("UUIDs are valid HTTP header values"),
        );
        return response;
    }

    match required_session(&parts, state) {
        Ok(_) => {}
        Err(status) => return plain_response(status, None),
    }

    match dispatch_json_rpc(message).await {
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
    let session_id = match required_session(&parts, state) {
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

fn required_session<'a>(parts: &'a Parts, state: &ServerState) -> Result<&'a str, StatusCode> {
    let Some(session_id) = parts
        .headers
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
    else {
        return Err(StatusCode::BAD_REQUEST);
    };
    if state.contains_session(session_id) {
        Ok(session_id)
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}

async fn collect_body(payload: Payload) -> Result<Vec<u8>, HttpResponse> {
    let mut result = Vec::new();
    match payload {
        Payload::None => {}
        Payload::Fixed(mut payload) => match payload.next().await {
            Some(Ok(bytes)) => append_body_chunk(&mut result, bytes.as_ref())
                .map_err(|status| plain_response(status, None))?,
            Some(Err(_)) | None => {
                return Err(json_rpc_error_response(
                    StatusCode::BAD_REQUEST,
                    "Malformed HTTP request body",
                ))
            }
        },
        Payload::Stream(mut payload) => {
            while let Some(chunk) = payload.next().await {
                match chunk {
                    Ok(bytes) => append_body_chunk(&mut result, bytes.as_ref())
                        .map_err(|status| plain_response(status, None))?,
                    Err(_) => {
                        return Err(json_rpc_error_response(
                            StatusCode::BAD_REQUEST,
                            "Malformed HTTP request body",
                        ))
                    }
                }
            }
        }
    }
    Ok(result)
}

fn append_body_chunk(result: &mut Vec<u8>, chunk: &[u8]) -> Result<(), StatusCode> {
    if result.len().saturating_add(chunk.len()) > MAX_REQUEST_BODY_BYTES {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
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

fn initializations_use_http_protocol_version(message: &Value) -> bool {
    match message {
        Value::Array(messages) => messages
            .iter()
            .filter(|message| is_initialize(message))
            .all(uses_http_protocol_version),
        _ => uses_http_protocol_version(message),
    }
}

fn uses_http_protocol_version(message: &Value) -> bool {
    message
        .pointer("/params/protocolVersion")
        .and_then(Value::as_str)
        == Some(ProtocolVersion::V_2025_03_26.as_str())
}

/// Parses and validates the JSON-RPC envelope before it reaches the shared
/// dispatcher. This function is deliberately synchronous so random byte input
/// can be property-tested without entering an async runtime.
pub(crate) fn parse_json_rpc(body: &[u8]) -> Result<Value, &'static str> {
    let message: Value = serde_json::from_slice(body).map_err(|_| "Malformed JSON")?;
    match &message {
        Value::Object(_) if is_valid_json_rpc_message(&message) => Ok(message),
        Value::Array(messages)
            if !messages.is_empty() && messages.iter().all(is_valid_json_rpc_message) =>
        {
            Ok(message)
        }
        _ => Err("Invalid JSON-RPC request"),
    }
}

fn is_valid_json_rpc_message(message: &Value) -> bool {
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return false;
    }
    message.get("method").and_then(Value::as_str).is_some()
        || (message.get("id").is_some()
            && (message.get("result").is_some() || message.get("error").is_some()))
}

async fn dispatch_json_rpc(message: Value) -> (DispatchResult, Value) {
    match message {
        Value::Array(messages) => {
            let mut responses = Vec::new();
            for message in messages {
                if let Some(response) = dispatch_single_json_rpc(message).await {
                    responses.push(response);
                }
            }
            if responses.is_empty() {
                (DispatchResult::Accepted, Value::Null)
            } else {
                (DispatchResult::Json, Value::Array(responses))
            }
        }
        message => match dispatch_single_json_rpc(message).await {
            Some(response) => (DispatchResult::Json, response),
            None => (DispatchResult::Accepted, Value::Null),
        },
    }
}

async fn dispatch_single_json_rpc(message: Value) -> Option<Value> {
    if is_json_rpc_response(&message) {
        return None;
    }
    let is_notification = message.get("id").is_none();
    let serialized = serde_json::to_string(&message).expect("JSON values serialize");
    let response =
        mcp::handle_request_with_protocol(&serialized, ProtocolVersion::V_2025_03_26.as_str())
            .await;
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
    let serialized = serde_json::to_vec(&body).expect("JSON values serialize");
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONNECTION, "close")
        .body(Payload::Fixed(FixedPayload::new(serialized)))
        .expect("static HTTP response is valid")
}

fn json_rpc_error_response(status: StatusCode, message: &'static str) -> HttpResponse {
    let body = json!({
        "jsonrpc": "2.0",
        "id": Value::Null,
        "error": {
            "code": -32600,
            "message": message,
        }
    });
    let serialized = serde_json::to_vec(&body).expect("JSON values serialize");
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
    use proptest::prelude::*;

    const NEAR_VALID_REQUEST: &[u8] =
        br#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;

    fn corrupt_near_valid_request(index: usize, replacement: u8) -> Vec<u8> {
        let mut bytes = NEAR_VALID_REQUEST.to_vec();
        bytes[index] = replacement;
        bytes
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
                Ok(_) | Err("Malformed JSON") | Err("Invalid JSON-RPC request")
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
                Ok(_) | Err("Malformed JSON") | Err("Invalid JSON-RPC request")
            ));
        }
    }

    #[test]
    fn json_rpc_parser_rejects_structurally_invalid_messages() {
        assert_eq!(
            parse_json_rpc(br#"{"jsonrpc":"2.0"}"#),
            Err("Invalid JSON-RPC request")
        );
        assert_eq!(parse_json_rpc(br#"[]"#), Err("Invalid JSON-RPC request"));
        assert_eq!(parse_json_rpc(b"not-json"), Err("Malformed JSON"));
    }

    #[monoio::test_all(enable_timer = true)]
    async fn idle_sse_stream_releases_its_server_lease_after_the_bounded_lifetime() {
        let state = ServerState::new("127.0.0.1:3000".parse().unwrap());
        let _response = sse_response(&state);
        assert_eq!(state.active_sse_stream_count(), 1);

        sleep(SSE_STREAM_LIFETIME + Duration::from_millis(100)).await;
        assert_eq!(state.active_sse_stream_count(), 0);
    }
}
