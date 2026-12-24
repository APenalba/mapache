//! Text shared from another map app: usually a name, an address and a link.

use super::{get, position};
use crate::geo::LatLon;
use crate::http::{Failure, Request, Response};
use crate::route::Place;

#[derive(Clone, Debug, PartialEq)]
pub enum Shared {
    /// The name is empty when the link holds only a position.
    Place(Place),
    /// The link names the place without saying where it is.
    Search { text: String, near: Option<LatLon> },
    /// A short link. Give the answer to [`expanded`], whether or not redirects were followed.
    Expand(Request),
}

/// The destination in a shared text, or None if there is no link of a known map in it.
pub fn read(text: &str) -> Option<Shared> {
    // Far more than any app shares.
    if text.len() > 8_192 {
        return None;
    }
    text.split_whitespace().find_map(|word| {
        let lower = word.to_ascii_lowercase();
        let schemes = ["https://", "http://", "geo:"];
        let start = schemes
            .iter()
            .filter_map(|scheme| lower.find(scheme))
            .min()?;
        link(&word[start..])
    })
}

pub fn expanded(response: &Response) -> Result<Shared, Failure> {
    let long = response.header("location").unwrap_or(&response.url);
    if let Some(shared) = link(long)
        && (response.header("location").is_some() || !matches!(shared, Shared::Expand(_)))
    {
        return Ok(shared);
    }
    response.success()?;
    Err(Failure::Unexpected("where a short link leads"))
}

fn link(link: &str) -> Option<Shared> {
    link_to(&behind_consent(link).unwrap_or_else(|| link.into()))
}

/// Where a page that asks for consent goes on to.
fn behind_consent(link: &str) -> Option<String> {
    let (_, address) = link.split_once("://")?;
    let (address, query) = address.split_once('?')?;
    let host = address.split('/').next()?.to_ascii_lowercase();
    is_google(host.strip_prefix("consent.")?).then_some(())?;
    Query(query).get("continue")
}

fn link_to(link: &str) -> Option<Shared> {
    if link
        .get(..4)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("geo:"))
    {
        let uri = link.get(4..)?;
        return geo(uri);
    }
    let link = link.trim_end_matches(['.', ',', ';', '!', ')', '>', '"', '\'']);
    let (_, address) = link.split_once("://")?;
    let address = address.split('#').next()?;
    let (address, query) = address.split_once('?').unwrap_or((address, ""));
    let (host, path) = address.split_once('/').unwrap_or((address, ""));
    let host = host.to_ascii_lowercase();
    let is_short = match host.as_str() {
        "maps.app.goo.gl" | "goo.gl" | "maps.apple" | "share.google" => true,
        "maps.apple.com" => path.starts_with("p/"),
        _ => false,
    };
    if is_short {
        // Never in the clear, even if the link was written so.
        let (_, address) = link.split_once("://")?;
        return Some(Shared::Expand(get(format!("https://{address}"))));
    }
    let site = ["www.", "maps.", "ul."]
        .iter()
        .find_map(|prefix| host.strip_prefix(prefix))
        .unwrap_or(&host);
    let query = Query(query);
    match site {
        "apple.com" if host == "maps.apple.com" => apple(&query),
        "waze.com" => waze(path, &query),
        _ if is_google(site) => google(path, &query),
        _ => None,
    }
}

/// `google.` and a country's ending: "com", "lu", "co.uk".
fn is_google(site: &str) -> bool {
    site.strip_prefix("google.").is_some_and(|ending| {
        ending.split('.').count() <= 2
            && ending.split('.').all(|part| {
                matches!(part.len(), 2 | 3) && part.bytes().all(|b| b.is_ascii_lowercase())
            })
    })
}

fn google(path: &str, query: &Query) -> Option<Shared> {
    let path = path.strip_prefix("maps").unwrap_or(path);
    let path = path.strip_prefix('/').unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    let is_view = |part: &&str| part.starts_with('@') || part.starts_with("data=");
    let split = parts.iter().position(is_view).unwrap_or(parts.len());
    let (mut names, view) = parts.split_at(split);
    if view.is_empty()
        && let [before @ .., ""] = names
    {
        names = before;
    }
    let data = view.iter().find_map(|part| part.strip_prefix("data="));
    let data = decode(data.unwrap_or_default());
    // Only the middle of the screen, which may be far from the place.
    let centre = view.iter().find_map(|part| part.strip_prefix('@'));
    let centre = centre.map(decode).and_then(|centre| {
        let mut numbers = centre.split(',');
        coordinates(&format!("{},{}", numbers.next()?, numbers.next()?))
    });
    let centre = centre.or_else(|| {
        ["ll", "center"]
            .iter()
            .find_map(|key| coordinates(&query.get(key)?))
    });

    let (name, pin) = match names.first() {
        Some(&"dir") if names.len() > 2 => (decode(names.last()?), destination(&data)),
        Some(&"place") => (decode(names.get(1).unwrap_or(&"")), pin(&data)),
        Some(&"search") if names.len() > 1 => (decode(names[1]), None),
        _ => (String::new(), pin(&data)),
    };
    if let Some(at) = pin {
        return Some(place(&name, at));
    }
    let wanted = ["destination", "daddr", "q", "query"]
        .iter()
        .find_map(|key| query.get(key));
    let is_directions = names.first() == Some(&"dir");
    let wanted = wanted.or(Some(name)).filter(|text| !text.is_empty());
    match wanted {
        Some(text) => labelled(&text).or(Some(Shared::Search { text, near: centre })),
        // The view of a route says nothing about where it ends.
        None if is_directions => None,
        None => Some(place("", centre?)),
    }
}

