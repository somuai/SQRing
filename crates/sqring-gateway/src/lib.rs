//! Transparent raw-JSON MCP gateway with native memory-tool injection.

use async_io::Timer;
use flume::Sender;
use futures_lite::future;
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde_json::{json, Map, Value};
use sqring_memory::{CacheLookup, RecordInput, ToolCallCacheKey};
use sqring_shard::{ShardError, ShardedMemory};
use std::{
    collections::HashMap,
    future::Future,
    io::{BufRead, BufReader, Read, Write},
    pin::Pin,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::Duration,
};
use thiserror::Error;
use time::format_description::well_known::Rfc3339;
use tracing::Instrument;

const MAX_UPSTREAM_LINE_BYTES: usize = 4 * 1024 * 1024;
const MAX_UPSTREAM_HTTP_BYTES: usize = 4 * 1024 * 1024;
const MAX_UNSOLICITED_MESSAGES: usize = 1_024;
const RESERVED_TOOL_NAMES: [&str; 6] = [
    "memory_record",
    "memory_record_delete",
    "memory_retrieve",
    "memory_tool_call_cache_put",
    "memory_tool_call_cache_get",
    "memory_tool_call_cache_delete",
];

type ExchangeFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<Value>, GatewayError>> + Send + 'a>>;
type OrderedResponse = (Vec<Value>, Value);
type PendingResponses = Arc<Mutex<HashMap<String, Sender<Result<OrderedResponse, String>>>>>;

