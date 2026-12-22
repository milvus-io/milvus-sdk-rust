// Licensed to the LF AI & Data foundation under one
// or more contributor license agreements. See the NOTICE file
// distributed with this work for additional information
// regarding copyright ownership. The ASF licenses this file
// to you under the Apache License, Version 2.0 (the
// "License"); you may not use this file except in compliance
// with the License. You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Consumer-facing OpenTelemetry tracing and metrics (the `otel` feature).
//!
//! When the `otel` feature is enabled and the host application has installed a global
//! `opentelemetry::global` tracer/meter provider, every logical client operation (Search, Query,
//! Insert, Upsert, Delete, RunAnalyzer) is recorded as a client-kind span on the SDK's tracer and
//! measured by a call counter and a duration histogram on the SDK's meter. The W3C
//! `traceparent`/`tracestate` are injected into the gRPC metadata of every RPC attempt together
//! with the matching `client_request_id`, so client spans link up with server-side Milvus
//! telemetry into one distributed trace.
//!
//! No SDK configuration is required: signals flow to whatever global provider the host application
//! installed, and with no provider registered the OpenTelemetry global API is a no-op so the
//! recording cost is negligible. With the feature disabled every item in this module is a no-op.

#[cfg(feature = "otel")]
use std::time::Instant;

/// The SDK's OpenTelemetry instrumentation name (tracer/meter source name).
#[cfg(feature = "otel")]
pub(crate) const SDK_NAME: &str = "milvus-sdk-rust";

/// The tag key carrying the RPC system (`grpc`).
#[cfg(feature = "otel")]
pub(crate) const RPC_SYSTEM_TAG: &str = "rpc.system";

/// The tag key carrying the logical SDK operation (e.g. `Search`).
#[cfg(feature = "otel")]
pub(crate) const OPERATION_TAG: &str = "milvus.operation";

/// The tag key carrying the target collection name, when the operation targets a collection.
#[cfg(feature = "otel")]
pub(crate) const COLLECTION_TAG: &str = "db.collection.name";

/// The tag key carrying the outcome of the operation (`ok` or `error`).
#[cfg(feature = "otel")]
pub(crate) const STATUS_TAG: &str = "status";

/// The name of the gRPC-call counter instrument.
#[cfg(feature = "otel")]
pub(crate) const CALLS_METRIC: &str = "milvus.client.rpc.calls";

/// The name of the gRPC-call duration histogram instrument.
#[cfg(feature = "otel")]
pub(crate) const DURATION_METRIC: &str = "milvus.client.rpc.duration";

/// The W3C trace context carried by one client operation, delivered to the gRPC interceptor via a
/// task-local so every RPC attempt (including retries) injects matching headers.
#[cfg(feature = "otel")]
#[derive(Clone, Debug)]
pub(crate) struct ActiveTrace {
    trace_id: String,
    traceparent: String,
    tracestate: Option<String>,
}

#[cfg(feature = "otel")]
impl ActiveTrace {
    /// The lowercase 32-hex OpenTelemetry TraceID of the operation's span.
    pub(crate) fn trace_id(&self) -> &str {
        &self.trace_id
    }

    /// The W3C `traceparent` header value (`version-traceid-spanid-flags`).
    pub(crate) fn traceparent(&self) -> &str {
        &self.traceparent
    }

    /// The optional W3C `tracestate` header value.
    pub(crate) fn tracestate(&self) -> Option<&str> {
        self.tracestate.as_deref()
    }
}

/// Context carried by an active SDK span scope: the W3C trace headers to inject (when a span was
/// recorded), the optional API-level parent span context, and whether the current task is inside a
/// logical operation (so the per-RPC instrumentation in `with_rpc_span` leaves those RPCs to the
/// operation's span).
///
/// Stored in a single task-local so wrapping a facade embeds its future only once (nesting multiple
/// `tokio::task_local` scopes would embed the often-large operation future once per scope and can
/// overflow the test/application stack).
#[cfg(feature = "otel")]
#[derive(Clone)]
pub(crate) struct OperationContext {
    active_trace: Option<ActiveTrace>,
    api_context: Option<opentelemetry::Context>,
    logical: bool,
}

