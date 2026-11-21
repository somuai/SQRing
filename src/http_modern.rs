//! Experimental 2026-07-28 wire subset for the ephemeral loopback fixture.
use super::{json_response_with_status, native_memory, HttpResponse, ServerState};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use http::{HeaderMap, StatusCode};
use serde_json::{json, Value};

const VERSION: &str = "2026-07-28";
const META_VERSION: &str = "/params/_meta/io.modelcontextprotocol~1protocolVersion";
const META_CAPS: &str = "/params/_meta/io.modelcontextprotocol~1clientCapabilities";
const TOOL: &str = "memory_retrieve";
const AGENT: &str = "compat-only";

pub(super) fn is_candidate(headers: &HeaderMap, body: &Value) -> bool {
    headers.contains_key("mcp-method")
        || body.pointer(META_VERSION).is_some()
        || headers
            .get_all("mcp-protocol-version")
            .iter()
            .any(|value| value == VERSION)
}

fn one_header<'a>(headers: &'a HeaderMap, key: &str) -> Option<&'a str> {
    let all = headers.get_all(key);
    let mut iter = all.iter();
    let header = iter.next()?.to_str().ok()?;
    iter.next().is_none().then_some(header)
}

fn name_matches(header: Option<&str>, expected: &str) -> bool {
    let Some(value) = header else { return false };
    if let Some(encoded) = value
        .strip_prefix("=?base64?")
        .and_then(|rest| rest.strip_suffix("?="))
    {
        return STANDARD
            .decode(encoded)
            .is_ok_and(|bytes| bytes == expected.as_bytes());
    }
    value == expected
}

fn error(id: &Value, status: StatusCode, code: i32, message: &str) -> HttpResponse {
    json_response_with_status(
        status,
        json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}),
    )
}

pub(super) async fn handle(headers: &HeaderMap, body: &Value, state: &ServerState) -> HttpResponse {
    let Some(id) = body
        .get("id")
        .filter(|v| v.is_string() || v.is_i64() || v.is_u64())
    else {
        return error(
            &Value::Null,
            StatusCode::BAD_REQUEST,
            -32600,
            "Expected one request",
        );
    };
    let Some(method) = body.get("method").and_then(Value::as_str) else {
        return error(
            id,
            StatusCode::BAD_REQUEST,
            -32600,
            "Expected a request method",
        );
    };
    let version = body.pointer(META_VERSION).and_then(Value::as_str);
    let name = match method {
        "tools/call" | "prompts/get" => body.pointer("/params/name").and_then(Value::as_str),
        "resources/read" => body.pointer("/params/uri").and_then(Value::as_str),
        _ => None,
    };
    if headers.contains_key("mcp-session-id")
        || one_header(headers, "mcp-method") != Some(method)
        || one_header(headers, "mcp-protocol-version").is_none()
        || (version.is_some() && one_header(headers, "mcp-protocol-version") != version)
        || (matches!(method, "tools/call" | "prompts/get" | "resources/read")
            && !name.is_some_and(|target| name_matches(one_header(headers, "mcp-name"), target)))
    {
        return error(id, StatusCode::BAD_REQUEST, -32020, "Header mismatch");
    }
    let Some(version) = version.filter(|_| body.pointer(META_CAPS).is_some_and(Value::is_object))
    else {
        return error(
            id,
            StatusCode::BAD_REQUEST,
            -32602,
            "Invalid request metadata",
        );
    };
    if version != VERSION {
        return json_response_with_status(
            StatusCode::BAD_REQUEST,
            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32022,
                "message":"Unsupported protocol version",
                "data":{"supported":[VERSION],"requested":version}}}),
        );
    }
    let mut result = match method {
        "server/discover" => json!({"supportedVersions":[VERSION],"capabilities":{"tools":{}}}),
        "ping" => json!({}),
        "tools/list" => {
            if body.pointer("/params/cursor").is_some() {
                return error(id, StatusCode::BAD_REQUEST, -32602, "Unexpected cursor");
            }
            json!({"tools":[{
                "name":TOOL, "description":"Read synthetic compatibility memory.",
                "annotations":{"readOnlyHint":true},
                "inputSchema":{"type":"object","properties":{"agent_id":{"const":AGENT},
                    "limit":{"const":1}},"required":["agent_id","limit"],"additionalProperties":false}
            }]})
        }
        "tools/call" => {
            let args = json!({"agent_id":AGENT,"limit":1});
            if name != Some(TOOL) || body.pointer("/params/arguments") != Some(&args) {
                return error(
                    id,
                    StatusCode::BAD_REQUEST,
                    -32602,
                    "Read-only fixture arguments required",
                );
            }
            native_memory::execute(&state.memory, TOOL, &args).await
        }
        _ => return error(id, StatusCode::NOT_FOUND, -32601, "Method not found"),
    };
    if matches!(method, "server/discover" | "tools/list") {
        result["ttlMs"] = json!(0);
        result["cacheScope"] = json!("private");
    }
    result["resultType"] = json!("complete");
    result["_meta"] = json!({"io.modelcontextprotocol/serverInfo":{
        "name":"sqring-modern-fixture","version":env!("CARGO_PKG_VERSION")
    }});
    json_response_with_status(
        StatusCode::OK,
        json!({"jsonrpc":"2.0","id":id,"result":result}),
    )
}
