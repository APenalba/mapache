//! What the Google Maps page asks for, and its answers: nested lists without names, where any item may be
//! missing. Indexing a `Value` out of range gives null instead of a panic.

use super::bend::Line;
use super::{Trip, get_as, position};
use crate::geo::{LatLon, World};
use crate::http::{Failure, Request, Response, escape};
use crate::lang::{Lang, is_latin};
use crate::route::{Maneuver, Place, Route, Traffic, TrafficSpan, Turn};
use serde_json::Value;

fn get(url: String) -> Request {
    get_as("Mozilla/5.0", url)
}

/// A group of the `pb` parameter: it announces how many items it holds, those of inner groups included.
fn group(field: u8, items: &str) -> String {
    format!("!{field}m{}{items}", items.matches('!').count())
}

pub fn directions(trip: &Trip) -> Request {
    let end = |at: LatLon| {
        let position = group(3, &format!("!3d{:.7}!4d{:.7}", at.lat, at.lon));
        group(1, &(position + "!6e2"))
    };
    let mut roads = String::new();
    if trip.avoid.motorways {
        roads += "!1b1";
    }
    if trip.avoid.tolls {
        roads += "!2b1";
    }
    let mut options = String::new();
    if !roads.is_empty() {
        options += &group(2, &roads);
    }
    if trip.avoid.ferries {
        options += "!7b1";
    }
    // The route's line, then "by car" with the flags the page always sends: without them there is no route.
    options += "!14b1";
    options += &group(20, "!1e0!2e3!5e2!6b1!14b1");
    let pb = end(trip.from) + &end(trip.to) + &group(6, &options);
    get(format!(
        "https://www.google.com/maps/preview/directions?hl={}&pb={}",
        trip.lang.code(),
        escape(&pb)
    ))
}

/// The part of the world to prefer, 20 km across.
fn view(near: LatLon) -> String {
    let span = group(1, &format!("!1d20000!2d{:.3}!3d{:.3}", near.lon, near.lat));
    group(4, &(span + "!2m0" + &group(3, "!1i1024!2i768") + "!4f13.1")) + "!7i20!10b1"
}

pub fn suggest(text: &str, near: LatLon, lang: Lang) -> Request {
    let cursor = text.encode_utf16().count();
    get(format!(
        "https://www.google.com/s?tbm=map&ie=UTF-8&oe=UTF-8&gs_ri=maps&suggest=p&hl={}&q={}&pb={}",
        lang.code(),
        escape(text),
        escape(&format!("!2i{cursor}{}", view(near)))
    ))
}

pub fn search(text: &str, near: Option<LatLon>, lang: Lang) -> Request {
    let view = near
        .map(|near| format!("&pb={}", escape(&view(near))))
        .unwrap_or_default();
    get(format!(
        "https://www.google.com/search?tbm=map&ie=UTF-8&oe=UTF-8&hl={}&q={}{view}",
        lang.code(),
        escape(text)
    ))
}

