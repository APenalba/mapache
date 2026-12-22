//! The map beyond the offline pack: blocks of it, fetched before the rider gets there and kept on
//! the phone.

use super::{BlockId, Cell, CellId, Pack, turn::Turn};
use crate::{
    alert::Alert,
    geo::World,
    http::{Failure, Request, Response},
};
use std::collections::HashMap;

const ADDRESS: &str = "https://github.com/APenalba/trazada/releases/download/map/";

/// Blocks closer than this are open, and those further than that are closed.
const OPEN_WITHIN_M: f64 = 15_000.0;
const CLOSED_BEYOND_M: f64 = 40_000.0;
const PATIENCE_MS: u64 = 120_000;
/// For a block that is not there or was just fetched.
const DAY_MS: u64 = 86_400_000;
/// A new map is made every month.
const OLD_AFTER_DAYS: i64 = 45;

/// Where the phone keeps the files.
pub trait Shelf: Send {
    fn has(&self, name: &str) -> bool;
    fn read(&self, name: &str) -> Option<Vec<u8>>;
    fn write(&self, name: &str, bytes: &[u8]);
}

#[derive(Default)]
pub struct Blocks {
    shelf: Option<Box<dyn Shelf>>,
    /// Those near the rider, `None` if the shelf has none or a broken one.
    near: HashMap<BlockId, Option<Pack>>,
    /// Those the route goes through later on, in order.
    ahead: Vec<BlockId>,
    turns: HashMap<BlockId, Turn>,
    /// Days since 1970.
    today: i64,
}

impl Blocks {
    pub fn new(shelf: Box<dyn Shelf>) -> Self {
        Self {
            shelf: Some(shelf),
            ..Self::default()
        }
    }

    /// Opens what is near the rider and closes the rest. Returns the blocks that were opened.
    pub fn rider_at(&mut self, position: World, unix_s: i64) -> Vec<BlockId> {
        self.today = unix_s.div_euclid(86_400);
        self.near
            .retain(|id, _| id.distance_to(position) < CLOSED_BEYOND_M);
        let Some(shelf) = &self.shelf else {
            return vec![];
        };
        let corners = [-OPEN_WITHIN_M, OPEN_WITHIN_M].map(|m| BlockId::at(position.moved_by(m, m)));
        let mut opened = vec![];
        for y in corners[0].y..=corners[1].y {
            for x in corners[0].x..=corners[1].x {
                let id = BlockId { x, y };
                self.near.entry(id).or_insert_with(|| {
                    let pack = shelf.read(&id.file_name()).and_then(Pack::open);
                    opened.extend(pack.as_ref().map(|_| id));
                    pack
                });
            }
        }
        opened
    }

    /// The points of the road ahead.
    pub fn route_along(&mut self, points: impl Iterator<Item = World>) {
        self.ahead.clear();
        for id in points.map(BlockId::at) {
            if !self.ahead.contains(&id) {
                self.ahead.push(id);
            }
        }
    }

    /// `None` where no block has anything: across a border there may be more on the tiles.
    pub fn cell(&self, id: CellId) -> Option<Cell> {
        let pack = self.near.get(&BlockId::at(id.origin()))?.as_ref()?;
        pack.cell(id)
            .filter(|cell| !(cell.roads.is_empty() && cell.areas.is_empty()))
    }

    /// Those between two blocks are in both.
    pub fn cameras(&self) -> impl Iterator<Item = &Alert> {
        self.near.values().flatten().flat_map(Pack::cameras)
    }

    /// The next block to fetch, one at a time. `is_needed` tells whether something else has it.
    pub fn poll(
        &mut self,
        now_ms: u64,
        is_needed: impl Fn(BlockId) -> bool,
    ) -> Option<(BlockId, Request)> {
        let shelf = self.shelf.as_ref()?;
        if self.turns.values().any(|turn| turn.in_flight(now_ms)) {
            return None;
        }
        let is_missing = |pack: &Option<Pack>| {
            let built = pack.as_ref().map(|pack| days(pack.build_date()));
            built.is_none_or(|built| built + OLD_AFTER_DAYS < self.today)
        };
        let near = self.near.iter().filter(|(_, pack)| is_missing(pack));
        let ahead = self.ahead.iter();
        let ahead = ahead.filter(|id| !self.near.contains_key(id));
        let id = near.map(|(id, _)| id).chain(ahead).copied().find(|id| {
            let turn = self.turns.get(id).copied().unwrap_or_default();
            turn.is_due(now_ms)
                && is_needed(*id)
                && (self.near.contains_key(id) || !shelf.has(&id.file_name()))
        })?;
        self.turns.insert(id, Turn::ask(now_ms, PATIENCE_MS));
        let request = Request {
            url: format!("{ADDRESS}{}", id.file_name()),
            ..Request::default()
        };
        Some((id, request))
    }

    /// Returns whether the block was opened.
    pub fn answered(&mut self, now_ms: u64, id: BlockId, response: &Response) -> bool {
        let pack = response.success().and_then(|body| {
            let pack = Pack::open(body.to_vec()).ok_or(Failure::Unexpected("block"))?;
            if let Some(shelf) = &self.shelf {
                shelf.write(&id.file_name(), body);
            }
            Ok(pack)
        });
        let turn = match &pack {
            Err(failure) if response.status != 404 => Turn::after(&Err(failure.clone()), now_ms),
            _ => Turn::not_before(now_ms + DAY_MS),
        };
        self.turns.insert(id, turn);
        let (Ok(pack), Some(near)) = (pack, self.near.get_mut(&id)) else {
            return false;
        };
        *near = Some(pack);
        true
    }
}

/// Days since 1970 of a date like 20261224.
fn days(date: u32) -> i64 {
    let (year, month, day) = (date / 10_000, date / 100 % 100, date % 100);
    // The year begins in March, so that the leap day is its last.
    let (year, month) = match month {
        0..=2 => (i64::from(year) - 1, i64::from(month) + 9),
        _ => (i64::from(year), i64::from(month) - 3),
    };
    let leap_days = year / 4 - year / 100 + year / 400;
    year * 365 + leap_days + (month * 153 + 2) / 5 + i64::from(day) - 719_469
}
