//! The blocks of the map: fetched before the rider gets there and kept on the phone.
//!
//! The index says in which file of the server a block is, and the table at the start of that file
//! says where in it.

use super::{
    BlockId, Cell, CellId, Download, Pack, Table,
    index::{Area, Index},
    regions::{self, Region, RegionState},
    turn::{LONG_PAUSE_MS, Turn},
};
use crate::{
    alert::Alert,
    geo::World,
    http::{Failure, Request, Response},
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

/// The number is the format of what is there.
const ADDRESS: &str = "https://github.com/APenalba/mapache/releases/download/map-1/";
const INDEX: &str = "index.json";
const REGIONS: &str = "regions.json";
/// On the phone, the regions the rider asked for, one a line.
const CHOSEN: &str = "chosen.txt";

/// Blocks closer than this are open, and those further than that are closed.
const OPEN_WITHIN_M: f64 = 15_000.0;
const CLOSED_BEYOND_M: f64 = 40_000.0;

/// Paris has four megabytes, and connections on the road are slow.
const PATIENCE_MS: u64 = 610_000;
/// A block costs less than the tiles of the same ground, so it gets this long to come first.
const HEAD_START_MS: u64 = 20_000;
const DAY_MS: u64 = 86_400_000;

/// Where the phone keeps the files.
pub trait Shelf: Send {
    fn names(&self) -> Vec<String>;
    fn read(&self, name: &str) -> Option<Vec<u8>>;
    /// Returns whether there was room.
    fn write(&self, name: &str, bytes: &[u8]) -> bool;
    fn remove(&self, name: &str);
}

#[derive(Default)]
pub struct Blocks {
    shelf: Option<Box<dyn Shelf>>,
    /// The blocks on the shelf.
    kept: HashSet<BlockId>,
    index: Option<Index>,
    /// By the file they come from, `None` if it is not on the shelf.
    tables: HashMap<String, Option<Table>>,
    /// Those near the rider, `None` if the shelf has none or a broken one.
    near: HashMap<BlockId, Option<Pack>>,
    /// Since when some of those are missed.
    missed_since: HashMap<BlockId, u64>,
    /// Those the route goes through later on, in order.
    ahead: Vec<BlockId>,
    /// The cameras of those, once somebody wanted to see the whole route.
    ahead_cameras: HashMap<BlockId, Vec<Alert>>,
    regions: Vec<Region>,
    is_list_wanted: bool,
    /// The regions the rider asked for, and their blocks that are not here yet.
    chosen: Vec<String>,
    pending: Vec<BlockId>,
    /// All the blocks of those regions, and when those on the shelf were built, as far as known.
    chosen_blocks: Vec<BlockId>,
    dates: HashMap<BlockId, u32>,
    /// Downloads cost nothing, so what is old is renewed also far from the rider.
    is_free: bool,
    /// The shelf had no room the last time. Until then only what is near is worth fetching.
    is_full: bool,
    full_until_ms: u64,
    turns: HashMap<Download, Turn>,
    /// How many times in a row something was refused.
    refusals: HashMap<Download, u32>,
    here: World,
    /// Without a connection every block fails: pause them all, longer each time.
    failures: u32,
    paused_until_ms: u64,
}

impl Blocks {
    pub fn new(shelf: Box<dyn Shelf>) -> Self {
        let names = shelf.names();
        let chosen = shelf.read(CHOSEN).unwrap_or_default();
        let chosen = String::from_utf8(chosen).unwrap_or_default();
        let mut blocks = Self {
            kept: names
                .iter()
                .filter_map(|name| BlockId::from_file_name(name))
                .collect(),
            index: shelf.read(INDEX).and_then(|json| Index::read(&json)),
            chosen: chosen.lines().map(str::to_owned).collect(),
            shelf: Some(shelf),
            ..Self::default()
        };
        if !blocks.chosen.is_empty() {
            blocks.read_regions();
        }
        blocks
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        self.shelf.as_ref()?.read(name)
    }

    fn write(&mut self, name: &str, bytes: &[u8]) -> bool {
        let shelf = self.shelf.as_ref();
        let is_written = shelf.is_some_and(|shelf| shelf.write(name, bytes));
        self.is_full |= !is_written;
        is_written
    }

    /// Opens what is near the rider and closes the rest. Returns the blocks that were opened.
    pub fn rider_at(&mut self, position: World) -> Vec<BlockId> {
        self.here = position;
        self.near
            .retain(|id, _| id.distance_to(position) < CLOSED_BEYOND_M);
        self.missed_since.retain(|id, _| self.near.contains_key(id));
        let mut opened = vec![];
        for id in BlockId::around(position, OPEN_WITHIN_M) {
            if self.shelf.is_none() || self.near.contains_key(&id) {
                continue;
            }
            let pack = self.read(&id.file_name()).and_then(Pack::open);
            match pack {
                Some(_) => opened.push(id),
                None => {
                    // Fetched before, but there was no room to keep it.
                    self.turns
                        .retain(|what, turn| *what != Download::Block(id) || turn.in_flight(0));
                }
            }
            self.near.insert(id, pack);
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

    /// Whether there are roads: at the edge of what was built a cell may have only a lake.
    pub fn has_ground(&self, cell: CellId) -> bool {
        self.cell(cell).is_some_and(|cell| !cell.roads.is_empty())
    }

    /// Whether the block of a place is being fetched.
    pub fn is_coming(&self, position: World, now_ms: u64) -> bool {
        let turn = self.turns.get(&Download::Block(BlockId::at(position)));
        turn.is_some_and(|turn| turn.in_flight(now_ms))
    }

    /// Whether the block of a place may be here so soon that its tiles are not worth asking for.
    pub fn is_awaited(&self, cell: CellId, now_ms: u64) -> bool {
        let id = BlockId::at(cell.origin());
        let since = self.missed_since.get(&id);
        let is_refused = self.refusals.contains_key(&Download::Block(id));
        since.is_some_and(|since| now_ms < since + HEAD_START_MS)
            && now_ms >= self.paused_until_ms
            && !is_refused
            && self.step(id).is_some()
    }

    /// `None` where no block has anything.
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
        self.ahead_cameras.retain(|id, _| self.ahead.contains(id));
        for &id in &self.ahead {
            if self.kept.contains(&id)
                && !self.near.contains_key(&id)
                && !self.ahead_cameras.contains_key(&id)
                && let Some(pack) = self.read(&id.file_name()).and_then(Pack::open)
            {
                self.ahead_cameras.insert(id, pack.cameras().to_vec());
            }
        }
    }

    fn area(&self, id: BlockId) -> Option<&Area> {
        self.index.as_ref()?.area(id)
    }

    /// Where a block is, if its table is here and has it.
    fn place(&self, id: BlockId) -> Option<(&Area, Range<u64>)> {
        let area = self.area(id)?;
        let table = self.tables.get(&area.file)?.as_ref()?;
        Some((area, table.find(id)?))
    }

    /// What to fetch next to have a block, `None` if the server has no such block.
    fn step(&self, id: BlockId) -> Option<Download> {
        if self.index.is_none() {
            return Some(Download::Index);
        }
        let area = self.area(id)?;
        match self.tables.get(&area.file) {
            Some(Some(table)) if table.find(id).is_none() => None,
            Some(Some(_)) => Some(Download::Block(id)),
            _ => Some(Download::Table(area.first_block())),
        }
    }

    fn read_table(&mut self, id: BlockId) {
        let Some(area) = self.area(id) else {
            return;
        };
        if !self.tables.contains_key(&area.file) {
            let file = area.file.clone();
            let table = self
                .read(&table_name(&file))
                .and_then(|bytes| Table::read(&bytes));
            self.tables.insert(file, table);
        }
    }

    /// The next thing to fetch, one at a time.
    pub fn poll(&mut self, now_ms: u64) -> Option<(Download, Request)> {
        self.shelf.as_ref()?;
        if now_ms < self.paused_until_ms || self.turns.values().any(|turn| turn.in_flight(now_ms)) {
            return None;
        }
        for (id, _) in self.near.iter().filter(|(_, pack)| pack.is_none()) {
            self.missed_since.entry(*id).or_insert(now_ms);
        }
        let is_old = |id: BlockId, pack: &Pack| {
            self.area(id)
                .is_some_and(|area| pack.build_date() < area.date)
        };
        let near = self.near.iter();
        let near = near.filter(|(id, pack)| pack.as_ref().is_none_or(|pack| is_old(**id, pack)));
        // The one under the rider first, and what is missing before what is old.
        let mut near: Vec<_> = near
            .map(|(id, pack)| (pack.is_some(), id.distance_to(self.here), *id))
            .collect();
        near.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let ahead = self.ahead.iter().filter(|id| !self.near.contains_key(id));
        let ahead = ahead.filter(|id| !self.kept.contains(id));
        let mut wanted: Vec<BlockId> = near.iter().map(|(_, _, id)| *id).collect();
        if now_ms >= self.full_until_ms {
            wanted.extend(ahead);
            wanted.extend(&self.pending);
            if self.is_free {
                self.read_date();
                wanted.extend(self.old_blocks());
            }
        }

        let is_due = |blocks: &Self, what| {
            let turn = blocks.turns.get(&what).copied().unwrap_or_default();
            turn.is_due(now_ms)
        };
        let is_renewing = self.is_free && !self.chosen_blocks.is_empty();
        let is_index_wanted = !self.near.is_empty() || !wanted.is_empty() || is_renewing;
        let mut next = None;
        if self.is_list_wanted && is_due(self, Download::Regions) {
            next = Some(Download::Regions);
        } else if is_index_wanted && is_due(self, Download::Index) {
            next = Some(Download::Index);
        } else {
            for id in wanted {
                self.read_table(id);
                match self.step(id) {
                    // The list may name one that is not there any more.
                    None => self.pending.retain(|other| *other != id),
                    Some(what) if is_due(self, what) => {
                        next = Some(what);
                        break;
                    }
                    Some(_) => {}
                }
            }
        }
        let what = next?;
        let request = self.request(what)?;
        self.turns.insert(what, Turn::ask(now_ms, PATIENCE_MS));
        Some((what, request))
    }

    /// Looks at when one more block of the chosen regions was built. One at a time, because the
    /// whole block is read.
    fn read_date(&mut self) {
        let mut blocks = self.chosen_blocks.iter().copied();
        let next = blocks.find(|id| self.kept.contains(id) && !self.dates.contains_key(id));
        if let Some(id) = next {
            let pack = self.read(&id.file_name()).and_then(Pack::open);
            // A broken one is as old as can be.
            self.dates
                .insert(id, pack.map_or(0, |pack| pack.build_date()));
        }
    }

    /// Those of the chosen regions the server has a newer one of.
    fn old_blocks(&self) -> impl Iterator<Item = BlockId> {
        let blocks = self.chosen_blocks.iter().copied();
        blocks.filter(|id| {
            let date = self.dates.get(id).filter(|_| self.kept.contains(id));
            date.zip(self.area(*id))
                .is_some_and(|(date, area)| *date < area.date)
        })
    }

    fn request(&self, what: Download) -> Option<Request> {
        let (name, range) = match what {
            Download::Index => (INDEX, None),
            Download::Regions => (REGIONS, None),
            Download::Table(id) => {
                let area = self.area(id)?;
                (&*area.file, Some(0..area.table))
            }
            Download::Block(id) => {
                let (area, range) = self.place(id)?;
                (&*area.file, Some(range))
            }
            Download::TileList | Download::Tile(_) => return None,
        };
        let headers = range.map(|range| {
            let last = range.end.saturating_sub(1);
            ("Range".to_owned(), format!("bytes={}-{last}", range.start))
        });
        Some(Request {
            url: format!("{ADDRESS}{name}"),
            headers: headers.into_iter().collect(),
            ..Request::default()
        })
    }

    /// Returns the block that was opened, if one was.
    pub fn answered(
        &mut self,
        now_ms: u64,
        what: Download,
        response: &Response,
    ) -> Option<BlockId> {
        let mut opened = None;
        let result = match what {
            Download::Index => self.index_answered(response),
            Download::Regions => self.regions_answered(response),
            Download::Table(id) => self.table_answered(id, response),
            Download::Block(id) => self.block_answered(id, response).map(|pack| {
                if let Some(near) = self.near.get_mut(&id) {
                    *near = Some(pack);
                    self.missed_since.remove(&id);
                    opened = Some(id);
                }
            }),
            Download::TileList | Download::Tile(_) => return None,
        };
        let turn = match &result {
            Ok(()) => {
                self.failures = 0;
                self.refusals.remove(&what);
                Turn::not_before(now_ms + DAY_MS)
            }
            Err(Failure::Unreachable) => {
                self.paused_until_ms = now_ms + (15_000 << self.failures.min(3));
                self.failures += 1;
                Turn::after(&result, now_ms)
            }
            Err(_) => {
                self.failures = 0;
                let refusals = self.refusals.entry(what).or_default();
                let pause = LONG_PAUSE_MS << (*refusals).min(4);
                *refusals += 1;
                Turn::not_before(now_ms + pause)
            }
        };
        self.turns.insert(what, turn);
        if self.is_full {
            self.full_until_ms = now_ms + LONG_PAUSE_MS;
        }
        if response.status == 404 && what != Download::Index {
            // The file has given way to a newer one, which the index knows.
            let index = self.turns.entry(Download::Index).or_default();
            if index.is_far(now_ms) {
                *index = Turn::default();
            }
        }
        opened
    }

    fn index_answered(&mut self, response: &Response) -> Result<(), Failure> {
        let body = response.success()?;
        let index = Index::read(body).ok_or(Failure::Unexpected("index"))?;
        self.write(INDEX, body);
        if let Some(shelf) = &self.shelf {
            for name in shelf.names() {
                let file = name.strip_suffix(TABLE);
                if file.is_some_and(|file| !index.has_file(file)) {
                    shelf.remove(&name);
                }
            }
        }
        self.tables.retain(|file, _| index.has_file(file));
        // What was asked of the old file of an area says nothing of its new one.
        let is_same = |what: &Download| match *what {
            Download::Table(id) | Download::Block(id) => {
                self.area(id).map(|area| &area.file) == index.area(id).map(|area| &area.file)
            }
            _ => true,
        };
        let turns = self.turns.keys().chain(self.refusals.keys());
        let past: Vec<Download> = turns.filter(|what| !is_same(what)).copied().collect();
        for what in past {
            self.turns.remove(&what);
            self.refusals.remove(&what);
        }
        self.index = Some(index);
        Ok(())
    }

    fn table_answered(&mut self, id: BlockId, response: &Response) -> Result<(), Failure> {
        let wrong = Failure::Unexpected("table");
        let area = self.area(id).ok_or(wrong.clone())?.clone();
        let bytes = part(response, area.table)?;
        let table = Table::read(bytes).filter(|table| table.build_date == area.date);
        let table = table.ok_or(wrong)?;
        self.write(&table_name(&area.file), bytes);
        self.tables.insert(area.file, Some(table));
        Ok(())
    }

    fn block_answered(&mut self, id: BlockId, response: &Response) -> Result<Pack, Failure> {
        let wrong = Failure::Unexpected("block");
        let (_, range) = self.place(id).ok_or(wrong.clone())?;
        let bytes = part(response, range.end - range.start)?;
        let pack = Pack::open(bytes.to_vec()).ok_or(wrong)?;
        if self.write(&id.file_name(), bytes) {
            self.is_full = false;
            self.kept.insert(id);
            self.dates.insert(id, pack.build_date());
            self.pending.retain(|other| *other != id);
        }
        Ok(pack)
    }
}

const TABLE: &str = ".table";

fn table_name(file: &str) -> String {
    format!("{file}{TABLE}")
}

/// The body of an answer to a request for some bytes. A server may send the whole file instead.
fn part(response: &Response, length: u64) -> Result<&[u8], Failure> {
    let body = response.success()?;
    if response.status != 206 || body.len() as u64 != length {
        return Err(Failure::Unexpected("range"));
    }
    Ok(body)
}

/// The regions.
impl Blocks {
    /// Somebody looks at the list.
    pub fn show_regions(&mut self) {
        if self.regions.is_empty() {
            self.read_regions();
        }
        self.is_list_wanted = true;
    }

    fn read_regions(&mut self) {
        let regions = self.read(REGIONS).and_then(|json| regions::read(&json));
        // Without them, those the rider asked for are looked up in the new list.
        self.is_list_wanted |= regions.is_none();
        self.regions = regions.unwrap_or_default();
        self.choose();
    }

    /// Looks again at which blocks of the chosen regions are missing.
    fn choose(&mut self) {
        let mut seen = HashSet::new();
        let chosen = self
            .regions
            .iter()
            .filter(|region| self.chosen.contains(&region.id));
        let blocks = chosen.flat_map(|region| &region.blocks).copied();
        self.chosen_blocks = blocks.filter(|id| seen.insert(*id)).collect();
        let missing = self.chosen_blocks.iter().copied();
        self.pending = missing.filter(|id| !self.kept.contains(id)).collect();
    }

    pub fn set_free(&mut self, is_free: bool) {
        self.is_free = is_free;
    }

    /// Whether the phone has no room for what is downloaded.
    pub fn is_full(&self) -> bool {
        self.is_full
    }

    /// The rider may have made room.
    fn try_to_keep_again(&mut self) {
        self.is_full = false;
        self.full_until_ms = 0;
        for id in &self.pending {
            let what = Download::Block(*id);
            if self.turns.get(&what).is_some_and(|turn| !turn.in_flight(0)) {
                self.turns.remove(&what);
            }
        }
    }

    pub fn regions(&self) -> Vec<RegionState> {
        let pending: HashSet<&BlockId> = self.pending.iter().collect();
        let state = |region: &Region| RegionState {
            id: region.id.clone(),
            countries: region.countries.clone(),
            is_whole: region.is_whole,
            name: region.name.clone(),
            bytes: region.bytes,
            kept: region
                .blocks
                .iter()
                .filter(|id| self.kept.contains(id))
                .count(),
            count: region.blocks.len(),
            is_downloading: self.chosen.contains(&region.id)
                && region.blocks.iter().any(|id| pending.contains(id)),
        };
        self.regions.iter().map(state).collect()
    }

    /// The blocks that are not here yet.
    pub fn download_region(&mut self, id: &str) {
        self.set_chosen(id, true);
        // Now, whatever happened before.
        self.paused_until_ms = 0;
        for (what, _) in self.refusals.drain() {
            self.turns.remove(&what);
        }
        self.try_to_keep_again();
    }

    /// Fetches no more of it. What is here stays.
    pub fn cancel_region(&mut self, id: &str) {
        self.set_chosen(id, false);
    }

    /// Other regions the rider asked for keep the blocks they share with it.
    pub fn remove_region(&mut self, id: &str) {
        self.set_chosen(id, false);
        let (removed, others): (Vec<&Region>, Vec<&Region>) =
            self.regions.iter().partition(|region| region.id == id);
        let others = others
            .iter()
            .filter(|region| self.chosen.contains(&region.id));
        let shared: HashSet<&BlockId> = others.flat_map(|region| &region.blocks).collect();
        for block in removed.iter().flat_map(|region| &region.blocks) {
            if !shared.contains(block) && self.kept.remove(block) {
                self.turns.remove(&Download::Block(*block));
                if let Some(shelf) = &self.shelf {
                    shelf.remove(&block.file_name());
                }
            }
        }
        self.try_to_keep_again();
    }

    fn set_chosen(&mut self, id: &str, is_chosen: bool) {
        self.chosen.retain(|chosen| chosen != id);
        if is_chosen {
            self.chosen.push(id.to_owned());
        }
        self.write(CHOSEN, self.chosen.join("\n").as_bytes());
        self.choose();
    }

    fn regions_answered(&mut self, response: &Response) -> Result<(), Failure> {
        let body = response.success()?;
        self.regions = regions::read(body).ok_or(Failure::Unexpected("regions"))?;
        self.write(REGIONS, body);
        self.choose();
        Ok(())
    }

    /// Whether the list or a block the rider is waiting for could not be fetched.
    pub fn is_stuck(&self, now_ms: u64) -> bool {
        let list = self.turns.get(&Download::Regions);
        let has_failed = list.is_some_and(|turn| !turn.is_due(now_ms) && !turn.in_flight(now_ms));
        let is_waiting = self.is_list_wanted && self.regions.is_empty();
        (is_waiting && has_failed) || (now_ms < self.paused_until_ms && !self.pending.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::pack;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    #[derive(Clone, Default)]
    struct Drawer(Arc<Mutex<HashMap<String, Vec<u8>>>>, Arc<AtomicBool>);

    impl Shelf for Drawer {
        fn names(&self) -> Vec<String> {
            self.0.lock().unwrap().keys().cloned().collect()
        }

        fn read(&self, name: &str) -> Option<Vec<u8>> {
            self.0.lock().unwrap().get(name).cloned()
        }

        fn write(&self, name: &str, bytes: &[u8]) -> bool {
            let is_full = self.1.load(Ordering::Relaxed);
            if !is_full {
                self.0.lock().unwrap().insert(name.into(), bytes.into());
            }
            !is_full
        }

        fn remove(&self, name: &str) {
            self.0.lock().unwrap().remove(name);
        }
    }

    impl BlockId {
        fn middle(self) -> World {
            let half = 1 << 22;
            let [x, y] = [self.x, self.y].map(|at| (at << 23) + half);
            World { x, y }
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

    /// A server with one area, as it was built on some day.
    struct Server {
        date: u32,
        file: Vec<u8>,
        table: usize,
    }

    const BLOCKS: [(u32, u32); 4] = [(258, 190), (259, 190), (260, 190), (260, 191)];

    impl Server {
        fn new(date: u32) -> Self {
            let pack = block(date);
            let blocks = BLOCKS.map(|(x, y)| (BlockId { x, y }, pack.len() as u32));
            let mut file = Table::write(date, &blocks);
            let table = file.len();
            file.extend(pack.repeat(BLOCKS.len()));
            Self { date, file, table }
        }

        fn answer(&self, request: &Request) -> Response {
            let name = request.url.strip_prefix(ADDRESS).unwrap();
            let (date, table) = (self.date, self.table);
            if name == INDEX {
                let index = format!(
                    r#"{{"format":1,"areas":[{{"bounds":[250,180,270,200],"file":"a-{date}.map","date":{date},"table":{table}}}]}}"#
                );
                return answer(200, index.into());
            }
            if name == REGIONS {
                let regions = r#"{"regions":[
                    {"id":"a","countries":["ES"],"parent":null,"name":"A","bytes":9,"blocks":[[258,190,3]]},
                    {"id":"b","countries":["ES"],"parent":"a","name":"B","bytes":9,"blocks":[[260,190,1],[260,191,1]]}]}"#;
                return answer(200, regions.into());
            }
            if name != format!("a-{date}.map") {
                return answer(404, vec![]);
            }
            let range = request.headers[0].1.strip_prefix("bytes=").unwrap();
            let (first, last) = range.split_once('-').unwrap();
            let range = first.parse::<usize>().unwrap()..=last.parse().unwrap();
            answer(206, self.file[range].to_vec())
        }

        /// Answers everything until there is nothing more to ask for. Returns the downloads.
        fn serve(&self, blocks: &mut Blocks, now_ms: u64) -> Vec<Download> {
            let next = std::iter::from_fn(|| {
                let (what, request) = blocks.poll(now_ms)?;
                assert!(blocks.poll(now_ms).is_none(), "one at a time");
                blocks.answered(now_ms, what, &self.answer(&request));
                Some(what)
            });
            next.take(20).collect()
        }
    }

    fn kept(blocks: &Blocks) -> Vec<usize> {
        blocks.regions().iter().map(|region| region.kept).collect()
    }

    #[test]
    fn regions_share_blocks() {
        let drawer = Drawer::default();
        let server = Server::new(20_261_201);
        let mut blocks = Blocks::new(Box::new(drawer.clone()));
        blocks.show_regions();
        assert_eq!(server.serve(&mut blocks, 0), [Download::Regions]);
        blocks.download_region("a");
        let downloads = server.serve(&mut blocks, 0);
        assert_eq!(downloads.len(), 5, "the index, the table and three blocks");
        assert_eq!(kept(&blocks), [3, 1]);

        blocks.download_region("b");
        assert!(blocks.regions()[1].is_downloading);
        blocks.cancel_region("b");
        assert!(server.serve(&mut blocks, 0).is_empty());
        assert_eq!(kept(&blocks), [3, 1]);

        // The rider's choice outlives the app.
        blocks.download_region("b");
        let mut blocks = Blocks::new(Box::new(drawer.clone()));
        assert!(!server.serve(&mut blocks, 0).is_empty());
        assert_eq!(kept(&blocks), [3, 2]);
        blocks.remove_region("a");
        assert_eq!(kept(&blocks), [1, 2]);
        blocks.remove_region("b");
        assert_eq!(kept(&blocks), [0, 0]);
    }

    #[test]
    fn a_newer_block_takes_the_place_of_the_old_one() {
        let place = BlockId { x: 259, y: 190 }.middle();
        let drawer = Drawer::default();
        let mut blocks = Blocks::new(Box::new(drawer.clone()));
        blocks.rider_at(place);
        let [old, new] = [20_261_201, 20_270_101].map(Server::new);
        assert_eq!(old.serve(&mut blocks, 0).len(), 3);
        assert!(old.serve(&mut blocks, DAY_MS - 1).is_empty());
        // Next day the server has another file: the index, its table and the block.
        assert_eq!(new.serve(&mut blocks, DAY_MS).len(), 3);
        assert!(new.serve(&mut blocks, DAY_MS + 1).is_empty());
        let tables = drawer
            .names()
            .into_iter()
            .filter(|name| name.ends_with(TABLE));
        assert_eq!(tables.collect::<Vec<_>>(), ["a-20270101.map.table"]);

        // The app starts again with everything at hand.
        let mut blocks = Blocks::new(Box::new(drawer));
        assert_eq!(blocks.rider_at(place).len(), 1);
        assert_eq!(new.serve(&mut blocks, 0), [Download::Index]);
    }

    #[test]
    fn a_new_file_is_read_at_once() {
        let mut blocks = Blocks::new(Box::new(Drawer::default()));
        let [old, new] = [20_261_224, 2_612_242_105].map(Server::new);
        blocks.rider_at(BlockId { x: 258, y: 190 }.middle());
        assert_eq!(old.serve(&mut blocks, 0).len(), 3);
        // The old file is gone within the day, when the rider needs another block of the area.
        let id = BlockId { x: 260, y: 191 };
        blocks.rider_at(id.middle());
        let downloads = new.serve(&mut blocks, DAY_MS / 2);
        assert_eq!(downloads[..2], [Download::Block(id), Download::Index]);
        assert!(matches!(downloads[2], Download::Table(_)));
        assert_eq!(downloads[3], Download::Block(id));
    }

    #[test]
    fn a_region_is_renewed_when_it_costs_nothing() {
        let mut blocks = Blocks::new(Box::new(Drawer::default()));
        let [old, new] = [20_261_201, 20_270_101].map(Server::new);
        blocks.show_regions();
        blocks.download_region("a");
        assert_eq!(old.serve(&mut blocks, 0).len(), 6);
        assert!(
            new.serve(&mut blocks, DAY_MS)
                .iter()
                .all(|what| *what == Download::Regions)
        );
        blocks.set_free(true);
        let downloads = new.serve(&mut blocks, 2 * DAY_MS);
        let is_block = |what: &&Download| matches!(what, Download::Block(_));
        assert_eq!(downloads.iter().filter(is_block).count(), 3);
        assert!(new.serve(&mut blocks, 2 * DAY_MS + 1).is_empty());
    }

    #[test]
    fn a_full_phone_is_said_and_not_filled_again_and_again() {
        let drawer = Drawer::default();
        let server = Server::new(20_261_201);
        let mut blocks = Blocks::new(Box::new(drawer.clone()));
        blocks.show_regions();
        blocks.download_region("a");
        server.serve(&mut blocks, 0);
        blocks.remove_region("a");
        assert!(!blocks.is_full());

        drawer.1.store(true, Ordering::Relaxed);
        blocks.download_region("a");
        assert_eq!(server.serve(&mut blocks, 1).len(), 1);
        assert!(blocks.is_full());
        assert!(server.serve(&mut blocks, LONG_PAUSE_MS).is_empty());

        drawer.1.store(false, Ordering::Relaxed);
        blocks.download_region("a");
        assert_eq!(server.serve(&mut blocks, LONG_PAUSE_MS).len(), 3);
        assert!(!blocks.is_full());
        assert_eq!(kept(&blocks), [3, 1]);
    }

    #[test]
    fn a_whole_file_is_no_answer_for_a_block() {
        let server = Server::new(20_261_201);
        let mut blocks = Blocks::new(Box::new(Drawer::default()));
        blocks.rider_at(BlockId { x: 259, y: 190 }.middle());
        for _ in 0..2 {
            let (what, request) = blocks.poll(0).unwrap();
            blocks.answered(0, what, &server.answer(&request));
        }
        let mut now_ms = 0;
        for minutes in [10, 20, 40] {
            let (what, _) = blocks.poll(now_ms).unwrap();
            blocks.answered(now_ms, what, &answer(200, server.file.clone()));
            let pause = minutes * 60_000;
            assert!(blocks.poll(now_ms + pause - 1).is_none());
            now_ms += pause;
        }
        // An old index names a file that is gone: ask for the new one at once.
        let (what, _) = blocks.poll(now_ms).unwrap();
        blocks.answered(now_ms, what, &answer(404, vec![]));
        assert_eq!(blocks.poll(now_ms).unwrap().0, Download::Index);
    }

    #[test]
    fn the_sea_is_not_asked_for() {
        let server = Server::new(20_261_201);
        let mut blocks = Blocks::new(Box::new(Drawer::default()));
        for (x, y) in [(265, 195), (10, 10)] {
            blocks.rider_at(BlockId { x, y }.middle());
            let downloads = server.serve(&mut blocks, 0);
            assert!(
                !downloads
                    .iter()
                    .any(|what| matches!(what, Download::Block(_)))
            );
        }
    }
}