fn parse(response: &Response) -> Result<Value, Failure> {
    let landed = response.header("location").unwrap_or(&response.url);
    if landed.contains("//consent.google.") || landed.contains("/sorry/") {
        return Err(Failure::Refused);
    }
    let body = response.success()?;
    let json = body
        .strip_prefix(b")]}'")
        .ok_or(Failure::Unexpected("not the usual JSON"))?;
    // Some answers say they are Latin-1, and there every byte is one character.
    let json = match std::str::from_utf8(json) {
        Ok(json) => json.into(),
        Err(_) => json.iter().copied().map(char::from).collect::<String>(),
    };
    serde_json::from_str(&json).map_err(|_| Failure::Unexpected("damaged JSON"))
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// A length no longer than a trip can be.
fn metres(value: &Value) -> Option<f32> {
    let metres = value.as_f64()?;
    (0.0..1e7).contains(&metres).then_some(metres as f32)
}

fn lat_lon(value: &Value) -> Option<LatLon> {
    position(value[2].as_f64()?, value[3].as_f64()?)
}

/// Rows without a feature id are only words to search for, and their coordinates may be the middle of
/// the country.
pub fn suggestions(response: &Response) -> Result<Vec<Place>, Failure> {
    let root = parse(response)?;
    if !root[0].is_array() {
        return Err(Failure::Unexpected("suggestions"));
    }
    let place = |row: &Value| {
        let row = &row[22];
        row[13][0][0].as_str()?;
        Some(Place {
            name: row[1][0].as_str()?.into(),
            detail: text(&row[2][0]).into(),
            position: lat_lon(&row[11])?,
        })
    };
    let rows = items(&root[0][1]);
    if !rows.is_empty() && rows.iter().all(|row| row[22][1][0].as_str().is_none()) {
        return Err(Failure::Unexpected("suggestions"));
    }
    Ok(rows.iter().filter_map(place).collect())
}

pub fn found(response: &Response) -> Result<Vec<Place>, Failure> {
    let root = parse(response)?;
    if !root[0].is_array() {
        return Err(Failure::Unexpected("search results"));
    }
    let place = |row: &Value| {
        let row = &row[14];
        Some(Place {
            name: row[11].as_str()?.into(),
            detail: text(&row[39]).into(),
            position: lat_lon(&row[9])?,
        })
    };
    // A list begins with a row that is not a place.
    let rows = items(&root[0][1]);
    let places: Vec<_> = rows.iter().filter_map(place).collect();
    if places.is_empty() && rows.iter().any(|row| row[14].is_array()) {
        return Err(Failure::Unexpected("search results"));
    }
    Ok(places)
}

pub fn routes(response: &Response) -> Result<Vec<Route>, Failure> {
    let root = parse(response)?;
    let answer = &root[0];
    let state = answer[3]
        .as_u64()
        .ok_or(Failure::Unexpected("directions state"))?;
    let found = items(&answer[1]);
    if found.is_empty() {
        return match state {
            0 => Err(Failure::Unexpected("routes")),
            _ => Ok(Vec::new()),
        };
    }
    let mut routes = Vec::new();
    let mut failure = None;
    for (i, found) in found.iter().enumerate() {
        match route(found, &answer[7][i]) {
            Ok(route) => routes.push(route),
            Err(error) => failure = failure.or(Some(error)),
        }
    }
    match failure {
        Some(failure) if routes.is_empty() => Err(failure),
        _ => Ok(routes),
    }
}

fn route(found: &Value, line: &Value) -> Result<Route, Failure> {
    let about = &found[0];
    let points = points(line).ok_or(Failure::Unexpected("route line"))?;
    let along_m = Route::measure(&points);
    let length_m = along_m.last().copied().unwrap_or_default();
    let duration = about[10][0][0].as_f64().or(about[3][0].as_f64());
    let duration_s = duration.ok_or(Failure::Unexpected("duration"))? as u32;
    let stated_m = metres(&about[2][0])
        .filter(|m| *m >= 1.0)
        .ok_or(Failure::Unexpected("route length"))?;
    if !agree(length_m, stated_m) {
        return Err(Failure::Unexpected("route length"));
    }
    // Google measures the same line a few metres longer or shorter than we do.
    let scale = length_m / stated_m;

    let maneuvers = maneuvers(&found[1], &points, &along_m, scale)?;
    Ok(Route {
        summary: text(&about[1]).into(),
        traffic: traffic(items(&found[3][0]), scale, length_m),
        duration_s,
        maneuvers,
        points,
        along_m,
    })
}

/// Whether two measures of the same line are close enough, with room for rounding in a short one.
fn agree(a_m: f32, b_m: f32) -> bool {
    (a_m - b_m).abs() < 50.0 + a_m * 0.05
}

/// Latitudes and longitudes in 1e-7 degrees, each value the difference from the one before.
fn points(line: &Value) -> Option<Vec<World>> {
    let (lats, lons) = (items(&line[0]), items(&line[1]));
    if lats.len() < 2 || lats.len() != lons.len() {
        return None;
    }
    let (mut lat, mut lon) = (0i64, 0i64);
    let point = |(d_lat, d_lon): (&Value, &Value)| {
        lat = lat.checked_add(d_lat.as_i64()?)?;
        lon = lon.checked_add(d_lon.as_i64()?)?;
        Some(position(lat as f64 / 1e7, lon as f64 / 1e7)?.to_world())
    };
    lats.iter().zip(lons).map(point).collect()
}

/// Each row says how the traffic is from there to the next row.
fn traffic(rows: &[Value], scale: f32, length_m: f32) -> Vec<TrafficSpan> {
    let start = |row: &Value| Some((metres(&row[0])? * scale).min(length_m));
    let mut spans: Vec<TrafficSpan> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let level = match row[3].as_u64() {
            Some(3) => Traffic::Slow,
            Some(1 | 2) => Traffic::Jam,
            _ => continue,
        };
        let to_m = rows.get(i + 1).map_or(Some(length_m), start);
        let (Some(from_m), Some(to_m)) = (start(row), to_m) else {
            continue;
        };
        let end_m = spans.last().map_or(0.0, |last| last.to_m);
        if to_m <= from_m || from_m < end_m {
            continue;
        }
        match spans.last_mut() {
            Some(last) if last.level == level && last.to_m == from_m => last.to_m = to_m,
            _ => spans.push(TrafficSpan {
                from_m,
                to_m,
                level,
            }),
        }
    }
    spans
}