#[cfg(feature = "otel")]
tokio::task_local! {
    static OPERATION_CONTEXT: OperationContext;
}

/// A client-kind OpenTelemetry span covering one logical SDK operation and all of its retried RPCs.
#[cfg(feature = "otel")]
pub(crate) struct OperationScope {
    operation: String,
    span: opentelemetry::global::BoxedSpan,
    span_valid: bool,
    instruments: Instruments,
    started: Instant,
    finished: bool,
}

#[cfg(not(feature = "otel"))]
pub(crate) struct OperationScope;

#[cfg(feature = "otel")]
struct Instruments {
    calls: opentelemetry::metrics::Counter<u64>,
    duration: opentelemetry::metrics::Histogram<f64>,
}

impl OperationScope {
    /// Creates an operation scope, parented on the current OpenTelemetry context.
    ///
    /// The scope is created whenever the `otel` feature is enabled so the call counter and duration
    /// histogram flow to whichever global meter provider the host application installed,
    /// independently of whether a tracer provider (and therefore a recorded span) is present. With
    /// no provider registered every operation is a cheap no-op.
    #[cfg(feature = "otel")]
    pub(crate) fn start(operation: String, collection: &str) -> Option<Self> {
        use opentelemetry::trace::{Span, SpanKind, Tracer};
        let tracer = opentelemetry::global::tracer(SDK_NAME);
        let parent = OPERATION_CONTEXT
            .try_with(|context| context.api_context.clone())
            .ok()
            .flatten()
            .unwrap_or_else(opentelemetry::Context::current);
        let mut span = tracer.build_with_context(
            tracer
                .span_builder(operation.clone())
                .with_kind(SpanKind::Client),
            &parent,
        );
        let span_valid = span.span_context().is_valid();
        if span_valid {
            span.set_attribute(opentelemetry::KeyValue::new(RPC_SYSTEM_TAG, "grpc"));
            span.set_attribute(opentelemetry::KeyValue::new(
                OPERATION_TAG,
                operation.clone(),
            ));
            if !collection.is_empty() {
                span.set_attribute(opentelemetry::KeyValue::new(
                    COLLECTION_TAG,
                    collection.to_owned(),
                ));
            }
        }
        Some(Self {
            operation,
            span,
            span_valid,
            instruments: instruments(),
            started: Instant::now(),
            finished: false,
        })
    }

    #[cfg(not(feature = "otel"))]
    pub(crate) fn start(_operation: String, _collection: &str) -> Option<Self> {
        None
    }

    /// Marks the span as an API-level parent (`milvus.api=true`), so a logical operation span that
    /// already covers a whole multi-RPC facade also serves as its parent span.
    #[cfg(feature = "otel")]
    pub(crate) fn mark_as_api_span(&mut self) {
        use opentelemetry::trace::Span;
        if self.span_valid {
            self.span
                .set_attribute(opentelemetry::KeyValue::new("milvus.api", "true"));
        }
    }

    /// The W3C trace context of the operation's span, when the span was recorded.
    #[cfg(feature = "otel")]
    pub(crate) fn active_trace(&self) -> Option<ActiveTrace> {
        use opentelemetry::trace::Span;
        if !self.span_valid {
            return None;
        }
        let context = self.span.span_context();
        let state = context.trace_state().header();
        Some(ActiveTrace {
            trace_id: context.trace_id().to_string(),
            traceparent: w3c_traceparent(context),
            tracestate: (!state.is_empty()).then_some(state),
        })
    }

    /// Runs `future` with the operation's trace context and in-operation marker scoped to the
    /// current task, so the gRPC interceptor injects matching W3C headers on every RPC attempt of
    /// the operation and nested RPC instrumentation is skipped.
    #[cfg(feature = "otel")]
    pub(crate) async fn wrap<F>(&self, future: F) -> F::Output
    where
        F: std::future::Future,
    {
        OPERATION_CONTEXT
            .scope(
                OperationContext {
                    active_trace: self.active_trace(),
                    api_context: None,
                    logical: true,
                },
                future,
            )
            .await
    }

