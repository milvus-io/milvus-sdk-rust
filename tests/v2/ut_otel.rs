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

//! In-process mock integration tests for the consumer-facing OpenTelemetry feature (`otel`).
//!
//! Kept in a dedicated test binary so its global tracer/meter provider mutations run in their own
//! process and cannot race other tests in the `v2_ut` binary. Run with
//! `cargo test --features otel --test v2_ut_otel`.

#![cfg(feature = "otel")]

#[path = "ut/common.rs"]
mod common;

use common::MockServer;
use milvus::v2::request::dql::{QueryIteratorRequest, QueryRequest};
use milvus::v2::{
    CollectionSchema, DataType, FieldSchema, IndexParam, IndexType, MetricType, TelemetryConfig,
};
use opentelemetry::trace::Status;
use opentelemetry_sdk::metrics::data::ResourceMetrics;
use opentelemetry_sdk::metrics::reader::MetricReader;
use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::trace::{InMemorySpanExporter, SdkTracerProvider};

// Serializes the tests in this binary: they mutate the process-global OpenTelemetry providers, so
// concurrent execution would let one test observe the other's providers.
static OTEL_PROVIDER_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn query_request() -> QueryRequest {
    QueryRequest::builder()
        .collection_name("books")
        .filter("id >= 0")
        .limit(10)
        .build()
        .unwrap()
}

fn metric_names(metrics: &[ResourceMetrics]) -> Vec<&str> {
    metrics
        .iter()
        .flat_map(|resource| resource.scope_metrics())
        .flat_map(|scope| scope.metrics())
        .map(|metric| metric.name())
        .collect()
}