fn maneuvers(
    legs: &Value,
    points: &[World],
    along_m: &[f32],
    scale: f32,
) -> Result<Vec<Maneuver>, Failure> {
    let line = Line::new(points, along_m);
    let length_m = along_m.last().copied().unwrap_or_default();
    let steps = items(legs)
        .iter()
        .flat_map(|leg| items(&leg[1]))
        .flat_map(|visual_group| items(&visual_group[1]));

    let mut maneuvers = Vec::new();
    let mut expected_m = 0.0;
    let mut previous = 0;
    let mut missed = 0;
    for step in steps {
        let step_m = metres(&step[0][2][0]).ok_or(Failure::Unexpected("step length"))? * scale;
        let start = lat_lon(&step[0][7][2]).map(LatLon::to_world);
        let vertex = start.and_then(|start| vertex(start, expected_m, previous, points, along_m));
        let at_m = vertex.map_or(expected_m, |i| along_m[i]).min(length_m);
        previous = vertex.unwrap_or(previous);
        expected_m = at_m + step_m;

        let step = Step::read(step);
        let turn = match maneuvers.is_empty() {
            true => Turn::Depart,
            false => step.turn(&line, at_m, expected_m),
        };
        // Taken for "straight on", which nobody announces.
        if turn == Turn::Straight && !step.has_known_icon() {
            let bend = line.bend(at_m, at_m);
            missed += usize::from(bend.is_some_and(|bend| bend.abs() > 30.0));
        }
        let (road, is_direction) = step.road(turn);
        maneuvers.push(Maneuver {
            along_m: at_m,
            turn,
            road,
            is_direction,
            exit: step.motorway_exit(),
        });
    }
    if maneuvers.is_empty() {
        return Err(Failure::Unexpected("steps"));
    }
    // Entering a square may come without an icon, but that is one step in many.
    if missed * 4 > maneuvers.len() {
        return Err(Failure::Unexpected("step icons"));
    }
    if !agree(length_m, expected_m) {
        return Err(Failure::Unexpected("step lengths"));
    }
    maneuvers.push(Maneuver {
        along_m: length_m,
        turn: Turn::Arrive,
        road: String::new(),
        is_direction: false,
        exit: None,
    });
    Ok(maneuvers)
}

