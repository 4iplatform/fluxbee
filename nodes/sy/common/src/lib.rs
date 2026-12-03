#![forbid(unsafe_code)]

//! The library of Fluxbee's SY services written as crates of their own, `nodes/sy/<name>`:
//! SY.cloud, SY.web and SY.blob (README.md).

pub mod blob_config;
pub mod cloud_config;
pub mod config;
pub mod frontdesk_contract;
pub mod node;
pub mod provision;
pub mod response_envelope;
pub mod router_message;
pub mod web_config;
