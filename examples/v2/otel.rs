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

//! Demonstrates consumer-facing OpenTelemetry tracing and metrics (the `otel` feature).
//!
//! Run with:
//!
//! ```text
//! cargo run --example v2_otel --features otel
//! ```
//!
//! Every logical client operation (Search, Query, Insert, ...) is recorded as a client-kind span
//! on the `milvus-sdk-rust` tracer and as a call counter / duration histogram on its meter, and the
//! W3C `traceparent`/`client_request_id` are sent to the Milvus server on every RPC. Spans and
//! metrics are printed to stdout by the in-process exporters installed below; a real application
//! installs an OpenTelemetry collector instead (e.g. via `opentelemetry-otlp`).

mod utils;

use milvus::v2 as sdk;
use milvus::v2::error::Result;
use milvus::v2::prelude::*;
use opentelemetry_sdk::metrics::reader::MetricReader;
use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::trace::{InMemorySpanExporter, SdkTracerProvider};
use utils::*;

#[tokio::main]
async fn main() -> Result<()> {
    // Install global OpenTelemetry providers: spans are exported synchronously to an in-memory
    // exporter, and metrics are collected on demand and printed after the demo.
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

    let client = client().await?;
    let collection = "RUST_V2_OTEL";
    drop_collection(&client, collection).await;
    client
        .create_collection(
            sdk::request::collection::CreateSimpleCollectionRequest::builder()
                .collection_name(collection)
                .primary_field(ID_FIELD)
                .vector_field(VECTOR_FIELD)
                .dimension(DIMENSION as u32)
                .build()?,
        )
        .await?;

    let rows: Vec<_> = (0..10)
        .map(|id| {
            serde_json::json!({
                ID_FIELD: id,
                TEXT_FIELD: format!("row {id}"),
                VECTOR_FIELD: float_vector(DIMENSION),
            })
        })
        .collect();
    let inserted = client
        .insert(
            sdk::request::dml::InsertRequest::builder()
                .collection_name(collection)
                .rows(rows)
                .build()?,
        )
        .await?;
    println!("{} rows inserted.", inserted.insert_count());

    // Load the collection into memory before searching; searching an unloaded collection fails
    // with "collection not loaded" on a real Milvus server.
    client
        .load_collection(
            sdk::request::collection::LoadCollectionRequest::builder()
                .collection_name(collection)
                .build()?,
        )
        .await?;

    let search = client
        .search(
            SearchRequest::builder()
                .collection_name(collection)
                .vector_field(VECTOR_FIELD)
                .vectors(SearchVectors::Float(vec![float_vector(DIMENSION)]))
                .output_fields([ID_FIELD, TEXT_FIELD])
                .limit(3)
                .build()?,
        )
        .await?;
    println!(
        "search returned {} hits",
        search
            .results()
            .iter()
            .map(|result| result.rows().map(|rows| rows.count()).unwrap_or(0))
            .sum::<usize>()
    );

    // Print the spans emitted for the operations above.
    for span in span_exporter.get_finished_spans().unwrap() {
        let attributes: Vec<String> = span
            .attributes
            .iter()
            .map(|kv| format!("{}={}", kv.key.as_str(), kv.value))
            .collect();
        println!(
            "span name={} kind={:?} trace={} status={:?} attributes=[{}]",
            span.name,
            span.span_kind,
            span.span_context.trace_id(),
            span.status,
            attributes.join(", ")
        );
    }

    // Flush and print the recorded metrics.
    metric_reader.force_flush().unwrap();
    for resource in metric_exporter.get_finished_metrics().unwrap() {
        for scope in resource.scope_metrics() {
            for metric in scope.metrics() {
                println!("metric {} ({})", metric.name(), metric.description());
            }
        }
    }

    drop_collection(&client, collection).await;
    Ok(())
}