/// The point of the line where a step starts. The line may pass there twice, so only the stretch where
/// the lengths of the steps put it counts.
fn vertex(
    start: World,
    expected_m: f32,
    previous: usize,
    points: &[World],
    along_m: &[f32],
) -> Option<usize> {
    const MARGIN_M: f32 = 60.0;
    let first = along_m.partition_point(|m| *m < expected_m - MARGIN_M);
    let end = along_m.partition_point(|m| *m <= expected_m + MARGIN_M);
    (first.max(previous)..end)
        .map(|i| (i, points[i].distance_to(start)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, metres)| *metres < 20.0)
        .map(|(i, _)| i)
}

/// One step's instruction. The icon is always there, the markup in about half of the steps.
struct Step<'a> {
    icon: &'a str,
    markup: &'a str,
    /// The sentence, cut where its formatting changes.
    pieces: &'a [Value],
}

fn is_name(piece: &Value) -> bool {
    piece[0] == 2 && piece[1][1] == 1
}

impl<'a> Step<'a> {
    fn read(step: &'a Value) -> Self {
        Self {
            icon: text(&step[2][1]).rsplit("dir-tt-").next().unwrap_or(""),
            markup: text(&step[0][1]),
            pieces: items(&step[0][14]),
        }
    }

    fn has_known_icon(&self) -> bool {
        ["straight", "merge", "ferry", "left", "right"]
            .iter()
            .any(|word| self.icon.contains(word))
    }

    fn turn(&self, line: &Line, at_m: f32, end_m: f32) -> Turn {
        let left = self.icon.ends_with("left");
        let side = |to_left, to_right| if left { to_left } else { to_right };
        let has = |word| self.icon.contains(word);
        if has("roundabout") {
            return self.roundabout(line, at_m, end_m);
        }
        if has("merge") {
            return self.merge(line, at_m);
        }
        if has("ferry") {
            return Turn::Ferry;
        }
        if !left && !self.icon.ends_with("right") {
            return Turn::Straight;
        }
        if has("uturn") || has("u-turn") {
            side(Turn::UTurnLeft, Turn::UTurnRight)
        } else if has("ramp") {
            side(Turn::ExitLeft, Turn::ExitRight)
        } else if has("keep") || has("fork") || self.says_keep() {
            side(Turn::KeepLeft, Turn::KeepRight)
        } else if has("slight") {
            side(Turn::SlightLeft, Turn::SlightRight)
        } else if has("sharp") {
            side(Turn::SharpLeft, Turn::SharpRight)
        } else {
            side(Turn::Left, Turn::Right)
        }
    }

    /// "Keep left" comes with the icon of a turn, and without markup only the sentence tells.
    fn says_keep(&self) -> bool {
        self.markup.contains("type='KEEP'")
            || self
                .words()
                .any(|word| matches!(word.as_str(), "keep" | "mantente" | "mantenerte"))
    }

    /// Joining a road has one icon for all sides. Without a side it is just merging.
    fn merge(&self, line: &Line, at_m: f32) -> Turn {
        let markup = between(self.markup, "side='", "'").map(|side| side == "LEFT");
        let words = || {
            self.words().find_map(|word| match word.as_str() {
                "left" => Some(true),
                "right" => Some(false),
                word if word.starts_with("izquierd") => Some(true),
                word if word.starts_with("derech") => Some(false),
                _ => None,
            })
        };
        let bend = || {
            let bend = line.bend(at_m, at_m).filter(|bend| bend.abs() > 25.0);
            bend.map(|bend| bend < 0.0)
        };
        let left = markup.or_else(words).or_else(bend);
        left.map_or(Turn::Merge, |left| line.ramp(at_m, left))
    }

    /// The sentence without the names of roads and places.
    fn words(&self) -> impl Iterator<Item = String> {
        let plain = self.pieces.iter().filter(|piece| !is_name(piece));
        plain
            .flat_map(|piece| text(&piece[1][0]).split(|c: char| !c.is_alphabetic()))
            .map(str::to_lowercase)
    }

