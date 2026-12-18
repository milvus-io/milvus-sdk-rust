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
#[path = "ut/otel.rs"]
mod otel;