#[tokio::test]
async fn otel_span_trace_headers_and_metrics_are_emitted_and_correlated() {
    let _lock = OTEL_PROVIDER_LOCK.lock().await;

    // Phase 1: with no global OpenTelemetry provider installed, a call carries neither W3C trace
    // headers nor a client_request_id (the pre-otel fallback) and emits no spans.
    let server = MockServer::start_with_telemetry(TelemetryConfig::new().enabled(false)).await;
    server
        .client
        .query(query_request())
        .await
        .expect("mock query succeeds");
    assert_eq!(
        server.service.traceparents("query").last(),
        Some(&None),
        "no provider: no traceparent should be sent"
    );
    assert_eq!(
        server.service.client_request_ids("query").last(),
        Some(&None),
        "no provider: no client_request_id should be sent"
    );

    // Phase 2: install in-memory tracer/meter providers and verify the correlated signals.
    let span_exporter = InMemorySpanExporter::default();
    let tracer_provider = SdkTracerProvider::builder()
        .with_simple_exporter(span_exporter.clone())
        .build();
    opentelemetry::global::set_tracer_provider(tracer_provider);

    let metric_exporter = InMemoryMetricExporter::default();
    let metric_reader = PeriodicReader::builder(metric_exporter.clone()).build();
    let meter_provider = SdkMeterProvider::builder()
        .with_reader(metric_reader.clone())
        .build();
    opentelemetry::global::set_meter_provider(meter_provider);

    server
        .client
        .query(query_request())
        .await
        .expect("mock query succeeds");

    // The server received a matching client_request_id and W3C traceparent.
    let trace_id = server
        .service
        .client_request_ids("query")
        .last()
        .and_then(Clone::clone)
        .expect("query carried a client_request_id");
    assert_eq!(
        trace_id.len(),
        32,
        "client_request_id must be a 32-hex TraceID"
    );
    let traceparent = server
        .service
        .traceparents("query")
        .last()
        .and_then(Clone::clone)
        .expect("query carried a traceparent");
    let parts: Vec<&str> = traceparent.split('-').collect();
    assert_eq!(
        parts.len(),
        4,
        "traceparent must be version-traceid-spanid-flags"
    );
    assert_eq!(
        parts[1], trace_id,
        "client_request_id and traceparent must share the same trace id"
    );

    // A non-operation RPC (describe_collection is not wrapped by begin_operation) is also traced
    // and propagated through the per-RPC instrumentation, so every interface is covered.
    server
        .client
        .describe_collection(
            milvus::v2::request::collection::DescribeCollectionRequest::builder()
                .collection_name("books")
                .build()
                .unwrap(),
        )
        .await
        .expect("mock describe succeeds");
    let dc_trace_id = server
        .service
        .client_request_ids("describe_collection")
        .last()
        .and_then(Clone::clone)
        .expect("describe_collection carried a client_request_id");
    assert_eq!(
        dc_trace_id.len(),
        32,
        "describe_collection client_request_id must be a 32-hex TraceID"
    );
    let dc_traceparent = server
        .service
        .traceparents("describe_collection")
        .last()
        .and_then(Clone::clone)
        .expect("describe_collection carried a traceparent");
    let dc_parts: Vec<&str> = dc_traceparent.split('-').collect();
    assert_eq!(dc_parts.len(), 4);
    assert_eq!(
        dc_parts[1], dc_trace_id,
        "describe_collection client_request_id and traceparent must share the same trace id"
    );
    let spans = span_exporter.get_finished_spans().unwrap();
    let dc_span = spans
        .iter()
        .find(|span| span.span_context.trace_id().to_string() == dc_trace_id)
        .expect("a describe_collection span matching the wire trace id was emitted");
    assert_eq!(dc_span.name.as_ref(), "DescribeCollection");

    // The emitted span matches the wire trace id and carries the expected attributes.
    let spans = span_exporter.get_finished_spans().unwrap();
    let span = spans
        .iter()
        .find(|span| span.span_context.trace_id().to_string() == trace_id)
        .expect("a span matching the wire trace id was emitted");
    assert_eq!(span.name.as_ref(), "Query");
    let attrs: Vec<(String, String)> = span
        .attributes
        .iter()
        .map(|kv| (kv.key.as_str().to_owned(), kv.value.to_string()))
        .collect();
    assert!(attrs.contains(&("rpc.system".to_owned(), "grpc".to_owned())));
    assert!(attrs.contains(&("milvus.operation".to_owned(), "Query".to_owned())));
    assert!(attrs.contains(&("db.collection.name".to_owned(), "books".to_owned())));
    assert!(attrs.contains(&("status".to_owned(), "ok".to_owned())));
    assert!(
        attrs.contains(&("milvus.api".to_owned(), "true".to_owned())),
        "the Query operation span must also serve as its API-level parent span"
    );
    assert!(
        matches!(span.status, Status::Ok),
        "successful query must be an ok span"
    );

    // The traceparent header carries the span's span id and sampling flag.
    let flags = if span.span_context.is_sampled() {
        "01"
    } else {
        "00"
    };
    let expected_traceparent = format!("00-{}-{}-{}", trace_id, span.span_context.span_id(), flags);
    assert_eq!(traceparent, expected_traceparent);

    // The call counter and duration histogram were recorded.
    metric_reader.force_flush().unwrap();
    let metrics = metric_exporter.get_finished_metrics().unwrap();
    let names = metric_names(&metrics);
    assert!(
        names.contains(&"milvus.client.rpc.calls"),
        "call counter must be recorded"
    );
    assert!(
        names.contains(&"milvus.client.rpc.duration"),
        "duration histogram must be recorded"
    );

    server.shutdown().await;

    // Restore no-op global providers so the otel feature's changed default behavior (every
    // operation carries a span trace id as client_request_id) does not leak into the other test in
    // this binary.
    opentelemetry::global::set_tracer_provider(
        opentelemetry::trace::noop::NoopTracerProvider::new(),
    );
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );
}

#[tokio::test]
async fn metrics_flow_without_a_tracer_provider() {
    let _lock = OTEL_PROVIDER_LOCK.lock().await;

    // Only a meter provider is installed: no spans and no trace headers flow, but the call counter
    // and duration histogram must still be recorded (metrics are decoupled from span validity).
    opentelemetry::global::set_tracer_provider(
        opentelemetry::trace::noop::NoopTracerProvider::new(),
    );

    let metric_exporter = InMemoryMetricExporter::default();
    let metric_reader = PeriodicReader::builder(metric_exporter.clone()).build();
    let meter_provider = SdkMeterProvider::builder()
        .with_reader(metric_reader.clone())
        .build();
    opentelemetry::global::set_meter_provider(meter_provider);

    let server = MockServer::start_with_telemetry(TelemetryConfig::new().enabled(false)).await;
    server
        .client
        .query(query_request())
        .await
        .expect("mock query succeeds");

    assert_eq!(
        server.service.traceparents("query").last(),
        Some(&None),
        "no tracer provider: no traceparent should be sent"
    );

    metric_reader.force_flush().unwrap();
    let metrics = metric_exporter.get_finished_metrics().unwrap();
    let names = metric_names(&metrics);
    assert!(
        names.contains(&"milvus.client.rpc.calls"),
        "call counter must be recorded without a tracer provider"
    );
    assert!(
        names.contains(&"milvus.client.rpc.duration"),
        "duration histogram must be recorded without a tracer provider"
    );

    server.shutdown().await;
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );
}

