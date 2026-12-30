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

use super::common::{wait_for_operation_totals, MockServer};
use milvus::v2::prelude::*;
use std::time::Duration;
use tonic::Code;

fn insert_request() -> InsertRequest {
    InsertRequest::builder()
        .collection_name("books")
        .columns(vec![
            FieldData::Int64 {
                name: "id".into(),
                values: vec![1],
            },
            FieldData::VarChar {
                name: "text".into(),
                values: vec!["book".into()],
            },
            FieldData::FloatVector {
                name: "vector".into(),
                values: vec![vec![0.1, 0.2]],
            },
        ])
        .build()
        .unwrap()
}

fn zero_row_column_request() -> InsertRequest {
    InsertRequest::builder()
        .collection_name("books")
        .columns(vec![FieldData::Int64 {
            name: "id".into(),
            values: Vec::new(),
        }])
        .build()
        .expect("a non-empty column vector passes request-shape validation")
}

fn upsert_request(insert: InsertRequest) -> UpsertRequest {
    UpsertRequest::builder()
        .insert(insert)
        .build()
        .expect("valid upsert request")
}

fn delete_request() -> DeleteRequest {
    DeleteRequest::builder()
        .collection_name("books")
        .ids(Ids::Int64(vec![1]))
        .build()
        .expect("valid delete request")
}

#[tokio::test]
async fn dml_telemetry_records_each_logical_result_once() {
    let server = MockServer::start_with_telemetry(
        TelemetryConfig::new().heartbeat_interval(Duration::from_millis(5)),
    )
    .await;

    server
        .client
        .insert(insert_request())
        .await
        .expect("mock insert succeeds");
    server
        .client
        .insert(zero_row_column_request())
        .await
        .expect_err("zero-row insert fails local validation");

    server
        .client
        .upsert(upsert_request(insert_request()))
        .await
        .expect("mock upsert succeeds");
    server
        .client
        .upsert(upsert_request(zero_row_column_request()))
        .await
        .expect_err("zero-row upsert fails local validation");

    server
        .client
        .delete(delete_request())
        .await
        .expect("mock delete succeeds");
    server
        .service
        .fail_next_transport("delete", Code::InvalidArgument);
    server
        .client
        .delete(delete_request())
        .await
        .expect_err("non-retriable mock delete failure reaches the caller");

    for operation in ["Insert", "Upsert", "Delete"] {
        let totals = wait_for_operation_totals(&server.client, operation, 2).await;
        assert_eq!(totals.request_count, 2, "{operation}");
        assert_eq!(totals.success_count, 1, "{operation}");
        assert_eq!(totals.error_count, 1, "{operation}");
        assert!(totals.max_latency_ms > 0.0, "{operation}");
    }
    assert_eq!(server.service.call_count("insert"), 1);
    assert_eq!(server.service.call_count("upsert"), 1);
    assert_eq!(server.service.call_count("delete"), 2);

    let errors = server.client.telemetry().recent_errors(10);
    for operation in ["Insert", "Upsert", "Delete"] {
        let matching: Vec<_> = errors
            .iter()
            .filter(|error| error.operation == operation)
            .collect();
        assert_eq!(matching.len(), 1, "{operation}");
        assert_eq!(matching[0].collection, "books");
    }
    server.shutdown().await;
}

#[tokio::test]
async fn column_based_insert_and_upsert_reject_zero_rows_before_rpc() {
    let server = MockServer::start().await;

    let insert_error = server
        .client
        .insert(zero_row_column_request())
        .await
        .expect_err("zero-row insert columns must fail locally");
    assert!(
        insert_error
            .to_string()
            .contains("columns must contain at least one row"),
        "unexpected insert error: {insert_error}"
    );

    let upsert_error = server
        .client
        .upsert(
            UpsertRequest::builder()
                .insert(zero_row_column_request())
                .build()
                .expect("valid upsert request shape"),
        )
        .await
        .expect_err("zero-row upsert columns must fail locally");
    assert!(
        upsert_error
            .to_string()
            .contains("columns must contain at least one row"),
        "unexpected upsert error: {upsert_error}"
    );

    assert_eq!(server.service.call_count("insert"), 0);
    assert_eq!(server.service.call_count("upsert"), 0);
    server.shutdown().await;
}

