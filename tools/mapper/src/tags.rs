//! What OpenStreetMap tags mean for a rider.

use mapache_core::lang::is_latin;
use mapache_core::map::{AreaKind, PlaceKind, RoadClass};
use std::{collections::HashMap, sync::LazyLock};

pub type Tags<'a> = HashMap<&'a str, &'a str>;

#[derive(Clone, Debug)]
pub struct RoadTags {
    pub class: RoadClass,
    pub link: bool,
    pub oneway: bool,
    pub tunnel: bool,
    pub bridge: bool,
    pub roundabout: bool,
    /// Reserved for motor vehicles, though not a motorway.
    pub motorroad: bool,
    pub zone: Option<Zone>,
    /// A tag names the zone, so its limit is as good as a sign.
    pub zone_is_known: bool,
    /// Signposted, along the points and against them.
    pub limits: [Option<Limit>; 2],
    pub name: String,
    pub reference: String,
    /// The points run against the traffic of this one-way road.
    pub reversed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Kmh(u8),
    Unlimited,
    /// "What the law says in such a zone", which depends on the country.
    Zone(Zone),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Living,
    Urban,
    Rural,
    Motorway,
}

pub fn road(tags: &Tags) -> Option<RoadTags> {
    let highway = *tags.get("highway")?;
    let (kind, link) = match highway.strip_suffix("_link") {
        Some(kind) => (kind, true),
        None => (highway, false),
    };
    let class = match kind {
        "motorway" => RoadClass::Motorway,
        "trunk" => RoadClass::Trunk,
        "primary" => RoadClass::Primary,
        "secondary" => RoadClass::Secondary,
        "tertiary" => RoadClass::Tertiary,
        "unclassified" | "residential" | "living_street" | "road" => RoadClass::Minor,
        "service" => RoadClass::Service,
        _ => return None,
    };
    let is = |key: &str, value: &str| tags.get(key) == Some(&value);
    let set = |key: &str| tags.get(key).is_some_and(|value| *value != "no");
    let access = ["motorcycle", "motor_vehicle", "vehicle", "access"];
    let access = access.iter().find_map(|key| tags.get(key)).copied();
    if matches!(
        access,
        Some("no" | "private" | "agricultural" | "forestry" | "emergency")
    ) || is("area", "yes")
        || matches!(
            tags.get("service").copied(),
            Some("driveway" | "parking_aisle" | "drive-through" | "emergency_access")
        )
    {
        return None;
    }

    let roundabout = is("junction", "roundabout") || is("junction", "circular");
    let reversed = is("oneway", "-1");
    let oneway = match tags.get("oneway").copied() {
        Some("yes" | "true" | "1" | "-1") => true,
        Some("no") => false,
        _ => roundabout || kind == "motorway",
    };
    let limit = |key: &str| tags.get(key).and_then(|value| parse_limit(value));
    let motorcycles = limit("maxspeed:motorcycle");
    let both = limit("maxspeed");
    let of_lanes = |key: &str| tags.get(key).and_then(|value| limit_of_lanes(value));
    let all_lanes = of_lanes("maxspeed:lanes");
    let mut limits = ["forward", "backward"].map(|way| {
        limit(&format!("maxspeed:motorcycle:{way}"))
            .or(motorcycles)
            .or_else(|| limit(&format!("maxspeed:{way}")))
            .or(both)
            .or_else(|| of_lanes(&format!("maxspeed:lanes:{way}")))
            .or(all_lanes)
    });
    if reversed {
        limits.swap(0, 1);
    }
    let zones = [
        "source:maxspeed",
        "maxspeed:type",
        "zone:maxspeed",
        "zone:traffic",
    ];
    let zone = zones.iter().find_map(|key| match limit(key) {
        Some(Limit::Zone(zone)) => Some(zone),
        _ => None,
    });
    let zone_is_known = zone.is_some();
    let zone = zone.or(match highway {
        "living_street" => Some(Zone::Living),
        "residential" => Some(Zone::Urban),
        _ => None,
    });
    let text = |key: &str| tags.get(key).map_or("", |value| value.trim());
    Some(RoadTags {
        class,
        link,
        oneway,
        tunnel: set("tunnel"),
        bridge: set("bridge"),
        roundabout,
        motorroad: is("motorroad", "yes"),
        zone,
        zone_is_known,
        limits,
        name: latin_name(tags).unwrap_or_default().to_owned(),
        reference: text("ref").split(';').next().unwrap_or("").to_owned(),
        reversed,
    })
}

/// The limit of a road that only has those of its lanes, if they are all the same.
fn limit_of_lanes(value: &str) -> Option<Limit> {
    let mut lanes = value.split('|').map(parse_limit);
    let first = lanes.next()??;
    lanes.all(|lane| lane == Some(first)).then_some(first)
}