#[derive(Debug, Error)]
pub enum GatewayError {
    #[error("upstream I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("upstream HTTP failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("upstream response timed out")]
    Timeout,
    #[error("upstream closed before responding")]
    UpstreamClosed,
    #[error("malformed upstream response: {0}")]
    MalformedUpstream(&'static str),
    #[error("upstream tool name collides with reserved SQRing tool: {0}")]
    ReservedToolCollision(String),
    #[error("invalid gateway request: {0}")]
    InvalidRequest(&'static str),
    #[error(transparent)]
    Shard(#[from] ShardError),
}

pub trait Upstream: Send + Sync {
    fn exchange(&self, message: Value) -> ExchangeFuture<'_>;

    /// Enables continuous relay of unsolicited upstream messages. Once a
    /// subscriber is taken, those messages are no longer also returned from
    /// `exchange`, avoiding duplicates on the downstream wire.
    fn subscribe_unsolicited(&self) -> Option<flume::Receiver<Value>> {
        None
    }
}

#[derive(Debug, Clone)]
pub struct CachePolicy {
    pub ttl: Duration,
}

#[derive(Debug, Clone)]
pub struct RequestContext {
    pub cache_agent_id: String,
    pub correlation_id: String,
}

pub struct Gateway {
    upstream: Arc<dyn Upstream>,
    memory: ShardedMemory,
    cache_policies: HashMap<String, CachePolicy>,
    collision: Mutex<CollisionState>,
}

#[derive(Default)]
enum CollisionState {
    #[default]
    Unknown,
    Clear,
    Found(String),
}

impl Gateway {
    pub fn new(
        upstream: Arc<dyn Upstream>,
        memory: ShardedMemory,
        cache_policies: HashMap<String, CachePolicy>,
    ) -> Self {
        Self {
            upstream,
            memory,
            cache_policies,
            collision: Mutex::new(CollisionState::Unknown),
        }
    }

    /// Handles one downstream JSON-RPC message and returns upstream messages
    /// in wire order, including notifications that preceded the response.
    pub async fn handle(
        &self,
        message: Value,
        context: &RequestContext,
    ) -> Result<Vec<Value>, GatewayError> {
        let span = tracing::info_span!(
            "sqring.gateway.request",
            correlation_id = %context.correlation_id,
        );
        self.handle_traced(message, context).instrument(span).await
    }

    async fn handle_traced(
        &self,
        message: Value,
        context: &RequestContext,
    ) -> Result<Vec<Value>, GatewayError> {
        if let Some(batch) = message.as_array() {
            if batch.is_empty() {
                return Err(GatewayError::InvalidRequest("JSON-RPC batch is empty"));
            }
            let mut unsolicited = Vec::new();
            let mut responses = Vec::new();
            for item in batch {
                for output in self.handle_single(item.clone(), context).await? {
                    if output.get("method").is_some() {
                        unsolicited.push(output);
                    } else {
                        responses.push(output);
                    }
                }
            }
            if !responses.is_empty() {
                unsolicited.push(Value::Array(responses));
            }
            return Ok(unsolicited);
        }
        self.handle_single(message, context).await
    }

    async fn handle_single(
        &self,
        message: Value,
        context: &RequestContext,
    ) -> Result<Vec<Value>, GatewayError> {
        let method = message.get("method").and_then(Value::as_str);
        match method {
            Some("initialize") => self.initialize(message).await,
            Some("tools/list") => self.list_tools(message).await,
            Some("tools/call") => self.call_tool(message, context).await,
            _ => {
                self.upstream
                    .exchange(message)
                    .instrument(tracing::info_span!(
                        "sqring.gateway.upstream",
                        correlation_id = %context.correlation_id,
                    ))
                    .await
            }
        }
    }

    async fn initialize(&self, message: Value) -> Result<Vec<Value>, GatewayError> {
        let mut messages = self.upstream.exchange(message).await?;
        if let Some(response) = messages
            .iter_mut()
            .rev()
            .find(|message| message.get("result").is_some() || message.get("error").is_some())
        {
            if response.get("result").is_some() {
                let capabilities = response
                    .pointer_mut("/result/capabilities")
                    .and_then(Value::as_object_mut)
                    .ok_or(GatewayError::MalformedUpstream(
                        "initialize result has no capabilities object",
                    ))?;
                capabilities
                    .entry("tools")
                    .or_insert_with(|| json!({"listChanged": false}));
            }
        }
        Ok(messages)
    }

    async fn list_tools(&self, message: Value) -> Result<Vec<Value>, GatewayError> {
        let inject = message
            .pointer("/params/cursor")
            .and_then(Value::as_str)
            .is_none();
        let mut discovery_messages =
            if inject && matches!(&*self.collision.lock().unwrap(), CollisionState::Unknown) {
                self.ensure_reserved_names_are_free(None).await?
            } else {
                Vec::new()
            };
        let mut messages = self.upstream.exchange(message).await?;
        let Some(response) = messages
            .iter_mut()
            .rev()
            .find(|message| message.get("result").is_some() || message.get("error").is_some())
        else {
            return Err(GatewayError::MalformedUpstream(
                "tools/list did not return a response",
            ));
        };
        let is_last_page = response
            .pointer("/result/nextCursor")
            .and_then(Value::as_str)
            .is_none();
        let Some(tools) = response
            .pointer_mut("/result/tools")
            .and_then(Value::as_array_mut)
        else {
            if response.get("error").is_some() {
                return Ok(messages);
            }
            return Err(GatewayError::MalformedUpstream(
                "tools/list result has no tools array",
            ));
        };
        for tool in tools.iter() {
            if let Some(name) = tool.get("name").and_then(Value::as_str) {
                if RESERVED_TOOL_NAMES.contains(&name) {
                    *self.collision.lock().unwrap() = CollisionState::Found(name.to_owned());
                    return Err(GatewayError::ReservedToolCollision(name.to_owned()));
                }
            }
        }
        if is_last_page {
            *self.collision.lock().unwrap() = CollisionState::Clear;
        }
        if !inject {
            return Ok(messages);
        }
        tools.extend(memory_tools());
        discovery_messages.extend(messages);
        messages = discovery_messages;
        Ok(messages)
    }

    async fn call_tool(
        &self,
        message: Value,
        context: &RequestContext,
    ) -> Result<Vec<Value>, GatewayError> {
        let name = message
            .pointer("/params/name")
            .and_then(Value::as_str)
            .ok_or(GatewayError::InvalidRequest(
                "tools/call requires params.name",
            ))?
            .to_owned();
        let arguments = message
            .pointer("/params/arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if RESERVED_TOOL_NAMES.contains(&name.as_str()) {
            let mut messages = self.ensure_reserved_names_are_free(Some(context)).await?;
            let result = self
                .execute_memory_tool(&name, &arguments)
                .instrument(tracing::info_span!(
                    "sqring.gateway.shard",
                    correlation_id = %context.correlation_id,
                ))
                .await;
            if let Some(id) = message.get("id").cloned() {
                messages.push(json!({"jsonrpc":"2.0", "id": id, "result": result}));
            }
            return Ok(messages);
        }

        let Some(policy) = self.cache_policies.get(&name) else {
            return self.upstream_exchange(message, context).await;
        };
        let key = ToolCallCacheKey::new(&context.cache_agent_id, &name, arguments);
        if let Ok(CacheLookup::Hit { result, .. }) = self.memory.cache_get(&key).await {
            return Ok(message.get("id").cloned().map_or_else(Vec::new, |id| {
                vec![json!({"jsonrpc":"2.0", "id": id, "result": result})]
            }));
        }

        let expected_id = message.get("id").cloned();
        let messages = self.upstream_exchange(message, context).await?;
        if let Some(result) = response_result(&messages, expected_id.as_ref()) {
            if is_valid_call_tool_result(result)
                && result.get("isError").and_then(Value::as_bool) != Some(true)
            {
                let _ = self.memory.cache_put(key, result.clone(), policy.ttl).await;
            }
        }
        Ok(messages)
    }

    async fn upstream_exchange(
        &self,
        message: Value,
        context: &RequestContext,
    ) -> Result<Vec<Value>, GatewayError> {
        self.upstream
            .exchange(message)
            .instrument(tracing::info_span!(
                "sqring.gateway.upstream",
                correlation_id = %context.correlation_id,
            ))
            .await
    }

    async fn ensure_reserved_names_are_free(
        &self,
        context: Option<&RequestContext>,
    ) -> Result<Vec<Value>, GatewayError> {
        match &*self.collision.lock().unwrap() {
            CollisionState::Clear => return Ok(Vec::new()),
            CollisionState::Found(name) => {
                return Err(GatewayError::ReservedToolCollision(name.clone()))
            }
            CollisionState::Unknown => {}
        }

        let mut cursor = None::<String>;
        let mut notifications = Vec::new();
        loop {
            let params = cursor
                .as_ref()
                .map_or_else(|| json!({}), |cursor| json!({"cursor": cursor}));
            let probe = json!({
                "jsonrpc":"2.0", "id":"sqring-reserved-name-probe",
                "method":"tools/list", "params":params
            });
            let messages = match context {
                Some(context) => self.upstream_exchange(probe, context).await?,
                None => self.upstream.exchange(probe).await?,
            };
            notifications.extend(
                messages
                    .iter()
                    .filter(|message| message.get("method").is_some())
                    .cloned(),
            );
            let response = messages
                .iter()
                .rev()
                .find(|message| message.get("result").is_some() || message.get("error").is_some())
                .ok_or(GatewayError::MalformedUpstream(
                    "tools/list collision probe did not return a response",
                ))?;
            if response.get("error").is_some() {
                return Err(GatewayError::MalformedUpstream(
                    "tools/list collision probe returned an error",
                ));
            }
            let tools = response
                .pointer("/result/tools")
                .and_then(Value::as_array)
                .ok_or(GatewayError::MalformedUpstream(
                    "tools/list collision probe has no tools array",
                ))?;
            if let Some(name) = tools.iter().find_map(|tool| {
                let name = tool.get("name")?.as_str()?;
                RESERVED_TOOL_NAMES.contains(&name).then(|| name.to_owned())
            }) {
                *self.collision.lock().unwrap() = CollisionState::Found(name.clone());
                return Err(GatewayError::ReservedToolCollision(name));
            }
            cursor = response
                .pointer("/result/nextCursor")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if cursor.is_none() {
                *self.collision.lock().unwrap() = CollisionState::Clear;
                return Ok(notifications);
            }
        }
    }

    async fn execute_memory_tool(&self, name: &str, args: &Value) -> Value {
        let result = match name {
            "memory_record" => self.memory_record(args).await,
            "memory_record_delete" => self.memory_record_delete(args).await,
            "memory_retrieve" => self.memory_retrieve(args).await,
            "memory_tool_call_cache_put" => self.memory_cache_put(args).await,
            "memory_tool_call_cache_get" => self.memory_cache_get(args).await,
            "memory_tool_call_cache_delete" => self.memory_cache_delete(args).await,
            _ => unreachable!("reserved tool list and dispatcher agree"),
        };
        match result {
            Ok(structured) => json!({
                "content": [{"type":"text", "text": structured.to_string()}],
                "structuredContent": structured
            }),
            Err(error) => json!({
                "isError": true,
                "content": [{"type":"text", "text": error.to_string()}]
            }),
        }
    }

    async fn memory_record(&self, args: &Value) -> Result<Value, GatewayError> {
        let mut input = RecordInput::new(
            required_str(args, "agent_id")?,
            required_str(args, "content")?,
        );
        input.metadata = args.get("metadata").cloned().unwrap_or_else(|| json!({}));
        input.vector = optional_vector(args, "vector")?;
        let record = self.memory.record(input).await?;
        Ok(json!({
            "id": record.id,
            "created_at": format_time(record.created_at),
            "vector_indexed": record.vector_indexed
        }))
    }

    async fn memory_record_delete(&self, args: &Value) -> Result<Value, GatewayError> {
        let deleted = self
            .memory
            .record_delete(
                required_str(args, "agent_id")?,
                required_u64(args, "record_id")?,
            )
            .await?;
        Ok(json!({"deleted": deleted}))
    }

    async fn memory_retrieve(&self, args: &Value) -> Result<Value, GatewayError> {
        let query = optional_vector(args, "query_vector")?;
        let limit = match args.get("limit") {
            None => 10,
            Some(_) => usize::try_from(required_u64(args, "limit")?)
                .map_err(|_| GatewayError::InvalidRequest("limit"))?,
        };
        let records = self
            .memory
            .retrieve(required_str(args, "agent_id")?, query.as_deref(), limit)
            .await?;
        let records = records
            .into_iter()
            .map(|entry| {
                let mut value = json!({
                    "id": entry.record.id,
                    "agent_id": entry.record.agent_id,
                    "content": entry.record.content,
                    "metadata": entry.record.metadata,
                    "created_at": format_time(entry.record.created_at),
                    "vector_indexed": entry.record.vector_indexed
                });
                if let Some(similarity) = entry.similarity {
                    value["similarity"] = json!(similarity);
                }
                value
            })
            .collect::<Vec<_>>();
        Ok(json!({"records": records}))
    }

    async fn memory_cache_put(&self, args: &Value) -> Result<Value, GatewayError> {
        let key = cache_key(args)?;
        let ttl_ms = required_u64(args, "ttl_ms")?;
        let result = args
            .get("result")
            .cloned()
            .ok_or(GatewayError::InvalidRequest("result is required"))?;
        let write = self
            .memory
            .cache_put(key, result, Duration::from_millis(ttl_ms))
            .await?;
        Ok(json!({"expires_at": format_time(write.expires_at), "replaced": write.replaced}))
    }

    async fn memory_cache_get(&self, args: &Value) -> Result<Value, GatewayError> {
        match self.memory.cache_get(&cache_key(args)?).await? {
            CacheLookup::Miss => Ok(json!({"hit": false})),
            CacheLookup::Hit { result, expires_at } => Ok(json!({
                "hit": true, "result": result, "expires_at": format_time(expires_at)
            })),
        }
    }

    async fn memory_cache_delete(&self, args: &Value) -> Result<Value, GatewayError> {
        let deleted = self.memory.cache_delete(&cache_key(args)?).await?;
        Ok(json!({"deleted": deleted}))
    }
}

fn response_result<'a>(messages: &'a [Value], expected_id: Option<&Value>) -> Option<&'a Value> {
    messages
        .iter()
        .rev()
        .find(|message| {
            message.get("jsonrpc") == Some(&json!("2.0"))
                && message.get("id") == expected_id
                && message.get("result").is_some()
                && message.get("error").is_none()
        })
        .and_then(|message| message.get("result"))
}

fn is_valid_call_tool_result(result: &Value) -> bool {
    let Some(object) = result.as_object() else {
        return false;
    };
    let Some(content) = object.get("content").and_then(Value::as_array) else {
        return false;
    };
    if !content.iter().all(|block| {
        block
            .as_object()
            .and_then(|block| block.get("type"))
            .and_then(Value::as_str)
            .is_some()
    }) {
        return false;
    }
    object.get("isError").is_none_or(Value::is_boolean)
        && object.get("structuredContent").is_none_or(Value::is_object)
}

fn required_str<'a>(args: &'a Value, field: &'static str) -> Result<&'a str, GatewayError> {
    args.get(field)
        .and_then(Value::as_str)
        .ok_or(GatewayError::InvalidRequest(field))
}

fn required_u64(args: &Value, field: &'static str) -> Result<u64, GatewayError> {
    args.get(field)
        .and_then(Value::as_u64)
        .ok_or(GatewayError::InvalidRequest(field))
}

fn optional_vector(args: &Value, field: &'static str) -> Result<Option<Vec<f32>>, GatewayError> {
    let Some(value) = args.get(field) else {
        return Ok(None);
    };
    let array = value
        .as_array()
        .ok_or(GatewayError::InvalidRequest(field))?;
    array
        .iter()
        .map(|value| {
            value
                .as_f64()
                .map(|number| number as f32)
                .ok_or(GatewayError::InvalidRequest(field))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn cache_key(args: &Value) -> Result<ToolCallCacheKey, GatewayError> {
    Ok(ToolCallCacheKey::new(
        required_str(args, "agent_id")?,
        required_str(args, "tool_name")?,
        args.get("arguments")
            .cloned()
            .ok_or(GatewayError::InvalidRequest("arguments is required"))?,
    ))
}

fn format_time(value: time::OffsetDateTime) -> String {
    value
        .format(&Rfc3339)
        .unwrap_or_else(|_| value.unix_timestamp().to_string())
}

pub fn memory_tools() -> Vec<Value> {
    vec![
        tool(
            "memory_record",
            "Append an episodic memory record; reaching the per-agent retention cap evicts that agent's oldest retained record",
            json!({
                "type":"object", "properties": {
                    "agent_id":{"type":"string"}, "content":{"type":"string"},
                    "vector":{"type":"array","items":{"type":"number"}},
                    "metadata":{"type":"object"}
                }, "required":["agent_id","content"]
            }),
            false,
            true,
        ),
        tool(
            "memory_record_delete",
            "Delete one episodic memory record",
            json!({
                "type":"object", "properties": {
                    "agent_id":{"type":"string"}, "record_id":{"type":"integer","minimum":1}
                }, "required":["agent_id","record_id"]
            }),
            false,
            true,
        ),
        tool(
            "memory_retrieve",
            "Retrieve recent or semantically similar memory",
            json!({
                "type":"object", "properties": {
                    "agent_id":{"type":"string"},
                    "query_vector":{"type":"array","items":{"type":"number"}},
                    "limit":{"type":"integer","minimum":1,"default":10}
                }, "required":["agent_id"]
            }),
            true,
            false,
        ),
        tool(
            "memory_tool_call_cache_put",
            "Store or replace an explicit tool-call cache result",
            cache_schema(true),
            false,
            true,
        ),
        tool(
            "memory_tool_call_cache_get",
            "Read an explicit tool-call cache result",
            cache_schema(false),
            true,
            false,
        ),
        tool(
            "memory_tool_call_cache_delete",
            "Delete an explicit tool-call cache result",
            cache_schema(false),
            false,
            true,
        ),
    ]
}

fn tool(
    name: &str,
    description: &str,
    input_schema: Value,
    read_only: bool,
    destructive: bool,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
        "annotations": {
            "readOnlyHint": read_only,
            "openWorldHint": false,
            "destructiveHint": destructive
        }
    })
}

fn cache_schema(put: bool) -> Value {
    let mut properties = Map::from_iter([
        ("agent_id".into(), json!({"type":"string"})),
        ("tool_name".into(), json!({"type":"string"})),
        ("arguments".into(), json!({"type":"object"})),
    ]);
    let mut required = vec![json!("agent_id"), json!("tool_name"), json!("arguments")];
    if put {
        properties.insert("result".into(), json!({"type":"object"}));
        properties.insert("ttl_ms".into(), json!({"type":"integer","minimum":1}));
        required.extend([json!("result"), json!("ttl_ms")]);
    }
    json!({"type":"object", "properties":properties, "required":required})
}

pub struct StdioUpstream {
    inner: Arc<StdioInner>,
}

struct StdioInner {
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    pending: PendingResponses,
    active_requests: Arc<AtomicUsize>,
    unsolicited_receiver: flume::Receiver<Value>,
    relay_enabled: AtomicBool,
    next_id: AtomicU64,
    timeout: Duration,
}

impl StdioUpstream {
    pub fn spawn(program: &str, args: &[String], timeout: Duration) -> Result<Self, GatewayError> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take().ok_or(GatewayError::UpstreamClosed)?;
        let stdout = child.stdout.take().ok_or(GatewayError::UpstreamClosed)?;
        if let Some(stderr) = child.stderr.take() {
            thread::spawn(move || {
                let mut sink = std::io::sink();
                let _ = std::io::copy(&mut BufReader::new(stderr), &mut sink);
            });
        }
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let preceding = Arc::new(Mutex::new(Vec::new()));
        let active_requests = Arc::new(AtomicUsize::new(0));
        let (unsolicited_sender, unsolicited_receiver) = flume::bounded(MAX_UNSOLICITED_MESSAGES);
        spawn_stdio_reader(
            stdout,
            pending.clone(),
            preceding.clone(),
            active_requests.clone(),
            unsolicited_sender,
        );
        Ok(Self {
            inner: Arc::new(StdioInner {
                child: Mutex::new(child),
                stdin: Mutex::new(stdin),
                pending,
                active_requests,
                unsolicited_receiver,
                relay_enabled: AtomicBool::new(false),
                next_id: AtomicU64::new(1),
                timeout,
            }),
        })
    }
}

impl Upstream for StdioUpstream {
    fn exchange(&self, mut message: Value) -> ExchangeFuture<'_> {
        Box::pin(async move {
            let downstream_id = message.get("id").cloned();
            let is_request = message.get("method").is_some() && downstream_id.is_some();
            let receiver = if is_request {
                let upstream_id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
                message["id"] = json!(upstream_id);
                let key = upstream_id.to_string();
                let (sender, receiver) = flume::bounded(1);
                self.inner.pending.lock().unwrap().insert(key, sender);
                self.inner.active_requests.fetch_add(1, Ordering::SeqCst);
                Some(receiver)
            } else {
                None
            };
            if let Err(error) = write_stdio_message(&self.inner.stdin, &message) {
                if is_request {
                    self.inner
                        .pending
                        .lock()
                        .unwrap()
                        .remove(&canonical_id(message.get("id").unwrap()));
                    self.inner.active_requests.fetch_sub(1, Ordering::SeqCst);
                }
                return Err(error);
            }
            let Some(receiver) = receiver else {
                return Ok(self.drain_unsolicited_if_unsubscribed());
            };
            let receive = async {
                receiver
                    .recv_async()
                    .await
                    .map_err(|_| GatewayError::UpstreamClosed)?
                    .map_err(|_| GatewayError::UpstreamClosed)
            };
            let timeout = async {
                Timer::after(self.inner.timeout).await;
                Err(GatewayError::Timeout)
            };
            let result = future::race(receive, timeout).await;
            if matches!(result, Err(GatewayError::Timeout)) {
                if let Some(id) = message.get("id") {
                    let removed = self
                        .inner
                        .pending
                        .lock()
                        .unwrap()
                        .remove(&canonical_id(id))
                        .is_some();
                    if removed {
                        self.inner.active_requests.fetch_sub(1, Ordering::SeqCst);
                    }
                }
            }
            let (mut messages, mut response) = result?;
            response["id"] = downstream_id.unwrap_or(Value::Null);
            messages.extend(self.drain_unsolicited_if_unsubscribed());
            messages.push(response);
            Ok(messages)
        })
    }

