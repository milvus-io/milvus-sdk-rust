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

//! Request types for insert, upsert, and delete operations.

use crate::proto::milvus;
use crate::v2::error::{Error, Result};
use crate::v2::request::validation::required;
use crate::v2::types::{ConsistencyLevel, FieldData, FilterTemplateValue, Ids};
use serde_json::Value;
use std::collections::HashMap;

pub use crate::v2::types::{
    EntityRow, FieldPartialUpdateOp, FieldPartialUpdateOpType, MissingRowPolicy, WriteCondition,
    WriteConditionOp,
};

///////////////////////////////////////////////////////////////////////////////
// InsertRequest
///////////////////////////////////////////////////////////////////////////////
/// Parameters for the ClientV2 insert operation.
///
/// ```
/// use milvus::v2::request::dml::InsertRequest;
/// use milvus::v2::FieldData;
///
/// let request = InsertRequest::builder()
///     .collection_name("books")
///     .columns(vec![
///         FieldData::Int64 {
///             name: "id".into(),
///             values: vec![1, 2],
///         },
///         FieldData::FloatVector {
///             name: "vector".into(),
///             values: vec![vec![0.1, 0.2], vec![0.3, 0.4]],
///         },
///     ])
///     .build()?;
/// assert_eq!(request.collection_name(), "books");
/// assert_eq!(request.columns().len(), 2);
/// # Ok::<(), milvus::v2::error::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct InsertRequest {
    pub(crate) database_name: Option<String>,
    pub(crate) collection_name: String,
    pub(crate) partition_name: String,
    pub(crate) columns: Vec<FieldData>,
    pub(crate) rows: Vec<EntityRow>,
    pub(crate) rls_principal: Option<String>,
    pub(crate) skip_rls: bool,
}

impl InsertRequest {
    fn empty() -> Self {
        Self {
            database_name: Default::default(),
            collection_name: Default::default(),
            partition_name: Default::default(),
            columns: Default::default(),
            rows: Default::default(),
            rls_principal: Default::default(),
            skip_rls: Default::default(),
        }
    }

    /// Creates a builder for this request.
    pub fn builder() -> InsertRequestBuilder {
        InsertRequestBuilder {
            value: Self::empty(),
            rows: Vec::new(),
        }
    }

    /// Converts this request back into a builder while preserving its current values.
    pub fn into_builder(mut self) -> InsertRequestBuilder {
        let rows = std::mem::take(&mut self.rows)
            .into_iter()
            .map(Value::Object)
            .collect();
        InsertRequestBuilder { value: self, rows }
    }

    /// Returns the database name.
    pub fn database_name(&self) -> &Option<String> {
        &self.database_name
    }

    /// Returns the collection name.
    pub fn collection_name(&self) -> &str {
        &self.collection_name
    }

    /// Returns the partition name.
    pub fn partition_name(&self) -> &str {
        &self.partition_name
    }

    /// Returns the columns.
    pub fn columns(&self) -> &[FieldData] {
        &self.columns
    }

    /// Returns the rows.
    pub fn rows(&self) -> &[EntityRow] {
        &self.rows
    }

    /// Returns the row-level security principal name.
    pub fn rls_principal(&self) -> &Option<String> {
        &self.rls_principal
    }

    /// Returns whether the request explicitly bypasses row-level security.
    pub fn should_skip_rls(&self) -> bool {
        self.skip_rls
    }

    pub(crate) fn to_proto_with_fields(
        &self,
        fields_data: Vec<crate::proto::schema::FieldData>,
        num_rows: usize,
        schema_timestamp: u64,
        default_db: &str,
    ) -> Result<milvus::InsertRequest> {
        Ok(milvus::InsertRequest {
            base: None,
            db_name: self
                .database_name
                .clone()
                .unwrap_or_else(|| default_db.to_owned()),
            collection_name: self.collection_name.clone(),
            partition_name: self.partition_name.clone(),
            fields_data,
            hash_keys: Vec::new(),
            num_rows: num_rows as u32,
            schema_timestamp,
            namespace: None,
            rls_principal: self.rls_principal.clone().unwrap_or_default(),
            skip_rls: self.skip_rls,
            ..Default::default()
        })
    }
}

///////////////////////////////////////////////////////////////////////////////
// InsertRequestBuilder
///////////////////////////////////////////////////////////////////////////////
/// Builder for InsertRequest.
#[derive(Debug, Clone)]
pub struct InsertRequestBuilder {
    value: InsertRequest,
    rows: Vec<Value>,
}

impl InsertRequestBuilder {
    /// Sets the database name and returns the updated value.
    pub fn database_name(mut self, value: impl Into<String>) -> Self {
        self.value.database_name = Some(value.into());
        self
    }

    /// Sets the collection name and returns the updated value.
    pub fn collection_name(mut self, value: impl Into<String>) -> Self {
        self.value.collection_name = value.into();
        self
    }

    /// Sets the partition name and returns the updated value.
    pub fn partition_name(mut self, value: impl Into<String>) -> Self {
        self.value.partition_name = value.into();
        self
    }

    /// Sets the row-level security principal name and returns the updated value.
    ///
    /// Required on row-bearing requests against collections with RLS enabled unless
    /// [`Self::skip_rls`] is set.
    pub fn rls_principal(mut self, value: impl Into<String>) -> Self {
        self.value.rls_principal = Some(value.into());
        self
    }

    /// Sets whether the request explicitly bypasses row-level security and returns the updated
    /// value.
    pub fn skip_rls(mut self, value: bool) -> Self {
        self.value.skip_rls = value;
        self
    }