#[tokio::test]
async fn server_error_marks_span_and_metric_labels_as_error() {
    let _lock = OTEL_PROVIDER_LOCK.lock().await;

    let span_exporter = InMemorySpanExporter::default();
    let tracer_provider = SdkTracerProvider::builder()
        .with_simple_exporter(span_exporter.clone())
        .build();
    opentelemetry::global::set_tracer_provider(tracer_provider);

    let metric_exporter = InMemoryMetricExporter::default();
    let metric_reader = PeriodicReader::builder(metric_exporter.clone()).build();
    let meter_provider = SdkMeterProvider::builder()
        .with_reader(metric_reader.clone())
        .build();
    opentelemetry::global::set_meter_provider(meter_provider);

    let server = MockServer::start_with_telemetry(TelemetryConfig::new().enabled(false)).await;
    // A non-retryable transport failure surfaces as a failed query, exercising the error path of
    // the operation span/metrics.
    server
        .service
        .fail_next_transport("query", tonic::Code::InvalidArgument);
    let result = server.client.query(query_request()).await;
    assert!(
        result.is_err(),
        "injected transport failure must fail the query"
    );

    // The emitted span is an error span with the bounded status=error attribute.
    let spans = span_exporter.get_finished_spans().unwrap();
    let error_span = spans
        .iter()
        .find(|span| span.name.as_ref() == "Query")
        .expect("a Query span was emitted for the failed query");
    assert!(
        matches!(error_span.status, Status::Error { .. }),
        "failed query must produce an error span"
    );
    assert!(
        error_span
            .attributes
            .iter()
            .any(|kv| { kv.key.as_str() == "status" && kv.value.to_string() == "error" }),
        "span must carry the bounded status=error attribute"
    );

    // The call counter carries the bounded status=error label, not the error message.
    metric_reader.force_flush().unwrap();
    let metrics = metric_exporter.get_finished_metrics().unwrap();
    let labels = calls_metric_labels(&metrics);
    assert!(
        labels.contains(&("status".to_owned(), "error".to_owned())),
        "call counter must carry the bounded status=error label (labels: {labels:?})"
    );

    server.shutdown().await;
    opentelemetry::global::set_tracer_provider(
        opentelemetry::trace::noop::NoopTracerProvider::new(),
    );
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );
}

#[tokio::test]
async fn cancelled_operation_closes_the_span() {
    let _lock = OTEL_PROVIDER_LOCK.lock().await;

    let span_exporter = InMemorySpanExporter::default();
    let tracer_provider = SdkTracerProvider::builder()
        .with_simple_exporter(span_exporter.clone())
        .build();
    opentelemetry::global::set_tracer_provider(tracer_provider);

    let metric_exporter = InMemoryMetricExporter::default();
    let metric_reader = PeriodicReader::builder(metric_exporter.clone()).build();
    let meter_provider = SdkMeterProvider::builder()
        .with_reader(metric_reader.clone())
        .build();
    opentelemetry::global::set_meter_provider(meter_provider);

    let server = MockServer::start_with_telemetry(TelemetryConfig::new().enabled(false)).await;
    // A zero timeout drops the client future mid-operation; the span must be closed by the scope's
    // Drop impl rather than retained open until shutdown.
    let cancelled = tokio::time::timeout(
        std::time::Duration::ZERO,
        server.client.query(query_request()),
    )
    .await;
    assert!(cancelled.is_err(), "zero timeout must cancel the query");

    let spans = span_exporter.get_finished_spans().unwrap();
    let cancelled_span = spans
        .iter()
        .find(|span| span.name.as_ref() == "Query")
        .expect("the cancelled operation's span must be closed (exported) by the Drop impl");
    assert!(
        matches!(cancelled_span.status, Status::Error { .. }),
        "a cancelled operation must close its span as an error"
    );

    // The cancelled call is also recorded by the call counter with the bounded status=error label,
    // so the metric series stays consistent with the emitted error span.
    metric_reader.force_flush().unwrap();
    let metrics = metric_exporter.get_finished_metrics().unwrap();
    let labels = calls_metric_labels(&metrics);
    assert!(
        labels.contains(&("status".to_owned(), "error".to_owned())),
        "cancelled call must be recorded with the status=error label (labels: {labels:?})"
    );

    server.shutdown().await;
    opentelemetry::global::set_tracer_provider(
        opentelemetry::trace::noop::NoopTracerProvider::new(),
    );
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );
}

