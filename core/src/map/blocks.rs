//! The map beyond the offline pack: blocks of it, fetched before the rider gets there and kept on
//! the phone.

use super::{
    BlockId, Cell, CellId, Pack,
    regions::{self, Region, RegionState},
    turn::Turn,
};
use crate::{
    alert::Alert,
    geo::World,
    http::{Failure, Request, Response},
};
use std::collections::HashMap;

const ADDRESS: &str = "https://github.com/APenalba/mapache/releases/download/map/";

/// Blocks closer than this are open, and those further than that are closed.
const OPEN_WITHIN_M: f64 = 15_000.0;
const CLOSED_BEYOND_M: f64 = 40_000.0;
const REGIONS: &str = "regions.json";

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
    fn remove(&self, name: &str);
}

#[derive(Default)]
pub struct Blocks {
    shelf: Option<Box<dyn Shelf>>,
    /// Those near the rider, `None` if the shelf has none or a broken one.
    near: HashMap<BlockId, Option<Pack>>,
    /// Those the route goes through later on, in order.
    ahead: Vec<BlockId>,
    /// The cameras of those, once somebody wanted to see the whole route.
    ahead_cameras: HashMap<BlockId, Vec<Alert>>,
    turns: HashMap<BlockId, Turn>,
    /// Those the rider asked for, and what there is to ask for.
    chosen: Vec<BlockId>,
    regions: Vec<Region>,
    /// When the list may be fetched, once somebody wants to see it.
    list: Option<Turn>,
    /// Days since 1970.
    today: i64,
    here: World,
    /// Without a connection every block fails: pause them all, longer each time.
    failures: u32,
    paused_until_ms: u64,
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
        self.here = position;
        let turns = &mut self.turns;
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
                    // Fetched before but there was no room to keep it.
                    if pack.is_none() && turns.get(&id).is_some_and(|turn| !turn.in_flight(0)) {
                        turns.remove(&id);
                    }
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

    pub fn has_ground(&self, cell: CellId) -> bool {
        self.cell(cell).is_some()
    }

