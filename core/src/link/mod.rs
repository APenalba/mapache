//! The conversation with the dash.
//!
//! Built from the protocol notes of maxdash (<https://github.com/lntvan166/maxdash>), measured on a
//! Yamaha NMAX, and from what was seen on the MT-07's own dash, part 006-B4160.

mod frame;
mod pace;
mod session;

pub use frame::{Decoder, Frame, encode};
pub use pace::Pace;
pub use session::{Event, ListKind, Session};
