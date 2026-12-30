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

//! Matches a Text field with an rg-style grep query via a QueryScan function chain.
//!
//! Requires a Milvus server supporting QueryScan; older servers may ignore the chain.

mod utils;

use milvus::v2 as sdk;
use milvus::v2::error::Result;
use milvus::v2::prelude::*;
use serde_json::json;
use utils::*;

const COLLECTION: &str = "RUST_V2_GREP";
const PRIMARY: &str = "id";
const TEXT: &str = "body";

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
                .name(TEXT)
                .data_type(sdk::DataType::Text),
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
        .load_collection(
            sdk::request::collection::LoadCollectionRequest::builder()
                .collection_name(COLLECTION)
                .build()?,
        )
        .await?;

    client
        .insert(
            InsertRequest::builder()
                .collection_name(COLLECTION)
                .rows(vec![
                    json!({PRIMARY: 1, TEXT: "Milvus is a vector database built for similarity search."}),
                    json!({PRIMARY: 2, TEXT: "Milvus stores, indexes and manages billions of vector embeddings."}),
                    json!({PRIMARY: 3, TEXT: "The Milvus Rust SDK talks to the Milvus server over gRPC."}),
                    json!({PRIMARY: 4, TEXT: "Scalar filtering narrows the candidate set before vector search."}),
                ])
                .build()?,
        )
        .await?;

    // Case-insensitive match for the word "milvus", exported under `matches`.
    let response = client
        .grep(
            GrepRequest::builder()
                .collection_name(COLLECTION)
                .text_field(TEXT)
                .args("-i -e 'milvus'")
                .output_fields([PRIMARY, TEXT])
                .limit(10)
                .build()?,
        )
        .await?;
    println!("grep matched {} rows", response.results().get_row_count());
    print_query_results(response.results())?;

    // A document-level filter restricts which candidates are scanned.
    let filtered = client
        .grep(
            GrepRequest::builder()
                .collection_name(COLLECTION)
                .text_field(TEXT)
                .args("-i -e 'sdk'")
                .filter(format!("{PRIMARY} >= 3"))
                .limit(10)
                .build()?,
        )
        .await?;
    println!(
        "filtered grep matched {} rows",
        filtered.results().get_row_count()
    );

    drop_collection(&client, COLLECTION).await;
    Ok(())
}