    #[cfg(not(feature = "otel"))]
    pub(crate) async fn wrap<F>(&self, future: F) -> F::Output
    where
        F: std::future::Future,
    {
        future.await
    }

    /// Ends the span (when recorded) and records the call counter and duration histogram.
    #[cfg(feature = "otel")]
    pub(crate) fn finish<T>(&mut self, result: &crate::v2::error::Result<T>) {
        use opentelemetry::trace::{Span, Status};
        self.finished = true;
        // The `status` tag is bounded (`ok`/`error`) on the span attribute and on the metric labels
        // so each distinct error message does not become a new series on metric backends; the full
        // error detail is carried by the span's status description only.
        let outcome = match result {
            Ok(_) => "ok",
            Err(_) => "error",
        };
        if self.span_valid {
            let status = match result {
                Ok(_) => Status::Ok,
                Err(error) => Status::error(error.to_string()),
            };
            self.span
                .set_attribute(opentelemetry::KeyValue::new(STATUS_TAG, outcome.to_owned()));
            self.span.set_status(status);
            self.span.end();
        }
        self.record_metrics(outcome, self.started.elapsed());
    }

    #[cfg(not(feature = "otel"))]
    pub(crate) fn finish<T>(&mut self, _result: &crate::v2::error::Result<T>) {}

    /// Records the call counter and duration histogram for `outcome`.
    #[cfg(feature = "otel")]
    fn record_metrics(&self, outcome: &str, elapsed: std::time::Duration) {
        let attributes = [
            opentelemetry::KeyValue::new(OPERATION_TAG, self.operation.clone()),
            opentelemetry::KeyValue::new(STATUS_TAG, outcome.to_owned()),
        ];
        self.instruments.calls.add(1, &attributes);
        self.instruments
            .duration
            .record(elapsed.as_secs_f64(), &attributes);
    }
}

/// Closes the span and records the call counter/duration when the operation future is cancelled or
/// dropped before [`OperationScope::finish`] ran, so batch exporters do not retain an open span and
/// the metric series stays consistent with the emitted error span. The metrics are recorded
/// regardless of span validity/sampling (matching `finish`), so a cancelled operation is present in
/// `milvus.client.rpc.calls`/`milvus.client.rpc.duration` even in metrics-only or sampled-out
/// deployments; only the span close is gated on the span being recorded.
#[cfg(feature = "otel")]
impl Drop for OperationScope {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        use opentelemetry::trace::Span;
        if self.span_valid && self.span.is_recording() {
            self.span.set_status(opentelemetry::trace::Status::error(
                "operation cancelled before completion",
            ));
            self.span.end();
        }
        self.record_metrics("error", self.started.elapsed());
    }
}