/// Returns the `(key, value)` label pairs of the `milvus.client.rpc.calls` counter.
fn calls_metric_labels(metrics: &[ResourceMetrics]) -> Vec<(String, String)> {
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
    metrics
        .iter()
        .flat_map(|resource| resource.scope_metrics())
        .flat_map(|scope| scope.metrics())
        .find(|metric| metric.name() == "milvus.client.rpc.calls")
        .map(|metric| match metric.data() {
            AggregatedMetrics::U64(MetricData::Sum(sum)) => sum
                .data_points()
                .flat_map(|point| {
                    point
                        .attributes()
                        .map(|kv| (kv.key.as_str().to_owned(), kv.value.to_string()))
                })
                .collect(),
            _ => vec![],
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn ambient_context_propagates_w3c_headers_and_tracestate() {
    let _lock = OTEL_PROVIDER_LOCK.lock().await;

    // No tracer/meter provider: a bare RPC creates no recorded span, so the interceptor falls back
    // to the ambient thread-local context for header injection.
    opentelemetry::global::set_tracer_provider(
        opentelemetry::trace::noop::NoopTracerProvider::new(),
    );
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );

    let server = MockServer::start_with_telemetry(TelemetryConfig::new().enabled(false)).await;

    // Attach an ambient context carrying a W3C traceparent + tracestate (extracted from a remote
    // carrier) on the current thread; the current-thread tokio test runtime keeps the gRPC
    // interceptor on the same thread. The W3C propagator is installed explicitly (the default
    // global propagator is a no-op).
    opentelemetry::global::set_text_map_propagator(
        opentelemetry_sdk::propagation::TraceContextPropagator::new(),
    );
    let mut carrier = std::collections::HashMap::new();
    carrier.insert(
        "traceparent".to_owned(),
        "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01".to_owned(),
    );
    carrier.insert("tracestate".to_owned(), "vendor=abc".to_owned());
    let ambient =
        opentelemetry::global::get_text_map_propagator(|propagator| propagator.extract(&carrier));
    let _guard = ambient.attach();

    server
        .client
        .describe_collection(
            milvus::v2::request::collection::DescribeCollectionRequest::builder()
                .collection_name("books")
                .build()
                .unwrap(),
        )
        .await
        .expect("mock describe succeeds");

    // The bare RPC inherits the ambient trace id and forwards both the traceparent and tracestate.
    let trace_id = server
        .service
        .client_request_ids("describe_collection")
        .last()
        .and_then(Clone::clone)
        .expect("describe_collection carried a client_request_id");
    assert_eq!(trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
    let traceparent = server
        .service
        .traceparents("describe_collection")
        .last()
        .and_then(Clone::clone)
        .expect("describe_collection carried a traceparent");
    assert_eq!(
        traceparent.split('-').nth(1),
        Some("4bf92f3577b34da6a3ce929d0e0e4736"),
        "traceparent must carry the ambient trace id"
    );
    let tracestate = server
        .service
        .tracestates("describe_collection")
        .last()
        .and_then(Clone::clone)
        .expect("describe_collection carried a tracestate");
    assert_eq!(tracestate, "vendor=abc");

    server.shutdown().await;
    opentelemetry::global::set_tracer_provider(
        opentelemetry::trace::noop::NoopTracerProvider::new(),
    );
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );
}

#[tokio::test]
async fn create_collection_emits_a_parent_span_with_child_rpc_spans() {
    let _lock = OTEL_PROVIDER_LOCK.lock().await;

    let span_exporter = InMemorySpanExporter::default();
    let tracer_provider = SdkTracerProvider::builder()
        .with_simple_exporter(span_exporter.clone())
        .build();
    opentelemetry::global::set_tracer_provider(tracer_provider);
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );

    let server = MockServer::start_with_telemetry(TelemetryConfig::new().enabled(false)).await;

    // create_collection with an index param drives the multi-stage flow: create RPC -> create_index
    // RPC -> load_collection RPC, all nested under one API-level parent span.
    server
        .client
        .create_collection(
            milvus::v2::request::collection::CreateCollectionRequest::builder()
                .collection_name("otel_console")
                .schema(
                    CollectionSchema::new()
                        .add_field(
                            FieldSchema::new()
                                .name("id")
                                .data_type(DataType::Int64)
                                .primary_key(true),
                        )
                        .add_field(
                            FieldSchema::new()
                                .name("vector")
                                .data_type(DataType::FloatVector)
                                .dimension(4),
                        ),
                )
                .index_param(
                    IndexParam::new()
                        .field_name("vector")
                        .index_name("vector_idx")
                        .index_type(IndexType::Flat)
                        .metric_type(MetricType::L2),
                )
                .build()
                .unwrap(),
        )
        .await
        .expect("mock create collection succeeds");

    let spans = span_exporter.get_finished_spans().unwrap();
    let parent = spans
        .iter()
        .find(|span| {
            span.name.as_ref() == "CreateCollection"
                && span
                    .attributes
                    .iter()
                    .any(|kv| kv.key.as_str() == "milvus.api")
        })
        .expect("an API-level parent span must cover create_collection");
    assert!(
        parent
            .attributes
            .iter()
            .any(|kv| kv.key.as_str() == "milvus.api" && kv.value.to_string() == "true"),
        "the create_collection parent span must carry milvus.api=true"
    );
    let parent_id = parent.span_context.span_id();
    for child_name in ["CreateIndex", "LoadCollection"] {
        assert!(
            spans
                .iter()
                .any(|span| span.name.as_ref() == child_name && span.parent_span_id == parent_id),
            "the {child_name} RPC span must be a child of the create_collection parent span"
        );
    }

    server.shutdown().await;
    opentelemetry::global::set_tracer_provider(
        opentelemetry::trace::noop::NoopTracerProvider::new(),
    );
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );
}