    /// Sets the columns and returns the updated value.
    pub fn columns(mut self, value: Vec<FieldData>) -> Self {
        self.value.columns = value;
        self
    }

    /// Replaces the current rows with JSON values validated by [`Self::build`].
    pub fn rows<I, R>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = R>,
        R: Into<Value>,
    {
        self.rows = values.into_iter().map(Into::into).collect();
        self
    }

    /// Appends one JSON value validated as a row by [`Self::build`].
    pub fn row(mut self, value: impl Into<Value>) -> Self {
        self.rows.push(value.into());
        self
    }

    /// Validates the configured values and builds the request.
    ///
    /// # Errors
    ///
    /// Returns [`crate::v2::error::Error::Validation`] when:
    /// - `collection_name` must not be empty
    /// - `data`: columns and rows cannot both be provided
    ///
    /// Empty data is allowed: the client short-circuits an empty insert into an
    /// empty result without issuing the RPC, matching pymilvus.
    pub fn build(self) -> Result<InsertRequest> {
        required("collection_name", &self.value.collection_name)?;
        if !self.value.columns.is_empty() && !self.rows.is_empty() {
            return Err(Error::validation(
                "data".into(),
                "columns and rows cannot both be provided".into(),
            ));
        }
        let rows = self
            .rows
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                let Value::Object(row) = value else {
                    return Err(Error::validation(
                        format!("rows[{index}]"),
                        "must be a JSON object".into(),
                    ));
                };
                Ok(row)
            })
            .collect::<Result<_>>()?;
        let mut value = self.value;
        value.rows = rows;
        Ok(value)
    }
}

///////////////////////////////////////////////////////////////////////////////
// UpsertRequest
///////////////////////////////////////////////////////////////////////////////
/// Parameters for the ClientV2 upsert operation.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct UpsertRequest {
    pub(crate) insert: InsertRequest,
    pub(crate) partial_update: bool,
    pub(crate) field_ops: Vec<FieldPartialUpdateOp>,
    pub(crate) write_condition: Option<WriteCondition>,
}

impl UpsertRequest {
    fn empty() -> Self {
        Self {
            insert: InsertRequest::empty(),
            partial_update: Default::default(),
            field_ops: Default::default(),
            write_condition: Default::default(),
        }
    }

    /// Creates a builder for this request.
    pub fn builder() -> UpsertRequestBuilder {
        UpsertRequestBuilder {
            value: Self::empty(),
        }
    }

    /// Converts this request back into a builder while preserving its current values.
    pub fn into_builder(self) -> UpsertRequestBuilder {
        UpsertRequestBuilder { value: self }
    }

    /// Returns the insert.
    pub fn insert(&self) -> &InsertRequest {
        &self.insert
    }

    /// Returns the row-level security principal name.
    pub fn rls_principal(&self) -> &Option<String> {
        &self.insert.rls_principal
    }

    /// Returns whether the request explicitly bypasses row-level security.
    pub fn should_skip_rls(&self) -> bool {
        self.insert.skip_rls
    }

    /// Returns whether partial update.
    pub fn is_partial_update(&self) -> bool {
        self.partial_update
            || self.write_condition.is_some()
            || self
                .field_ops
                .iter()
                .any(|operation| operation.op_type != FieldPartialUpdateOpType::Replace)
    }

    /// Returns the field ops.
    pub fn field_ops(&self) -> &[FieldPartialUpdateOp] {
        &self.field_ops
    }

    /// Returns the conditional write condition.
    pub fn write_condition(&self) -> &Option<WriteCondition> {
        &self.write_condition
    }
}

///////////////////////////////////////////////////////////////////////////////
// UpsertRequestBuilder
///////////////////////////////////////////////////////////////////////////////
/// Builder for UpsertRequest.
#[derive(Debug, Clone)]
pub struct UpsertRequestBuilder {
    value: UpsertRequest,
}

impl UpsertRequestBuilder {
    /// Sets the insert and returns the updated value.
    pub fn insert(mut self, value: InsertRequest) -> Self {
        self.value.insert = value;
        self
    }

    /// Sets the row-level security principal name and returns the updated value.
    ///
    /// Required on row-bearing requests against collections with RLS enabled unless
    /// [`Self::skip_rls`] is set.
    pub fn rls_principal(mut self, value: impl Into<String>) -> Self {
        self.value.insert.rls_principal = Some(value.into());
        self
    }

    /// Sets whether the request explicitly bypasses row-level security and returns the updated
    /// value.
    pub fn skip_rls(mut self, value: bool) -> Self {
        self.value.insert.skip_rls = value;
        self
    }

    /// Sets the partial update and returns the updated value.
    pub fn partial_update(mut self, value: bool) -> Self {
        self.value.partial_update = value;
        self
    }

    /// Sets the field ops and returns the updated value.
    pub fn field_ops(mut self, value: Vec<FieldPartialUpdateOp>) -> Self {
        self.value.field_ops = value;
        self
    }

    /// Adds one field op to the existing values.
    pub fn add_field_op(mut self, value: FieldPartialUpdateOp) -> Self {
        self.value.field_ops.push(value);
        self
    }

    /// Sets the conditional write condition and returns the updated value.
    ///
    /// A write condition implies partial-update semantics and restricts the
    /// upsert to rows whose supplied version column passes the comparison.
    /// See [`WriteCondition`] for the accepted version-column constraints.
    pub fn write_condition(mut self, value: WriteCondition) -> Self {
        self.value.write_condition = Some(value);
        self
    }

