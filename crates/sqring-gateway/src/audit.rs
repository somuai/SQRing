use crate::{format_time, GatewayError, RequestContext};
use serde_json::{json, Value};
use std::{io::Write, sync::Arc};

#[derive(Debug, Clone, PartialEq)]
pub struct AuditEntry {
    pub timestamp: String,
    pub caller: String,
    pub correlation_id: String,
    pub tool: String,
    pub arguments: Value,
    pub result: Value,
    pub source: AuditSource,
    pub outcome: AuditOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditSource {
    Upstream,
    Cache,
    Gateway,
    Native,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditOutcome {
    Success,
    ToolError,
    Rejected,
    TransportError,
    Notification,
    Interrupted,
    CacheHit,
}

impl AuditOutcome {
    pub fn status(self) -> &'static str {
        match self {
            Self::Success | Self::Notification => "success",
            Self::ToolError | Self::Rejected => "tool_error",
            Self::TransportError | Self::Interrupted => "transport_error",
            Self::CacheHit => "cache_hit",
        }
    }
}

pub trait AuditSink: Send + Sync {
    fn record(&self, entry: &AuditEntry) -> Result<(), String>;
}

/// Dedicated JSON Lines sink, independent of tracing filters. No in-process
/// queue is retained; operators must capture stderr and manage access/retention.
#[derive(Debug, Default)]
pub struct StderrAuditSink;

impl AuditSink for StderrAuditSink {
    fn record(&self, entry: &AuditEntry) -> Result<(), String> {
        let value = json!({
            "event":"sqring_gateway_audit", "timestamp":entry.timestamp,
            "caller":entry.caller, "correlation_id":entry.correlation_id,
            "tool":entry.tool, "arguments":entry.arguments,
            "status":entry.outcome.status(),
            "interrupted":entry.outcome == AuditOutcome::Interrupted,
            "source":match entry.source { AuditSource::Upstream => "upstream", AuditSource::Cache => "cache", AuditSource::Gateway => "gateway", AuditSource::Native => "native" },
        });
        let mut stderr = std::io::stderr().lock();
        serde_json::to_writer(&mut stderr, &value).map_err(|error| error.to_string())?;
        stderr.write_all(b"\n").map_err(|error| error.to_string())?;
        stderr.flush().map_err(|error| error.to_string())
    }
}

/// Compatibility name: this sink also uses the dedicated writer, never a
/// filterable tracing event. Prefer `StderrAuditSink` for new integrations.
#[derive(Debug, Default)]
pub struct TracingAuditSink;
impl AuditSink for TracingAuditSink {
    fn record(&self, entry: &AuditEntry) -> Result<(), String> {
        StderrAuditSink.record(entry)
    }
}

pub(crate) fn redact_arguments(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| {
                    let lower = key.to_ascii_lowercase();
                    let value = if ["password", "secret", "token", "key"]
                        .iter()
                        .any(|needle| lower.contains(needle))
                    {
                        Value::String("[REDACTED]".into())
                    } else {
                        redact_arguments(value)
                    };
                    (key.clone(), value)
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.iter().map(redact_arguments).collect()),
        _ => value.clone(),
    }
}

pub(crate) struct PendingAudit {
    sink: Arc<dyn AuditSink>,
    entry: AuditEntry,
    armed: bool,
}

impl PendingAudit {
    pub(crate) fn new(
        sink: Arc<dyn AuditSink>,
        context: &RequestContext,
        tool: &str,
        arguments: &Value,
    ) -> Self {
        Self {
            sink,
            armed: true,
            entry: AuditEntry {
                timestamp: format_time(time::OffsetDateTime::now_utc()),
                caller: context.cache_agent_id.clone(),
                correlation_id: context.correlation_id.clone(),
                tool: tool.to_owned(),
                arguments: redact_arguments(arguments),
                result: json!({"interrupted":"call future dropped; execution outcome unknown"}),
                source: AuditSource::Gateway,
                outcome: AuditOutcome::Interrupted,
            },
        }
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.armed
    }

    pub(crate) fn finish(
        &mut self,
        result: Value,
        source: AuditSource,
        outcome: AuditOutcome,
    ) -> Result<(), GatewayError> {
        // Disarm before the sink invocation: a sink error is one failed attempt,
        // not a second misleading cancellation entry from Drop.
        self.armed = false;
        self.entry.timestamp = format_time(time::OffsetDateTime::now_utc());
        self.entry.result = redact_arguments(&result);
        self.entry.source = source;
        self.entry.outcome = outcome;
        self.sink.record(&self.entry).map_err(GatewayError::Audit)
    }
}

impl Drop for PendingAudit {
    fn drop(&mut self) {
        if self.armed {
            self.entry.timestamp = format_time(time::OffsetDateTime::now_utc());
            if self.sink.record(&self.entry).is_err() {
                let _ = writeln!(
                    std::io::stderr(),
                    "SQRing audit write failed for interrupted call"
                );
            }
        }
    }
}