/// `!3d<lat>!4d<lon>`: the pin of a place.
fn pin(data: &str) -> Option<LatLon> {
    let mut items = data.split('!').peekable();
    let mut pin = None;
    while let Some(item) = items.next() {
        let lat = item.strip_prefix("3d");
        let lon = items.peek().and_then(|next| next.strip_prefix("4d"));
        if let (Some(lat), Some(lon)) = (lat, lon) {
            pin = coordinates(&format!("{lat},{lon}")).or(pin);
        }
    }
    pin
}

/// The end of a directions link. Each stop is a group `!1m<items>` holding `!2m2!1d<lon>!2d<lat>` if its
/// position is known; the last one may lack it, and then no other stop's position will do.
fn destination(data: &str) -> Option<LatLon> {
    let items: Vec<&str> = data.split('!').skip(1).collect();
    let mut rest = items.as_slice();
    while let [outer, inner @ ..] = rest
        && outer.starts_with("4m")
    {
        rest = inner;
    }
    let mut last: &[&str] = &[];
    while let [head, tail @ ..] = rest {
        let Some((field, count)) = head.split_once('m') else {
            rest = tail;
            continue;
        };
        let (group, after) = tail.split_at_checked(count.parse().ok()?)?;
        if field == "1" {
            last = group;
        }
        rest = after;
    }
    let position = last.iter().position(|item| *item == "2m2")?;
    let lon = last.get(position + 1)?.strip_prefix("1d")?;
    let lat = last.get(position + 2)?.strip_prefix("2d")?;
    coordinates(&format!("{lat},{lon}"))
}

fn apple(query: &Query) -> Option<Shared> {
    let name = query.get("name").or(query.get("q")).or(query.get("query"));
    let at = ["coordinate", "ll"]
        .iter()
        .find_map(|key| coordinates(&query.get(key)?));
    let ends = ["destination", "daddr"];
    if let Some(end) = ends.iter().find_map(|key| query.get(key)) {
        return labelled(&end).or(Some(Shared::Search {
            text: end,
            near: None,
        }));
    }
    match (at, name.or(query.get("address"))) {
        (Some(at), Some(name)) if coordinates(&name).is_none() => Some(place(&name, at)),
        (Some(at), _) => Some(place("", at)),
        (None, Some(text)) => labelled(&text).or(Some(Shared::Search { text, near: None })),
        (None, None) => None,
    }
}

fn waze(path: &str, query: &Query) -> Option<Shared> {
    let to = query.get("to");
    let to = to.as_deref().and_then(|to| to.strip_prefix("ll."));
    let at = to
        .and_then(coordinates)
        .or_else(|| coordinates(&query.get("ll")?))
        .or_else(|| coordinates(&query.get("latlng")?))
        .or_else(|| geohash(path.strip_prefix("ul/h")?));
    let name = query.get("q").unwrap_or_default();
    match at {
        Some(at) => Some(place(&name, at)),
        None if name.is_empty() => None,
        None => labelled(&name).or(Some(Shared::Search {
            text: name,
            near: None,
        })),
    }
}

/// `geo:<lat>,<lon>?q=<lat>,<lon>(<name>)`. With words in `q` the position is only where to look, and
/// often 0,0.
fn geo(uri: &str) -> Option<Shared> {
    let (at, query) = uri.split_once('?').unwrap_or((uri, ""));
    let at = at.split(';').next().and_then(coordinates);
    let at = at.filter(|at| *at != LatLon::new(0.0, 0.0));
    match Query(query).get("q") {
        Some(text) => labelled(&text).or(Some(Shared::Search { text, near: at })),
        None => Some(place("", at?)),
    }
}

