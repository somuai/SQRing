use crate::bench::run_benchmark;
use crate::resp::RespClient;
use serde_json::{json, Value};

/// The established stdio contract. Streamable HTTP deliberately negotiates a
/// newer protocol revision in `crate::http` because it did not exist in this
/// revision.
pub const STDIO_PROTOCOL_VERSION: &str = "2024-11-05";

pub async fn handle_request(req_str: &str) -> Option<Value> {
    handle_request_with_protocol(req_str, STDIO_PROTOCOL_VERSION).await
}

pub async fn handle_request_with_protocol(req_str: &str, protocol_version: &str) -> Option<Value> {
    let req = parse_stdio_line(req_str).ok()?;

    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|m| m.as_str())?;

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": protocol_version,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "iouring-mcp-redis",
                    "version": "0.1.0"
                }
            }
        })),
        "notifications/initialized" => None,
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "redis_set",
                        "description": "SET key value (io_uring backend)",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "key": { "type": "string" },
                                "value": { "type": "string" }
                            },
                            "required": ["key", "value"]
                        }
                    },
                    {
                        "name": "redis_get",
                        "description": "GET key (io_uring backend)",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "key": { "type": "string" }
                            },
                            "required": ["key"]
                        }
                    },
                    {
                        "name": "redis_del",
                        "description": "DEL key (io_uring backend)",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "key": { "type": "string" }
                            },
                            "required": ["key"]
                        }
                    },
                    {
                        "name": "redis_hset",
                        "description": "HSET key field value (io_uring backend)",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "key": { "type": "string" },
                                "field": { "type": "string" },
                                "value": { "type": "string" }
                            },
                            "required": ["key", "field", "value"]
                        }
                    },
                    {
                        "name": "redis_hget",
                        "description": "HGET key field (io_uring backend)",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "key": { "type": "string" },
                                "field": { "type": "string" }
                            },
                            "required": ["key", "field"]
                        }
                    },
                    {
                        "name": "bench_compare",
                        "description": "Head-to-head io_uring vs epoll latency benchmark",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "iterations": { "type": "integer", "default": 1000 }
                            }
                        }
                    }
                ]
            }
        })),
        "tools/call" => {
            let params = req.get("params")?;
            let name = params.get("name").and_then(|n| n.as_str())?;
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));

            let result_content = match execute_tool(name, &arguments).await {
                Ok(res) => json!({
                    "content": [{ "type": "text", "text": res }]
                }),
                Err(err) => json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": err }]
                }),
            };

            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result_content
            }))
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": "Method not found"
            }
        })),
    }
}

/// Parses one UTF-8 line supplied by the stdio transport.
///
/// Line framing and dispatch behavior deliberately remain in `main.rs` so
/// malformed input continues to be skipped without writing non-MCP output to
/// stdout. Keeping lexical parsing here gives the stdio path a direct fuzzing
/// seam without invoking tools or a Redis connection.
pub(crate) fn parse_stdio_line(line: &str) -> Result<Value, &'static str> {
    serde_json::from_str(line).map_err(|_| "Malformed JSON")
}

async fn execute_tool(name: &str, args: &Value) -> Result<String, String> {
    let addr = "127.0.0.1:6379";

    match name {
        "redis_set" => {
            let key = args
                .get("key")
                .and_then(|k| k.as_str())
                .ok_or("Missing key")?;
            let val = args
                .get("value")
                .and_then(|v| v.as_str())
                .ok_or("Missing value")?;
            let mut client = RespClient::connect(addr).await.map_err(|e| e.to_string())?;
            client.set(key, val).await.map_err(|e| e.to_string())
        }
        "redis_get" => {
            let key = args
                .get("key")
                .and_then(|k| k.as_str())
                .ok_or("Missing key")?;
            let mut client = RespClient::connect(addr).await.map_err(|e| e.to_string())?;
            client.get(key).await.map_err(|e| e.to_string())
        }
        "redis_del" => {
            let key = args
                .get("key")
                .and_then(|k| k.as_str())
                .ok_or("Missing key")?;
            let mut client = RespClient::connect(addr).await.map_err(|e| e.to_string())?;
            client.del(key).await.map_err(|e| e.to_string())
        }
        "redis_hset" => {
            let key = args
                .get("key")
                .and_then(|k| k.as_str())
                .ok_or("Missing key")?;
            let field = args
                .get("field")
                .and_then(|f| f.as_str())
                .ok_or("Missing field")?;
            let val = args
                .get("value")
                .and_then(|v| v.as_str())
                .ok_or("Missing value")?;
            let mut client = RespClient::connect(addr).await.map_err(|e| e.to_string())?;
            client
                .hset(key, field, val)
                .await
                .map_err(|e| e.to_string())
        }
        "redis_hget" => {
            let key = args
                .get("key")
                .and_then(|k| k.as_str())
                .ok_or("Missing key")?;
            let field = args
                .get("field")
                .and_then(|f| f.as_str())
                .ok_or("Missing field")?;
            let mut client = RespClient::connect(addr).await.map_err(|e| e.to_string())?;
            client.hget(key, field).await.map_err(|e| e.to_string())
        }
        "bench_compare" => {
            let iterations = args
                .get("iterations")
                .and_then(|i| i.as_u64())
                .unwrap_or(1000) as usize;
            let bench_result = run_benchmark(iterations).await?;
            Ok(serde_json::to_string_pretty(&bench_result).unwrap())
        }
        _ => Err(format!("Unknown tool: {}", name)),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_stdio_line;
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
        fn arbitrary_stdio_bytes_return_a_finite_parse_outcome(
            bytes in prop::collection::vec(any::<u8>(), 0..4096),
        ) {
            let result = std::str::from_utf8(&bytes)
                .map_err(|_| "Invalid UTF-8")
                .and_then(parse_stdio_line);
            prop_assert!(matches!(
                result,
                Ok(_) | Err("Invalid UTF-8") | Err("Malformed JSON")
            ));
        }

        #[test]
        fn corrupted_near_valid_stdio_envelopes_return_a_finite_parse_outcome(
            index in 0..NEAR_VALID_REQUEST.len(),
            replacement in any::<u8>(),
        ) {
            let bytes = corrupt_near_valid_request(index, replacement);
            let result = std::str::from_utf8(&bytes)
                .map_err(|_| "Invalid UTF-8")
                .and_then(parse_stdio_line);
            prop_assert!(matches!(
                result,
                Ok(_) | Err("Invalid UTF-8") | Err("Malformed JSON")
            ));
        }
    }
}