#[tokio::test]
async fn write_condition_reaches_the_upsert_wire() {
    let server = MockServer::start().await;

    let response = server
        .client
        .upsert(
            UpsertRequest::builder()
                .insert(
                    InsertRequest::builder()
                        .collection_name("books")
                        .columns(vec![
                            FieldData::Int64 {
                                name: "id".into(),
                                values: vec![1],
                            },
                            FieldData::Int64 {
                                name: "version".into(),
                                values: vec![2],
                            },
                        ])
                        .build()
                        .expect("valid insert request"),
                )
                .write_condition(
                    WriteCondition::new()
                        .field("version")
                        .op(WriteConditionOp::Gt)
                        .on_missing(MissingRowPolicy::SkipIfMissing),
                )
                .build()
                .expect("valid upsert request"),
        )
        .await
        .expect("mock upsert succeeds");

    assert_eq!(response.upsert_count(), 1);
    assert_eq!(server.service.call_count("upsert"), 1);
    let request = server.service.request_text("upsert");
    assert!(
        request.contains("partial_update: true"),
        "a write condition must imply partial_update: {request}"
    );
    server.assert_request_contains("upsert", &["write_condition: Some("]);
    server.assert_request_contains("upsert", &["field: \"version\""]);
    server.shutdown().await;
}

#[tokio::test]
async fn row_based_write_condition_reaches_the_upsert_wire() {
    let server = MockServer::start().await;

    let response = server
        .client
        .upsert(
            UpsertRequest::builder()
                .insert(
                    InsertRequest::builder()
                        .collection_name("books")
                        .rows(vec![serde_json::json!({
                            "id": 1,
                            "text": "book",
                            "version": 2,
                        })])
                        .build()
                        .expect("valid insert request"),
                )
                .write_condition(
                    WriteCondition::new()
                        .field("version")
                        .op(WriteConditionOp::Gt)
                        .on_missing(MissingRowPolicy::SkipIfMissing),
                )
                .build()
                .expect("valid upsert request"),
        )
        .await
        .expect("mock upsert succeeds");

    assert_eq!(response.upsert_count(), 1);
    assert_eq!(server.service.call_count("upsert"), 1);
    let request = server.service.request_text("upsert");
    assert!(
        request.contains("partial_update: true"),
        "a write condition must imply partial_update: {request}"
    );
    server.assert_request_contains("upsert", &["write_condition: Some("]);
    server.assert_request_contains("upsert", &["field: \"version\""]);
    server.assert_request_contains("upsert", &["field_name: \"version\""]);
    server.shutdown().await;
}

#[tokio::test]
async fn write_condition_wire_covers_gte_error_if_missing_and_payload_requirement() {
    let server = MockServer::start().await;

    let response = server
        .client
        .upsert(
            UpsertRequest::builder()
                .insert(
                    InsertRequest::builder()
                        .collection_name("books")
                        .rows(vec![serde_json::json!({
                            "id": 1,
                            "text": "book",
                            "version": 3,
                        })])
                        .build()
                        .expect("valid insert request"),
                )
                .write_condition(
                    WriteCondition::new()
                        .field("version")
                        .op(WriteConditionOp::Gte)
                        .on_missing(MissingRowPolicy::ErrorIfMissing),
                )
                .build()
                .expect("valid upsert request"),
        )
        .await
        .expect("mock upsert succeeds");

    assert_eq!(response.upsert_count(), 1);
    assert_eq!(server.service.call_count("upsert"), 1);
    let request = server.service.request_text("upsert");
    assert!(
        request.contains("partial_update: true"),
        "a write condition must imply partial_update: {request}"
    );
    assert!(
        request.contains(
            "write_condition: Some(WriteCondition { field: \"version\", op: Gte, on_missing: ErrorIfMissing"
        ),
        "GTE and ErrorIfMissing must reach the wire: {request}"
    );

    // A write_condition referencing a version column absent from the payload is
    // rejected locally, before any RPC is dispatched.
    let error = server
        .client
        .upsert(
            UpsertRequest::builder()
                .insert(
                    InsertRequest::builder()
                        .collection_name("books")
                        .rows(vec![serde_json::json!({ "id": 1, "text": "book" })])
                        .build()
                        .expect("valid insert request"),
                )
                .write_condition(WriteCondition::new().field("version"))
                .build()
                .expect("valid upsert request shape"),
        )
        .await
        .expect_err("write_condition version column must be supplied in the payload");
    assert!(
        error
            .to_string()
            .contains("must be supplied in the upsert payload"),
        "unexpected upsert error: {error}"
    );
    assert_eq!(server.service.call_count("upsert"), 1);
    server.shutdown().await;
}