/// Reads a `maxspeed` value. Limits that depend on the hour, the weather or a changing sign are
/// not known in advance, so they count as missing.
pub fn parse_limit(value: &str) -> Option<Limit> {
    let value = value.trim();
    // One value per lane: the rider may use the fastest.
    if value.contains('|') {
        let lanes = value.split('|').filter_map(parse_limit);
        return lanes.max_by_key(|limit| match limit {
            Limit::Kmh(kmh) => u16::from(*kmh),
            Limit::Unlimited => 1000,
            Limit::Zone(_) => 0,
        });
    }
    match value {
        "none" => return Some(Limit::Unlimited),
        "walk" => return Some(Limit::Zone(Zone::Living)),
        _ => {}
    }
    if let Some((country, zone)) = value.split_once(':') {
        if !country.starts_with(|c: char| c.is_ascii_uppercase()) {
            return None;
        }
        return match zone {
            "urban" => Some(Limit::Zone(Zone::Urban)),
            "rural" => Some(Limit::Zone(Zone::Rural)),
            "motorway" => Some(Limit::Zone(Zone::Motorway)),
            "living_street" => Some(Limit::Zone(Zone::Living)),
            "bicycle_road" => Some(Limit::Kmh(30)),
            _ => parse_limit(zone.strip_prefix("zone")?.trim_start_matches(':')),
        };
    }
    let digits = value.trim_end_matches(|c: char| !c.is_ascii_digit());
    let number: f64 = digits.parse().ok()?;
    let kmh = match value[digits.len()..].trim() {
        "" | "km/h" | "kmh" | "kph" => number,
        "mph" => number * 1.609_344,
        _ => return None,
    };
    (5.0..=160.0)
        .contains(&kmh)
        .then(|| Limit::Kmh(kmh.round() as u8))
}

/// What the law of a country, or of a region with its own, says where there are no signs.
#[derive(Clone, Copy)]
pub struct Country {
    limits: &'static [Option<Option<u8>>; 6],
    /// Those of its country, as the list has none for this region.
    pub is_inherited: bool,
}

impl Country {
    /// From an ISO 3166 code, of the country or one of its regions.
    pub fn from_code(code: &str) -> Option<Self> {
        static LAWS: LazyLock<HashMap<&str, [Option<Option<u8>>; 6]>> = LazyLock::new(|| {
            let rows = include_str!("law.csv").lines();
            let rows = rows.filter(|row| !row.starts_with('#')).skip(1);
            let law = |row: &'static str| {
                let (code, limits) = row.split_once(',')?;
                let mut limits = limits.split(',').map(|limit| match parse_limit(limit)? {
                    Limit::Kmh(kmh) => Some(Some(kmh)),
                    Limit::Unlimited => Some(None),
                    Limit::Zone(_) => None,
                });
                Some((code, std::array::from_fn(|_| limits.next().flatten())))
            };
            rows.filter_map(law).collect()
        });
        let country = code.split('-').next()?;
        let own = LAWS.get(code);
        Some(Self {
            limits: own.or_else(|| LAWS.get(country))?,
            is_inherited: own.is_none(),
        })
    }

    /// The legal limit where no sign says otherwise. `Some(None)` where there is none.
    pub fn legal_limit(self, zone: Zone, road: &RoadTags) -> Option<Option<u8>> {
        // The law allows full speed on a slip road, but no rider would call that its limit.
        if road.class == RoadClass::Service || (road.link && zone != Zone::Urban) {
            return None;
        }
        let [living, street, urban, rural, expressway, motorway] = *self.limits;
        match zone {
            Zone::Living => living,
            Zone::Urban if road.class == RoadClass::Minor => street.or(urban),
            Zone::Urban => urban,
            Zone::Rural if road.motorroad && road.oneway => expressway,
            Zone::Rural => rural,
            Zone::Motorway => motorway,
        }
    }
}

pub fn area(tags: &Tags) -> Option<AreaKind> {
    let tag = |key: &str| tags.get(key).copied().unwrap_or("");
    match (tag("natural"), tag("landuse"), tag("waterway")) {
        ("water", _, _) | (_, "reservoir" | "basin", _) | (_, _, "riverbank" | "dock") => {
            Some(AreaKind::Water)
        }
        ("wood", _, _) | (_, "forest", _) => Some(AreaKind::Forest),
        (_, "residential" | "commercial" | "retail" | "industrial", _) => Some(AreaKind::BuiltUp),
        _ => None,
    }
}

/// The name in letters the dash can draw, if there is one.
pub fn latin_name<'a>(tags: &Tags<'a>) -> Option<&'a str> {
    let romanised = || {
        let mut names: Vec<_> = tags
            .iter()
            .filter(|(key, _)| {
                key.starts_with("name:")
                    && ["-Latn", "_rm", "_pinyin"]
                        .iter()
                        .any(|end| key.ends_with(end))
            })
            .collect();
        names.sort_unstable();
        names
            .into_iter()
            .map(|(_, name)| name.trim())
            .find(|name| is_latin(name))
    };
    let names = ["name", "name:en", "int_name"].iter();
    let mut names = names.filter_map(|key| Some(tags.get(key)?.trim()));
    names
        .find(|name| !name.is_empty() && is_latin(name))
        .or_else(romanised)
}

