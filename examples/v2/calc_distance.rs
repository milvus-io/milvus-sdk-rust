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
// See the License for the specific language governing permissions
// and limitations under the License.

//! Demonstrates the `calc_distance` query param (milvus-io/milvus#54878), which returns a
//! per-row distance/similarity column from `query()`.
//!
//! A single collection carries six vector fields and the example runs `calc_distance` on each
//! via `QueryRequest::extra_params` (the `calc_distance` key is forwarded as a server query
//! param):
//!
//! | Field | Metric | Reference form |
//! |---|---|---|
//! | `FloatVector` | L2 / COSINE | float32 array |
//! | `Int8Vector` | L2 | integer array |
//! | `Float16Vector` | L2 | float32 array (rounded server-side) |
//! | `BFloat16Vector` | L2 | float32 array (rounded server-side) |
//! | `BinaryVector` | HAMMING | byte array (dim/8, 0-255) |
//! | `SparseFloatVector` | IP | `{index: value}` object |
//!
//! It also demonstrates the expression-form reference (`"vector": "id == 2"`, resolved
//! server-side). Mirrors the C# `CalcDistanceExample` (milvus-sdk-csharp#228) and the C++
//! `examples/src/v2/calc_distance.cpp`.
//!
//! Prerequisite: a server upgraded with the `calc_distance` feature. When the server returns
//! query rows without the `distance` column the example prints a hint and exits non-zero.

mod utils;

use milvus::v2 as sdk;
use milvus::v2::error::Result;
use milvus::v2::prelude::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use utils::*;

const COLLECTION: &str = "RUST_V2_CALC_DISTANCE";
const ID: &str = "id";
const FLOAT_FIELD: &str = "vec_float";
const INT8_FIELD: &str = "vec_int8";
const FP16_FIELD: &str = "vec_fp16";
const BF16_FIELD: &str = "vec_bf16";
const BINARY_FIELD: &str = "vec_binary";
const SPARSE_FIELD: &str = "vec_sparse";
const DISTANCE: &str = "distance";
const DENSE_DIM: usize = 4;
const BINARY_DIM: usize = 64; // 8 packed bytes
const ENTITY_COUNT: usize = 50;

fn reference_float_vector(pk: i64) -> Vec<f32> {
    (0..DENSE_DIM)
        .map(|j| 0.1 * (pk + j as i64 + 1) as f32)
        .collect()
}

fn reference_int8_vector(pk: i64) -> Vec<i8> {
    (0..DENSE_DIM)
        .map(|j| ((pk + j as i64 + 1) % 20) as i8)
        .collect()
}

fn reference_binary_vector(pk: i64) -> Vec<u8> {
    (0..BINARY_DIM / 8)
        .map(|j| ((pk * 13 + j as i64 * 7) % 256) as u8)
        .collect()
}

fn sparse_vector(pk: i64) -> SparseVector {
    (0..DENSE_DIM)
        .map(|j| (j as u32, 0.1 * (pk + j as i64 + 1) as f32))
        .collect()
}

fn sparse_json(vector: &SparseVector) -> Value {
    let mut map = serde_json::Map::new();
    for (index, value) in vector {
        map.insert(index.to_string(), json!(value));
    }
    Value::Object(map)
}

fn calc_distance_param(metric_type: &str, field: &str, vector: Value) -> String {
    json!({
        "metric_type": metric_type,
        "field": field,
        "vector": vector,
        "output_name": DISTANCE,
    })
    .to_string()
}

fn unsupported_distance_hint() -> Error {
    println!(
        "The connected Milvus server does not support calc_distance. \
         Please use a server with the calc_distance feature."
    );
    Error::Unexpected("calc_distance unsupported by the connected server".into())
}

fn print_distance_row(row: &ResultRow<'_>) -> Result<()> {
    if row.get(DISTANCE).is_err() {
        return Err(unsupported_distance_hint());
    }
    println!(
        "  {{id: {}, distance: {:.4}}}",
        row.get_i64(ID)?,
        row.get_f32(DISTANCE)?
    );
    Ok(())
}

fn print_distance_results(results: &QueryResults) -> Result<()> {
    let mut rows = results.rows()?;
    let first = rows
        .next()
        .ok_or_else(|| Error::Unexpected("calc_distance query returned no rows".into()))?;
    print_distance_row(&first)?;
    for row in rows {
        print_distance_row(&row)?;
    }
    Ok(())
}

