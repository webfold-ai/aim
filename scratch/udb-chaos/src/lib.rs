//! Fault-injection and crash-recovery harness for UniversalDB drivers.
//!
//! Two independent halves, both driven from binaries so a crash can be a real
//! `SIGKILL` of a real process:
//!
//! * [`toxic_proxy`] — a small TCP toxic proxy (latency / bandwidth /
//!   reset_peer / timeout) used by the Postgres run in Part A.
//! * [`workload`] — the correctness workload and its invariant checks, shared by
//!   every driver under test.
//!
//! [`results`] emits the sangdb-bench JSON schema the fork's numbers are
//! recorded in.

pub mod results;
pub mod toxic_proxy;
pub mod workload;