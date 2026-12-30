//! Canonical JSON wire adapter.
//!
//! The external state is `serde_json::Value`. V2 only touches JSON at the API
//! boundary; internally it uses typed state.

pub mod compat;
pub mod template;
pub mod value;