async fn run_calc_distance(
    client: &ClientV2,
    metric_type: &str,
    field: &str,
    vector: Value,
    title: &str,
) -> Result<()> {
    let response = client
        .query(
            QueryRequest::builder()
                .collection_name(COLLECTION)
                .filter(format!("{ID} >= 0"))
                .output_fields([ID])
                .limit(10)
                .extra_params(HashMap::from([(
                    "calc_distance".to_owned(),
                    calc_distance_param(metric_type, field, vector),
                )]))
                .build()?,
        )
        .await?;
    println!("============================================================");
    println!("{title}");
    println!("============================================================");
    print_distance_results(response.results())?;
    Ok(())
}

async fn run_calc_distance_iterator(
    client: &ClientV2,
    metric_type: &str,
    field: &str,
    vector: Value,
    title: &str,
) -> Result<()> {
    let mut iterator = client
        .query_iterator(
            QueryIteratorRequest::builder()
                .query(
                    QueryRequest::builder()
                        .collection_name(COLLECTION)
                        .filter(format!("{ID} >= 0"))
                        .output_fields([ID])
                        .extra_params(HashMap::from([(
                            "calc_distance".to_owned(),
                            calc_distance_param(metric_type, field, vector),
                        )]))
                        .build()?,
                )
                .batch_size(10)
                .build()?,
        )
        .await?;
    println!("============================================================");
    println!("{title}");
    println!("============================================================");
    while let Some(page) = iterator.next().await? {
        for row in page.results().rows()? {
            print_distance_row(&row)?;
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let client = client().await?;
    drop_collection(&client, COLLECTION).await;

    let schema = sdk::CollectionSchema::new()
        .add_field(
            sdk::FieldSchema::new()
                .name(ID)
                .data_type(sdk::DataType::Int64)
                .primary_key(true),
        )
        .add_field(
            sdk::FieldSchema::new()
                .name(FLOAT_FIELD)
                .data_type(sdk::DataType::FloatVector)
                .dimension(DENSE_DIM as u32),
        )
        .add_field(
            sdk::FieldSchema::new()
                .name(INT8_FIELD)
                .data_type(sdk::DataType::Int8Vector)
                .dimension(DENSE_DIM as u32),
        )
        .add_field(
            sdk::FieldSchema::new()
                .name(FP16_FIELD)
                .data_type(sdk::DataType::Float16Vector)
                .dimension(DENSE_DIM as u32),
        )
        .add_field(
            sdk::FieldSchema::new()
                .name(BF16_FIELD)
                .data_type(sdk::DataType::BFloat16Vector)
                .dimension(DENSE_DIM as u32),
        )
        .add_field(
            sdk::FieldSchema::new()
                .name(BINARY_FIELD)
                .data_type(sdk::DataType::BinaryVector)
                .dimension(BINARY_DIM as u32),
        )
        .add_field(
            sdk::FieldSchema::new()
                .name(SPARSE_FIELD)
                .data_type(sdk::DataType::SparseFloatVector),
        );
    client
        .create_collection(
            sdk::request::collection::CreateCollectionRequest::builder()
                .collection_name(COLLECTION)
                .schema(schema)
                .build()?,
        )
        .await?;
    client
        .create_index(
            sdk::request::index::CreateIndexRequest::builder()
                .collection_name(COLLECTION)
                .index_params(vec![
                    IndexParam::new()
                        .field_name(FLOAT_FIELD)
                        .index_type(IndexType::Hnsw)
                        .metric_type(MetricType::L2),
                    IndexParam::new()
                        .field_name(INT8_FIELD)
                        .index_type(IndexType::Hnsw)
                        .metric_type(MetricType::L2),
                    IndexParam::new()
                        .field_name(FP16_FIELD)
                        .index_type(IndexType::Hnsw)
                        .metric_type(MetricType::L2),
                    IndexParam::new()
                        .field_name(BF16_FIELD)
                        .index_type(IndexType::Hnsw)
                        .metric_type(MetricType::L2),
                    IndexParam::new()
                        .field_name(BINARY_FIELD)
                        .index_type(IndexType::BinIvfFlat)
                        .metric_type(MetricType::Hamming),
                    IndexParam::new()
                        .field_name(SPARSE_FIELD)
                        .index_type(IndexType::SparseInvertedIndex)
                        .metric_type(MetricType::Ip),
                ])
                .build()?,
        )
        .await?;
    client
        .load_collection(
            sdk::request::collection::LoadCollectionRequest::builder()
                .collection_name(COLLECTION)
                .build()?,
        )
        .await?;

    let ids: Vec<i64> = (0..ENTITY_COUNT).map(|i| i as i64).collect();
    let columns = vec![
        sdk::FieldData::int64(ID, ids),
        sdk::FieldData::float_vector(
            FLOAT_FIELD,
            (0..ENTITY_COUNT)
                .map(|i| reference_float_vector(i as i64))
                .collect(),
        ),
        sdk::FieldData::int8_vector(
            INT8_FIELD,
            (0..ENTITY_COUNT)
                .map(|i| reference_int8_vector(i as i64))
                .collect(),
        ),
        sdk::FieldData::float16_vector(
            FP16_FIELD,
            (0..ENTITY_COUNT)
                .map(|i| sdk::array_f32_to_f16(&reference_float_vector(i as i64)))
                .collect(),
        ),
        sdk::FieldData::bfloat16_vector(
            BF16_FIELD,
            (0..ENTITY_COUNT)
                .map(|i| sdk::array_f32_to_bf16(&reference_float_vector(i as i64)))
                .collect(),
        ),
        sdk::FieldData::binary_vector(
            BINARY_FIELD,
            (0..ENTITY_COUNT)
                .map(|i| reference_binary_vector(i as i64))
                .collect(),
        ),
        sdk::FieldData::sparse_float_vector(
            SPARSE_FIELD,
            (0..ENTITY_COUNT).map(|i| sparse_vector(i as i64)).collect(),
        ),
    ];
    let insert = client
        .insert(
            InsertRequest::builder()
                .collection_name(COLLECTION)
                .columns(columns)
                .build()?,
        )
        .await?;
    println!("{} rows inserted.", insert.insert_count());

    let reference = reference_float_vector(2);
    run_calc_distance(
        &client,
        "L2",
        FLOAT_FIELD,
        json!(reference),
        "FloatVector calc_distance L2 (reference is the vector of row 2)",
    )
    .await?;
    run_calc_distance(
        &client,
        "COSINE",
        FLOAT_FIELD,
        json!(reference),
        "FloatVector calc_distance COSINE (reference is the vector of row 2)",
    )
    .await?;
    run_calc_distance(
        &client,
        "L2",
        INT8_FIELD,
        json!(reference_int8_vector(2)),
        "Int8Vector calc_distance L2 (reference is the vector of row 2)",
    )
    .await?;
    run_calc_distance(
        &client,
        "L2",
        FP16_FIELD,
        json!(reference),
        "Float16Vector calc_distance L2 (reference is the vector of row 2)",
    )
    .await?;
    run_calc_distance(
        &client,
        "L2",
        BF16_FIELD,
        json!(reference),
        "BFloat16Vector calc_distance L2 (reference is the vector of row 2)",
    )
    .await?;
    run_calc_distance(
        &client,
        "HAMMING",
        BINARY_FIELD,
        json!(reference_binary_vector(2)),
        "BinaryVector calc_distance HAMMING (reference is the vector of row 2)",
    )
    .await?;
    run_calc_distance(
        &client,
        "IP",
        SPARSE_FIELD,
        sparse_json(&sparse_vector(2)),
        "SparseFloatVector calc_distance IP (reference is the vector of row 2)",
    )
    .await?;
    // Expression form: the vector is a string selecting exactly one row, resolved server-side.
    run_calc_distance(
        &client,
        "L2",
        FLOAT_FIELD,
        json!(format!("{ID} == 2")),
        "Expression form (vector: \"id == 2\") on FloatVector L2",
    )
    .await?;
    // Query-iterator form: every page carries the synthetic distance column.
    run_calc_distance_iterator(
        &client,
        "L2",
        FLOAT_FIELD,
        json!(reference_float_vector(2)),
        "Query iterator calc_distance L2 (reference is the vector of row 2)",
    )
    .await?;

    drop_collection(&client, COLLECTION).await;
    Ok(())
}
