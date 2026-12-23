//! Hands out cells from wherever they are, and keeps the recent ones.

use super::{
    BlockId, Cell, CellId, Level, Pack, RegionState, Shelf, blocks::Blocks, mvt, turn::Turn,
};
use crate::{
    alert::Alert,
    geo::{LatLon, World},
    http::{Failure, Request, Response},
};
use std::{collections::HashMap, sync::Arc};

/// Lists the address of the current tiles, which changes with every update of them.
const TILE_LIST: &str = "https://tiles.openfreemap.org/planet";
/// Whom to thank where tiles are shown.
pub const TILES_ATTRIBUTION: &str = "OpenFreeMap © OpenMapTiles © OpenStreetMap contributors";

const KEPT: usize = 128;
const AT_ONCE: usize = 2;
/// A missing cell nobody asked for in this many calls is not worth a download any more.
const FORGOTTEN_AFTER: u64 = 16;
const MATCHING_RADIUS_M: f64 = 500.0;

const PATIENCE_MS: u64 = 30_000;

#[derive(Default)]
pub struct Atlas {
    pack: Option<Pack>,
    blocks: Blocks,
    /// Changes with the cameras.
    revision: u64,
    slots: HashMap<CellId, Slot>,
    /// Counts the calls to `cells`, to tell recent slots from old ones.
    calls: u64,
    tile_url: Option<String>,
    list: Turn,
}

#[derive(Default)]
struct Slot {
    cell: Option<Arc<Cell>>,
    used: u64,
    turn: Turn,
}

/// Something to download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Download {
    TileList,
    Tile(CellId),
    Block(BlockId),
    Regions,
}

/// What is known of the ground at a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// Roads with their limits, and the fixed cameras.
    Complete,
    /// That is being downloaded.
    Coming,
    /// Only the roads, from the tiles.
    RoadsOnly,
    Unknown,
}

impl Atlas {
    /// Without a shelf there are no blocks.
    pub fn new(pack: Option<Pack>, shelf: Option<Box<dyn Shelf>>) -> Self {
        Self {
            pack,
            blocks: shelf.map(Blocks::new).unwrap_or_default(),
            ..Self::default()
        }
    }

    /// Call it with every position, for the blocks around it.
    pub fn rider_at(&mut self, position: LatLon, unix_s: i64) {
        for id in self.blocks.rider_at(position.to_world(), unix_s) {
            self.opened(id);
        }
    }

    pub fn ground(&self, position: LatLon, now_ms: u64) -> Ground {
        let position = position.to_world();
        let cell = CellId::at(Level::Detail, position);
        let has_block = self.blocks.has_ground(cell);
        if has_block || self.pack.as_ref().is_some_and(|pack| pack.covers(cell)) {
            Ground::Complete
        } else if self.blocks.is_coming(position, now_ms) {
            Ground::Coming
        } else if self
            .slots
            .get(&cell)
            .is_some_and(|slot| slot.cell.is_some())
        {
            Ground::RoadsOnly
        } else {
            Ground::Unknown
        }
    }

    pub fn show_regions(&mut self) {
        self.blocks.show_regions();
    }

    pub fn regions(&self) -> Vec<RegionState> {
        self.blocks.regions()
    }

    pub fn download_region(&mut self, id: &str) {
        self.blocks.download_region(id);
    }

    pub fn remove_region(&mut self, id: &str) {
        self.blocks.remove_region(id);
    }

    /// Whether a download the rider is waiting for failed and will be tried again.
    pub fn is_stuck(&self, now_ms: u64) -> bool {
        self.blocks.is_stuck(now_ms)
    }

    /// Where the rider will be later on.
    pub fn route_along(&mut self, points: impl Iterator<Item = World>) {
        self.blocks.route_along(points);
    }

    /// What was drawn from tiles there comes from the block from now on.
    fn opened(&mut self, id: BlockId) {
        self.revision += 1;
        self.slots
            .retain(|cell, _| BlockId::at(cell.origin()) != id);
    }

    /// Fixed cameras of the map that is open.
    pub fn cameras(&self) -> Vec<&Alert> {
        self.with_pack(self.blocks.cameras())
    }