    fn subscribe_unsolicited(&self) -> Option<flume::Receiver<Value>> {
        if self.inner.relay_enabled.swap(true, Ordering::SeqCst) {
            None
        } else {
            Some(self.inner.unsolicited_receiver.clone())
        }
    }
}

impl StdioUpstream {
    fn drain_unsolicited_if_unsubscribed(&self) -> Vec<Value> {
        if self.inner.relay_enabled.load(Ordering::SeqCst) {
            Vec::new()
        } else {
            self.inner.unsolicited_receiver.try_iter().collect()
        }
    }

    #[cfg(test)]
    fn pending_len(&self) -> usize {
        self.inner.pending.lock().unwrap().len()
    }
}

impl Drop for StdioInner {
    fn drop(&mut self) {
        if let Ok(child) = self.child.get_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn write_stdio_message(stdin: &Mutex<ChildStdin>, message: &Value) -> Result<(), GatewayError> {
    let mut stdin = stdin.lock().unwrap();
    serde_json::to_writer(&mut *stdin, message)
        .map_err(|_| GatewayError::MalformedUpstream("could not serialize request"))?;
    stdin.write_all(b"\n")?;
    stdin.flush()?;
    Ok(())
}

fn spawn_stdio_reader(
    stdout: impl Read + Send + 'static,
    pending: PendingResponses,
    preceding: Arc<Mutex<Vec<Value>>>,
    active_requests: Arc<AtomicUsize>,
    unsolicited_sender: Sender<Value>,
) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        loop {
            line.clear();
            match read_bounded_line(&mut reader, &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let Ok(message) = parse_stdio_upstream_line(&line) else {
                        break;
                    };
                    let is_response = message.get("method").is_none()
                        && (message.get("result").is_some() || message.get("error").is_some());
                    let key = message.get("id").map(canonical_id);
                    if is_response {
                        if let Some(sender) = key
                            .as_ref()
                            .and_then(|key| pending.lock().unwrap().remove(key))
                        {
                            let before = std::mem::take(&mut *preceding.lock().unwrap());
                            active_requests.fetch_sub(1, Ordering::SeqCst);
                            let _ = sender.send(Ok((before, message)));
                        }
                        continue;
                    }
                    if active_requests.load(Ordering::SeqCst) > 0 {
                        let mut before = preceding.lock().unwrap();
                        if before.len() == MAX_UNSOLICITED_MESSAGES {
                            break;
                        }
                        before.push(message);
                    } else if unsolicited_sender.send(message).is_err() {
                        break;
                    }
                }
            }
        }
        for (_, sender) in pending.lock().unwrap().drain() {
            let _ = sender.send(Err("upstream closed".into()));
        }
    });
}

