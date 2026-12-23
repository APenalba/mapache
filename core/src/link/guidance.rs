//! Turn directions in the dash's own words, for its view without a map.

use crate::route::Turn;

/// The most turns the dash takes at once, and the longest texts.
const LIST_LENGTH: usize = 50;
const MAX_ROAD: usize = 64;
const MAX_INSTRUCTION: usize = 112;

/// What the dash shows of the next turn.
#[derive(Clone, Debug, PartialEq)]
pub struct Guidance {
    pub icon: u8,
    pub distance_m: f64,
    pub road: String,
    pub remaining_m: f64,
    pub remaining_min: i32,
    /// Hour and minute of the arrival.
    pub arrival: Option<(u8, u8)>,
    /// Which of the listed turns it is.
    pub index: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListedTurn {
    pub icon: u8,
    pub text: String,
    /// From the turn before.
    pub leg_m: f64,
}

impl Guidance {
    pub(super) fn encode(&self) -> Vec<u8> {
        let road = super::cut(&self.road, MAX_ROAD);
        let (near, near_unit) = rounded(self.distance_m);
        let (far, far_unit) = rounded(self.remaining_m);
        const LANES: u8 = 0;
        [
            &[self.icon][..],
            &near.to_le_bytes(),
            &[near_unit.len() as u8, road.len() as u8],
            &far.to_le_bytes(),
            &[far_unit.len() as u8],
            &self.remaining_min.to_le_bytes(),
            &[LANES],
            near_unit.as_bytes(),
            road.as_bytes(),
            far_unit.as_bytes(),
        ]
        .concat()
    }
}

/// The payloads of the list's header and of its turns from `from` on.
pub(super) fn encode_list(turns: &[ListedTurn], from: usize) -> (Vec<u8>, Vec<Vec<u8>>) {
    let left = &turns[from.min(turns.len())..];
    let count = left.len().min(LIST_LENGTH);
    let has_more = left.len() > count;
    let header = [&(count as u16).to_le_bytes()[..], &[has_more.into()]].concat();
    let item = |(index, turn): (usize, &ListedTurn)| {
        let text = super::cut(&turn.text, MAX_INSTRUCTION);
        let (leg, unit) = rounded(turn.leg_m);
        [
            &(index as u16).to_le_bytes()[..],
            &[turn.icon, text.len() as u8, unit.len() as u8],
            &leg.to_le_bytes(),
            unit.as_bytes(),
            text.as_bytes(),
        ]
        .concat()
    };
    let items = turns.iter().enumerate().skip(from).take(count).map(item);
    (header, items.collect())
}

/// Whether the turns sent from `from` on still reach far enough beyond `index`.
pub(super) fn list_covers(from: usize, index: usize) -> bool {
    (from..from + LIST_LENGTH - 10).contains(&index)
}

/// Coarser with the distance, so that the message changes only as often as somebody can read it.
fn rounded(metres: f64) -> (f32, &'static str) {
    let to = |step: f64| ((metres / step).round() * step) as f32;
    match metres {
        ..15.5 => (to(1.0), "m"),
        ..155.0 => (to(10.0), "m"),
        ..950.0 => (to(50.0), "m"),
        ..9500.0 => ((metres / 100.0).round() as f32 / 10.0, "km"),
        _ => ((metres / 1000.0).round() as f32, "km"),
    }
}

/// The dash's own numbers for its turn pictures.
pub fn turn_icon(turn: Turn) -> u8 {
    match turn {
        Turn::Arrive => 0,
        Turn::KeepLeft | Turn::SlightLeft => 6,
        Turn::KeepRight | Turn::SlightRight => 7,
        Turn::Depart | Turn::Straight | Turn::Merge => 8,
        Turn::ExitLeft => 10,
        Turn::ExitRight => 11,
        Turn::Ferry => 13,
        Turn::Roundabout { degrees: None, .. } => 14,
        // Counted in eighths of the way round, anticlockwise.
        Turn::Roundabout {
            degrees: Some(degrees),
            ..
        } => {
            14 + ((180.0 - f32::from(degrees)) / 45.0)
                .round()
                .clamp(1.0, 8.0) as u8
        }
        Turn::SharpLeft => 32,
        Turn::SharpRight => 33,
        Turn::Left => 34,
        Turn::Right => 35,
        Turn::UTurnLeft => 36,
        Turn::UTurnRight => 37,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_next_turn_as_the_dash_reads_it() {
        let guidance = Guidance {
            icon: turn_icon(Turn::Left),
            distance_m: 204.0,
            road: "Calle Mayor".into(),
            remaining_m: 12_100.0,
            remaining_min: 14,
            arrival: None,
            index: 0,
        };
        let expected = b"\x22\0\0\x48\x43\x01\x0B\0\0\x40\x41\x02\x0E\0\0\0\0mCalle Mayorkm";
        assert_eq!(guidance.encode(), expected);
    }

    #[test]
    fn lists_turns_with_their_number_in_the_route() {
        let turn = ListedTurn {
            icon: 18,
            text: "Avenida".into(),
            leg_m: 1210.0,
        };
        let (header, items) = encode_list(&vec![turn; 60], 5);
        assert_eq!(header, [50, 0, 1]);
        assert_eq!(items.len(), 50);
        assert_eq!(items[0], b"\x05\0\x12\x07\x02\x9A\x99\x99\x3FkmAvenida");
    }

    #[test]
    fn roundabouts_show_the_way_out() {
        let icon = |degrees| {
            turn_icon(Turn::Roundabout {
                exit: None,
                degrees,
            })
        };
        let icons = [Some(90), Some(0), Some(-90), Some(-180), None].map(icon);
        assert_eq!(icons, [16, 18, 20, 22, 14]);
    }
}
