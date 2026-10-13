//! HTTP-only adapter; the gateway's dispatch path remains unchanged.

use serde_json::{json, Value};
use sqring_memory::{CacheLookup, RecordInput, ToolCallCacheKey};
use sqring_shard::ShardedMemory;
use std::{error::Error, time::Duration};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

type ToolResult = Result<Value, Box<dyn Error>>;

pub fn is_native_tool(name: &str) -> bool {
    matches!(
        name,
        "memory_record"
            | "memory_record_delete"
            | "memory_retrieve"
            | "memory_tool_call_cache_put"
            | "memory_tool_call_cache_get"
            | "memory_tool_call_cache_delete"
    )
}

pub async fn execute(memory: &ShardedMemory, name: &str, args: &Value) -> Value {
    match execute_inner(memory, name, args).await {
        Ok(value) => json!({
            "content": [{"type":"text", "text": value.to_string()}],
            "structuredContent": value
        }),
        Err(error) => json!({
            "isError": true,
            "content": [{"type":"text", "text": error.to_string()}]
        }),
    }
}

async fn execute_inner(memory: &ShardedMemory, name: &str, args: &Value) -> ToolResult {
    match name {
        "memory_record" => {
            let mut input = RecordInput::new(string(args, "agent_id")?, string(args, "content")?);
            input.metadata = args.get("metadata").cloned().unwrap_or_else(|| json!({}));
            input.vector = vector(args, "vector")?;
            let record = memory.record(input).await?;
            Ok(
                json!({"id":record.id, "created_at":timestamp(record.created_at),
                "vector_indexed":record.vector_indexed}),
            )
        }
        "memory_record_delete" => Ok(json!({"deleted": memory.record_delete(
            string(args, "agent_id")?, unsigned(args, "record_id")?
        ).await?})),
        "memory_retrieve" => {
            let query = vector(args, "query_vector")?;
            let limit = if args.get("limit").is_some() {
                usize::try_from(unsigned(args, "limit")?)?
            } else {
                10
            };
            let entries = memory
                .retrieve(string(args, "agent_id")?, query.as_deref(), limit)
                .await?;
            let records = entries
                .into_iter()
                .map(|entry| {
                    let mut value = json!({
                        "id":entry.record.id, "agent_id":entry.record.agent_id,
                        "content":entry.record.content, "metadata":entry.record.metadata,
                        "created_at":timestamp(entry.record.created_at),
                        "vector_indexed":entry.record.vector_indexed
                    });
                    if let Some(similarity) = entry.similarity {
                        value["similarity"] = json!(similarity);
                    }
                    value
                })
                .collect::<Vec<_>>();
            Ok(json!({"records":records}))
        }
        "memory_tool_call_cache_put" => {
            let key = cache_key(args)?;
            let ttl = Duration::from_millis(unsigned(args, "ttl_ms")?);
            let value = args.get("result").cloned().ok_or("result is required")?;
            let write = memory.cache_put(key, value, ttl).await?;
            Ok(json!({"expires_at":timestamp(write.expires_at), "replaced":write.replaced}))
        }
        "memory_tool_call_cache_get" => match memory.cache_get(&cache_key(args)?).await? {
            CacheLookup::Miss => Ok(json!({"hit":false})),
            CacheLookup::Hit { result, expires_at } => Ok(json!({
                "hit":true, "result":result, "expires_at":timestamp(expires_at)
            })),
        },
        "memory_tool_call_cache_delete" => Ok(json!({
            "deleted":memory.cache_delete(&cache_key(args)?).await?
        })),
        _ => Err("unknown native tool".into()),
    }
}

fn string<'a>(args: &'a Value, field: &'static str) -> Result<&'a str, &'static str> {
    args.get(field).and_then(Value::as_str).ok_or(field)
}

fn unsigned(args: &Value, field: &'static str) -> Result<u64, &'static str> {
    args.get(field).and_then(Value::as_u64).ok_or(field)
}

fn vector(args: &Value, field: &'static str) -> Result<Option<Vec<f32>>, &'static str> {
    let Some(value) = args.get(field) else {
        return Ok(None);
    };
    value
        .as_array()
        .ok_or(field)?
        .iter()
        .map(|value| value.as_f64().map(|number| number as f32).ok_or(field))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn cache_key(args: &Value) -> Result<ToolCallCacheKey, &'static str> {
    Ok(ToolCallCacheKey::new(
        string(args, "agent_id")?,
        string(args, "tool_name")?,
        args.get("arguments")
            .cloned()
            .ok_or("arguments is required")?,
    ))
}

fn timestamp(value: OffsetDateTime) -> String {
    value
        .format(&Rfc3339)
        .unwrap_or_else(|_| value.unix_timestamp().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use sqring_gateway::{Gateway, GatewayError, RequestContext, Upstream};
    use sqring_memory::MemoryStoreConfig;
    use sqring_shard::ShardConfig;
    use std::{collections::HashMap, num::NonZeroUsize, sync::Arc};

    struct DiscoveryOnly;
    impl Upstream for DiscoveryOnly {
        fn exchange(
            &self,
            message: Value,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Vec<Value>, GatewayError>> + Send + '_>,
        > {
            Box::pin(async move {
                assert_eq!(message["method"], "tools/list");
                Ok(vec![
                    json!({"jsonrpc":"2.0", "id":message["id"], "result":{"tools":[]}}),
                ])
            })
        }
    }

    fn memory() -> ShardedMemory {
        ShardedMemory::new(ShardConfig {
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
        .unwrap()
    }

    #[test]
    fn http_and_unchanged_gateway_share_result_contract_and_store() {
        futures_lite::future::block_on(async {
            let memory = memory();
            let gateway = Gateway::new(Arc::new(DiscoveryOnly), memory.clone(), HashMap::new());
            let context = RequestContext {
                cache_agent_id: "contract".into(),
                correlation_id: "contract".into(),
            };
            let recorded = execute(
                &memory,
                "memory_record",
                &json!({
                    "agent_id":"contract", "content":"shared", "vector":[1.0,0.0]
                }),
            )
            .await;
            assert_eq!(recorded["structuredContent"]["vector_indexed"], true);
            for (name, args) in [
                (
                    "memory_retrieve",
                    json!({"agent_id":"contract", "query_vector":[1.0,0.0], "limit":8}),
                ),
                (
                    "memory_tool_call_cache_get",
                    json!({"agent_id":"contract", "tool_name":"tool", "arguments":{}}),
                ),
            ] {
                let direct = execute(&memory, name, &args).await;
                let proxied = gateway
                    .handle(
                        json!({"jsonrpc":"2.0", "id":1,
                            "method":"tools/call", "params":{"name":name,"arguments":args}
                        }),
                        &context,
                    )
                    .await
                    .unwrap();
                assert_eq!(proxied.last().unwrap()["result"], direct);
            }
            let schemas = sqring_gateway::memory_tools();
            assert_eq!(schemas.len(), 6);
            assert!(schemas
                .iter()
                .all(|tool| is_native_tool(tool["name"].as_str().unwrap())));
            assert!(!is_native_tool("redis_get"));
        });
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn malformed_native_arguments_return_clean_tool_errors(bytes in prop::collection::vec(any::<u8>(), 0..1024)) {
            let args: Value = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
            let memory = memory();
            futures_lite::future::block_on(async {
                for tool in sqring_gateway::memory_tools() {
                    let result = execute(&memory, tool["name"].as_str().unwrap(), &args).await;
                    assert!(result["isError"] == true || result.get("structuredContent").is_some());
                    assert_eq!(result["content"][0]["type"], "text");
                }
            });
        }
    }
}