fn read_bounded_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> Result<usize, GatewayError> {
    let mut limited = reader.take((MAX_UPSTREAM_LINE_BYTES + 1) as u64);
    let read = limited.read_until(b'\n', line)?;
    if line.len() > MAX_UPSTREAM_LINE_BYTES {
        return Err(GatewayError::MalformedUpstream(
            "stdio response exceeds the line limit",
        ));
    }
    Ok(read)
}

pub fn parse_stdio_upstream_line(line: &[u8]) -> Result<Value, GatewayError> {
    if line.len() > MAX_UPSTREAM_LINE_BYTES {
        return Err(GatewayError::MalformedUpstream(
            "stdio response exceeds the line limit",
        ));
    }
    serde_json::from_slice(line)
        .map_err(|_| GatewayError::MalformedUpstream("stdio response is not JSON"))
}

fn canonical_id(value: &Value) -> String {
    value.to_string()
}

pub struct HttpUpstream {
    inner: Arc<HttpInner>,
}

struct HttpInner {
    client: Client,
    stream_client: Client,
    endpoint: String,
    session_id: Mutex<Option<String>>,
    protocol_version: Mutex<Option<String>>,
    relay_enabled: AtomicBool,
    sse_started: AtomicBool,
    sse_ready: Arc<(Mutex<bool>, Condvar)>,
    relay_sender: Sender<Value>,
    relay_receiver: flume::Receiver<Value>,
    stop: Arc<AtomicBool>,
    timeout: Duration,
}

