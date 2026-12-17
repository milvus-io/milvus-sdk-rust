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

//! Consumer-facing OpenTelemetry integration tests (run with `cargo test --features otel`).
//!
//! These exercise the `otel` feature end to end against the in-process mock server: the emitted
//! client-kind span, the W3C `traceparent`/`client_request_id` metadata the server receives, and
//! the call counter / duration histogram.

#![cfg(feature = "otel")]

use crate::common::MockServer;
use milvus::v2::request::dql::QueryRequest;
use milvus::v2::TelemetryConfig;
use opentelemetry::trace::Status;
use opentelemetry_sdk::metrics::data::ResourceMetrics;
use opentelemetry_sdk::metrics::reader::MetricReader;
use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::trace::{InMemorySpanExporter, SdkTracerProvider};

fn query_request() -> QueryRequest {
    QueryRequest::builder()
        .collection_name("books")
        .filter("id >= 0")
        .limit(10)
        .build()
        .unwrap()
}

#[tokio::test]
async fn otel_span_trace_headers_and_metrics_are_emitted_and_correlated() {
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
    let metrics: Vec<ResourceMetrics> = metric_exporter.get_finished_metrics().unwrap();
    let metric_names: Vec<&str> = metrics
        .iter()
        .flat_map(|resource| resource.scope_metrics())
        .flat_map(|scope| scope.metrics())
        .map(|metric| metric.name())
        .collect();
    assert!(
        metric_names.contains(&"milvus.client.rpc.calls"),
        "call counter must be recorded"
    );
    assert!(
        metric_names.contains(&"milvus.client.rpc.duration"),
        "duration histogram must be recorded"
    );

    server.shutdown().await;

    // Restore no-op global providers so the otel feature's changed default behavior (every
    // operation carries a span trace id as client_request_id) does not leak into concurrently
    // running tests in this binary.
    opentelemetry::global::set_tracer_provider(
        opentelemetry::trace::noop::NoopTracerProvider::new(),
    );
    opentelemetry::global::set_meter_provider(
        opentelemetry::metrics::noop::NoopMeterProvider::new(),
    );
}
