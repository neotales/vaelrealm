//! In-process telemetry hooks.
//!
//! These types are shaped so a later OpenTelemetry exporter can consume them.
//! This crate does not depend on an OpenTelemetry SDK.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;

use crate::SecretRedactor;
use serde::{Deserialize, Serialize};

/// Severity for [`TelemetryEvent::Log`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Operator-facing failure.
    Error,
    /// Recoverable or surprising condition.
    Warn,
    /// Normal progress.
    Info,
    /// Diagnostic detail.
    Debug,
    /// High-volume tracing detail.
    Trace,
}

/// One telemetry record.
///
/// Every variant carries a sorted attribute map so exporters do not have to
/// special-case missing context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TelemetryEvent {
    /// A span opened.
    SpanStart {
        /// Span name.
        name: String,
        /// Span attributes.
        attributes: BTreeMap<String, String>,
    },
    /// A span closed.
    SpanEnd {
        /// Span name, matching the corresponding start when the caller has one.
        name: String,
        /// Elapsed time in milliseconds.
        duration_ms: u64,
        /// False when the span ended in failure.
        ok: bool,
        /// Failure text, already scrubbed by the caller.
        error: Option<String>,
        /// Span attributes.
        attributes: BTreeMap<String, String>,
    },
    /// A monotonic counter sample.
    Counter {
        /// Instrument name.
        name: String,
        /// Amount to add.
        value: u64,
        /// Instrument attributes.
        attributes: BTreeMap<String, String>,
    },
    /// A histogram sample.
    Histogram {
        /// Instrument name.
        name: String,
        /// Observed value.
        value: f64,
        /// Instrument attributes.
        attributes: BTreeMap<String, String>,
    },
    /// A structured log line.
    Log {
        /// Severity.
        level: LogLevel,
        /// Message text. Callers scrub secrets before recording.
        message: String,
        /// Log attributes.
        attributes: BTreeMap<String, String>,
    },
}

/// Receives [`TelemetryEvent`] values.
///
/// Implementations must be safe to share across threads. They must not panic
/// on a full buffer or a shut-down exporter.
pub trait TelemetrySink: Send + Sync {
    /// Records one event.
    fn record(&self, event: TelemetryEvent);
}

/// Redacts every textual event field before handing it to another sink.
///
/// Structured attribute values must also be scrubbed before JSON serialization.
pub struct RedactingTelemetrySink {
    sink: Arc<dyn TelemetrySink>,
    redactor: Arc<SecretRedactor>,
}

impl RedactingTelemetrySink {
    /// Wraps `sink` with the shared, dynamically updated secret registry.
    pub fn new(sink: Arc<dyn TelemetrySink>, redactor: Arc<SecretRedactor>) -> Self {
        Self { sink, redactor }
    }
}

impl TelemetrySink for RedactingTelemetrySink {
    fn record(&self, mut event: TelemetryEvent) {
        let (text, attributes) = match &mut event {
            TelemetryEvent::SpanStart { name, attributes }
            | TelemetryEvent::Counter {
                name, attributes, ..
            }
            | TelemetryEvent::Histogram {
                name, attributes, ..
            } => (name, attributes),
            TelemetryEvent::SpanEnd {
                name,
                error,
                attributes,
                ..
            } => {
                if let Some(error) = error {
                    *error = self.redactor.scrub(error);
                }
                (name, attributes)
            }
            TelemetryEvent::Log {
                message,
                attributes,
                ..
            } => (message, attributes),
        };
        *text = self.redactor.scrub(text);
        *attributes = std::mem::take(attributes)
            .into_iter()
            .map(|(key, value)| (self.redactor.scrub(&key), self.redactor.scrub(&value)))
            .collect();
        self.sink.record(event);
    }
}

/// Discards every event.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopTelemetrySink;

impl TelemetrySink for NoopTelemetrySink {
    fn record(&self, _event: TelemetryEvent) {}
}

/// Bounded ring buffer of events, oldest dropped first.
pub struct InMemoryTelemetrySink {
    capacity: usize,
    events: Mutex<VecDeque<TelemetryEvent>>,
}

impl fmt::Debug for InMemoryTelemetrySink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InMemoryTelemetrySink")
            .field("capacity", &self.capacity)
            .field("len", &self.len())
            .finish()
    }
}

impl InMemoryTelemetrySink {
    /// Stores at most `capacity` events. Zero discards everything.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            events: Mutex::new(VecDeque::new()),
        }
    }

    /// Number of events currently retained.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.lock().map(|guard| guard.len()).unwrap_or(0)
    }

    /// True when no events are retained.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// A copy of the retained events, oldest first.
    #[must_use]
    pub fn snapshot(&self) -> Vec<TelemetryEvent> {
        self.events
            .lock()
            .map(|guard| guard.iter().cloned().collect())
            .unwrap_or_default()
    }
}

impl TelemetrySink for InMemoryTelemetrySink {
    fn record(&self, event: TelemetryEvent) {
        let Ok(mut events) = self.events.lock() else {
            return;
        };
        if self.capacity == 0 {
            return;
        }
        while events.len() >= self.capacity {
            events.pop_front();
        }
        events.push_back(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter(name: &str, value: u64) -> TelemetryEvent {
        TelemetryEvent::Counter {
            name: name.to_owned(),
            value,
            attributes: BTreeMap::from([("resource".to_owned(), "dns".to_owned())]),
        }
    }

    #[test]
    fn memory_sink_is_a_bounded_ring() {
        let sink = InMemoryTelemetrySink::new(2);
        sink.record(counter("a", 1));
        sink.record(counter("b", 2));
        sink.record(counter("c", 3));
        let snapshot = sink.snapshot();
        assert_eq!(snapshot.len(), 2);
        assert!(matches!(&snapshot[0], TelemetryEvent::Counter { name, .. } if name == "b"));
        assert!(
            matches!(&snapshot[1], TelemetryEvent::Counter { name, value, .. } if name == "c" && *value == 3)
        );
    }

    #[test]
    fn noop_and_zero_capacity_drop_events() {
        let noop = NoopTelemetrySink;
        noop.record(TelemetryEvent::Log {
            level: LogLevel::Info,
            message: "hello".to_owned(),
            attributes: BTreeMap::new(),
        });
        let sink = InMemoryTelemetrySink::new(0);
        sink.record(TelemetryEvent::SpanStart {
            name: "plan".to_owned(),
            attributes: BTreeMap::new(),
        });
        sink.record(TelemetryEvent::SpanEnd {
            name: "plan".to_owned(),
            duration_ms: 4,
            ok: true,
            error: None,
            attributes: BTreeMap::new(),
        });
        sink.record(TelemetryEvent::Histogram {
            name: "apply_ms".to_owned(),
            value: 1.5,
            attributes: BTreeMap::new(),
        });
        assert!(sink.is_empty());
    }
}