    fn roundabout(&self, line: &Line, at_m: f32, end_m: f32) -> Turn {
        const ORDINALS: [&str; 10] = [
            "FIRST", "SECOND", "THIRD", "FOURTH", "FIFTH", "SIXTH", "SEVENTH", "EIGHTH", "NINTH",
            "TENTH",
        ];
        let ordinal = between(self.markup, "<exit number='", "'");
        let exit = ordinal.and_then(|word| ORDINALS.iter().position(|o| *o == word));
        // Entering and leaving are separate steps when a stop lies in the circle.
        let whole = !self.markup.contains("'ROUNDABOUT_EXIT'");
        // The icon has the side of the road in that country. A small circle does not show it so well.
        let clockwise = match self.icon.rsplit('-').next() {
            Some("left") => true,
            Some("right") => false,
            _ => line.goes_clockwise(at_m, end_m).unwrap_or(false),
        };
        let out_m = line.roundabout_exit(at_m, end_m, clockwise);
        let degrees = out_m
            .filter(|_| whole && at_m > 15.0)
            .and_then(|out_m| line.bend(at_m, out_m));
        Turn::Roundabout {
            exit: exit.map(|i| i as u8 + 1),
            degrees: degrees.map(|degrees| degrees.round() as i16),
            clockwise,
        }
    }

    /// "9", or the ordinal in a roundabout, as the sentence shows it.
    fn exit_label(&self) -> Option<&'a str> {
        // With attributes or without, and inside of an <exitlist>.
        let mut exits = self.markup.split("<exit").skip(1);
        let exit = exits.find(|exit| exit.starts_with([' ', '>']))?;
        between(exit, ">", "</exit>")
    }

    fn motorway_exit(&self) -> Option<String> {
        if self.markup.contains("<exit number=") {
            return None;
        }
        let label = self.exit_label()?;
        // Germany adds the name: "2-Trier-Ehrang".
        let number = match label.split_once('-') {
            Some((number, name)) if !name.starts_with(|c: char| c.is_ascii_digit()) => number,
            _ => label,
        };
        Some(number.trim().into()).filter(|number: &String| !number.is_empty())
    }

    /// The first highlighted name, once past the road the rider is already on ("X turns left onto Y"),
    /// the roundabout's own name and the exit's number. With whether it is a direction on a sign.
    fn road(&self, turn: Turn) -> (String, bool) {
        let label = self.exit_label().and_then(|label| {
            let is_label = |p: &Value| is_name(p) && text(&p[1][0]) == label;
            self.pieces.iter().position(is_label)
        });
        let pieces = match label {
            Some(label) => &self.pieces[label + 1..],
            None => {
                let current = self.pieces.iter().take_while(|p| is_name(p)).count();
                &self.pieces[current..]
            }
        };
        let before = pieces.iter().take_while(|p| !is_name(p)).last();
        let words = before.map_or("", |piece| text(&piece[1][0]).trim_end());
        let is_direction = words.ends_with("dirección") || words.ends_with("toward");
        // One name may come in several pieces: "Avenue de l", "'", "Aéroport". After a bar comes
        // another one for the same road: "首都高速3号渋谷線/Route 3".
        let mut names = vec![String::new()];
        for piece in pieces.iter().skip_while(|p| !is_name(p)) {
            let words = text(&piece[1][0]);
            match names.last_mut() {
                Some(name) if is_name(piece) => name.extend(words.chars().filter(is_visible)),
                _ if words == "/" => names.push(String::new()),
                _ => break,
            }
        }
        let known = names.iter().position(|name| is_latin(name));
        let name = names.swap_remove(known.unwrap_or(0));
        let compass_point = turn == Turn::Depart && name.starts_with(char::is_lowercase);
        let name = if compass_point { String::new() } else { name };
        (name, is_direction)
    }
}

