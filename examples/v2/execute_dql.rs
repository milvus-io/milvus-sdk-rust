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

//! Executes multiple independent search requests in a single batch RPC.

mod utils;

use milvus::v2 as sdk;
use milvus::v2::error::Result;
use milvus::v2::prelude::*;
use serde_json::json;
use utils::*;

const COLLECTION: &str = "RUST_V2_EXECUTE_DQL";
const PRIMARY: &str = "id";
const VECTOR: &str = "vector";
const TEXT: &str = "text";
const DIMENSION: usize = 4;

#[tokio::main]
async fn main() -> Result<()> {
    let client = client().await?;
    drop_collection(&client, COLLECTION).await;

    let schema = sdk::CollectionSchema::new()
        .add_field(
            sdk::FieldSchema::new()
                .name(PRIMARY)
                .data_type(sdk::DataType::Int64)
                .primary_key(true),
        )
        .add_field(
            sdk::FieldSchema::new()
                .name(VECTOR)
                .data_type(sdk::DataType::FloatVector)
                .dimension(DIMENSION as u32),
        )
        .add_field(
            sdk::FieldSchema::new()
                .name(TEXT)
                .data_type(sdk::DataType::VarChar)
                .max_length(100),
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
                .index_params(vec![IndexParam::new()
                    .field_name(VECTOR)
                    .index_type(IndexType::Hnsw)
                    .metric_type(MetricType::L2)])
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

    let rows: Vec<_> = (0..4)
        .map(|id| {
            json!({
                PRIMARY: id,
                VECTOR: utils::float_vector(DIMENSION),
                TEXT: format!("doc {id}"),
            })
        })
        .collect();
    client
        .insert(
            InsertRequest::builder()
                .collection_name(COLLECTION)
                .rows(rows)
                .build()?,
        )
        .await?;
    flush(&client, COLLECTION).await?;

    // Two independent searches shipped in one ExecuteDQL RPC.
    let response = client
        .execute_dql(
            ExecuteDqlRequest::builder()
                .requests(vec![
                    SearchRequest::builder()
                        .collection_name(COLLECTION)
                        .vector_field(VECTOR)
                        .vectors(SearchVectors::Float(vec![utils::float_vector(DIMENSION)]))
                        .filter(format!("{TEXT} like 'doc 0%'"))
                        .limit(2)
                        .build()?,
                    SearchRequest::builder()
                        .collection_name(COLLECTION)
                        .vector_field(VECTOR)
                        .vectors(SearchVectors::Float(vec![utils::float_vector(DIMENSION)]))
                        .filter(format!("{TEXT} like 'doc 1%'"))
                        .limit(2)
                        .build()?,
                ])
                .max_concurrency(2)
                .timeout_ms(5_000)
                .build()?,
        )
        .await?;

    for (index, item) in response.results().iter().enumerate() {
        if !item.ok() {
            println!("request {index} failed: {:?}", item.error());
            continue;
        }
        let search = item.result().expect("ok item has a result");
        let matched = search
            .results()
            .get_results()
            .iter()
            .map(|result| result.get_scores().len())
            .sum::<usize>();
        println!("request {index} matched {matched} rows");
    }

    drop_collection(&client, COLLECTION).await;
    Ok(())
}