    /// Validates the configured values and builds the request.
    ///
    /// # Errors
    ///
    /// Returns [`crate::v2::error::Error::Validation`] when:
    /// - `collection_name` must not be empty
    /// - `field_ops.field_name` must not be empty
    /// - `write_condition.field` must not be empty
    /// - `write_condition` is incompatible with non-REPLACE `field_ops`
    /// - `data`: columns and rows cannot both be provided
    ///
    /// Empty data is allowed: the client short-circuits an empty upsert into an
    /// empty result without issuing the RPC, matching pymilvus.
    pub fn build(self) -> Result<UpsertRequest> {
        required("collection_name", &self.value.insert.collection_name)?;
        for operation in &self.value.field_ops {
            required("field_ops.field_name", operation.get_field_name())?;
            if operation.get_op_type() == FieldPartialUpdateOpType::PathReplace
                && operation.get_path().is_empty()
            {
                return Err(Error::validation(
                    "field_ops.path".into(),
                    format!(
                        "PATH_REPLACE requires a path for field {}",
                        operation.get_field_name()
                    ),
                ));
            }
        }
        if let Some(condition) = &self.value.write_condition {
            required("write_condition.field", condition.get_field())?;
            for operation in &self.value.field_ops {
                let version_field = operation.get_field_name() == condition.get_field();
                let gte = condition.get_op() == WriteConditionOp::Gte;
                if operation.get_op_type() != FieldPartialUpdateOpType::Replace
                    && (version_field || gte)
                {
                    return Err(Error::validation(
                        "write_condition".into(),
                        format!(
                            "write_condition is incompatible with field_ops on {}",
                            operation.get_field_name()
                        ),
                    ));
                }
            }
        }
        if !self.value.insert.columns.is_empty() && !self.value.insert.rows.is_empty() {
            return Err(Error::validation(
                "data".into(),
                "columns and rows cannot both be provided".into(),
            ));
        }
        Ok(self.value)
    }
}

///////////////////////////////////////////////////////////////////////////////
// DeleteRequest
///////////////////////////////////////////////////////////////////////////////
/// Parameters for the ClientV2 delete operation.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DeleteRequest {
    pub(crate) database_name: Option<String>,
    pub(crate) collection_name: String,
    pub(crate) partition_name: String,
    pub(crate) filter: String,
    pub(crate) filter_templates: HashMap<String, FilterTemplateValue>,
    pub(crate) ids: Ids,
    pub(crate) consistency_level: ConsistencyLevel,
    pub(crate) rls_principal: Option<String>,
    pub(crate) skip_rls: bool,
}

impl DeleteRequest {
    /// Creates a builder for this request.
    pub fn builder() -> DeleteRequestBuilder {
        DeleteRequestBuilder {
            value: Self::empty(),
        }
    }

    /// Converts this request back into a builder while preserving its current values.
    pub fn into_builder(self) -> DeleteRequestBuilder {
        DeleteRequestBuilder { value: self }
    }

    /// Returns the database name.
    pub fn database_name(&self) -> &Option<String> {
        &self.database_name
    }

    /// Returns the collection name.
    pub fn collection_name(&self) -> &str {
        &self.collection_name
    }

    /// Returns the partition name.
    pub fn partition_name(&self) -> &str {
        &self.partition_name
    }

    /// Returns the filter.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Returns the filter templates.
    ///
    /// **Breaking change in 3.0.2:** releases 3.0.0 and 3.0.1 exposed this as
    /// `HashMap<String, serde_json::Value>`; it now returns `HashMap<String, FilterTemplateValue>` —
    /// see [`FilterTemplateValue`]. Callers reading `&HashMap<String, serde_json::Value>` must adapt.
    pub fn filter_templates(&self) -> &HashMap<String, FilterTemplateValue> {
        &self.filter_templates
    }

    /// Returns the ids.
    pub fn ids(&self) -> &Ids {
        &self.ids
    }

    /// Returns the consistency level.
    pub fn consistency_level(&self) -> ConsistencyLevel {
        self.consistency_level
    }

    /// Returns the row-level security principal name.
    pub fn rls_principal(&self) -> &Option<String> {
        &self.rls_principal
    }

    /// Returns whether the request explicitly bypasses row-level security.
    pub fn should_skip_rls(&self) -> bool {
        self.skip_rls
    }

    pub(crate) fn has_ids(&self) -> bool {
        !self.ids.is_empty()
    }

    pub(crate) fn into_proto(
        self,
        default_db: &str,
        primary_field_name: Option<&str>,
    ) -> Result<milvus::DeleteRequest> {
        let (expr, expr_template_values) = if !self.filter.is_empty() {
            (
                self.filter,
                self.filter_templates
                    .into_iter()
                    .map(|(key, value)| (key, value.into_proto()))
                    .collect(),
            )
        } else {
            let primary_field_name = primary_field_name.ok_or_else(|| {
                Error::MalformedResponse("collection schema has no primary key".into())
            })?;
            (
                format!("{primary_field_name} in {{ids}}"),
                [("ids".to_owned(), json_template(self.ids.into_json())?)]
                    .into_iter()
                    .collect(),
            )
        };
        Ok(milvus::DeleteRequest {
            base: None,
            db_name: self.database_name.unwrap_or_else(|| default_db.to_owned()),
            collection_name: self.collection_name,
            partition_name: self.partition_name,
            expr,
            hash_keys: Vec::new(),
            consistency_level: self.consistency_level.into_proto() as i32,
            expr_template_values,
            rls_principal: self.rls_principal.unwrap_or_default(),
            skip_rls: self.skip_rls,
            ..Default::default()
        })
    }
}

