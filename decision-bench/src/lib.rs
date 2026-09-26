//! decision-bench harness: shared schema, judge, report writer.
//!
//! Closed-form only. Every backend produces an NDJSON of scored rows and
//! a sidecar JSON with three columns (quality / speed / baseline).
//! No model calls in the scoring path.
pub mod schema;
pub mod judge;
pub mod report;
pub mod captures;
pub mod reservoir;
pub mod features;