#[tokio::test]
async fn write_condition_is_schema_validated_before_the_upsert_rpc() {
    let server = MockServer::start().await;
    let request = |condition: WriteCondition| {
        UpsertRequest::builder()
            .insert(
                InsertRequest::builder()
                    .collection_name("books")
                    .columns(vec![FieldData::Int64 {
                        name: "id".into(),
                        values: vec![1],
                    }])
                    .build()
                    .expect("valid insert request"),
            )
            .write_condition(condition)
            .build()
            .expect("valid upsert request shape")
    };

    let primary_key = server
        .client
        .upsert(request(WriteCondition::new().field("id")))
        .await
        .expect_err("a primary-key version column must fail local schema validation");
    assert!(
        primary_key
            .to_string()
            .contains("must not be a primary, partition, or clustering key"),
        "unexpected upsert error: {primary_key}"
    );

    let non_integer = server
        .client
        .upsert(request(WriteCondition::new().field("text")))
        .await
        .expect_err("a non-integer version column must fail local schema validation");
    assert!(
        non_integer
            .to_string()
            .contains("must be an Int8/Int16/Int32/Int64 scalar field"),
        "unexpected upsert error: {non_integer}"
    );

    assert_eq!(server.service.call_count("upsert"), 0);
    server.shutdown().await;
}

#[tokio::test]
async fn local_validation_errors_force_refresh_the_shared_schema() {
    let server = MockServer::start().await;
    let invalid = || {
        InsertRequest::builder()
            .collection_name("books")
            .columns(vec![
                FieldData::Int64 {
                    name: "id".into(),
                    values: vec![1],
                },
                FieldData::VarChar {
                    name: "text".into(),
                    values: vec!["book".into()],
                },
                FieldData::FloatVector {
                    name: "vector".into(),
                    values: vec![vec![0.1, 0.2, 0.3]],
                },
            ])
            .build()
            .expect("request shape is valid before schema validation")
    };

    for _ in 0..2 {
        let error = server
            .client
            .insert(invalid())
            .await
            .expect_err("wrong vector dimension must fail locally");
        assert!(
            error.to_string().contains("vector dimension 3"),
            "unexpected validation error: {error}"
        );
    }

    assert_eq!(server.service.call_count("describe_collection"), 3);
    assert_eq!(server.service.call_count("insert"), 0);
    server.shutdown().await;
}

#[tokio::test]
async fn stale_schema_is_force_refreshed_after_local_validation_mismatch() {
    let server = MockServer::start().await;
    let describe_before = server.service.call_count("describe_collection");
    server
        .client
        .insert(insert_request())
        .await
        .expect("prime the schema cache");
    // The process-wide schema cache may already hold this collection from a concurrent test,
    // so the first insert issues either zero (cache hit) or one (cache miss) describe.
    let describe_after_prime = server.service.call_count("describe_collection");
    assert!(
        describe_after_prime - describe_before <= 1,
        "priming the schema cache issues at most one describe_collection"
    );

    server
        .service
        .rename_collection_field("default", "books", "text", "title");
    server
        .client
        .insert(
            InsertRequest::builder()
                .collection_name("books")
                .columns(vec![
                    FieldData::Int64 {
                        name: "id".into(),
                        values: vec![2],
                    },
                    FieldData::VarChar {
                        name: "title".into(),
                        values: vec!["refreshed book".into()],
                    },
                    FieldData::FloatVector {
                        name: "vector".into(),
                        values: vec![vec![0.3, 0.4]],
                    },
                ])
                .build()
                .expect("valid request shape"),
        )
        .await
        .expect("insert succeeds after forced schema refresh");

    assert_eq!(
        server.service.call_count("describe_collection"),
        describe_after_prime + 1,
        "the local validation mismatch must force exactly one schema refresh"
    );
    assert_eq!(server.service.call_count("insert"), 2);
    server.shutdown().await;
}