impl DeleteRequest {
    fn empty() -> Self {
        Self {
            database_name: None,
            collection_name: String::new(),
            partition_name: String::new(),
            filter: String::new(),
            filter_templates: HashMap::new(),
            ids: Ids::default(),
            consistency_level: ConsistencyLevel::Strong,
            rls_principal: None,
            skip_rls: false,
        }
    }
}

///////////////////////////////////////////////////////////////////////////////
// DeleteRequestBuilder
///////////////////////////////////////////////////////////////////////////////
/// Builder for DeleteRequest.
#[derive(Debug, Clone)]
pub struct DeleteRequestBuilder {
    value: DeleteRequest,
}

impl DeleteRequestBuilder {
    /// Sets the database name and returns the updated value.
    pub fn database_name(mut self, value: impl Into<String>) -> Self {
        self.value.database_name = Some(value.into());
        self
    }

    /// Sets the collection name and returns the updated value.
    pub fn collection_name(mut self, value: impl Into<String>) -> Self {
        self.value.collection_name = value.into();
        self
    }

    /// Sets the partition name and returns the updated value.
    pub fn partition_name(mut self, value: impl Into<String>) -> Self {
        self.value.partition_name = value.into();
        self
    }

    /// Sets the filter and returns the updated value.
    pub fn filter(mut self, value: impl Into<String>) -> Self {
        self.value.filter = value.into();
        self
    }

    /// Sets the filter templates and returns the updated value.
    ///
    /// **Breaking change in 3.0.2:** releases 3.0.0 and 3.0.1 took
    /// `HashMap<String, serde_json::Value>`; this now takes `HashMap<String, FilterTemplateValue>` —
    /// see [`FilterTemplateValue`]. Existing callers that passed JSON values (e.g. `json!([1, 2, 3])`)
    /// must use the enum variants or the provided `From` conversions
    /// (e.g. `FilterTemplateValue::Int64Array(vec![1, 2, 3])` or `vec![1i64, 2, 3].into()`).
    pub fn filter_templates(mut self, value: HashMap<String, FilterTemplateValue>) -> Self {
        self.value.filter_templates = value;
        self
    }

    /// Adds a filter template entry — including a `FilterTemplateValue::Bytes` client-built
    /// membership-filter blob for a `membership_match` expression in a delete filter — and returns
    /// the updated value. The blob is sent as native protobuf `TemplateValue.bytes_val`, never
    /// base64-inflated through a string field.
    pub fn add_filter_template(
        mut self,
        key: impl Into<String>,
        value: FilterTemplateValue,
    ) -> Self {
        self.value.filter_templates.insert(key.into(), value);
        self
    }

    /// Sets the ids and returns the updated value.
    pub fn ids(mut self, value: Ids) -> Self {
        self.value.ids = value;
        self
    }

    /// Sets the consistency level and returns the updated value.
    pub fn consistency_level(mut self, value: ConsistencyLevel) -> Self {
        self.value.consistency_level = value;
        self
    }

    /// Sets the row-level security principal name and returns the updated value.
    ///
    /// Required on row-bearing requests against collections with RLS enabled unless
    /// [`Self::skip_rls`] is set.
    pub fn rls_principal(mut self, value: impl Into<String>) -> Self {
        self.value.rls_principal = Some(value.into());
        self
    }

    /// Sets whether the request explicitly bypasses row-level security and returns the updated
    /// value.
    pub fn skip_rls(mut self, value: bool) -> Self {
        self.value.skip_rls = value;
        self
    }

    /// Validates the configured values and builds the request.
    ///
    /// # Errors
    ///
    /// Returns [`crate::v2::error::Error::Validation`] when:
    /// - `collection_name` must not be empty
    /// - `condition`: deletion condition must be specified by primary keys or filter
    /// - `condition`: only one deletion condition can be specified
    pub fn build(self) -> Result<DeleteRequest> {
        required("collection_name", &self.value.collection_name)?;
        match (self.value.filter.is_empty(), self.value.ids.is_empty()) {
            (true, true) => Err(Error::validation(
                "condition".into(),
                "deletion condition must be specified by primary keys or filter".into(),
            )),
            (false, false) => Err(Error::validation(
                "condition".into(),
                "only one deletion condition can be specified".into(),
            )),
            _ => Ok(self.value),
        }
    }
}

pub(crate) fn validate_columns(columns: &[FieldData]) -> Result<usize> {
    let count = columns.first().map(FieldData::len).unwrap_or(0);
    if count == 0 {
        return Err(Error::validation(
            "columns".into(),
            "columns must contain at least one row".into(),
        ));
    }
    if columns.iter().any(|column| column.len() != count) {
        return Err(Error::validation(
            "columns".into(),
            "all columns must have the same row count".into(),
        ));
    }
    Ok(count)
}