fn geohash(text: &str) -> Option<LatLon> {
    const DIGITS: &str = "0123456789bcdefghjkmnpqrstuvwxyz";
    let (mut lat, mut lon) = ((-90.0, 90.0), (-180.0, 180.0));
    let mut is_lon = true;
    let text = text.trim_end_matches('/');
    if text.len() < 5 {
        return None;
    }
    for letter in text.chars() {
        let digit = DIGITS.find(letter.to_ascii_lowercase())?;
        for bit in (0..5).rev() {
            let range: &mut (f64, f64) = if is_lon { &mut lon } else { &mut lat };
            let middle = (range.0 + range.1) / 2.0;
            match digit >> bit & 1 {
                1 => range.0 = middle,
                _ => range.1 = middle,
            }
            is_lon = !is_lon;
        }
    }
    position((lat.0 + lat.1) / 2.0, (lon.0 + lon.1) / 2.0)
}

/// What stands before the first comma is the name, the rest its address.
fn place(name: &str, position: LatLon) -> Shared {
    let (name, detail) = name.split_once(',').unwrap_or((name, ""));
    Shared::Place(Place {
        name: name.trim().into(),
        detail: detail.trim().into(),
        position,
    })
}

/// "48.86,2.35", or "48.86,2.35(Name)".
fn labelled(text: &str) -> Option<Shared> {
    let text = text.strip_prefix("loc:").unwrap_or(text);
    let (at, name) = text.split_once('(').unwrap_or((text, ""));
    let name = name.strip_suffix(')').unwrap_or(name);
    Some(place(name, coordinates(at)?))
}

fn coordinates(text: &str) -> Option<LatLon> {
    let (lat, lon) = text.split_once(',')?;
    let number = |text: &str| {
        let text = text.trim();
        let plain = text
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'.' | b'-' | b'+'));
        text.parse().ok().filter(|_| plain)
    };
    position(number(lat)?, number(lon)?)
}

struct Query<'a>(&'a str);

impl Query<'_> {
    fn get(&self, key: &str) -> Option<String> {
        let mut pairs = self.0.split('&').filter_map(|pair| pair.split_once('='));
        let (_, value) = pairs.find(|(name, value)| *name == key && !value.is_empty())?;
        Some(decode(value))
    }
}

