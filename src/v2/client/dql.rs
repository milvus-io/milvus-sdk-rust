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

//! ClientV2 query and search operations.

use super::ClientV2;
use crate::proto::common;
use crate::v2::error::status_to_result;
use crate::v2::error::{Error, Result};
use crate::v2::{request, response};

impl ClientV2 {
    /// Queries entities that match a filter expression or a typed primary-key selection.
    ///
    /// Output fields and consistency are controlled by the request. Session consistency uses the
    /// endpoint/database/collection timestamp recorded by successful DML; other consistency levels
    /// use the corresponding Milvus guarantee semantics. The response owns decoded rows, while
    /// its row iterator provides a borrowing traversal for allocation-sensitive callers.
    ///
    /// ```
    /// # use milvus::v2::prelude::*;
    /// # use milvus::v2::error::Result;
    /// # async fn example(client: &ClientV2) -> Result<()> {
    /// let request = QueryRequest::builder()
    ///     .collection_name("books")
    ///     .filter("id > 0")
    ///     .output_fields(["id", "title"])
    ///     .limit(10)
    ///     .build()?;
    /// let response = client.query(request).await?;
    /// for row in response.results().rows()? {
    ///     println!("id = {}", row.get_i64("id")?);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn query(
        &self,
        request: request::dql::QueryRequest,
    ) -> Result<response::dql::QueryResponse> {
        self.query_with_cluster(request, "").await
    }

    pub(super) async fn query_with_cluster(
        &self,
        request: request::dql::QueryRequest,
        cluster_id: &str,
    ) -> Result<response::dql::QueryResponse> {
        let collection = request.collection_name.clone();
        let mut telemetry = self.telemetry.begin_operation("Query", &collection);
        let operation = async {
            let database = self.effective_database(request.database_name.as_deref());
            let guarantee = self
                .deduce_guarantee_timestamp(&database, &collection, request.consistency_level)
                .await?;
            let primary_field = if request.ids.is_empty() {
                None
            } else {
                Some(self.primary_field_name(&database, &collection).await?)
            };
            let mut raw = request.into_proto(&database, primary_field.as_deref(), guarantee)?;
            set_cluster_param(&mut raw.query_params, cluster_id);
            let response = rpc_with_retry!(self, query, raw)?;
            status_to_result(&response.status)?;
            response::dql::QueryResponse::from_proto(response)
        };
        let result = telemetry.run(operation).await;
        telemetry.finish(&result);
        result
    }

    /// Matches a VarChar/Text field against an rg-style pattern and returns query rows enriched
    /// with a matching-line details column.
    ///
    /// Runs a `QueryScan`-stage grep function chain through ordinary query semantics; requires a
    /// server supporting QueryScan. The response's `match_field` column carries one JSON object
    /// per selected input whose `items` array describes matched lines (`type` `match`/`context`,
    /// `text`, `line_number`, `absolute_offset`, `starts`, `ends`); `-c`/`-l` arguments produce a
    /// count object or an empty object instead. The exact shape is server-defined and may evolve.
    ///
    /// ```
    /// # use milvus::v2::prelude::*;
    /// # use milvus::v2::error::Result;
    /// # async fn example(client: &ClientV2) -> Result<()> {
    /// let request = GrepRequest::builder()
    ///     .collection_name("books")
    ///     .text_field("body")
    ///     .args("-i -e 'milvus'")
    ///     .limit(20)
    ///     .build()?;
    /// let response = client.grep(request).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn grep(
        &self,
        request: request::dql::GrepRequest,
    ) -> Result<response::dql::QueryResponse> {
        self.grep_with_cluster(request, "").await
    }

    pub(super) async fn grep_with_cluster(
        &self,
        request: request::dql::GrepRequest,
        cluster_id: &str,
    ) -> Result<response::dql::QueryResponse> {
        let query = request.into_query_request()?;
        self.query_with_cluster(query, cluster_id).await
    }

    /// Retrieves entities by their primary-key values.
    ///
    /// The client resolves the collection's primary-key field from its schema, so callers provide
    /// IDs rather than a protobuf field name. The request cannot combine IDs with a filter; use
    /// [`ClientV2::query`] for expression-based selection.
    pub async fn get(
        &self,
        request: request::dql::GetRequest,
    ) -> Result<response::dql::GetResponse> {
        self.get_with_cluster(request, "").await
    }

    pub(super) async fn get_with_cluster(
        &self,
        request: request::dql::GetRequest,
        cluster_id: &str,
    ) -> Result<response::dql::GetResponse> {
        if request.ids.is_empty() {
            return Ok(response::dql::QueryResponse::empty());
        }
        let collection = request.collection_name.clone();
        let mut telemetry = self.telemetry.begin_operation("Query", &collection);
        let operation = async {
            let database = self.effective_database(request.database_name.as_deref());
            let guarantee = self
                .deduce_guarantee_timestamp(&database, &collection, request.consistency_level)
                .await?;
            let primary_field = self.primary_field_name(&database, &collection).await?;
            let mut raw = request.into_proto(&database, &primary_field, guarantee)?;
            set_cluster_param(&mut raw.query_params, cluster_id);
            let response = rpc_with_retry!(self, query, raw)?;
            status_to_result(&response.status)?;
            response::dql::QueryResponse::from_proto(response)
        };
        let result = telemetry.run(operation).await;
        telemetry.finish(&result);
        result
    }

    /// Searches vector fields and returns ranked hits for each query vector.
    ///
    /// The collection must have a compatible vector index or be loaded according to the server's
    /// search requirements. Search consistency follows the request and the shared DML timestamp
    /// cache; decoded hits expose IDs, scores, and requested output fields.
    ///
    /// ```
    /// # use milvus::v2::prelude::*;
    /// # use milvus::v2::error::Result;
    /// # async fn example(client: &ClientV2) -> Result<()> {
    /// let request = SearchRequest::builder()
    ///     .collection_name("books")
    ///     .vectors(SearchVectors::Float(vec![vec![0.1, 0.2, 0.3, 0.4]]))
    ///     .output_fields(["id", "title"])
    ///     .limit(5)
    ///     .build()?;
    /// let response = client.search(request).await?;
    /// for query in response.results().iter() {
    ///     for (index, row) in query.rows()?.enumerate() {
    ///         println!("score = {}", query.get_scores()[index]);
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn search(
        &self,
        request: request::dql::SearchRequest,
    ) -> Result<response::dql::SearchResponse> {
        self.search_with_cluster(request, "").await
    }

    pub(super) async fn search_with_cluster(
        &self,
        request: request::dql::SearchRequest,
        cluster_id: &str,
    ) -> Result<response::dql::SearchResponse> {
        let collection = request.collection_name.clone();
        let mut telemetry = self.telemetry.begin_operation("Search", &collection);
        let operation = async {
            let database = self.effective_database(request.database_name.as_deref());
            let guarantee = self
                .deduce_guarantee_timestamp(&database, &collection, request.consistency_level)
                .await?;
            let mut raw = request.into_proto(&database, guarantee)?;
            set_cluster_param(&mut raw.search_params, cluster_id);
            let response = rpc_with_retry!(self, search, raw)?;
            status_to_result(&response.status)?;
            response::dql::SearchResponse::from_proto(response)
        };
        let result = telemetry.run(operation).await;
        telemetry.finish(&result);
        result
    }

    /// Executes multiple vector searches and combines them with the requested reranking strategy.
    ///
    /// Each child search must use compatible collection fields and query-vector dimensions. The
    /// returned response preserves one result set per query vector after server-side reranking.
    pub async fn hybrid_search(
        &self,
        request: request::dql::HybridSearchRequest,
    ) -> Result<response::dql::HybridSearchResponse> {
        self.hybrid_search_with_cluster(request, "").await
    }

    pub(super) async fn hybrid_search_with_cluster(
        &self,
        request: request::dql::HybridSearchRequest,
        cluster_id: &str,
    ) -> Result<response::dql::HybridSearchResponse> {
        let collection = request.collection_name.clone();
        let mut telemetry = self.telemetry.begin_operation("HybridSearch", &collection);
        let operation = async {
            let database = self.effective_database(request.database_name.as_deref());
            let guarantee = self
                .deduce_guarantee_timestamp(&database, &collection, request.consistency_level)
                .await?;
            let mut raw = request.into_proto(&database, guarantee)?;
            set_cluster_param(&mut raw.rank_params, cluster_id);
            let response = rpc_with_retry!(self, hybrid_search, raw)?;
            status_to_result(&response.status)?;
            response::dql::SearchResponse::from_proto(response)
        };
        let result = telemetry.run(operation).await;
        telemetry.finish(&result);
        result
    }

    /// Executes an ordered batch of read-only search requests in a single RPC.
    ///
    /// Each item may target a different database (via `database_name`) and collection. The
    /// response holds one per-request result in input order, and individual items can fail
    /// independently of the rest of the batch.
    ///
    /// Guarantee timestamps are deduced per item, so a batch spanning uncached collections pays
    /// one schema lookup per collection (cached process-wide after the first).
    ///
    /// ```
    /// # use milvus::v2::prelude::*;
    /// # use milvus::v2::error::Result;
    /// # async fn example(client: &ClientV2) -> Result<()> {
    /// let request = ExecuteDqlRequest::builder()
    ///     .requests(vec![
    ///         SearchRequest::builder()
    ///             .collection_name("books")
    ///             .vectors(SearchVectors::Float(vec![vec![0.1, 0.2, 0.3, 0.4]]))
    ///             .limit(5)
    ///             .build()?,
    ///     ])
    ///     .build()?;
    /// let response = client.execute_dql(request).await?;
    /// for item in response.results() {
    ///     println!("ok = {}", item.ok());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn execute_dql(
        &self,
        request: request::dql::ExecuteDqlRequest,
    ) -> Result<response::dql::ExecuteDqlResponse> {
        self.execute_dql_with_cluster(request, "").await
    }

    pub(super) async fn execute_dql_with_cluster(
        &self,
        request: request::dql::ExecuteDqlRequest,
        cluster_id: &str,
    ) -> Result<response::dql::ExecuteDqlResponse> {
        let request::dql::ExecuteDqlRequest {
            requests,
            max_concurrency,
            timeout_ms,
        } = request;
        let expected = requests.len();
        // The RPC is an ordered batch that may span several databases and collections, so
        // telemetry is attributed to a constant batch label rather than the first item only.
        let collection = "_batch".to_owned();
        let mut telemetry = self.telemetry.begin_operation("ExecuteDql", &collection);
        let operation = async {
            let mut item_protos = Vec::with_capacity(expected);
            for item in requests {
                let database = self.effective_database(item.database_name().as_deref());
                let guarantee = self
                    .deduce_guarantee_timestamp(
                        &database,
                        item.collection_name(),
                        item.consistency_level(),
                    )
                    .await?;
                let mut proto = item.into_proto(&database, guarantee)?;
                set_cluster_param(&mut proto.search_params, cluster_id);
                item_protos.push(proto);
            }
            let raw = request::dql::ExecuteDqlRequest::into_proto(
                item_protos,
                max_concurrency,
                timeout_ms,
            );
            let response = rpc_with_retry!(self, execute_dql, raw)?;
            status_to_result(&response.status)?;
            response::dql::ExecuteDqlResponse::from_proto(response, expected)
        };
        let result = telemetry.run(operation).await;
        telemetry.finish(&result);
        result
    }

    async fn primary_field_name(&self, database: &str, collection: &str) -> Result<String> {
        let description = self
            .get_collection_description(database, collection)
            .await?;
        description
            .schema
            .as_ref()
            .and_then(|schema| schema.fields.iter().find(|field| field.is_primary_key))
            .map(|field| field.name.clone())
            .ok_or_else(|| Error::MalformedResponse("collection schema has no primary key".into()))
    }
}

pub(super) fn set_cluster_param(params: &mut Vec<common::KeyValuePair>, cluster_id: &str) {
    // Only touch params when a session actually provides a cluster id. On the
    // plain (non-session) path cluster_id is empty, so any user-supplied
    // `cluster_id` param is left verbatim.
    if cluster_id.is_empty() {
        return;
    }
    params.retain(|pair| pair.key != "cluster_id");
    params.push(common::KeyValuePair {
        key: "cluster_id".into(),
        value: cluster_id.to_owned(),
    });
}