    /// Whether the block of a place is being fetched.
    pub fn is_coming(&self, position: World, now_ms: u64) -> bool {
        let turn = self.turns.get(&BlockId::at(position));
        turn.is_some_and(|turn| turn.in_flight(now_ms))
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

    /// Those of the blocks the route goes through later on, as far as they are on the shelf.
    pub fn cameras_ahead(&self) -> impl Iterator<Item = &Alert> {
        self.ahead_cameras.values().flatten()
    }

    /// Reads each block only once: they are half a megabyte.
    pub fn read_ahead(&mut self) {
        let Some(shelf) = &self.shelf else {
            return;
        };
        self.ahead_cameras.retain(|id, _| self.ahead.contains(id));
        for id in &self.ahead {
            if !self.near.contains_key(id)
                && !self.ahead_cameras.contains_key(id)
                && let Some(pack) = shelf.read(&id.file_name()).and_then(Pack::open)
            {
                self.ahead_cameras.insert(*id, pack.cameras().to_vec());
            }
        }
    }

    /// The next block to fetch, one at a time. `is_needed` is false for what something else has:
    /// only a rider who asks for it gets it.
    pub fn poll(
        &mut self,
        now_ms: u64,
        is_needed: impl Fn(BlockId) -> bool,
    ) -> Option<(BlockId, Request)> {
        let shelf = self.shelf.as_ref()?;
        if now_ms < self.paused_until_ms || self.turns.values().any(|turn| turn.in_flight(now_ms)) {
            return None;
        }
        let is_old = |pack: &Pack| days(pack.build_date()) + OLD_AFTER_DAYS < self.today;
        let near = self.near.iter();
        let near = near.filter(|(_, pack)| pack.as_ref().is_none_or(is_old));
        // The one under the rider first, and what is missing before what is old.
        let mut near: Vec<_> = near
            .map(|(id, pack)| (pack.is_some(), id.distance_to(self.here), id))
            .collect();
        near.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let ahead = self.ahead.iter().filter(|id| !self.near.contains_key(id));
        let ahead = ahead.filter(|id| !shelf.has(&id.file_name()));
        let on_the_way = near.iter().map(|(_, _, id)| *id).chain(ahead);
        let wanted = on_the_way.filter(|id| is_needed(**id)).chain(&self.chosen);
        let id = wanted.copied().find(|id| {
            let turn = self.turns.get(id).copied().unwrap_or_default();
            turn.is_due(now_ms)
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
        match &pack {
            Err(Failure::Unreachable) => {
                self.paused_until_ms = now_ms + (15_000 << self.failures.min(3));
                self.failures += 1;
            }
            _ => self.failures = 0,
        }
        let turn = match &pack {
            Err(failure) if response.status != 404 => Turn::after(&Err(failure.clone()), now_ms),
            _ => Turn::not_before(now_ms + DAY_MS),
        };
        self.turns.insert(id, turn);
        if turn.is_far(now_ms) {
            self.chosen.retain(|chosen| *chosen != id);
        }
        let (Ok(pack), Some(near)) = (pack, self.near.get_mut(&id)) else {
            return false;
        };
        *near = Some(pack);
        true
    }
}

impl Blocks {
    /// Somebody looks at the list of regions.
    pub fn show_regions(&mut self) {
        if self.regions.is_empty() {
            let kept = self.shelf.as_ref().and_then(|shelf| shelf.read(REGIONS));
            self.regions = kept
                .and_then(|json| regions::read(&json))
                .unwrap_or_default();
        }
        self.list.get_or_insert_default();
    }

    pub fn regions(&self) -> Vec<RegionState> {
        let has = |id: &&BlockId| {
            let shelf = self.shelf.as_ref();
            shelf.is_some_and(|shelf| shelf.has(&id.file_name()))
        };
        let state = |region: &Region| RegionState {
            id: region.id.clone(),
            country: region.country.clone(),
            name: region.name.clone(),
            bytes: region.bytes,
            kept: region.blocks.iter().filter(has).count(),
            count: region.blocks.len(),
            is_downloading: region.blocks.iter().any(|id| self.chosen.contains(id)),
        };
        self.regions.iter().map(state).collect()
    }

    /// The blocks that are not here yet.
    pub fn download_region(&mut self, id: &str) {
        let Some(shelf) = &self.shelf else {
            return;
        };
        self.paused_until_ms = 0;
        for region in self.regions.iter().filter(|region| region.id == id) {
            for block in &region.blocks {
                if !self.chosen.contains(block) && !shelf.has(&block.file_name()) {
                    // Now, whatever happened before.
                    self.turns.remove(block);
                    self.chosen.push(*block);
                }
            }
        }
    }

    pub fn remove_region(&mut self, id: &str) {
        for region in self.regions.iter().filter(|region| region.id == id) {
            self.chosen.retain(|block| !region.blocks.contains(block));
            for block in &region.blocks {
                self.turns.remove(block);
                if let Some(shelf) = &self.shelf {
                    shelf.remove(&block.file_name());
                }
            }
        }
    }

    pub fn poll_list(&mut self, now_ms: u64) -> Option<Request> {
        let list = self.list.as_mut().filter(|list| list.is_due(now_ms))?;
        *list = Turn::ask(now_ms, PATIENCE_MS);
        Some(Request {
            url: format!("{ADDRESS}{REGIONS}"),
            ..Request::default()
        })
    }

    pub fn list_answered(&mut self, now_ms: u64, response: &Response) {
        let regions = response
            .success()
            .and_then(|body| regions::read(body).ok_or(Failure::Unexpected("regions")));
        self.list = Some(match regions {
            Ok(regions) => {
                self.regions = regions;
                if let Some(shelf) = &self.shelf {
                    shelf.write(REGIONS, &response.body);
                }
                Turn::not_before(now_ms + DAY_MS)
            }
            Err(failure) => Turn::after(&Err(failure), now_ms),
        });
    }

    /// Whether the list or a block the rider is waiting for could not be fetched.
    pub fn is_stuck(&self, now_ms: u64) -> bool {
        let failed = |turn: &Turn| !turn.is_due(now_ms) && !turn.in_flight(now_ms);
        let list = self.list.as_ref().filter(|_| self.regions.is_empty());
        list.is_some_and(failed) || (now_ms < self.paused_until_ms && !self.chosen.is_empty())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::pack;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Drawer(Arc<Mutex<HashMap<String, Vec<u8>>>>);

    impl Shelf for Drawer {
        fn has(&self, name: &str) -> bool {
            self.0.lock().unwrap().contains_key(name)
        }

        fn read(&self, name: &str) -> Option<Vec<u8>> {
            self.0.lock().unwrap().get(name).cloned()
        }

        fn write(&self, name: &str, bytes: &[u8]) {
            self.0.lock().unwrap().insert(name.into(), bytes.into());
        }

        fn remove(&self, name: &str) {
            self.0.lock().unwrap().remove(name);
        }
    }

    fn answer(status: u16, body: Vec<u8>) -> Response {
        Response {
            status,
            body,
            ..Response::default()
        }
    }

    /// A map with nothing on it.
    fn block(build_date: u32) -> Vec<u8> {
        let mut file = pack::MAGIC.to_vec();
        file.extend(pack::VERSION.to_le_bytes());
        let grids = [16; 2];
        let header = [build_date, 0, 0, 0, 0, 0, 0, 0, 0];
        file.extend(header.into_iter().chain(grids).flat_map(u32::to_le_bytes));
        file.extend([0; 32]);
        file
    }

    #[test]
    fn a_region_is_downloaded_once() {
        let drawer = Drawer::default();
        let mut blocks = Blocks::new(Box::new(drawer.clone()));
        blocks.show_regions();
        assert!(blocks.poll_list(0).is_some());
        let list = r#"{"regions":[{"id":"a","country":"ES","name":"A",
            "blocks":[[258,190,1000],[259,190,500],[260,190,10]]}]}"#;
        blocks.list_answered(1, &answer(200, list.into()));
        assert!(blocks.poll_list(2).is_none());
        blocks.download_region("a");

        let mut now_ms = 10;
        let mut fetch = |blocks: &mut Blocks, status| {
            let (id, _) = blocks.poll(now_ms, |_| true).expect("a block to fetch");
            assert!(blocks.poll(now_ms, |_| true).is_none(), "one at a time");
            blocks.answered(now_ms, id, &answer(status, block(20_261_201)));
            now_ms += 1;
        };
        fetch(&mut blocks, 200);
        // One that does not exist must not keep the others waiting.
        fetch(&mut blocks, 404);
        assert!(blocks.regions()[0].is_downloading);
        fetch(&mut blocks, 200);
        assert!(blocks.poll(100, |_| true).is_none());
        let region = &blocks.regions()[0];
        assert_eq!((region.kept, region.count, region.bytes), (2, 3, 1510));
        assert!(!region.is_downloading);

        // What is here is not fetched again.
        blocks.download_region("a");
        let (id, _) = blocks.poll(200, |_| false).expect("the missing one");
        blocks.answered(201, id, &answer(200, block(20_261_201)));
        assert!(blocks.poll(202, |_| false).is_none());
        assert_eq!(blocks.regions()[0].kept, 3);
        assert!(!blocks.regions()[0].is_downloading);

        blocks.remove_region("a");
        assert_eq!(blocks.regions()[0].kept, 0);
        assert_eq!(drawer.0.lock().unwrap().len(), 1, "only the list");
    }

    #[test]
    fn an_old_block_serves_until_there_is_a_new_one() {
        let drawer = Drawer::default();
        let place = crate::geo::LatLon::new(41.0, 2.5).to_world();
        let id = BlockId::at(place);
        drawer.write(&id.file_name(), &block(20_261_001));
        let mut blocks = Blocks::new(Box::new(drawer.clone()));
        let christmas = 1_798_156_800;
        assert_eq!(blocks.rider_at(place, christmas), [id]);
        let is_it = |other| other == id;
        assert!(blocks.poll(0, is_it).is_some());
        blocks.answered(1, id, &answer(200, block(20_261_201)));
        assert!(blocks.poll(2, is_it).is_none());
    }

    #[test]
    fn counts_days() {
        assert_eq!(days(19_700_101), 0);
        assert_eq!(days(20_240_229), 19_782);
        assert_eq!(days(20_270_301), 20_878);
    }
}