/// Undoes URL escaping. A plus is a space; a real one is written `%2B`.
fn decode(text: &str) -> String {
    let mut decoded = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [byte, tail @ ..] = rest {
        rest = tail;
        let escaped = match (byte, tail) {
            (b'%', [high, low, after @ ..]) => {
                let digit = |b: &u8| char::from(*b).to_digit(16);
                digit(high)
                    .zip(digit(low))
                    .map(|(high, low)| ((high * 16 + low) as u8, after))
            }
            _ => None,
        };
        match escaped {
            Some((byte, after)) => {
                decoded.push(byte);
                rest = after;
            }
            None if *byte == b'+' => decoded.push(b' '),
            None => decoded.push(*byte),
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> (String, f64, f64) {
        match read(text) {
            Some(Shared::Place(place)) => (place.name, place.position.lat, place.position.lon),
            other => panic!("{text}: {other:?}"),
        }
    }

    fn searched(text: &str) -> String {
        match read(text) {
            Some(Shared::Search { text, .. }) => text,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn the_pin_wins_over_the_middle_of_the_map() {
        let link = "Look: https://www.google.com/maps/place/Caf%C3%A9+A%2BB+100%25,+Metz/@49.1,6.1,17z/data=!3m1!4b1!4m6!3m5!1s0x0:0x0!8m2!3d49.1193!4d6.1757!16s%2Fg%2F1";
        assert_eq!(found(link), ("Café A+B 100%".into(), 49.1193, 6.1757));

        let link = "https://www.google.com/maps/place/Porta+Nigra/@49.7,6.6,17z";
        assert_eq!(searched(link), "Porta Nigra");
        let link = "https://maps.google.com/?q=Porta+Nigra,+Trier&ll=49.7,6.6";
        assert_eq!(searched(link), "Porta Nigra, Trier");
        assert_eq!(
            found("https://www.google.lu/maps/@49.7,6.6,15z"),
            (String::new(), 49.7, 6.6)
        );
    }

    #[test]
    fn a_directions_link_leads_to_its_end_and_never_to_its_start() {
        let start = "!1m5!1m1!1s0x1:0x2!2m2!1d6.1757!2d49.1193";
        let end = "!1m5!1m1!1s0x3:0x4!2m2!1d6.6440!2d49.7596";
        let link = |data: &str| {
            format!("https://www.google.com/maps/dir/Metz/Porta+Nigra/@49.4,6.4,10z/data={data}")
        };
        assert_eq!(
            found(&link(&format!("!4m13!4m12{start}{end}!3e0"))),
            ("Porta Nigra".into(), 49.7596, 6.6440)
        );
        assert_eq!(
            searched(&link(&format!("!4m9!4m8{start}!1m0!3e0"))),
            "Porta Nigra"
        );
        assert_eq!(
            read("https://www.google.com/maps/dir/Metz//@49.4,6.4,10z"),
            None
        );
    }

    #[test]
    fn other_apps_say_it_their_own_way() {
        let trier = |name: &str| (name.into(), 49.7596, 6.644);
        for (text, name) in [
            (
                "https://maps.apple.com/?ll=49.7596,6.6440&q=Porta%20Nigra",
                "Porta Nigra",
            ),
            (
                "https://maps.apple.com/place?coordinate=49.7596,6.644&name=Porta+Nigra",
                "Porta Nigra",
            ),
            ("https://waze.com/ul?ll=49.7596%2C6.6440&navigate=yes", ""),
            (
                "https://www.waze.com/live-map/directions?to=ll.49.7596%2C6.644",
                "",
            ),
            ("geo:49.7596,6.6440;u=35", ""),
            ("geo:0,0?q=49.7596,6.6440(Porta+Nigra)", "Porta Nigra"),
        ] {
            assert_eq!(found(text), trier(name), "{text}");
        }
        assert_eq!(searched("geo:0,0?q=Porta+Nigra"), "Porta Nigra");
        let (_, lat, lon) = found("https://waze.com/ul/hu4pruydqqvj");
        assert!((lat - 57.64911).abs() < 1e-5 && (lon - 10.40744).abs() < 1e-5);
    }

    #[test]
    fn apple_place_links_are_expanded_before_host_prefixes_are_removed() {
        for text in [
            "https://maps.apple/p/AbCdEf12345",
            "https://maps.apple.com/p/AbCdEf12345",
        ] {
            let Some(Shared::Expand(request)) = read(text) else {
                panic!("not a short link: {text}");
            };
            assert_eq!(request.url, text);
        }
    }

    #[test]
    fn a_short_link_is_asked_safely_and_read_from_where_it_leads() {
        let Some(Shared::Expand(request)) = read("Metz\nhttp://maps.app.goo.gl/AbC?g_st=ic") else {
            panic!("not a short link");
        };
        assert_eq!(request.url, "https://maps.app.goo.gl/AbC?g_st=ic");

        let long = "https://consent.google.com/m?continue=https%3A%2F%2Fwww.google.com%2Fmaps%3Fq%3D49.1%2C6.1&gl=LU";
        let moved = Response {
            status: 302,
            headers: vec![("location".into(), long.into())],
            url: request.url.clone(),
            ..Response::default()
        };
        assert!(matches!(expanded(&moved), Ok(Shared::Place(_))));
        let stuck = Response {
            status: 200,
            url: request.url,
            ..Response::default()
        };
        assert!(expanded(&stuck).is_err());
    }

    #[test]
    fn strange_links_are_left_alone() {
        for text in [
            "https://example.com/maps/@49.1,6.1,15z",
            "https://google.example.com/maps?q=49.1,6.1",
            "https://www.google.com/maps/@999,999,15z",
            "https://maps.google.com/?q=%",
            "https://www.google.com/maps/dir/a/b/data=!4m99!1m",
            "geo:nan,inf",
            "https://waze.com/ul/hé",
        ] {
            assert!(!matches!(read(text), Some(Shared::Place(_))), "{text}");
        }
    }

    #[test]
    fn shared_text_is_bounded_and_consent_is_only_unwrapped_once() {
        let destination = "https://www.google.com/maps?q=49.1%2C6.1";
        let nested = (0..6).fold(destination.to_owned(), |url, _| {
            format!(
                "https://consent.google.com/?continue={}",
                crate::http::escape(&url)
            )
        });
        assert!(nested.len() < 8_192);
        assert!(read(&nested).is_none());
        assert!(read(&"x".repeat(8_193)).is_none());
    }

    #[test]
    fn other_map_link_variants_keep_their_destination() {
        assert_eq!(
            searched("HTTPS://maps.apple.com/search?query=Porta+Nigra"),
            "Porta Nigra"
        );
        assert_eq!(
            found("https://www.google.com/maps/frame?center=49.7596%2C6.644"),
            (String::new(), 49.7596, 6.644)
        );
        assert_eq!(
            found("https://google.com/maps/@?center=49.7596%2C6.644"),
            (String::new(), 49.7596, 6.644)
        );
        assert_eq!(
            found(
                "https://consent.google.es/?continue=https%3A%2F%2Fgoogle.com%2Fmaps%3Fq%3D49.1%252C6.1"
            ),
            (String::new(), 49.1, 6.1)
        );
        assert!(matches!(
            read("https://share.google/AbCdEf"),
            Some(Shared::Expand(_))
        ));
    }
}