pub(crate) fn json_template(value: Value) -> Result<crate::proto::schema::TemplateValue> {
    use crate::proto::schema::{
        template_value, BoolArray, DoubleArray, LongArray, StringArray, TemplateArrayValue,
        TemplateValue,
    };
    let value = match value {
        Value::Bool(value) => template_value::Val::BoolVal(value),
        Value::Number(value) if value.is_i64() => {
            template_value::Val::Int64Val(value.as_i64().unwrap())
        }
        Value::Number(value) if value.is_u64() => {
            return Err(Error::validation(
                "filter_template".into(),
                format!("unsigned integer {value} exceeds i64::MAX"),
            ));
        }
        Value::Number(value) => {
            template_value::Val::FloatVal(value.as_f64().ok_or_else(|| {
                Error::conversion("filter template number cannot be represented as f64")
            })?)
        }
        Value::String(value) => template_value::Val::StringVal(value),
        Value::Array(values) if values.iter().all(Value::is_boolean) => {
            template_value::Val::ArrayVal(TemplateArrayValue {
                data: Some(crate::proto::schema::template_array_value::Data::BoolData(
                    BoolArray {
                        data: values.into_iter().map(|v| v.as_bool().unwrap()).collect(),
                    },
                )),
            })
        }
        Value::Array(values) if values.iter().all(|v| v.is_i64()) => {
            template_value::Val::ArrayVal(TemplateArrayValue {
                data: Some(crate::proto::schema::template_array_value::Data::LongData(
                    LongArray {
                        data: values.into_iter().map(|v| v.as_i64().unwrap()).collect(),
                    },
                )),
            })
        }
        Value::Array(values)
            if values.iter().any(|value| {
                matches!(value, Value::Number(number) if number.is_u64() && !number.is_i64())
            }) =>
        {
            return Err(Error::validation(
                "filter_template".into(),
                "unsigned integer in array exceeds i64::MAX".into(),
            ));
        }
        Value::Array(values) if values.iter().all(Value::is_number) => {
            template_value::Val::ArrayVal(TemplateArrayValue {
                data: Some(
                    crate::proto::schema::template_array_value::Data::DoubleData(DoubleArray {
                        data: values.into_iter().map(|v| v.as_f64().unwrap()).collect(),
                    }),
                ),
            })
        }
        Value::Array(values) if values.iter().all(Value::is_string) => {
            template_value::Val::ArrayVal(TemplateArrayValue {
                data: Some(
                    crate::proto::schema::template_array_value::Data::StringData(StringArray {
                        data: values
                            .into_iter()
                            .map(|v| v.as_str().unwrap().to_owned())
                            .collect(),
                    }),
                ),
            })
        }
        other => {
            return Err(Error::validation(
                "filter_template".into(),
                format!("unsupported JSON template value: {other}"),
            ))
        }
    };
    Ok(TemplateValue { val: Some(value) })
}

///////////////////////////////////////////////////////////////////////////////
// Test Cases
///////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod helper_method_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shared_dml_helpers_are_exercised() {
        assert_eq!(
            validate_columns(&[FieldData::Int64 {
                name: "id".into(),
                values: vec![1, 2],
            }])
            .unwrap(),
            2
        );
        assert!(json_template(json!([1, 2])).is_ok());
    }

    #[test]
    fn validate_columns_rejects_zero_rows() {
        assert!(matches!(
            validate_columns(&[FieldData::Int64 {
                name: "id".into(),
                values: Vec::new(),
            }]),
            Err(Error::Validation(error))
                if error.parameter() == "columns"
                    && error.reason() == "columns must contain at least one row"
        ));
    }

    #[test]
    fn json_template_rejects_unsigned_integers_above_i64_max() {
        use crate::proto::schema::template_value;

        let boundary = json_template(json!(i64::MAX as u64)).unwrap();
        assert!(matches!(
            boundary.val,
            Some(template_value::Val::Int64Val(i64::MAX))
        ));

        let out_of_range = i64::MAX as u64 + 1;
        assert!(matches!(
            json_template(json!(out_of_range)),
            Err(Error::Validation(error)) if error.parameter() == "filter_template"
        ));
        assert!(matches!(
            json_template(json!([1, out_of_range, 2.5])),
            Err(Error::Validation(error)) if error.parameter() == "filter_template"
        ));
    }
}

///////////////////////////////////////////////////////////////////////////////
// Test Cases
///////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod insert_request_tests {
    use super::{EntityRow, InsertRequest};
    use crate::v2::error::Error;
    use crate::v2::types::FieldData;
    use serde_json::json;

    #[test]
    fn build_rejects_columns_and_rows_together() {
        let result = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .columns(vec![FieldData::Int64 {
                name: "id".into(),
                values: vec![1],
            }])
            .build();
        assert!(result.is_err());
    }

    #[test]
    fn build_accepts_exactly_one_input_representation() {
        let request = InsertRequest::builder()
            .collection_name("books")
            .columns(vec![FieldData::Int64 {
                name: "id".into(),
                values: vec![1],
            }])
            .build()
            .unwrap();
        assert_eq!(request.columns.len(), 1);
        assert!(request.rows.is_empty());

        let request = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .build()
            .unwrap();
        assert!(request.columns.is_empty());
        assert_eq!(request.rows.len(), 1);

        let request = InsertRequest::builder()
            .collection_name("books")
            .columns(Vec::new())
            .rows(vec![EntityRow::new()])
            .build()
            .unwrap();
        assert!(request.columns.is_empty());
        assert_eq!(request.rows.len(), 1);
    }

    #[test]
    fn build_accepts_missing_or_empty_input() {
        assert!(InsertRequest::builder()
            .collection_name("books")
            .build()
            .is_ok());
        assert!(InsertRequest::builder()
            .collection_name("books")
            .columns(Vec::new())
            .build()
            .is_ok());
        assert!(InsertRequest::builder()
            .collection_name("books")
            .rows(Vec::<EntityRow>::new())
            .build()
            .is_ok());
    }

    #[test]
    fn row_appends_values_and_build_validates_json_objects() {
        let request = InsertRequest::builder()
            .collection_name("books")
            .row(json!({"id": 1, "title": "Rust"}))
            .row(json!({"id": 2, "title": "Milvus"}))
            .build()
            .unwrap();

        assert_eq!(request.rows().len(), 2);
        assert_eq!(request.rows()[0]["id"], json!(1));
        assert_eq!(request.rows()[1]["title"], json!("Milvus"));

        for value in [json!(null), json!(1), json!([1, 2])] {
            assert!(matches!(
                InsertRequest::builder()
                    .collection_name("books")
                    .row(value)
                    .build(),
                Err(Error::Validation(error))
                    if error.parameter() == "rows[0]"
                        && error.reason() == "must be a JSON object"
            ));
        }
    }

    #[test]
    fn rows_accepts_entity_rows_and_json_values_and_validates_in_build() {
        let entity_row = EntityRow::from_iter([("id".into(), json!(0))]);
        let request = InsertRequest::builder()
            .collection_name("books")
            .rows([entity_row])
            .build()
            .unwrap();
        assert_eq!(request.rows()[0]["id"], json!(0));

        let request = InsertRequest::builder()
            .collection_name("books")
            .rows([
                json!({"id": 1, "title": "Rust"}),
                json!({"id": 2, "title": "Milvus"}),
            ])
            .build()
            .unwrap();

        assert_eq!(request.rows().len(), 2);
        assert_eq!(request.rows()[0]["title"], json!("Rust"));
        assert_eq!(request.rows()[1]["id"], json!(2));

        assert!(matches!(
            InsertRequest::builder()
                .collection_name("books")
                .rows([json!({"id": 1}), json!(2)])
                .build(),
            Err(Error::Validation(error))
                if error.parameter() == "rows[1]"
                    && error.reason() == "must be a JSON object"
        ));
    }

    #[test]
    fn into_builder_preserves_validated_rows() {
        let request = InsertRequest::builder()
            .collection_name("books")
            .row(json!({"id": 1, "title": "Rust"}))
            .build()
            .unwrap()
            .into_builder()
            .partition_name("featured")
            .build()
            .unwrap();

        assert_eq!(request.partition_name(), "featured");
        assert_eq!(request.rows()[0]["id"], json!(1));
        assert_eq!(request.rows()[0]["title"], json!("Rust"));
    }
}

