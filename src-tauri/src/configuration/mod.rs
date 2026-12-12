//! Configuration composition, runtime apply, direct route editing, and validation.

pub(crate) mod apply;
pub(crate) mod capture_apply;
pub mod compose;
pub(crate) mod dns;
pub(crate) mod endpoint_dns;
pub(crate) mod endpoint_policy;
pub(crate) mod endpoint_state;
pub(crate) mod endpoints;
pub(crate) mod hosts;
pub(crate) mod material;
pub(crate) mod mobile_location;
pub(crate) mod native_validation;
mod report;
pub mod route_editor;
pub(crate) mod route_integrity;
pub(crate) mod runtime_apply;
pub mod targets;
pub(crate) mod user_endpoints;

pub use report::{CompositionReport, LayerReport};