/// Runs one retried gRPC call (`future`) inside an operation scope, recording a client-kind span,
/// call counter, and duration histogram for RPCs that are not already covered by a logical
/// operation scope. RPCs made inside a logical operation (Search, Query, Insert, ...) are left to
/// the operation's span so each logical call is recorded exactly once.
///
/// The bare RPC is named with its PascalCase-normalized method name (e.g. `search` ->
/// `Search`, `describe_collection` -> `DescribeCollection`), matching the casing of the logical
/// operation names so `milvus.operation` stays a single naming convention.
///
/// When the host application has no ambient span current, each bare RPC span is a root span and
/// starts a new trace, so polling/iterator loops (e.g. `wait_for_collection_loading`, iterator page
/// requests) emit one short trace per RPC. Installing an ambient span around the workload (the
/// standard OpenTelemetry setup) parents all these RPC spans into that single trace; to group a
/// loop into one trace without a host span, wrap the loop in a span of your own or batch the calls
/// under [`with_client_request_id`](crate::v2::with_client_request_id) scopes.
#[cfg(feature = "otel")]
pub(crate) async fn with_rpc_span<T, F>(operation: &'static str, future: F) -> F::Output
where
    F: std::future::Future<Output = crate::v2::error::Result<T>>,
{
    // Inside a logical operation the RPCs are covered by the operation's span; inside an API-level
    // parent span they become children of it and reuse its trace context (no second scope, so the
    // facade future is not embedded twice).
    let (logical, api_context) = OPERATION_CONTEXT
        .try_with(|context| (context.logical, context.api_context.clone()))
        .unwrap_or((false, None));
    if logical {
        return future.await;
    }
    let operation = pascal_case(operation);
    match OperationScope::start(operation, "") {
        Some(scope) => {
            let mut scope = scope;
            let result = if api_context.is_some() {
                future.await
            } else {
                scope.wrap(future).await
            };
            scope.finish(&result);
            result
        }
        None => future.await,
    }
}

#[cfg(not(feature = "otel"))]
pub(crate) async fn with_rpc_span<T, F>(_operation: &'static str, future: F) -> F::Output
where
    F: std::future::Future<Output = crate::v2::error::Result<T>>,
{
    future.await
}

/// The pieces of an API-level parent span that a caller (e.g. an iterator) holds across its
/// multi-stage operation and scopes over each step.
#[derive(Clone)]
pub(crate) struct ApiSpanHandle {
    #[cfg(feature = "otel")]
    context: opentelemetry::Context,
    #[cfg(feature = "otel")]
    active_trace: Option<ActiveTrace>,
}

/// Starts an API-level parent span and returns a handle holding it. The span is ended when the last
/// reference to the handle's context drops (the SDK span's `Drop` ends and exports it), so an
/// iterator can hold the handle for the whole iteration and end it on completion or drop. With no
/// tracer provider registered returns `None`.
#[cfg(feature = "otel")]
pub(crate) fn api_span_context(name: &'static str) -> Option<ApiSpanHandle> {
    use opentelemetry::trace::{Span, SpanKind, TraceContextExt, Tracer};
    let tracer = opentelemetry::global::tracer(SDK_NAME);
    let mut span = tracer.build_with_context(
        tracer.span_builder(name).with_kind(SpanKind::Client),
        &opentelemetry::Context::current(),
    );
    if !span.span_context().is_valid() {
        return None;
    }
    span.set_attribute(opentelemetry::KeyValue::new("milvus.api", "true"));
    let state = span.span_context().trace_state().header();
    let active_trace = Some(ActiveTrace {
        trace_id: span.span_context().trace_id().to_string(),
        traceparent: w3c_traceparent(span.span_context()),
        tracestate: (!state.is_empty()).then_some(state),
    });
    let context = opentelemetry::Context::current_with_span(span);
    Some(ApiSpanHandle {
        context,
        active_trace,
    })
}

#[cfg(not(feature = "otel"))]
pub(crate) fn api_span_context(_name: &'static str) -> Option<ApiSpanHandle> {
    None
}

/// Scopes `future` with an API-level parent span's context, so the RPC spans created inside parent
/// under it and reuse its trace headers. Used by iterators and multi-stage facades to cover each
/// page/RPC step.
#[cfg(feature = "otel")]
pub(crate) async fn with_api_span_handle<F>(handle: Option<ApiSpanHandle>, future: F) -> F::Output
where
    F: std::future::Future,
{
    match handle {
        Some(api) => {
            OPERATION_CONTEXT
                .scope(
                    OperationContext {
                        active_trace: api.active_trace,
                        api_context: Some(api.context),
                        logical: false,
                    },
                    future,
                )
                .await
        }
        None => future.await,
    }
}

#[cfg(not(feature = "otel"))]
pub(crate) async fn with_api_span_handle<F>(_handle: Option<ApiSpanHandle>, future: F) -> F::Output
where
    F: std::future::Future,
{
    future.await
}

/// Converts a snake_case RPC method name to PascalCase (e.g. `describe_collection` ->
/// `DescribeCollection`), matching the casing of logical operation names like `Search`/`Query`.
#[cfg(feature = "otel")]
fn pascal_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = true;
    for ch in name.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// Returns the W3C trace headers to inject into gRPC metadata, when a valid trace context is
/// available. The enclosing client operation's span takes precedence; otherwise the host
/// application's ambient OpenTelemetry context is used.
///
/// The ambient fallback reads the thread-local `opentelemetry::Context::current()`. On a
/// multi-threaded runtime the span attached on the calling task may not be visible to the gRPC
/// interceptor when it runs on another worker thread. RPCs made inside a client operation (Search,
/// Query, Insert, ...) are unaffected because the operation's trace context is carried by a
/// task-local over the whole operation future; to propagate an ambient context to other RPCs, the
/// host application should install a runtime context propagator (e.g. the opentelemetry tokio
/// `Context`/`FutureExt` integration).
#[cfg(feature = "otel")]
pub(crate) fn trace_headers() -> Option<Vec<(&'static str, String)>> {
    if let Ok(context) = OPERATION_CONTEXT.try_with(Clone::clone) {
        if let Some(trace) = context.active_trace {
            let mut headers = vec![
                ("client_request_id", trace.trace_id().to_owned()),
                ("traceparent", trace.traceparent().to_owned()),
            ];
            if let Some(state) = trace.tracestate() {
                headers.push(("tracestate", state.to_owned()));
            }
            return Some(headers);
        }
    }
    use opentelemetry::trace::TraceContextExt;
    let context = opentelemetry::Context::current();
    let span_context = context.span().span_context().clone();
    if !span_context.is_valid() {
        return None;
    }
    let mut headers = vec![
        ("client_request_id", span_context.trace_id().to_string()),
        ("traceparent", w3c_traceparent(&span_context)),
    ];
    let state = span_context.trace_state().header();
    if !state.is_empty() {
        headers.push(("tracestate", state));
    }
    Some(headers)
}

#[cfg(not(feature = "otel"))]
pub(crate) fn trace_headers() -> Option<Vec<(&'static str, String)>> {
    None
}

#[cfg(feature = "otel")]
fn instruments() -> Instruments {
    let meter = opentelemetry::global::meter(SDK_NAME);
    let calls = meter.u64_counter(CALLS_METRIC).with_unit("calls").build();
    let duration = meter.f64_histogram(DURATION_METRIC).with_unit("s").build();
    Instruments { calls, duration }
}

/// Formats a W3C `traceparent` header value for a span context (`version-traceid-spanid-flags`).
#[cfg(feature = "otel")]
fn w3c_traceparent(context: &opentelemetry::trace::SpanContext) -> String {
    let flags = if context.is_sampled() { "01" } else { "00" };
    format!("00-{}-{}-{}", context.trace_id(), context.span_id(), flags)
}

#[cfg(all(test, feature = "otel"))]
mod tests {
    use super::*;

    #[test]
    fn w3c_traceparent_formats_version_traceid_spanid_flags() {
        use opentelemetry::trace::{SpanContext, SpanId, TraceFlags, TraceId, TraceState};

        let context = SpanContext::new(
            TraceId::from_hex("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
            SpanId::from_hex("00f067aa0ba902b7").unwrap(),
            TraceFlags::SAMPLED,
            true,
            TraceState::default(),
        );
        assert_eq!(
            w3c_traceparent(&context),
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01"
        );
        assert_eq!(
            context.trace_id().to_string(),
            "4bf92f3577b34da6a3ce929d0e0e4736"
        );
    }

    #[test]
    fn trace_headers_are_absent_without_a_trace_context() {
        // No active operation scope and no provider-registered ambient context: no headers.
        assert!(trace_headers().is_none());
    }

    #[test]
    fn pascal_case_normalizes_snake_case_rpc_names() {
        assert_eq!(pascal_case("describe_collection"), "DescribeCollection");
        assert_eq!(pascal_case("search"), "Search");
        assert_eq!(pascal_case("get_replicate_info"), "GetReplicateInfo");
        assert_eq!(pascal_case("run_analyzer"), "RunAnalyzer");
    }
}