    /// Also those farther along the route, which are read from the shelf.
    pub fn cameras_on_route(&mut self) -> Vec<&Alert> {
        self.blocks.read_ahead();
        self.with_pack(self.blocks.cameras().chain(self.blocks.cameras_ahead()))
    }

    fn with_pack<'a>(&'a self, of_blocks: impl Iterator<Item = &'a Alert>) -> Vec<&'a Alert> {
        let pack = self.pack.as_ref();
        // Those on the ground of the pack are there too, perhaps with another id.
        let is_new = |camera: &&Alert| {
            let cell = CellId::at(Level::Overview, camera.position);
            pack.is_none_or(|pack| !pack.covers(cell))
        };
        let mut cameras: Vec<&Alert> = of_blocks.filter(is_new).collect();
        cameras.extend(pack.map_or(&[][..], Pack::cameras));
        cameras.sort_unstable_by_key(|camera| camera.id);
        cameras.dedup_by_key(|camera| camera.id);
        cameras
    }

    /// Changes when there may be other cameras.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Those of the cells that are at hand. The others are left for [`Atlas::poll`] to fetch.
    pub fn cells(&mut self, ids: &[CellId]) -> Vec<Arc<Cell>> {
        self.calls += 1;
        let mut found = Vec::with_capacity(ids.len());
        for &id in ids {
            let slot = self.slots.entry(id).or_insert_with(|| Slot {
                cell: (self.pack.as_ref().and_then(|pack| pack.cell(id)))
                    .or_else(|| self.blocks.cell(id))
                    .map(Arc::new),
                ..Slot::default()
            });
            slot.used = self.calls;
            found.extend(slot.cell.clone());
        }
        if self.slots.len() > KEPT {
            let mut uses: Vec<u64> = self.slots.values().map(|slot| slot.used).collect();
            uses.sort_unstable_by(|a, b| b.cmp(a));
            // Never less than what this call returned, however much that is.
            let oldest = uses[KEPT / 2].min(self.calls);
            self.slots.retain(|_, slot| slot.used >= oldest);
        }
        found
    }

    /// The detailed cells within some 500 m, enough to tell which road someone is on.
    pub fn around(&mut self, position: LatLon) -> Vec<Arc<Cell>> {
        let (centre, reach) = (position.to_world(), MATCHING_RADIUS_M);
        let first = CellId::at(Level::Detail, centre.moved_by(-reach, -reach));
        let last = CellId::at(Level::Detail, centre.moved_by(reach, reach));
        let ids = (first.y..=last.y).flat_map(|y| (first.x..=last.x).map(move |x| (x, y)));
        let level = Level::Detail;
        self.cells(&ids.map(|(x, y)| CellId { level, x, y }).collect::<Vec<_>>())
    }

    /// The next download to make. Give the answer to [`Atlas::answered`].
    pub fn poll(&mut self, now_ms: u64) -> Option<(Download, Request)> {
        let pack = self.pack.as_ref();
        let is_needed = |id: BlockId| {
            let [(x, y), (end_x, end_y)] = id.cells();
            let level = Level::Overview;
            let mut corners = [
                (x, y),
                (end_x - 1, y),
                (x, end_y - 1),
                (end_x - 1, end_y - 1),
            ]
            .into_iter();
            !corners.all(|(x, y)| pack.is_some_and(|pack| pack.covers(CellId { level, x, y })))
        };
        if let Some(request) = self.blocks.poll_list(now_ms) {
            return Some((Download::Regions, request));
        }
        if let Some((id, request)) = self.blocks.poll(now_ms, is_needed) {
            return Some((Download::Block(id), request));
        }
        self.poll_tiles(now_ms)
    }

    fn poll_tiles(&mut self, now_ms: u64) -> Option<(Download, Request)> {
        let waiting = |slot: &&Slot| slot.turn.in_flight(now_ms);
        if self.slots.values().filter(waiting).count() >= AT_ONCE {
            return None;
        }
        let recent = self.calls.saturating_sub(FORGOTTEN_AFTER);
        let missing = self.slots.iter_mut().filter(|(_, slot)| {
            slot.cell.is_none() && slot.used >= recent && slot.turn.is_due(now_ms)
        });
        let (&id, slot) = missing.max_by_key(|(_, slot)| slot.used)?;
        let request = |url| Request {
            url,
            ..Request::default()
        };
        if let Some(url) = &self.tile_url {
            slot.turn = Turn::ask(now_ms, PATIENCE_MS);
            return Some((Download::Tile(id), request(tile_url(url, id))));
        }
        if !self.list.is_due(now_ms) {
            return None;
        }
        self.list = Turn::ask(now_ms, PATIENCE_MS);
        Some((Download::TileList, request(TILE_LIST.to_owned())))
    }