///////////////////////////////////////////////////////////////////////////////
// Test Cases
///////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod delete_request_tests {
    use super::DeleteRequest;
    use crate::proto::schema::{template_array_value, template_value};
    use crate::v2::types::Ids;

    #[test]
    fn build_requires_exactly_one_deletion_condition() {
        assert!(DeleteRequest::builder()
            .collection_name("books")
            .build()
            .is_err());
        assert!(DeleteRequest::builder()
            .collection_name("books")
            .filter("id > 0")
            .ids(Ids::Int64(vec![1]))
            .build()
            .is_err());
        assert!(DeleteRequest::builder()
            .collection_name("books")
            .ids(Ids::Int64(Vec::new()))
            .build()
            .is_err());
        assert!(DeleteRequest::builder()
            .collection_name("books")
            .filter("id > 0")
            .build()
            .is_ok());
    }

    #[test]
    fn ids_encode_as_primary_key_filter_template() {
        let int_request = DeleteRequest::builder()
            .collection_name("books")
            .ids(Ids::Int64(vec![1, 2]))
            .build()
            .unwrap()
            .into_proto("default", Some("id"))
            .unwrap();
        assert_eq!(int_request.expr, "id in {ids}");
        let Some(template_value::Val::ArrayVal(values)) =
            &int_request.expr_template_values["ids"].val
        else {
            panic!("expected ID array template");
        };
        assert!(matches!(
            &values.data,
            Some(template_array_value::Data::LongData(values)) if values.data == vec![1, 2]
        ));

        let string_request = DeleteRequest::builder()
            .collection_name("books")
            .ids(Ids::VarChar(vec!["a".into(), "b".into()]))
            .build()
            .unwrap()
            .into_proto("default", Some("key"))
            .unwrap();
        assert_eq!(string_request.expr, "key in {ids}");
        let Some(template_value::Val::ArrayVal(values)) =
            &string_request.expr_template_values["ids"].val
        else {
            panic!("expected ID array template");
        };
        assert!(matches!(
            &values.data,
            Some(template_array_value::Data::StringData(values))
                if values.data == vec!["a".to_owned(), "b".to_owned()]
        ));
    }
}

