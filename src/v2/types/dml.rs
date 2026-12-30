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

//! Reusable value types for V2 data-manipulation operations.

use crate::proto::{milvus, schema};

///////////////////////////////////////////////////////////////////////////////
// FieldPartialUpdateOpType
///////////////////////////////////////////////////////////////////////////////
/// Operation applied to a field during a partial upsert.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum FieldPartialUpdateOpType {
    /// Overwrite the existing field value.
    #[default]
    Replace,
    /// Append the supplied elements to an existing array field.
    ArrayAppend,
    /// Remove every occurrence of the supplied elements from an existing array field.
    ArrayRemove,
    /// Replace the existing value selected by `path` (e.g. `[0]` on an Array field, or
    /// `[0][child]` on a struct field), matching pymilvus's `PATH_REPLACE` partial update.
    PathReplace,
}

impl FieldPartialUpdateOpType {
    pub(crate) fn into_proto(self) -> schema::field_partial_update_op::OpType {
        match self {
            Self::Replace => schema::field_partial_update_op::OpType::Replace,
            Self::ArrayAppend => schema::field_partial_update_op::OpType::ArrayAppend,
            Self::ArrayRemove => schema::field_partial_update_op::OpType::ArrayRemove,
            Self::PathReplace => schema::field_partial_update_op::OpType::PathReplace,
        }
    }
}

///////////////////////////////////////////////////////////////////////////////
// FieldPartialUpdateOp
///////////////////////////////////////////////////////////////////////////////
/// Describes how a field value is applied during an upsert.
///
/// `ArrayAppend` and `ArrayRemove` apply only to array fields and implicitly
/// enable partial-update semantics for the request. These array operations
/// require Milvus 2.6.17 or later. `PathReplace` replaces the value selected by
/// `path` (`[index]` or `[index][child]`) and requires `path` to be set.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FieldPartialUpdateOp {
    pub(crate) field_name: String,
    pub(crate) op_type: FieldPartialUpdateOpType,
    pub(crate) path: String,
}

impl FieldPartialUpdateOp {
    /// Creates a value initialized with its SDK defaults.
    pub fn new() -> Self {
        Self {
            field_name: String::new(),
            op_type: FieldPartialUpdateOpType::Replace,
            path: String::new(),
        }
    }

    /// Sets the field name and returns the updated value.
    pub fn field_name(mut self, value: impl Into<String>) -> Self {
        self.field_name = value.into();
        self
    }

    /// Sets the field name and returns this value for further mutation.
    pub fn set_field_name(&mut self, value: impl Into<String>) -> &mut Self {
        self.field_name = value.into();
        self
    }

    /// Returns the configured field name.
    pub fn get_field_name(&self) -> &str {
        &self.field_name
    }

    /// Sets the op type and returns the updated value.
    pub fn op_type(mut self, value: FieldPartialUpdateOpType) -> Self {
        self.op_type = value;
        self
    }

    /// Sets the op type and returns this value for further mutation.
    pub fn set_op_type(&mut self, value: FieldPartialUpdateOpType) -> &mut Self {
        self.op_type = value;
        self
    }

    /// Returns the configured op type.
    pub fn get_op_type(&self) -> FieldPartialUpdateOpType {
        self.op_type
    }

    /// Sets the replacement path (`[index]` or `[index][child]`) and returns the updated value.
    pub fn path(mut self, value: impl Into<String>) -> Self {
        self.path = value.into();
        self
    }

    /// Sets the replacement path and returns this value for further mutation.
    pub fn set_path(&mut self, value: impl Into<String>) -> &mut Self {
        self.path = value.into();
        self
    }

    /// Returns the configured replacement path.
    pub fn get_path(&self) -> &str {
        &self.path
    }

    pub(crate) fn into_proto(self) -> schema::FieldPartialUpdateOp {
        schema::FieldPartialUpdateOp {
            field_name: self.field_name,
            op: self.op_type.into_proto() as i32,
            path: self.path,
        }
    }
}

///////////////////////////////////////////////////////////////////////////////
// WriteConditionOp
///////////////////////////////////////////////////////////////////////////////
/// Version comparison operator for a conditional upsert [`WriteCondition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WriteConditionOp {
    /// The incoming version must be strictly greater than the stored version.
    Gt,
    /// The incoming version must be greater than or equal to the stored version.
    ///
    /// GTE permits only REPLACE operations on every field.
    Gte,
}

