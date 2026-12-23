//! The conversation with the dash.
//!
//! Built from the protocol notes of maxdash (<https://github.com/lntvan166/maxdash>), measured on a
//! Yamaha NMAX, and from what was seen on the MT-07's own dash, part 006-B4160.

mod frame;
mod guidance;
mod pace;
mod session;

pub use frame::{Decoder, Frame, encode};
pub use guidance::{Guidance, ListedTurn, turn_icon};
pub use pace::{Pace, Quality};
pub use session::{Event, ListKind, Session};

/// The longest start of `text` that fits in `max` bytes without splitting a character.
fn cut(text: &str, max: usize) -> &str {
    &text[..text.floor_char_boundary(max)]
}
