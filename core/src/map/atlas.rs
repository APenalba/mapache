//! Hands out cells from wherever they are, and keeps the recent ones.

use super::{Cell, CellId, Level, Pack, mvt};
use crate::{
    alert::Alert,
    geo::LatLon,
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

/// How long to wait for an answer, and after a failure that may pass or one that will not.
const PATIENCE_MS: u64 = 30_000;
const SHORT_PAUSE_MS: u64 = 15_000;
const LONG_PAUSE_MS: u64 = 10 * 60_000;

#[derive(Default)]
pub struct Atlas {
    pack: Option<Pack>,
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

/// When something may be asked for.
#[derive(Clone, Copy, Default)]
struct Turn {
    asked: bool,
    not_before: u64,
}

impl Turn {
    fn ask(now_ms: u64) -> Self {
        Self {
            asked: true,
            not_before: now_ms + PATIENCE_MS,
        }
    }

    fn after(result: &Result<(), Failure>, now_ms: u64) -> Self {
        let pause = match result {
            Ok(()) => 0,
            Err(Failure::Unreachable) => SHORT_PAUSE_MS,
            Err(_) => LONG_PAUSE_MS,
        };
        Self {
            asked: false,
            not_before: now_ms + pause,
        }
    }

    fn in_flight(self, now_ms: u64) -> bool {
        self.asked && self.not_before > now_ms
    }
}

impl Atlas {
    pub fn new(pack: Option<Pack>) -> Self {
        Self {
            pack,
            ..Self::default()
        }
    }

    pub fn pack(&self) -> Option<&Pack> {
        self.pack.as_ref()
    }

    /// Fixed cameras, wherever they are.
    pub fn cameras(&self) -> &[Alert] {
        self.pack.as_ref().map_or(&[], Pack::cameras)
    }

    /// Those of the cells that are at hand. The others are left for [`Atlas::poll`] to fetch.
    pub fn cells(&mut self, ids: &[CellId]) -> Vec<Arc<Cell>> {
        self.calls += 1;
        let mut found = Vec::with_capacity(ids.len());
        for &id in ids {
            let slot = self.slots.entry(id).or_insert_with(|| Slot {
                cell: self.pack.as_ref().and_then(|p| p.cell(id)).map(Arc::new),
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

    /// The next download to make: a cell, or without one the list of tiles. Give the answer to
    /// [`Atlas::answered`].
    pub fn poll(&mut self, now_ms: u64) -> Option<(Option<CellId>, Request)> {
        let waiting = |slot: &&Slot| slot.turn.in_flight(now_ms);
        if self.slots.values().filter(waiting).count() >= AT_ONCE {
            return None;
        }
        let recent = self.calls.saturating_sub(FORGOTTEN_AFTER);
        let missing = self.slots.iter_mut().filter(|(_, slot)| {
            slot.cell.is_none() && slot.used >= recent && slot.turn.not_before <= now_ms
        });
        let (&id, slot) = missing.max_by_key(|(_, slot)| slot.used)?;
        let request = |url| Request {
            url,
            ..Request::default()
        };
        if let Some(url) = &self.tile_url {
            slot.turn = Turn::ask(now_ms);
            return Some((Some(id), request(tile_url(url, id))));
        }
        if self.list.not_before > now_ms {
            return None;
        }
        self.list = Turn::ask(now_ms);
        Some((None, request(TILE_LIST.to_owned())))
    }

    pub fn answered(&mut self, now_ms: u64, id: Option<CellId>, response: &Response) {
        let body = response.success();
        let Some(id) = id else {
            let url = body.and_then(|body| listed_url(body).ok_or(Failure::Unexpected("list")));
            self.list = Turn::after(&url.clone().map(drop), now_ms);
            self.tile_url = url.ok();
            return;
        };
        if response.status == 404 {
            // Newer tiles have replaced these. The list knows where they are.
            self.tile_url = None;
        }
        // Without a slot the rider has left the place meanwhile.
        if let Some(slot) = self.slots.get_mut(&id) {
            let cell =
                body.and_then(|body| mvt::decode(id, body).ok_or(Failure::Unexpected("tile")));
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

    fn answer(status: u16, body: &str) -> Response {
        Response {
            status,
            body: body.into(),
            ..Response::default()
        }
    }

    #[test]
    fn tiles_that_were_replaced_are_found_again() {
        let mut atlas = Atlas::new(None);
        let id = CellId::at(Level::Detail, LatLon::new(40.4169, -3.7035).to_world());
        assert!(atlas.cells(&[id]).is_empty());

        let list = |version| {
            let json = r#"{"tiles":["https://example.org/V/{z}/{x}/{y}.pbf"]}"#;
            answer(200, &json.replace('V', version))
        };
        assert_eq!(atlas.poll(0).unwrap().0, None);
        assert!(atlas.poll(0).is_none(), "one list is enough");
        atlas.answered(100, None, &list("old"));
        let (asked, request) = atlas.poll(100).unwrap();
        assert_eq!(asked, Some(id));
        assert_eq!(
            request.url,
            format!("https://example.org/old/14/{}/{}.pbf", id.x, id.y)
        );

        atlas.answered(200, asked, &answer(404, ""));
        assert!(atlas.poll(300).is_none(), "not again at once");
        let later = 200 + LONG_PAUSE_MS;
        assert_eq!(atlas.poll(later).unwrap().0, None);
        atlas.answered(later, None, &list("new"));
        let (asked, request) = atlas.poll(later).unwrap();
        assert!(request.url.contains("/new/"));
        // An empty tile is an answer: there is nothing there.
        atlas.answered(later, asked, &answer(200, ""));
        assert_eq!(atlas.cells(&[id]).len(), 1);
        assert!(atlas.poll(later).is_none());
    }
}