impl HttpUpstream {
    pub fn new(endpoint: impl Into<String>, timeout: Duration) -> Result<Self, GatewayError> {
        let client = Client::builder().timeout(timeout).build()?;
        let stream_client = Client::builder()
            .connect_timeout(timeout)
            .timeout(timeout)
            .build()?;
        let (relay_sender, relay_receiver) = flume::bounded(MAX_UNSOLICITED_MESSAGES);
        Ok(Self {
            inner: Arc::new(HttpInner {
                client,
                stream_client,
                endpoint: endpoint.into(),
                session_id: Mutex::new(None),
                protocol_version: Mutex::new(None),
                relay_enabled: AtomicBool::new(false),
                sse_started: AtomicBool::new(false),
                sse_ready: Arc::new((Mutex::new(false), Condvar::new())),
                relay_sender,
                relay_receiver,
                stop: Arc::new(AtomicBool::new(false)),
                timeout,
            }),
        })
    }
}

impl Upstream for HttpUpstream {
    fn exchange(&self, message: Value) -> ExchangeFuture<'_> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let (sender, receiver) = flume::bounded(1);
            thread::spawn(move || {
                let result = http_exchange_blocking(&inner, message);
                let _ = sender.send(result);
            });
            let receive = async {
                receiver
                    .recv_async()
                    .await
                    .map_err(|_| GatewayError::UpstreamClosed)?
            };
            let timeout = async {
                Timer::after(self.inner.timeout + Duration::from_millis(50)).await;
                Err(GatewayError::Timeout)
            };
            future::race(receive, timeout).await
        })
    }

    fn subscribe_unsolicited(&self) -> Option<flume::Receiver<Value>> {
        if self.inner.relay_enabled.swap(true, Ordering::SeqCst) {
            None
        } else {
            maybe_start_http_sse(&self.inner);
            Some(self.inner.relay_receiver.clone())
        }
    }
}

impl Drop for HttpInner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let session_id = self.session_id.get_mut().ok().and_then(Option::take);
        if let Some(session_id) = session_id {
            let mut request = self
                .client
                .delete(&self.endpoint)
                .header("mcp-session-id", session_id)
                .header(ACCEPT, "application/json, text/event-stream");
            if let Some(version) = self.protocol_version.get_mut().ok().and_then(Option::take) {
                request = request.header("mcp-protocol-version", version);
            }
            let _ = request.send();
        }
    }
}