impl WriteConditionOp {
    pub(crate) fn into_proto(self) -> milvus::write_condition::Op {
        match self {
            Self::Gt => milvus::write_condition::Op::Gt,
            Self::Gte => milvus::write_condition::Op::Gte,
        }
    }
}

///////////////////////////////////////////////////////////////////////////////
// MissingRowPolicy
///////////////////////////////////////////////////////////////////////////////
/// Row policy applied when a conditional upsert finds no stored row for a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MissingRowPolicy {
    /// Insert the missing row using the existing insertion rules.
    InsertIfMissing,
    /// Skip the missing row so it is neither inserted nor reported.
    SkipIfMissing,
    /// Reject missing rows during preparation so the write fails.
    ErrorIfMissing,
}

impl MissingRowPolicy {
    pub(crate) fn into_proto(self) -> milvus::write_condition::MissingRowPolicy {
        match self {
            Self::InsertIfMissing => milvus::write_condition::MissingRowPolicy::InsertIfMissing,
            Self::SkipIfMissing => milvus::write_condition::MissingRowPolicy::SkipIfMissing,
            Self::ErrorIfMissing => milvus::write_condition::MissingRowPolicy::ErrorIfMissing,
        }
    }
}

///////////////////////////////////////////////////////////////////////////////
// WriteCondition
///////////////////////////////////////////////////////////////////////////////
/// Optional row-level version comparison carried by an upsert.
///
/// When set, the upsert becomes a conditional write that compares the supplied
/// version column against the stored row. The version column must be an ordinary
/// Int8/Int16/Int32/Int64 scalar column supplied in the request; it must not be
/// a primary key, partition key, clustering key, dynamic field, or struct
/// subfield. A conditional upsert implies partial-update semantics, and only
/// rows that pass the comparison appear in the returned IDs and succeeded
/// indices.
///
/// Requires a Milvus server that supports conditional writes (a current Milvus
/// dev-line server); on older servers the request is rejected with a server-side
/// error.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct WriteCondition {
    pub(crate) field: String,
    pub(crate) op: WriteConditionOp,
    pub(crate) on_missing: MissingRowPolicy,
}

impl WriteCondition {
    /// Creates a value initialized with its SDK defaults.
    ///
    /// Defaults to the `Gt` comparison operator and the `InsertIfMissing` missing-row policy;
    /// set [`Self::op`] explicitly (for example `Gte`) when the intended comparison is not
    /// strict greater-than.
    pub fn new() -> Self {
        Self {
            field: String::new(),
            op: WriteConditionOp::Gt,
            on_missing: MissingRowPolicy::InsertIfMissing,
        }
    }

    /// Sets the version field and returns the updated value.
    pub fn field(mut self, value: impl Into<String>) -> Self {
        self.field = value.into();
        self
    }

    /// Sets the version field and returns this value for further mutation.
    pub fn set_field(&mut self, value: impl Into<String>) -> &mut Self {
        self.field = value.into();
        self
    }

    /// Returns the configured version field.
    pub fn get_field(&self) -> &str {
        &self.field
    }

    /// Sets the comparison operator and returns the updated value.
    pub fn op(mut self, value: WriteConditionOp) -> Self {
        self.op = value;
        self
    }

    /// Sets the comparison operator and returns this value for further mutation.
    pub fn set_op(&mut self, value: WriteConditionOp) -> &mut Self {
        self.op = value;
        self
    }

    /// Returns the configured comparison operator.
    pub fn get_op(&self) -> WriteConditionOp {
        self.op
    }

    /// Sets the missing-row policy and returns the updated value.
    pub fn on_missing(mut self, value: MissingRowPolicy) -> Self {
        self.on_missing = value;
        self
    }

    /// Sets the missing-row policy and returns this value for further mutation.
    pub fn set_on_missing(&mut self, value: MissingRowPolicy) -> &mut Self {
        self.on_missing = value;
        self
    }

    /// Returns the configured missing-row policy.
    pub fn get_on_missing(&self) -> MissingRowPolicy {
        self.on_missing
    }

    pub(crate) fn into_proto(self) -> milvus::WriteCondition {
        milvus::WriteCondition {
            field: self.field,
            op: self.op.into_proto() as i32,
            on_missing: self.on_missing.into_proto() as i32,
        }
    }
}