#[tokio::test]
async fn dml_interfaces_reach_rpc_server() {
    let server = MockServer::start().await;
    let client = &server.client;

    let insert = client.insert(insert_request()).await.unwrap();
    assert_eq!(insert.ids().to_owned(), Ids::Int64(vec![1]));
    assert_eq!(insert.succeeded_indices().to_owned(), [0]);
    assert!(insert.failed_indices().is_empty());
    assert_eq!(insert.is_acknowledged().to_owned(), true);
    assert_eq!(insert.insert_count().to_owned(), 1);
    assert_eq!(insert.delete_count().to_owned(), 0);
    assert_eq!(insert.upsert_count().to_owned(), 0);
    assert_eq!(insert.timestamp().to_owned(), 10);

    let upsert = client
        .upsert(
            UpsertRequest::builder()
                .insert(insert_request())
                .build()
                .expect("valid request"),
        )
        .await
        .unwrap();
    assert_eq!(upsert.ids().to_owned(), Ids::Int64(vec![1]));
    assert_eq!(upsert.succeeded_indices().to_owned(), [0]);
    assert!(upsert.failed_indices().is_empty());
    assert_eq!(upsert.is_acknowledged().to_owned(), true);
    assert_eq!(upsert.insert_count().to_owned(), 0);
    assert_eq!(upsert.delete_count().to_owned(), 0);
    assert_eq!(upsert.upsert_count().to_owned(), 1);
    assert_eq!(upsert.timestamp().to_owned(), 11);

    let delete = client
        .delete(
            DeleteRequest::builder()
                .collection_name("books")
                .ids(Ids::Int64(vec![1]))
                .build()
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(delete.ids().to_owned(), Ids::Int64(vec![1]));
    assert_eq!(delete.succeeded_indices().to_owned(), [0]);
    assert!(delete.failed_indices().is_empty());
    assert_eq!(delete.is_acknowledged().to_owned(), true);
    assert_eq!(delete.insert_count().to_owned(), 0);
    assert_eq!(delete.delete_count().to_owned(), 1);
    assert_eq!(delete.upsert_count().to_owned(), 0);
    assert_eq!(delete.timestamp().to_owned(), 12);

    server.assert_request_contains("insert", &["collection_name: \"books\"", "num_rows: 1"]);
    server.assert_request_contains("upsert", &["collection_name: \"books\"", "num_rows: 1"]);
    server.assert_request_contains("delete", &["collection_name: \"books\""]);

    for rpc in ["describe_collection", "insert", "upsert", "delete"] {
        server.assert_called(rpc);
    }
    server.shutdown().await;
}

#[tokio::test]
async fn column_based_partial_upsert_allows_omitted_fields() {
    let server = MockServer::start().await;
    let client = &server.client;
    let update = InsertRequest::builder()
        .collection_name("books")
        .columns(vec![
            FieldData::Int64 {
                name: "id".into(),
                values: vec![1],
            },
            FieldData::VarChar {
                name: "text".into(),
                values: vec!["updated book".into()],
            },
        ])
        .build()
        .expect("build column-based partial upsert");

    let response = client
        .upsert(
            UpsertRequest::builder()
                .insert(update)
                .partial_update(true)
                .build()
                .expect("valid request"),
        )
        .await
        .expect("partially upsert columns");

    assert_eq!(response.upsert_count().to_owned(), 1);
    server.assert_request_contains(
        "upsert",
        &[
            "collection_name: \"books\"",
            "num_rows: 1",
            "partial_update: true",
        ],
    );
    server.shutdown().await;
}

#[tokio::test]
async fn field_operation_is_encoded_and_implicitly_enables_partial_update() {
    let server = MockServer::start().await;
    let client = &server.client;
    let update = InsertRequest::builder()
        .collection_name("books")
        .columns(vec![
            FieldData::Int64 {
                name: "id".into(),
                values: vec![1],
            },
            FieldData::array_varchar("tags", vec![vec!["new".into()]]),
        ])
        .build()
        .expect("build column-based field operation");

    let response = client
        .upsert(
            UpsertRequest::builder()
                .insert(update)
                .add_field_op(
                    FieldPartialUpdateOp::new()
                        .field_name("tags")
                        .op_type(FieldPartialUpdateOpType::ArrayAppend),
                )
                .build()
                .expect("valid request"),
        )
        .await
        .expect("upsert with field operation");

    assert_eq!(response.upsert_count(), 1);
    server.assert_request_contains(
        "upsert",
        &[
            "partial_update: true",
            "field_ops: [FieldPartialUpdateOp",
            "field_name: \"tags\"",
            "op: ArrayAppend",
        ],
    );
    server.shutdown().await;
}

#[tokio::test]
async fn empty_insert_short_circuits_without_rpc() {
    let server = MockServer::start().await;
    let client = &server.client;

    let response = client
        .insert(
            InsertRequest::builder()
                .collection_name("books")
                .build()
                .expect("empty data builds"),
        )
        .await
        .expect("empty insert returns an empty result");

    assert_eq!(response.insert_count(), 0);
    assert!(response.ids().is_empty());
    assert_eq!(server.service.call_count("insert"), 0);
    server.shutdown().await;
}

#[tokio::test]
async fn struct_insert_encodes_plain_payload_name_for_bracketed_wire_sub_field() {
    use milvus::proto::{common, schema};

    // Simulate a server that stores a sub-field added via `add_collection_field("events[label]")`
    // with the bracketed wire name. The SDK must match the user's plain `label` key and send the
    // plain name on the insert payload.
    let label = schema::FieldSchema {
        field_id: 201,
        name: "events[label]".into(),
        data_type: schema::DataType::Array as i32,
        element_type: schema::DataType::VarChar as i32,
        type_params: vec![common::KeyValuePair {
            key: "max_capacity".into(),
            value: "10".into(),
            ..Default::default()
        }],
        element_nullable: true,
        ..Default::default()
    };
    let schema = schema::CollectionSchema {
        name: "books".into(),
        fields: vec![schema::FieldSchema {
            field_id: 100,
            name: "id".into(),
            is_primary_key: true,
            data_type: schema::DataType::Int64 as i32,
            ..Default::default()
        }],
        struct_array_fields: vec![schema::StructArrayFieldSchema {
            field_id: 200,
            name: "events".into(),
            fields: vec![label],
            nullable: true,
            ..Default::default()
        }],
        ..Default::default()
    };

    let server = MockServer::start().await;
    server.service.seed_collection("default", "books", schema);
    server
        .client
        .insert(
            InsertRequest::builder()
                .collection_name("books")
                .rows(vec![
                    serde_json::json!({"id": 1, "events": [{"label": "a"}]}),
                ])
                .build()
                .expect("valid insert request"),
        )
        .await
        .expect("mock insert succeeds");

    // The DML payload carries the plain sub-field name (matching pymilvus), not `events[label]`.
    server.assert_request_contains("insert", &["field_name: \"label\""]);
    server.shutdown().await;
}

#[tokio::test]
async fn empty_upsert_short_circuits_without_rpc() {
    let server = MockServer::start().await;
    let client = &server.client;

    let response = client
        .upsert(
            UpsertRequest::builder()
                .insert(
                    InsertRequest::builder()
                        .collection_name("books")
                        .build()
                        .expect("empty data builds"),
                )
                .build()
                .expect("empty upsert builds"),
        )
        .await
        .expect("empty upsert returns an empty result");

    assert_eq!(response.upsert_count(), 0);
    assert!(response.ids().is_empty());
    assert_eq!(server.service.call_count("upsert"), 0);
    server.shutdown().await;
}
