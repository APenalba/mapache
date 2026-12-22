//! What OpenStreetMap tags mean for a rider.

use std::collections::HashMap;
use trazada_core::map::{AreaKind, PlaceKind, RoadClass};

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
    let both = limit("maxspeed");
    let mut limits = ["maxspeed:forward", "maxspeed:backward"].map(|key| limit(key).or(both));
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
        limits,
        name: text("name").to_owned(),
        reference: text("ref").split(';').next().unwrap_or("").to_owned(),
        reversed,
    })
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
    (5.0..=150.0)
        .contains(&kmh)
        .then(|| Limit::Kmh(kmh.round() as u8))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Country {
    Luxembourg,
    France,
    Belgium,
    Germany,
    Spain,
}

impl Country {
    /// From an ISO 3166 code, of the country or one of its regions.
    pub fn from_code(code: &str) -> Option<Self> {
        match code.get(..2)? {
            "LU" => Some(Self::Luxembourg),
            "FR" => Some(Self::France),
            "BE" => Some(Self::Belgium),
            "DE" => Some(Self::Germany),
            "ES" => Some(Self::Spain),
            _ => None,
        }
    }

    /// The legal limit where no sign says otherwise. `Some(None)` where there is none.
    pub fn legal_limit(self, zone: Zone, road: &RoadTags) -> Option<Option<u8>> {
        use Country::*;
        // The law allows full speed on a slip road, but no rider would call that its limit.
        if road.class == RoadClass::Service || (road.link && zone != Zone::Urban) {
            return None;
        }
        let expressway = road.motorroad && road.oneway;
        Some(match (zone, self) {
            (Zone::Living, Germany) => Some(7),
            (Zone::Living, _) => Some(20),
            // One lane each way means 30, and those with more are seldom small streets.
            (Zone::Urban, Spain) if road.class == RoadClass::Minor => Some(30),
            (Zone::Urban, _) => Some(50),
            (Zone::Motorway, Germany) => None,
            (Zone::Motorway, Belgium | Spain) => Some(120),
            (Zone::Motorway, _) => Some(130),
            (Zone::Rural, Germany) if expressway => None,
            (Zone::Rural, Germany) => Some(100),
            (Zone::Rural, France) if expressway => Some(110),
            (Zone::Rural, France) => Some(80),
            (Zone::Rural, Belgium) if expressway => Some(120),
            (Zone::Rural, Spain) if expressway => Some(100),
            (Zone::Rural, Belgium | Luxembourg | Spain) => Some(90),
        })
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