///////////////////////////////////////////////////////////////////////////////
// Test Cases
///////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::{
        FieldPartialUpdateOp, FieldPartialUpdateOpType, MissingRowPolicy, WriteCondition,
        WriteConditionOp,
    };
    use crate::proto::milvus;
    use crate::proto::schema;

    #[test]
    fn field_partial_update_op_defaults_and_setters() {
        let mut operation = FieldPartialUpdateOp::new();
        assert!(operation.get_field_name().is_empty());
        assert_eq!(operation.get_op_type(), FieldPartialUpdateOpType::Replace);

        operation
            .set_field_name("tags")
            .set_op_type(FieldPartialUpdateOpType::ArrayAppend);
        assert_eq!(operation.get_field_name(), "tags");
        assert_eq!(
            operation.get_op_type(),
            FieldPartialUpdateOpType::ArrayAppend
        );

        let proto = operation.into_proto();
        assert_eq!(proto.field_name, "tags");
        assert_eq!(
            proto.op,
            schema::field_partial_update_op::OpType::ArrayAppend as i32
        );
    }

    #[test]
    fn field_partial_update_op_supports_fluent_construction() {
        let operation = FieldPartialUpdateOp::new()
            .field_name("tags")
            .op_type(FieldPartialUpdateOpType::ArrayRemove);

        assert_eq!(operation.get_field_name(), "tags");
        assert_eq!(
            operation.get_op_type(),
            FieldPartialUpdateOpType::ArrayRemove
        );
    }

    #[test]
    fn path_replace_op_encodes_path_and_operation() {
        let mut operation = FieldPartialUpdateOp::new()
            .field_name("clips")
            .op_type(FieldPartialUpdateOpType::PathReplace)
            .path("[0][score]");
        assert_eq!(operation.get_path(), "[0][score]");
        operation.set_path("[1]");
        assert_eq!(operation.get_path(), "[1]");

        let proto = operation.into_proto();
        assert_eq!(proto.field_name, "clips");
        assert_eq!(
            proto.op,
            schema::field_partial_update_op::OpType::PathReplace as i32
        );
        assert_eq!(proto.path, "[1]");
    }

    #[test]
    fn write_condition_defaults_and_setters() {
        let mut condition = WriteCondition::new();
        assert!(condition.get_field().is_empty());
        assert_eq!(condition.get_op(), WriteConditionOp::Gt);
        assert_eq!(
            condition.get_on_missing(),
            MissingRowPolicy::InsertIfMissing
        );

        condition
            .set_field("version")
            .set_op(WriteConditionOp::Gte)
            .set_on_missing(MissingRowPolicy::SkipIfMissing);
        assert_eq!(condition.get_field(), "version");
        assert_eq!(condition.get_op(), WriteConditionOp::Gte);
        assert_eq!(condition.get_on_missing(), MissingRowPolicy::SkipIfMissing);
    }

    #[test]
    fn write_condition_supports_fluent_construction() {
        let condition = WriteCondition::new()
            .field("version")
            .op(WriteConditionOp::Gt)
            .on_missing(MissingRowPolicy::ErrorIfMissing);

        assert_eq!(condition.get_field(), "version");
        assert_eq!(condition.get_op(), WriteConditionOp::Gt);
        assert_eq!(condition.get_on_missing(), MissingRowPolicy::ErrorIfMissing);
    }

    #[test]
    fn write_condition_encodes_proto() {
        let proto = WriteCondition::new()
            .field("version")
            .op(WriteConditionOp::Gte)
            .on_missing(MissingRowPolicy::SkipIfMissing)
            .into_proto();
        assert_eq!(proto.field, "version");
        assert_eq!(proto.op, milvus::write_condition::Op::Gte as i32);
        assert_eq!(
            proto.on_missing,
            milvus::write_condition::MissingRowPolicy::SkipIfMissing as i32
        );

        let gt = WriteCondition::new()
            .field("version")
            .op(WriteConditionOp::Gt)
            .into_proto();
        assert_eq!(gt.op, milvus::write_condition::Op::Gt as i32);
        assert_eq!(
            gt.on_missing,
            milvus::write_condition::MissingRowPolicy::InsertIfMissing as i32
        );
    }
}