/// Arabic and Hebrew names bring marks for the direction of writing, which the dash would draw.
fn is_visible(character: &char) -> bool {
    !matches!(character, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn between<'a>(text: &'a str, before: &str, after: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(before)?;
    let (found, _) = rest.split_once(after)?;
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Metz to Nancy, without the parts nobody reads here.
    const SAMPLE: &str = include_str!("google_sample.json");

    fn answer(body: impl Into<Vec<u8>>) -> Response {
        Response {
            status: 200,
            body: body.into(),
            ..Response::default()
        }
    }

    fn sample() -> Route {
        routes(&answer(SAMPLE)).unwrap().remove(0)
    }

    /// A bend of `degrees` in the middle of 200 m.
    fn corner(degrees: f64) -> Vec<World> {
        let start = LatLon::new(49.6, 0.13).to_world();
        let corner = start.moved_by(0.0, -100.0);
        let (east, north) = degrees.to_radians().sin_cos();
        vec![start, corner, corner.moved_by(east * 100.0, -north * 100.0)]
    }

    fn turn_at(degrees: f64, icon: &str, markup: &str, sentence: &str) -> Turn {
        let points = corner(degrees);
        let along_m = Route::measure(&points);
        let pieces = serde_json::json!([[1, [sentence]], [2, ["Right Keep Rd", 1]]]);
        let step = Step {
            icon,
            markup,
            pieces: items(&pieces),
        };
        step.turn(&Line::new(&points, &along_m), 100.0, 200.0)
    }

    #[test]
    fn joining_a_road_has_a_side_only_when_something_tells() {
        let lanes = "Usa los 2 carriles izquierdos para tomar la rampa hacia ";
        for (degrees, markup, sentence, turn) in [
            (5.0, "<turn side='LEFT'>x</turn>", "", Turn::SlightLeft),
            (5.0, "", lanes, Turn::SlightLeft),
            (
                5.0,
                "",
                "Use the right 2 lanes to merge onto ",
                Turn::SlightRight,
            ),
            (65.0, "", "Merge onto ", Turn::Right),
            (5.0, "", "Merge onto ", Turn::Merge),
        ] {
            assert_eq!(
                turn_at(degrees, "merge", markup, sentence),
                turn,
                "{sentence}"
            );
        }
    }

    #[test]
    fn an_exit_is_its_number_and_where_it_leads() {
        let pieces = serde_json::json!([
            [2, ["Toma la salida "]],
            [2, ["16", 1]],
            [2, [" hacia "]],
            [2, ["Aeropuerto", 1]]
        ]);
        for tag in ["<exit>", "<exit lang='es'>"] {
            let step = Step {
                icon: "ramp-right",
                markup: &format!("<exitlist>{tag}16</exit></exitlist>"),
                pieces: items(&pieces),
            };
            assert_eq!(step.motorway_exit().as_deref(), Some("16"));
            assert_eq!(step.road(Turn::ExitRight).0, "Aeropuerto");
        }
    }

    #[test]
    fn a_road_has_the_name_the_rider_can_read() {
        for (names, road) in [
            (vec!["首都高速3号渋谷線", "/", "Route 3"], "Route 3"),
            (vec!["玉川通り", "/", "国道246号"], "玉川通り"),
            (
                vec!["Rue de l", "'", "Aéroport", "/", "N7"],
                "Rue de l'Aéroport",
            ),
            (vec!["\u{202b}الهرم\u{202c}\u{200e}"], "الهرم"),
        ] {
            let name = |text: &&str| match *text {
                "/" => serde_json::json!([1, [text]]),
                _ => serde_json::json!([2, [text, 1]]),
            };
            let mut pieces = vec![serde_json::json!([1, ["Merge onto "]])];
            pieces.extend(names.iter().map(name));
            let step = Step {
                icon: "merge",
                markup: "",
                pieces: &pieces,
            };
            assert_eq!(step.road(Turn::Merge).0, road);
        }
    }

    #[test]
    fn a_fork_is_not_a_turn() {
        let lanes = "Usa los 2 carriles izquierdos y mantente a la izquierda hacia ";
        assert_eq!(turn_at(-30.0, "turn-left", "", lanes), Turn::KeepLeft);
        assert_eq!(
            turn_at(-80.0, "turn-left", "", "Turn left onto "),
            Turn::Left
        );
    }

    #[test]
    fn rows_of_words_are_no_places_and_unreadable_rows_a_failure() {
        let row = |row: &str| answer(format!(")]}}'\n[[\"\",[[{}{row}]]]]", "null,".repeat(22)));
        let words = row(r#"[null,["petrol station"],null]"#);
        assert_eq!(suggestions(&words), Ok(Vec::new()));
        assert!(suggestions(&row("{}")).is_err());

        let only_heading = answer(")]}'\n[[\"\",[[\"\"]]]]");
        assert_eq!(found(&only_heading), Ok(Vec::new()));
    }

    fn step<'a>(route: &'a Route, road: &str, turn: Turn) -> &'a Maneuver {
        let mut steps = route.maneuvers.iter();
        steps
            .find(|m| m.road == road && m.turn == turn)
            .unwrap_or_else(|| panic!("no {turn:?} to {road} in {:#?}", route.maneuvers))
    }

    #[test]
    fn steps_say_where_to_go_and_by_which_road() {
        let route = sample();
        let fourth = Turn::Roundabout {
            exit: Some(4),
            degrees: Some(143),
            clockwise: false,
        };
        step(&route, "Pass. de Plantières", fourth);
        step(&route, "Av. Foch", Turn::KeepRight);
        step(&route, "A31", Turn::SlightLeft);
        let exit = step(&route, "Nancy-Centre Gare", Turn::ExitRight);
        assert_eq!(exit.exit.as_deref(), Some("20"));

        assert_eq!(route.maneuvers[0].turn, Turn::Depart);
        let arrival = route.maneuvers.last().unwrap();
        assert_eq!(arrival.turn, Turn::Arrive);
        assert_eq!(arrival.along_m, route.length_m());
    }

    /// The queue is on the quay. In Google's own metres it would begin before the corner.
    #[test]
    fn traffic_lies_on_our_measure_of_the_line() {
        let route = sample();
        let quay = step(&route, "Quai Claude le Lorrain", Turn::Right).along_m;
        let [queue] = route.traffic[..] else {
            panic!("{:?}", route.traffic)
        };
        assert_eq!(queue.level, Traffic::Slow);
        assert!((quay..quay + 50.0).contains(&queue.from_m), "{queue:?}");
        assert!((queue.to_m - queue.from_m - 220.0).abs() < 5.0);
    }

    #[test]
    fn a_changed_answer_is_a_failure() {
        for end in (0..SAMPLE.len() - 2).step_by(997) {
            assert!(routes(&answer(&SAMPLE.as_bytes()[..end])).is_err());
        }
        assert!(routes(&answer("<html>")).is_err());
        assert!(routes(&answer(")]}'\n[[[[7]],[[[]]]]]")).is_err());

        let whole: Value = serde_json::from_str(&SAMPLE[4..]).unwrap();
        let without = |path: &str| {
            let mut changed = whole.clone();
            *changed.pointer_mut(path).unwrap() = Value::Null;
            routes(&answer(format!(")]}}'\n{changed}")))
        };
        let failure = |what| Some(Failure::Unexpected(what));
        assert_eq!(without("/0/7").err(), failure("route line"));
        assert_eq!(without("/0/1/0/1").err(), failure("steps"));

        let without_icons = SAMPLE.replace("dir-tt-", "");
        let without_icons = without_icons
            .replace("turn-", "")
            .replace("left", "")
            .replace("right", "");
        assert!(routes(&answer(without_icons)).is_err());
        assert!(without("/0/1/0/3").is_ok_and(|routes| routes[0].traffic.is_empty()));
    }

    #[test]
    fn a_page_asking_for_consent_is_a_refusal() {
        let mut page = answer("<html>");
        page.url = "https://consent.google.com/m?continue=https://www.google.com/".into();
        assert_eq!(routes(&page).err(), Some(Failure::Refused));
    }
}