#[tokio::test]
async fn iterator_emits_a_parent_span_with_child_page_spans() {
    let _lock = OTEL_PROVIDER_LOCK.lock().await;

    let span_exporter = InMemorySpanExporter::default();
    let tracer_provider = SdkTracerProvider::builder()
        .with_simple_exporter(span_exporter.clone())
        .build();
    opentelemetry::global::set_tracer_provider(tracer_provider);
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );

    let server = MockServer::start_with_telemetry(TelemetryConfig::new().enabled(false)).await;

    // The mock returns up to 3 rows for "books", so a batch size of 1 drives multiple pages.
    let mut iterator = server
        .client
        .query_iterator(
            QueryIteratorRequest::builder()
                .query(
                    QueryRequest::builder()
                        .collection_name("books")
                        .filter("id >= 0")
                        .build()
                        .unwrap(),
                )
                .batch_size(1)
                .limit(3)
                .build()
                .unwrap(),
        )
        .await
        .unwrap();
    while iterator.next().await.unwrap().is_some() {}
    iterator.close().await.unwrap();

    // One API-level parent span covers the whole iteration, and every page RPC span nests under it.
    let spans = span_exporter.get_finished_spans().unwrap();
    let parent = spans
        .iter()
        .find(|span| span.name.as_ref() == "QueryIterator")
        .expect("an API-level parent span must cover the whole iteration");
    assert!(
        parent
            .attributes
            .iter()
            .any(|kv| kv.key.as_str() == "milvus.api" && kv.value.to_string() == "true"),
        "the iterator parent span must carry milvus.api=true"
    );
    let page_spans: Vec<_> = spans
        .iter()
        .filter(|span| span.name.as_ref() == "Query")
        .collect();
    assert!(
        page_spans.len() >= 2,
        "multi-page iteration must emit child page RPC spans"
    );
    assert!(
        page_spans
            .iter()
            .any(|page| { page.parent_span_id == parent.span_context.span_id() }),
        "the pages fetched through next() must be children of the iterator parent span"
    );

    server.shutdown().await;
    opentelemetry::global::set_tracer_provider(
        opentelemetry::trace::noop::NoopTracerProvider::new(),
    );
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );
}