    pub fn answered(&mut self, now_ms: u64, download: Download, response: &Response) {
        match download {
            Download::TileList => {
                let url = response.success();
                let url = url.and_then(|body| listed_url(body).ok_or(Failure::Unexpected("list")));
                self.list = Turn::after(&url.clone().map(drop), now_ms);
                self.tile_url = url.ok();
            }
            Download::Regions => self.blocks.list_answered(now_ms, response),
            Download::Tile(id) => self.tile_answered(now_ms, id, response),
            Download::Block(id) => {
                if self.blocks.answered(now_ms, id, response) {
                    self.opened(id);
                }
            }
        }
    }

    fn tile_answered(&mut self, now_ms: u64, id: CellId, response: &Response) {
        if response.status == 404 {
            // Newer tiles have replaced these. The list knows where they are.
            self.tile_url = None;
        }
        // Without a slot the rider has left the place meanwhile, or has a block of it.
        if let Some(slot) = self.slots.get_mut(&id) {
            let cell = response
                .success()
                .and_then(|body| mvt::decode(id, body).ok_or(Failure::Unexpected("tile")));
            slot.turn = Turn::after(&cell.as_ref().map(drop).map_err(Clone::clone), now_ms);
            slot.cell = cell.ok().map(Arc::new);
        }
    }
}

fn tile_url(template: &str, id: CellId) -> String {
    template
        .replace("{z}", &id.level.zoom().to_string())
        .replace("{x}", &id.x.to_string())
        .replace("{y}", &id.y.to_string())
}

/// The first address under `tiles` in a TileJSON.
fn listed_url(json: &[u8]) -> Option<String> {
    let json = std::str::from_utf8(json).ok()?;
    let (_, tiles) = json.split_once("\"tiles\"")?;
    let url = tiles.split('"').nth(1)?.replace("\\/", "/");
    let complete = ["{z}", "{x}", "{y}"].iter().all(|part| url.contains(part));
    (complete && url.starts_with("https://")).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::turn::LONG_PAUSE_MS;

    fn answer(status: u16, body: &str) -> Response {
        Response {
            status,
            body: body.into(),
            ..Response::default()
        }
    }

    #[test]
    fn tiles_that_were_replaced_are_found_again() {
        let mut atlas = Atlas::new(None, None);
        let id = CellId::at(Level::Detail, LatLon::new(40.4169, -3.7035).to_world());
        assert!(atlas.cells(&[id]).is_empty());

        let list = |version| {
            let json = r#"{"tiles":["https://example.org/V/{z}/{x}/{y}.pbf"]}"#;
            answer(200, &json.replace('V', version))
        };
        assert_eq!(atlas.poll(0).unwrap().0, Download::TileList);
        assert!(atlas.poll(0).is_none(), "one list is enough");
        atlas.answered(100, Download::TileList, &list("old"));
        let (asked, request) = atlas.poll(100).unwrap();
        assert_eq!(asked, Download::Tile(id));
        assert_eq!(
            request.url,
            format!("https://example.org/old/14/{}/{}.pbf", id.x, id.y)
        );

        atlas.answered(200, asked, &answer(404, ""));
        assert!(atlas.poll(300).is_none(), "not again at once");
        let later = 200 + LONG_PAUSE_MS;
        assert_eq!(atlas.poll(later).unwrap().0, Download::TileList);
        atlas.answered(later, Download::TileList, &list("new"));
        let (asked, request) = atlas.poll(later).unwrap();
        assert!(request.url.contains("/new/"));
        // An empty tile is an answer: there is nothing there.
        atlas.answered(later, asked, &answer(200, ""));
        assert_eq!(atlas.cells(&[id]).len(), 1);
        assert!(atlas.poll(later).is_none());
    }
}