fn http_exchange_blocking(inner: &HttpInner, message: Value) -> Result<Vec<Value>, GatewayError> {
    let initialize_version = (message.get("method") == Some(&json!("initialize")))
        .then(|| {
            message
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .flatten();
    let mut request = inner
        .client
        .post(&inner.endpoint)
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .json(&message);
    if let Some(session_id) = inner.session_id.lock().unwrap().clone() {
        request = request.header("mcp-session-id", session_id);
    }
    if let Some(protocol_version) = inner.protocol_version.lock().unwrap().clone() {
        request = request.header("mcp-protocol-version", protocol_version);
    }
    let mut response = request.send()?;
    if let Some(session_id) = response
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
    {
        *inner.session_id.lock().unwrap() = Some(session_id.to_owned());
    }
    if !response.status().is_success() {
        return Err(GatewayError::MalformedUpstream(
            "upstream returned a non-success HTTP status",
        ));
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let body = read_bounded_body(&mut response)?;
    if body.is_empty() {
        if let Some(version) = initialize_version {
            *inner.protocol_version.lock().unwrap() = Some(version);
        }
        maybe_start_http_sse(inner);
        wait_for_http_sse_ready(inner);
        return Ok(Vec::new());
    }
    let messages = if content_type.starts_with("text/event-stream") {
        parse_sse_messages(&body)
    } else {
        parse_json_messages(&body)
    }?;
    if let Some(requested_version) = initialize_version {
        let negotiated_version = messages
            .iter()
            .rev()
            .find_map(|message| {
                message
                    .pointer("/result/protocolVersion")
                    .and_then(Value::as_str)
            })
            .unwrap_or(&requested_version)
            .to_owned();
        *inner.protocol_version.lock().unwrap() = Some(negotiated_version);
    }
    maybe_start_http_sse(inner);
    wait_for_http_sse_ready(inner);
    Ok(messages)
}

fn read_bounded_body(reader: &mut impl Read) -> Result<Vec<u8>, GatewayError> {
    let mut body = Vec::new();
    reader
        .take((MAX_UPSTREAM_HTTP_BYTES + 1) as u64)
        .read_to_end(&mut body)?;
    if body.len() > MAX_UPSTREAM_HTTP_BYTES {
        return Err(GatewayError::MalformedUpstream(
            "HTTP response exceeds the body limit",
        ));
    }
    Ok(body)
}

fn maybe_start_http_sse(inner: &HttpInner) {
    if !inner.relay_enabled.load(Ordering::SeqCst) {
        return;
    }
    let Some(session_id) = inner.session_id.lock().unwrap().clone() else {
        return;
    };
    if inner.sse_started.swap(true, Ordering::SeqCst) {
        return;
    }
    let client = inner.stream_client.clone();
    let endpoint = inner.endpoint.clone();
    let protocol_version = inner.protocol_version.lock().unwrap().clone();
    let sender = inner.relay_sender.clone();
    let stop = inner.stop.clone();
    let ready = inner.sse_ready.clone();
    thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            let mut request = client
                .get(&endpoint)
                .header(ACCEPT, "text/event-stream")
                .header("mcp-session-id", &session_id);
            if let Some(version) = &protocol_version {
                request = request.header("mcp-protocol-version", version);
            }
            if let Ok(response) = request.send() {
                if response.status().is_success() {
                    let (ready_lock, ready_changed) = &*ready;
                    *ready_lock.lock().unwrap() = true;
                    ready_changed.notify_all();
                    relay_sse_stream(response, &sender, &stop);
                }
            }
            if !stop.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(50));
            }
        }
    });
}

fn wait_for_http_sse_ready(inner: &HttpInner) {
    if !inner.relay_enabled.load(Ordering::SeqCst) {
        return;
    }
    let (ready, ready_changed) = &*inner.sse_ready;
    let ready = ready.lock().unwrap();
    if !*ready {
        let _ = ready_changed.wait_timeout_while(ready, inner.timeout, |ready| !*ready);
    }
}

fn relay_sse_stream(response: impl Read, sender: &Sender<Value>, stop: &AtomicBool) {
    let mut reader = BufReader::new(response);
    let mut event_bytes = 0_usize;
    let mut data_lines = Vec::new();
    let mut line = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        line.clear();
        let Ok(read) = read_bounded_line(&mut reader, &mut line) else {
            break;
        };
        if read == 0 {
            break;
        }
        event_bytes = event_bytes.saturating_add(read);
        if event_bytes > MAX_UPSTREAM_HTTP_BYTES {
            break;
        }
        let Ok(text) = std::str::from_utf8(&line) else {
            break;
        };
        let text = text.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            if !data_lines.is_empty() {
                let data = data_lines.join("\n");
                let Ok(message) = serde_json::from_str(&data) else {
                    break;
                };
                if sender.send(message).is_err() {
                    break;
                }
                data_lines.clear();
            }
            event_bytes = 0;
        } else if let Some(data) = text.strip_prefix("data:") {
            data_lines.push(data.strip_prefix(' ').unwrap_or(data).to_owned());
        }
    }
}

pub fn parse_sse_messages(body: &[u8]) -> Result<Vec<Value>, GatewayError> {
    let text = std::str::from_utf8(body)
        .map_err(|_| GatewayError::MalformedUpstream("SSE body is not UTF-8"))?;
    let mut messages = Vec::new();
    let mut data_lines = Vec::new();
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if !data_lines.is_empty() {
                let data = data_lines.join("\n");
                messages.push(
                    serde_json::from_str(&data)
                        .map_err(|_| GatewayError::MalformedUpstream("SSE data is not JSON"))?,
                );
                data_lines.clear();
            }
        } else if let Some(data) = line.strip_prefix("data:") {
            data_lines.push(data.strip_prefix(' ').unwrap_or(data));
        }
    }
    if messages.is_empty() {
        return Err(GatewayError::MalformedUpstream(
            "SSE body contains no JSON-RPC messages",
        ));
    }
    Ok(messages)
}