/// Kind and population.
pub fn place(tags: &Tags) -> Option<(PlaceKind, u32)> {
    let (kind, usual) = match *tags.get("place")? {
        "city" => (PlaceKind::City, 100_000),
        "town" => (PlaceKind::Town, 10_000),
        "village" => (PlaceKind::Village, 500),
        "suburb" | "quarter" => (PlaceKind::Suburb, 3_000),
        _ => return None,
    };
    let population = tags.get("population").and_then(|text| text.parse().ok());
    Some((kind, population.unwrap_or(usual)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_limits_as_people_write_them() {
        use Limit::*;
        for (value, expected) in [
            ("50", Some(Kmh(50))),
            ("50 mph", Some(Kmh(80))),
            ("none", Some(Unlimited)),
            ("FR:urban", Some(Zone(super::Zone::Urban))),
            ("DE:zone:30", Some(Kmh(30))),
            ("BE:zone30", Some(Kmh(30))),
            ("80|100", Some(Kmh(100))),
            ("100|none|", Some(Unlimited)),
            ("signals", None),
            ("80 @ (22:00-06:00)", None),
            ("50;70", None),
            ("0", None),
            ("500", None),
            ("sign", None),
            ("ü|", None),
        ] {
            assert_eq!(parse_limit(value), expected, "{value}");
        }
    }

    #[test]
    fn lanes_count_when_they_agree() {
        let limits = |tags: &[(&'static str, &'static str)]| {
            let tags = tags.iter().copied().chain([("highway", "primary")]);
            super::road(&tags.collect()).unwrap().limits
        };
        let kmh = |kmh| Some(Limit::Kmh(kmh));
        assert_eq!(limits(&[("maxspeed:lanes", "70|70|70")]), [kmh(70); 2]);
        assert_eq!(limits(&[("maxspeed:lanes", "70|70|50")]), [None; 2]);
        assert_eq!(limits(&[("maxspeed:lanes", "70||70")]), [None; 2]);
        let both = [("maxspeed", "90"), ("maxspeed:lanes", "70|70")];
        assert_eq!(limits(&both), [kmh(90); 2]);
        let forward = [("maxspeed:lanes:forward", "70|70")];
        assert_eq!(limits(&forward), [kmh(70), None]);
    }

    #[test]
    fn a_limit_for_motorcycles_comes_first() {
        let limits = |tags: &[(&'static str, &'static str)]| {
            let road = [("highway", "primary"), ("maxspeed", "100")];
            super::road(&tags.iter().copied().chain(road).collect())
                .unwrap()
                .limits
        };
        let kmh = |kmh| Some(Limit::Kmh(kmh));
        assert_eq!(limits(&[("maxspeed:motorcycle", "70")]), [kmh(70); 2]);
        let forward = [("maxspeed:motorcycle:forward", "70")];
        assert_eq!(limits(&forward), [kmh(70), kmh(100)]);
        for value in ["45;50", "implicit", "no"] {
            assert_eq!(limits(&[("maxspeed:motorcycle", value)]), [kmh(100); 2]);
        }
    }

    #[test]
    fn the_law_of_a_region_before_that_of_its_country() {
        let road = |tags: &[(&'static str, &'static str)]| {
            super::road(&tags.iter().copied().collect()).unwrap()
        };
        let primary = road(&[("highway", "primary")]);
        for (code, zone, expected) in [
            ("BE-VLG", Zone::Rural, Some(Some(70))),
            ("BE-WAL", Zone::Rural, Some(Some(90))),
            ("FR-GES", Zone::Rural, Some(Some(80))),
            ("GB-ENG", Zone::Urban, Some(Some(48))),
            ("DE", Zone::Motorway, Some(None)),
            ("AR", Zone::Rural, None),
        ] {
            let law = Country::from_code(code).unwrap();
            assert_eq!(law.legal_limit(zone, &primary), expected, "{code}");
        }
        assert!(Country::from_code("XX").is_none());
        // Cardiff is in Wales, which has a law of its own.
        let is_inherited = |code| Country::from_code(code).unwrap().is_inherited;
        assert!(is_inherited("GB-CRF") && !is_inherited("GB-WLS"));
    }

    #[test]
    fn names_the_dash_can_draw() {
        let name =
            |tags: &[(&'static str, &'static str)]| latin_name(&tags.iter().copied().collect());
        assert_eq!(
            name(&[("name", "Đường Láng"), ("name:en", "Lang")]),
            Some("Đường Láng")
        );
        assert_eq!(
            name(&[("name", "銀座"), ("name:ja_rm", "Ginza")]),
            Some("Ginza")
        );
        assert_eq!(
            name(&[("name", "Αθήνα"), ("name:en", "Athens")]),
            Some("Athens")
        );
        assert_eq!(name(&[("name", "Москва")]), None);
    }

    #[test]
    fn a_way_drawn_against_its_traffic_swaps_its_limits() {
        let tags = Tags::from([
            ("highway", "primary"),
            ("oneway", "-1"),
            ("maxspeed", "70"),
            ("maxspeed:backward", "50"),
            ("maxspeed:conditional", "30 @ wet"),
        ]);
        let road = road(&tags).unwrap();
        assert!(road.oneway && road.reversed);
        assert_eq!(road.limits, [Some(Limit::Kmh(50)), Some(Limit::Kmh(70))]);
    }
}
