//! Trazada's core: it is fed bytes, positions and network answers, and says what to send, draw and speak.

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
