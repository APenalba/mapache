//! Mapache's core: it is fed bytes, positions and network answers, and says what to send, draw and speak.

pub mod alert;
pub mod draw;
pub mod engine;
pub mod geo;
pub mod http;
pub mod jpeg;
pub mod lang;
pub mod link;
pub mod map;
pub mod nav;
pub mod route;
pub mod service;
pub mod trial;
pub mod waze;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