///////////////////////////////////////////////////////////////////////////////
// Test Cases
///////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod builder_value_tests {
    use super::*;

    #[test]
    fn insert_request_default_values() {
        let value = InsertRequest::empty();

        assert!(value.database_name().is_none());
        assert!(value.collection_name().is_empty());
        assert!(value.partition_name().is_empty());
        assert!(value.columns().is_empty());
        assert!(value.rows().is_empty());
        assert!(InsertRequest::builder().build().is_err());
    }

    #[test]
    fn insert_request_populated_values() {
        let columns = vec![FieldData::Int64 {
            name: "id".to_owned(),
            values: vec![1, 2],
        }];
        let value = InsertRequest::builder()
            .database_name("database")
            .collection_name("collection")
            .partition_name("partition")
            .columns(columns.clone())
            .build()
            .expect("valid column input");

        assert_eq!(
            value.database_name().as_deref().to_owned(),
            Some("database")
        );
        assert_eq!(value.collection_name().to_owned(), "collection");
        assert_eq!(value.partition_name().to_owned(), "partition");
        assert_eq!(value.columns().to_owned(), columns);
        assert!(value.rows().is_empty());
    }

    #[test]
    fn delete_request_default_values() {
        let value = DeleteRequest::empty();

        assert!(value.database_name().is_none());
        assert!(value.collection_name().is_empty());
        assert!(value.partition_name().is_empty());
        assert!(value.filter().is_empty());
        assert!(value.filter_templates().is_empty());
        assert!(value.ids().is_empty());
        assert_eq!(value.consistency_level(), ConsistencyLevel::Strong);
        assert!(DeleteRequest::builder().build().is_err());
    }

    #[test]
    fn delete_request_populated_values() {
        let filter_templates =
            HashMap::from([("minimum".to_owned(), FilterTemplateValue::Int64(10))]);
        let value = DeleteRequest::builder()
            .database_name("database")
            .collection_name("collection")
            .partition_name("partition")
            .filter("id > {minimum}")
            .filter_templates(filter_templates.clone())
            .build()
            .expect("valid filter input");

        assert_eq!(
            value.database_name().as_deref().to_owned(),
            Some("database")
        );
        assert_eq!(value.collection_name().to_owned(), "collection");
        assert_eq!(value.partition_name().to_owned(), "partition");
        assert_eq!(value.filter().to_owned(), "id > {minimum}");
        assert_eq!(value.filter_templates().to_owned(), filter_templates);
        assert!(value.ids().is_empty());
    }

    #[test]
    fn delete_request_supports_consistency_level() {
        let value = DeleteRequest::builder()
            .collection_name("collection")
            .filter("id > 0")
            .consistency_level(ConsistencyLevel::Bounded)
            .build()
            .expect("valid filter input");
        assert_eq!(value.consistency_level(), ConsistencyLevel::Bounded);
    }

    #[test]
    fn upsert_request_default_values() {
        let value = UpsertRequest::empty();
        let expected_insert = InsertRequest::empty();
        let expected_partial_update: bool = false;
        let expected_field_ops: Vec<FieldPartialUpdateOp> = Vec::new();

        assert_eq!(value.insert().to_owned(), expected_insert);
        assert_eq!(
            value.is_partial_update().to_owned(),
            expected_partial_update
        );
        assert_eq!(value.field_ops(), expected_field_ops);
    }

    #[test]
    fn upsert_request_populated_values() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .build()
            .expect("valid insert request");
        let partial_update = true;
        let field_ops = vec![FieldPartialUpdateOp::new()
            .field_name("tags")
            .op_type(FieldPartialUpdateOpType::ArrayAppend)];
        let value = UpsertRequest::builder()
            .insert(insert.clone())
            .partial_update(partial_update.clone())
            .field_ops(field_ops.clone())
            .build()
            .expect("valid request");

        assert_eq!(value.insert().to_owned(), insert);
        assert_eq!(value.is_partial_update().to_owned(), partial_update);
        assert_eq!(value.field_ops(), field_ops);
    }

    #[test]
    fn insert_request_carries_rls_principal_and_skip_rls() {
        let value = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .rls_principal("alice")
            .build()
            .expect("valid insert request");
        assert_eq!(value.rls_principal().as_deref(), Some("alice"));
        assert!(!value.should_skip_rls());
        let proto = value
            .to_proto_with_fields(Vec::new(), 1, 0, "default")
            .expect("encode insert");
        assert_eq!(proto.rls_principal, "alice");
        assert!(!proto.skip_rls);

        let value = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .skip_rls(true)
            .build()
            .expect("valid insert request");
        assert!(value.should_skip_rls());
        let proto = value
            .to_proto_with_fields(Vec::new(), 1, 0, "default")
            .expect("encode insert");
        assert!(proto.skip_rls);
        assert!(proto.rls_principal.is_empty());
    }

    #[test]
    fn upsert_request_proxies_rls_principal_and_skip_rls() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .build()
            .expect("valid insert request");
        let value = UpsertRequest::builder()
            .insert(insert)
            .rls_principal("alice")
            .build()
            .expect("valid upsert request");
        assert_eq!(value.rls_principal().as_deref(), Some("alice"));
        assert!(!value.should_skip_rls());

        let value = UpsertRequest::builder()
            .insert(
                InsertRequest::builder()
                    .collection_name("books")
                    .rows(vec![EntityRow::new()])
                    .build()
                    .expect("valid insert request"),
            )
            .skip_rls(true)
            .build()
            .expect("valid upsert request");
        assert!(value.should_skip_rls());
        assert!(value.rls_principal().is_none());
    }

    #[test]
    fn upsert_request_carries_write_condition() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .build()
            .expect("valid insert request");
        let condition = WriteCondition::new()
            .field("version")
            .op(WriteConditionOp::Gte);
        let value = UpsertRequest::builder()
            .insert(insert)
            .write_condition(condition.clone())
            .build()
            .expect("valid upsert request");
        assert_eq!(value.write_condition(), &Some(condition));
        assert!(value.is_partial_update());
    }

    #[test]
    fn upsert_write_condition_requires_a_field() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .build()
            .expect("valid insert request");
        assert!(UpsertRequest::builder()
            .insert(insert)
            .write_condition(WriteCondition::new())
            .build()
            .is_err());
    }

    #[test]
    fn upsert_write_condition_rejects_non_replace_field_ops_on_version_field() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .build()
            .expect("valid insert request");
        let op = FieldPartialUpdateOp::new()
            .field_name("version")
            .op_type(FieldPartialUpdateOpType::ArrayAppend);
        assert!(UpsertRequest::builder()
            .insert(insert)
            .write_condition(WriteCondition::new().field("version"))
            .field_ops(vec![op])
            .build()
            .is_err());
    }

    #[test]
    fn upsert_gte_write_condition_rejects_non_replace_field_ops_on_any_field() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .build()
            .expect("valid insert request");
        let op = FieldPartialUpdateOp::new()
            .field_name("tags")
            .op_type(FieldPartialUpdateOpType::ArrayAppend);
        assert!(UpsertRequest::builder()
            .insert(insert)
            .write_condition(
                WriteCondition::new()
                    .field("version")
                    .op(WriteConditionOp::Gte),
            )
            .field_ops(vec![op])
            .build()
            .is_err());
    }

    #[test]
    fn upsert_gt_write_condition_allows_replace_field_ops() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .build()
            .expect("valid insert request");
        let op = FieldPartialUpdateOp::new().field_name("tags");
        let value = UpsertRequest::builder()
            .insert(insert)
            .write_condition(WriteCondition::new().field("version"))
            .field_ops(vec![op])
            .build()
            .expect("REPLACE ops are compatible with a GT write condition");
        assert!(value.is_partial_update());
    }

    #[test]
    fn delete_request_carries_rls_principal_and_skip_rls() {
        let value = DeleteRequest::builder()
            .collection_name("books")
            .filter("id > 0")
            .rls_principal("alice")
            .build()
            .expect("valid delete request");
        assert_eq!(value.rls_principal().as_deref(), Some("alice"));
        let proto = value.into_proto("default", None).expect("encode delete");
        assert_eq!(proto.rls_principal, "alice");
        assert!(!proto.skip_rls);

        let value = DeleteRequest::builder()
            .collection_name("books")
            .filter("id > 0")
            .skip_rls(true)
            .build()
            .expect("valid delete request");
        assert!(value.should_skip_rls());
        let proto = value.into_proto("default", None).expect("encode delete");
        assert!(proto.skip_rls);
        assert!(proto.rls_principal.is_empty());
    }

    #[test]
    fn non_replace_field_operation_implicitly_enables_partial_update() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::from_iter([
                ("id".to_owned(), serde_json::json!(1)),
                ("tags".to_owned(), serde_json::json!(["new"])),
            ])])
            .build()
            .expect("valid insert request");
        let value = UpsertRequest::builder()
            .insert(insert)
            .add_field_op(
                FieldPartialUpdateOp::new()
                    .field_name("tags")
                    .op_type(FieldPartialUpdateOpType::ArrayAppend),
            )
            .build()
            .expect("valid upsert request");

        assert!(value.is_partial_update());
    }

    #[test]
    fn field_operation_requires_a_field_name() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::new()])
            .build()
            .expect("valid insert request");

        assert!(UpsertRequest::builder()
            .insert(insert)
            .add_field_op(FieldPartialUpdateOp::new())
            .build()
            .is_err());
    }

    #[test]
    fn path_replace_requires_a_path() {
        let insert = InsertRequest::builder()
            .collection_name("books")
            .rows(vec![EntityRow::from_iter([
                ("id".to_owned(), serde_json::json!(1)),
                ("clips".to_owned(), serde_json::json!([{"score": 7}])),
            ])])
            .build()
            .expect("valid insert request");

        // A PATH_REPLACE op without a path is rejected by the builder.
        assert!(UpsertRequest::builder()
            .insert(insert.clone())
            .add_field_op(
                FieldPartialUpdateOp::new()
                    .field_name("clips")
                    .op_type(FieldPartialUpdateOpType::PathReplace),
            )
            .build()
            .is_err());

        // With a path the request builds and enables partial-update semantics.
        let value = UpsertRequest::builder()
            .insert(insert)
            .add_field_op(
                FieldPartialUpdateOp::new()
                    .field_name("clips")
                    .op_type(FieldPartialUpdateOpType::PathReplace)
                    .path("[0][score]"),
            )
            .build()
            .expect("valid upsert request");
        assert!(value.is_partial_update());
    }
}