fn parse_json_messages(body: &[u8]) -> Result<Vec<Value>, GatewayError> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| GatewayError::MalformedUpstream("HTTP body is not JSON"))?;
    match value {
        Value::Array(messages) => Ok(messages),
        message => Ok(vec![message]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_lite::future::block_on;
    use proptest::prelude::*;
    use sqring_memory::MemoryStoreConfig;
    use sqring_shard::ShardConfig;
    use std::num::NonZeroUsize;
    use tracing_subscriber::fmt::{format::FmtSpan, MakeWriter};

    #[derive(Clone)]
    struct TraceWriter(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for TraceWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for TraceWriter {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    struct FakeUpstream {
        calls: Mutex<Vec<Value>>,
        response: Value,
    }

    struct SequenceUpstream {
        calls: Mutex<Vec<Value>>,
    }

    impl Upstream for SequenceUpstream {
        fn exchange(&self, message: Value) -> ExchangeFuture<'_> {
            Box::pin(async move {
                self.calls.lock().unwrap().push(message.clone());
                let id = message.get("id").cloned().unwrap_or(Value::Null);
                let result = match message.get("method").and_then(Value::as_str) {
                    Some("tools/list") => json!({"tools":[]}),
                    Some("tools/call") => json!({"content":[{"type":"text","text":"upstream"}]}),
                    _ => json!({}),
                };
                Ok(vec![json!({"jsonrpc":"2.0","id":id,"result":result})])
            })
        }
    }

    impl Upstream for FakeUpstream {
        fn exchange(&self, message: Value) -> ExchangeFuture<'_> {
            Box::pin(async move {
                self.calls.lock().unwrap().push(message.clone());
                let mut response = self.response.clone();
                response["id"] = message.get("id").cloned().unwrap_or(Value::Null);
                Ok(vec![response])
            })
        }
    }

    #[test]
    fn correlation_id_is_present_in_gateway_and_upstream_spans() {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::fmt()
            .with_writer(TraceWriter(buffer.clone()))
            .with_span_events(FmtSpan::NEW)
            .without_time()
            .finish();
        let upstream = Arc::new(SequenceUpstream {
            calls: Mutex::new(Vec::new()),
        });
        let gateway = Gateway::new(upstream, test_memory(), HashMap::new());
        let context = RequestContext {
            cache_agent_id: "trace-agent".into(),
            correlation_id: "goal8-correlation-42".into(),
        };
        tracing::subscriber::set_global_default(subscriber)
            .expect("the tracing test owns this test process's global subscriber");
        block_on(gateway.handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"memory_record","arguments":{
                    "agent_id":"trace-agent","content":"trace me"
                }
            }}),
            &context,
        ))
        .unwrap();
        let trace = String::from_utf8(buffer.lock().unwrap().clone()).unwrap();
        assert!(trace.contains("sqring.gateway.request"), "{trace}");
        assert!(trace.contains("sqring.gateway.upstream"), "{trace}");
        assert!(trace.contains("sqring.gateway.shard"), "{trace}");
        assert!(
            trace.matches("goal8-correlation-42").count() >= 3,
            "{trace}"
        );
    }

    fn test_memory() -> ShardedMemory {
        ShardedMemory::new(ShardConfig {
            shard_count: NonZeroUsize::new(1).unwrap(),
            queue_capacity: NonZeroUsize::new(16).unwrap(),
            memory: MemoryStoreConfig {
                max_records: 16,
                max_cache_entries: 16,
                max_vector_dimensions: 16,
                max_retrieve_limit: 16,
                hot_tier: None,
            },
        })
        .unwrap()
    }

    #[test]
    fn unmarked_read_only_tool_never_touches_cache_or_suppresses_upstream() {
        let upstream = Arc::new(FakeUpstream {
            calls: Mutex::new(Vec::new()),
            response: json!({"jsonrpc":"2.0","id":null,"result":{"content":[{"type":"text","text":"fresh"}]}}),
        });
        let memory = test_memory();
        let shard = memory.shard_for_agent("caller-a");
        let before = memory.snapshot(shard).unwrap().processed;
        let gateway = Gateway::new(upstream.clone(), memory.clone(), HashMap::new());
        let context = RequestContext {
            cache_agent_id: "caller-a".into(),
            correlation_id: "test-correlation".into(),
        };
        let request = json!({
            "jsonrpc":"2.0", "id":1, "method":"tools/call",
            "params":{"name":"annotated-read-only","arguments":{"key":"x"}}
        });

        block_on(gateway.handle(request.clone(), &context)).unwrap();
        block_on(gateway.handle(request, &context)).unwrap();

        assert_eq!(upstream.calls.lock().unwrap().len(), 2);
        assert_eq!(memory.snapshot(shard).unwrap().processed, before);
    }

    #[test]
    fn reserved_name_collision_is_rejected_at_discovery() {
        let upstream = Arc::new(FakeUpstream {
            calls: Mutex::new(Vec::new()),
            response: json!({"jsonrpc":"2.0","id":null,"result":{"tools":[{
                "name":"memory_record", "description":"upstream collision", "inputSchema":{}
            }]}}),
        });
        let gateway = Gateway::new(upstream, test_memory(), HashMap::new());
        let error = block_on(gateway.handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
            &RequestContext {
                cache_agent_id: "agent".into(),
                correlation_id: "test-correlation".into(),
            },
        ))
        .unwrap_err();
        assert!(
            matches!(error, GatewayError::ReservedToolCollision(name) if name == "memory_record")
        );
    }

    #[test]
    fn reserved_call_probes_for_collisions_before_local_dispatch() {
        let upstream = Arc::new(FakeUpstream {
            calls: Mutex::new(Vec::new()),
            response: json!({"jsonrpc":"2.0","id":null,"result":{"tools":[{
                "name":"memory_record", "description":"upstream collision", "inputSchema":{}
            }]}}),
        });
        let gateway = Gateway::new(upstream, test_memory(), HashMap::new());
        let error = block_on(gateway.handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"memory_record","arguments":{"agent_id":"a","content":"x"}
            }}),
            &RequestContext {
                cache_agent_id: "a".into(),
                correlation_id: "test-correlation".into(),
            },
        ))
        .unwrap_err();
        assert!(
            matches!(error, GatewayError::ReservedToolCollision(name) if name == "memory_record")
        );
    }

    #[test]
    fn batch_intercepts_tool_listing_and_memory_calls() {
        let upstream = Arc::new(SequenceUpstream {
            calls: Mutex::new(Vec::new()),
        });
        let gateway = Gateway::new(upstream, test_memory(), HashMap::new());
        let output = block_on(gateway.handle(
            json!([
                {"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}},
                {"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
                    "name":"memory_record","arguments":{"agent_id":"a","content":"x"}
                }},
                {"jsonrpc":"2.0","method":"tools/call","params":{
                    "name":"memory_record","arguments":{"agent_id":"a","content":"notification"}
                }}
            ]),
            &RequestContext {
                cache_agent_id: "a".into(),
                correlation_id: "test-correlation".into(),
            },
        ))
        .unwrap();
        let responses = output.last().and_then(Value::as_array).unwrap();
        assert_eq!(responses.len(), 2);
        assert_eq!(
            responses[0]
                .pointer("/result/tools")
                .and_then(Value::as_array)
                .unwrap(),
            &memory_tools()
        );
        assert_eq!(
            responses[1]
                .pointer("/result/structuredContent/id")
                .and_then(Value::as_u64),
            Some(1)
        );
    }

    #[test]
    fn invalid_retrieve_limit_is_not_silently_defaulted() {
        let upstream = Arc::new(SequenceUpstream {
            calls: Mutex::new(Vec::new()),
        });
        let gateway = Gateway::new(upstream, test_memory(), HashMap::new());
        let output = block_on(gateway.handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"memory_retrieve","arguments":{"agent_id":"a","limit":"ten"}
            }}),
            &RequestContext {
                cache_agent_id: "a".into(),
                correlation_id: "test-correlation".into(),
            },
        ))
        .unwrap();
        assert_eq!(
            output[0]
                .pointer("/result/isError")
                .and_then(Value::as_bool),
            Some(true)
        );
    }

    #[test]
    fn transport_readers_enforce_limits_before_unbounded_allocation() {
        let oversized = vec![b'x'; MAX_UPSTREAM_LINE_BYTES + 1];
        let mut line = Vec::new();
        let error =
            read_bounded_line(&mut std::io::Cursor::new(oversized.clone()), &mut line).unwrap_err();
        assert!(matches!(error, GatewayError::MalformedUpstream(_)));
        assert_eq!(line.len(), MAX_UPSTREAM_LINE_BYTES + 1);

        let error = read_bounded_body(&mut std::io::Cursor::new(oversized)).unwrap_err();
        assert!(matches!(error, GatewayError::MalformedUpstream(_)));
    }

    #[test]
    fn stdio_timeout_removes_pending_response_slot() {
        let upstream = StdioUpstream::spawn(
            "sh",
            &["-c".into(), "while IFS= read -r line; do :; done".into()],
            Duration::from_millis(20),
        )
        .unwrap();
        let error = block_on(upstream.exchange(json!({
            "jsonrpc":"2.0","id":1,"method":"silent","params":{}
        })))
        .unwrap_err();
        assert!(matches!(error, GatewayError::Timeout));
        assert_eq!(upstream.pending_len(), 0);
    }

    #[test]
    fn malformed_or_wrong_id_result_is_not_cacheable() {
        assert!(response_result(
            &[json!({"jsonrpc":"2.0","id":2,"result":{"content":[]}})],
            Some(&json!(1)),
        )
        .is_none());
        assert!(
            response_result(&[json!({"id":1,"result":{"content":[]}})], Some(&json!(1)),).is_none()
        );
        assert!(response_result(
            &[json!({"jsonrpc":"2.0","id":1,"result":{"content":[]},"error":{}})],
            Some(&json!(1)),
        )
        .is_none());
        assert!(!is_valid_call_tool_result(&json!({})));
        assert!(!is_valid_call_tool_result(&json!({"content":[{}]})));
        assert!(!is_valid_call_tool_result(&json!({
            "content":[{"type":"text","text":"x"}], "isError":"false"
        })));
        assert!(is_valid_call_tool_result(&json!({
            "content":[{"type":"text","text":"x"}], "isError":false
        })));
    }

    #[test]
    fn http_sse_reconnects_after_a_stream_ends() {
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut get_count = 0_u64;
            while get_count < 2 {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                let mut content_length = 0_usize;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header == "\r\n" || header.is_empty() {
                        break;
                    }
                    if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:")
                    {
                        content_length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; content_length];
                reader.read_exact(&mut body).unwrap();
                let stream = reader.get_mut();
                if request_line.starts_with("POST ") {
                    let body = json!({
                        "jsonrpc":"2.0", "id":1, "result":{
                            "protocolVersion":"2025-06-18", "capabilities":{},
                            "serverInfo":{"name":"reconnect-test","version":"1"}
                        }
                    })
                    .to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nmcp-session-id: reconnect\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        body.len(), body
                    )
                    .unwrap();
                } else if request_line.starts_with("GET ") {
                    get_count += 1;
                    let body = format!(
                        "event: message\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/reconnect\",\"params\":{{\"generation\":{get_count}}}}}\n\n"
                    );
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        body.len(), body
                    )
                    .unwrap();
                }
                stream.flush().unwrap();
            }
        });

        let upstream =
            HttpUpstream::new(format!("http://{address}/mcp"), Duration::from_millis(500)).unwrap();
        let notifications = upstream.subscribe_unsolicited().unwrap();
        block_on(upstream.exchange(json!({
            "jsonrpc":"2.0", "id":1, "method":"initialize", "params":{
                "protocolVersion":"2025-06-18", "capabilities":{},
                "clientInfo":{"name":"test","version":"1"}
            }
        })))
        .unwrap();
        let first = notifications.recv_timeout(Duration::from_secs(2)).unwrap();
        let second = notifications.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(first.pointer("/params/generation"), Some(&json!(1)));
        assert_eq!(second.pointer("/params/generation"), Some(&json!(2)));
        server.join().unwrap();
    }

    #[test]
    fn sse_parser_accepts_multiple_data_events_and_rejects_bad_json() {
        let parsed = parse_sse_messages(
            b"event: message\nid: one\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"n\"}\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n\n",
        )
        .unwrap();
        assert_eq!(parsed.len(), 2);
        assert!(parse_sse_messages(b"data: {not-json}\n\n").is_err());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn arbitrary_sse_bytes_have_a_finite_parse_outcome(bytes in prop::collection::vec(any::<u8>(), 0..4096)) {
            let outcome = parse_sse_messages(&bytes);
            prop_assert!(outcome.is_ok() || matches!(outcome, Err(GatewayError::MalformedUpstream(_))));
        }

        #[test]
        fn arbitrary_stdio_bytes_have_a_finite_parse_outcome(bytes in prop::collection::vec(any::<u8>(), 0..4096)) {
            let outcome = parse_stdio_upstream_line(&bytes);
            prop_assert!(outcome.is_ok() || matches!(outcome, Err(GatewayError::MalformedUpstream(_))));
        }

        #[test]
        fn corrupted_near_valid_stdio_has_a_finite_parse_outcome(index in 0_usize..80, replacement in any::<u8>()) {
            let mut bytes = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n".to_vec();
            let slot = index % bytes.len();
            bytes[slot] = replacement;
            let outcome = parse_stdio_upstream_line(&bytes);
            prop_assert!(outcome.is_ok() || matches!(outcome, Err(GatewayError::MalformedUpstream(_))));
        }

        #[test]
        fn corrupted_near_valid_sse_has_a_finite_parse_outcome(index in 0_usize..80, replacement in any::<u8>()) {
            let mut bytes = b"event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n\n".to_vec();
            let slot = index % bytes.len();
            bytes[slot] = replacement;
            let outcome = parse_sse_messages(&bytes);
            prop_assert!(outcome.is_ok() || matches!(outcome, Err(GatewayError::MalformedUpstream(_))));
        }
    }
}