#[cfg(test)]
mod delete_bytes_template_tests {
    use super::*;

    #[test]
    fn delete_request_sends_bytes_template_as_bytes_val() {
        let blob = vec![0x4d, 0x52, 0x42, 0x31, 1, 0];
        let request = DeleteRequest::builder()
            .collection_name("books")
            .filter("membership_match(id, {blob}, type=roaring)")
            .add_filter_template("blob", FilterTemplateValue::Bytes(blob.clone()))
            .build()
            .unwrap();
        let proto = request.into_proto("default", Some("id")).unwrap();
        let value = proto.expr_template_values.get("blob").unwrap();
        assert!(matches!(
            &value.val,
            Some(crate::proto::schema::template_value::Val::BytesVal(bytes)) if bytes == &blob
        ));
    }

    #[test]
    fn delete_request_rejects_bytes_template_without_filter() {
        // A delete requires a filter or ids, so a template without a filter is rejected at build
        // time.
        let error = DeleteRequest::builder()
            .collection_name("books")
            .add_filter_template("blob", FilterTemplateValue::Bytes(vec![1, 2, 3]))
            .build()
            .unwrap_err();
        assert!(matches!(error, Error::Validation(e) if e.parameter() == "condition"));
    }

    #[test]
    fn delete_request_encodes_scalar_and_array_templates() {
        let request = DeleteRequest::builder()
            .collection_name("books")
            .filter("id in {ids} and status == {status}")
            .filter_templates(HashMap::from([
                ("ids".into(), FilterTemplateValue::Int64Array(vec![1, 2, 3])),
                (
                    "status".into(),
                    FilterTemplateValue::String("active".into()),
                ),
            ]))
            .build()
            .unwrap();
        let proto = request.into_proto("default", Some("id")).unwrap();
        assert!(matches!(
            &proto.expr_template_values["ids"].val,
            Some(crate::proto::schema::template_value::Val::ArrayVal(_))
        ));
        assert!(matches!(
            &proto.expr_template_values["status"].val,
            Some(crate::proto::schema::template_value::Val::StringVal(_))
        ));
    }
}
