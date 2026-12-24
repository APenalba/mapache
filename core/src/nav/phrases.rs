//! Sentences for the rider's ears, and short distances for the eyes.

use std::ops::Range;

use super::plan::Step;
use super::warnings::{Warning, is_speed_camera};
use crate::alert::{Alert, AlertKind};
use crate::lang::Lang;
use crate::route::{Maneuver, Turn};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Utterance {
    pub text: String,
    /// The bytes of `text` with a name in another language, for a voice that can pronounce it.
    pub foreign: Option<(Range<usize>, &'static str)>,
}

impl Utterance {
    fn new(text: String) -> Self {
        let mut letters = text.chars();
        let text = letters
            .next()
            .map(|first| first.to_uppercase().chain(letters).collect())
            .unwrap_or_default();
        Self {
            text,
            foreign: None,
        }
    }

    fn naming(text: String, name: &str) -> Self {
        let mut said = Self::new(text);
        if let Some(language) = name_language(name)
            && let Some(start) = said.text.rfind(name)
        {
            said.foreign = Some((start..start + name.len(), language));
        }
        said
    }

    /// The text cut where the language changes. `None` is the rider's own.
    pub fn parts(&self) -> Vec<(&str, Option<&'static str>)> {
        let Some((name, language)) = &self.foreign else {
            return vec![(&self.text, None)];
        };
        let before = (&self.text[..name.start], None);
        let after = (&self.text[name.end..], None);
        [before, (&self.text[name.clone()], Some(*language)), after]
            .into_iter()
            .filter(|(text, _)| text.chars().any(char::is_alphanumeric))
            .collect()
    }

    /// Roughly how long it takes to say.
    pub(super) fn seconds(&self) -> f64 {
        0.5 + 0.062 * self.text.chars().count() as f64
    }
}

impl From<String> for Utterance {
    fn from(text: String) -> Self {
        Self {
            text,
            foreign: None,
        }
    }
}

/// "350 m", "1,2 km".
pub fn short_distance(lang: Lang, metres: f64) -> String {
    let metres = metres.max(0.0);
    match metres {
        ..500.0 => format!("{:.0} m", (metres / 10.0).round() * 10.0),
        ..975.0 => format!("{:.0} m", (metres / 50.0).round() * 50.0),
        ..9950.0 => {
            let text = format!("{:.1} km", metres / 1000.0);
            lang.pick(text.clone(), text.replace('.', ","))
        }
        _ => format!("{:.0} km", metres / 1000.0),
    }
}

/// "En 300 m, gira a la derecha por la rue de Hollerich", to read on the phone.
pub fn describe_step(lang: Lang, step: &Step) -> String {
    let maneuver = step.maneuver;
    format!(
        "{} {}, {}{}",
        lang.pick("In", "En"),
        short_distance(lang, step.distance_m),
        action(lang, maneuver),
        towards(lang, maneuver.turn, maneuver.road.trim())
    )
}

/// "Gira a la derecha por la rue de Hollerich", to read on the dash.
pub fn describe_maneuver(lang: Lang, maneuver: &Maneuver) -> String {
    let road = towards(lang, maneuver.turn, maneuver.road.trim());
    Utterance::new(action(lang, maneuver) + &road).text
}

/// "Radar de 50 a 400 m", to read on the phone.
pub fn describe_alert(lang: Lang, alert: &Warning) -> String {
    let distance = short_distance(lang, alert.distance_m);
    let what = with_limit(lang, alert.kind, alert.limit_kmh);
    Utterance::new(lang.pick(
        format!("{what} in {distance}"),
        format!("{what} a {distance}"),
    ))
    .text
}

/// "Radar de 50", for its sign on the phone's map.
pub fn name_alert(lang: Lang, alert: &Alert) -> String {
    let limit = alert.limit_kmh.filter(|&limit| limit > 0);
    Utterance::new(with_limit(lang, alert.kind, limit)).text
}

fn spoken_distance(lang: Lang, metres: f64) -> String {
    let rounded = match metres {
        ..100.0 => (metres / 10.0).round().max(1.0) * 10.0,
        ..500.0 => (metres / 50.0).round() * 50.0,
        ..950.0 => (metres / 100.0).round() * 100.0,
        ..1250.0 => return lang.pick("one kilometre", "un kilómetro").into(),
        ..1750.0 => {
            return lang
                .pick("one and a half kilometres", "un kilómetro y medio")
                .into();
        }
        _ => {
            let km = (metres / 1000.0).round();
            return lang.pick(format!("{km} kilometres"), format!("{km} kilómetros"));
        }
    };
    lang.pick(format!("{rounded} metres"), format!("{rounded} metros"))
}

/// Announces a manoeuvre that is still some way off.
pub(super) fn ahead(lang: Lang, in_spain: bool, maneuver: &Maneuver, metres: f64) -> Utterance {
    let distance = spoken_distance(lang, metres);
    let name = &in_full(maneuver.road.trim(), in_spain);
    Utterance::naming(
        format!(
            "{} {distance}, {}{}",
            lang.pick("in", "en"),
            action(lang, maneuver),
            towards(lang, maneuver.turn, name)
        ),
        name,
    )
}

/// The manoeuvre is here. The road is only worth naming if the rider has not heard it yet.
pub(super) fn now(
    lang: Lang,
    in_spain: bool,
    maneuver: &Maneuver,
    then: Option<&Maneuver>,
    announced: bool,
) -> Utterance {
    let mut text = match (side(lang, maneuver.turn), announced) {
        (Some(side), true) => format!("{}, {side}", lang.pick("now", "ahora")),
        _ => action(lang, maneuver),
    };
    let name = if announced || then.is_some() {
        String::new()
    } else {
        in_full(maneuver.road.trim(), in_spain)
    };
    text += &towards(lang, maneuver.turn, &name);
    if let Some(then) = then {
        text += lang.pick(", and then ", ", y después, ");
        text += &side(lang, then.turn).unwrap_or_else(|| action(lang, then));
    }
    Utterance::naming(text, &name)
}

pub(super) fn arrived(lang: Lang) -> Utterance {
    Utterance::new(lang.pick("you have arrived", "has llegado").into())
}

pub(super) fn turn_round(lang: Lang) -> Utterance {
    let text = lang.pick("turn round when you can", "da la vuelta cuando puedas");
    Utterance::new(text.into())
}

pub(super) fn alert(lang: Lang, alert: &Warning) -> Utterance {
    let distance = spoken_distance(lang, alert.distance_m);
    let what = with_limit(lang, alert.kind, alert.limit_kmh);
    Utterance::new(lang.pick(
        format!("{what} in {distance}"),
        format!("{what} a {distance}"),
    ))
}

fn with_limit(lang: Lang, kind: AlertKind, limit_kmh: Option<u8>) -> String {
    let what = alert_name(lang, kind);
    match limit_kmh.filter(|_| is_speed_camera(kind)) {
        Some(limit) => lang.pick(format!("{limit} {what}"), format!("{what} de {limit}")),
        None => what.into(),
    }
}

fn alert_name(lang: Lang, kind: AlertKind) -> &'static str {
    let (english, spanish) = match kind {
        AlertKind::SpeedCamera => ("speed camera", "radar"),
        AlertKind::RedLightCamera => ("red light camera", "radar de semáforo"),
        AlertKind::SectionStart => ("average speed check", "radar de tramo"),
        AlertKind::SectionEnd => ("end of average speed check", "fin del radar de tramo"),
        AlertKind::Police => ("police", "policía"),
        AlertKind::MobileCamera => ("mobile speed camera", "radar móvil"),
        AlertKind::Accident => ("accident", "accidente"),
        AlertKind::Jam => ("traffic jam", "atasco"),
        AlertKind::RoadClosed => ("road closed", "carretera cortada"),
        AlertKind::RoadWorks => ("road works", "obras"),
        AlertKind::StoppedVehicle => ("stopped vehicle", "vehículo parado"),
        AlertKind::ObjectOnRoad => ("object on the road", "objeto en la calzada"),
        AlertKind::BadSurface => ("bad road surface", "firme en mal estado"),
        AlertKind::Weather => ("bad weather", "mal tiempo"),
        AlertKind::Hazard => ("hazard", "peligro"),
    };
    lang.pick(english, spanish)
}

/// The short form of a plain turn, as in "now, to the right".
fn side(lang: Lang, turn: Turn) -> Option<String> {
    let (english, spanish) = match turn {
        Turn::Left | Turn::SharpLeft | Turn::SlightLeft => ("to the left", "a la izquierda"),
        Turn::Right | Turn::SharpRight | Turn::SlightRight => ("to the right", "a la derecha"),
        _ => return None,
    };
    Some(lang.pick(english, spanish).into())
}

fn action(lang: Lang, maneuver: &Maneuver) -> String {
    let exit = maneuver.exit.as_deref().map(str::trim).unwrap_or_default();
    let (english, spanish) = match maneuver.turn {
        Turn::Depart | Turn::Straight => ("go straight on", "sigue recto"),
        Turn::SlightLeft => ("bear left", "gira ligeramente a la izquierda"),
        Turn::Left => ("turn left", "gira a la izquierda"),
        Turn::SharpLeft => ("turn sharp left", "gira bruscamente a la izquierda"),
        Turn::SlightRight => ("bear right", "gira ligeramente a la derecha"),
        Turn::Right => ("turn right", "gira a la derecha"),
        Turn::SharpRight => ("turn sharp right", "gira bruscamente a la derecha"),
        Turn::UTurnLeft | Turn::UTurnRight => ("make a U-turn", "cambia de sentido"),
        Turn::KeepLeft => ("keep left", "mantente a la izquierda"),
        Turn::KeepRight => ("keep right", "mantente a la derecha"),
        Turn::Merge => ("merge", "incorpórate"),
        Turn::ExitLeft | Turn::ExitRight if !exit.is_empty() => {
            return lang.pick(
                format!("take exit {exit}"),
                format!("toma la salida {exit}"),
            );
        }
        Turn::ExitLeft => (
            "take the exit on the left",
            "toma la salida de la izquierda",
        ),
        Turn::ExitRight => ("take the exit", "toma la salida"),
        Turn::Roundabout { exit, degrees, .. } => return roundabout(lang, exit, degrees),
        Turn::Ferry => ("take the ferry", "toma el ferri"),
        Turn::Arrive => ("you will reach your destination", "llegarás a tu destino"),
    };
    lang.pick(english, spanish).into()
}

fn roundabout(lang: Lang, exit: Option<u8>, degrees: Option<i16>) -> String {
    const ORDINALS: [(&str, &str); 6] = [
        ("first", "primera"),
        ("second", "segunda"),
        ("third", "tercera"),
        ("fourth", "cuarta"),
        ("fifth", "quinta"),
        ("sixth", "sexta"),
    ];
    let leave = match (exit, degrees) {
        (Some(exit @ 1..), _) => match ORDINALS.get(usize::from(exit) - 1) {
            Some((english, spanish)) => lang.pick(
                format!("take the {english} exit"),
                format!("toma la {spanish} salida"),
            ),
            None => lang.pick(
                format!("take exit number {exit}"),
                format!("toma la salida número {exit}"),
            ),
        },
        (_, Some(-35..=35)) | (_, None) => lang.pick("go straight on", "sigue recto").into(),
        (_, Some(..=-150 | 150..)) => lang.pick("turn back", "da la vuelta").into(),
        (_, Some(..0)) => lang.pick("turn left", "sal a la izquierda").into(),
        (_, Some(_)) => lang.pick("turn right", "sal a la derecha").into(),
    };
    lang.pick("at the roundabout, ", "en la rotonda, ")
        .to_owned()
        + &leave
}

/// Joins the road's name to the action, or nothing when there is no name.
fn towards(lang: Lang, turn: Turn, name: &str) -> String {
    if name.is_empty() || turn == Turn::Arrive {
        return String::new();
    }
    let article = article(name);
    match turn {
        Turn::Roundabout { .. }
        | Turn::ExitLeft
        | Turn::ExitRight
        | Turn::KeepLeft
        | Turn::KeepRight
        | Turn::Ferry => lang.pick(
            format!(", towards {name}"),
            format!(", hacia {article}{name}"),
        ),
        Turn::Merge => match article {
            "el " => lang.pick(format!(" onto {name}"), format!(" al {name}")),
            _ => lang.pick(format!(" onto {name}"), format!(" a {article}{name}")),
        },
        _ => lang.pick(format!(" onto {name}"), format!(" por {article}{name}")),
    }
}

/// Kinds of street, with their gender in Spanish and the language they give away.
const KINDS: [(&str, &str, Option<&str>); 46] = [
    ("rue", "la ", Some("fr-FR")),
    ("route", "la ", Some("fr-FR")),
    ("place", "la ", Some("fr-FR")),
    ("allée", "la ", Some("fr-FR")),
    ("impasse", "la ", Some("fr-FR")),
    ("montée", "la ", Some("fr-FR")),
    ("côte", "la ", Some("fr-FR")),
    ("cité", "la ", Some("fr-FR")),
    ("voie", "la ", Some("fr-FR")),
    ("autoroute", "la ", Some("fr-FR")),
    ("rocade", "la ", Some("fr-FR")),
    ("boulevard", "el ", Some("fr-FR")),
    ("chemin", "el ", Some("fr-FR")),
    ("quai", "el ", Some("fr-FR")),
    ("sentier", "el ", Some("fr-FR")),
    ("passage", "el ", Some("fr-FR")),
    ("pont", "el ", Some("fr-FR")),
    ("square", "el ", Some("fr-FR")),
    ("rond-point", "el ", Some("fr-FR")),
    ("avenue", "la ", Some("fr-FR")),
    ("calle", "la ", None),
    ("avenida", "la ", None),
    ("carretera", "la ", None),
    ("autopista", "la ", None),
    ("autovía", "la ", None),
    ("plaza", "la ", None),
    ("ronda", "la ", None),
    ("camino", "el ", None),
    ("paseo", "el ", None),
    ("rambla", "la ", None),
    ("gran", "la ", None),
    ("carrer", "el ", Some("ca-ES")),
    ("avinguda", "la ", Some("ca-ES")),
    ("plaça", "la ", Some("ca-ES")),
    ("passeig", "el ", Some("ca-ES")),
    ("passatge", "el ", Some("ca-ES")),
    ("camí", "el ", Some("ca-ES")),
    ("travessera", "la ", Some("ca-ES")),
    ("travessia", "la ", Some("ca-ES")),
    ("riera", "la ", Some("ca-ES")),
    ("baixada", "la ", Some("ca-ES")),
    ("moll", "el ", Some("ca-ES")),
    ("rua", "la ", Some("pt-PT")),
    ("puente", "el ", None),
    ("op", "", Some("de-DE")),
    ("um", "", Some("de-DE")),
];

/// Endings of German and Luxembourgish street names. There is no Luxembourgish voice, and a
/// German one comes close.
const ENDINGS: [(&str, &str); 9] = [
    ("straße", "la "),
    ("strasse", "la "),
    ("strooss", "la "),
    ("gaass", "la "),
    ("gasse", "la "),
    ("allee", "la "),
    ("platz", "la "),
    ("weg", "el "),
    ("wee", "el "),
];

fn kind_of(name: &str) -> Option<(&'static str, Option<&'static str>)> {
    let name = name.to_lowercase();
    let first = name.split_whitespace().next()?;
    KINDS
        .iter()
        .find(|(kind, ..)| *kind == first)
        .map(|&(_, article, language)| (article, language))
        .or_else(|| {
            ENDINGS
                .iter()
                .find(|(ending, _)| name.ends_with(ending))
                .map(|&(_, article)| (article, Some("de-DE")))
        })
}

/// The name without the abbreviations of maps, which a voice would spell out.
fn in_full(name: &str, in_spain: bool) -> String {
    const STARTS: [(&str, &str); 14] = [
        ("Av.", "Avenue"),
        ("Bd", "Boulevard"),
        ("Bd.", "Boulevard"),
        ("Blvd", "Boulevard"),
        ("Pass.", "Passage"),
        ("Pl.", "Place"),
        ("Rte", "Route"),
        ("Rte.", "Route"),
        ("Imp.", "Impasse"),
        ("All.", "Allée"),
        ("Chem.", "Chemin"),
        ("Ch.", "Chemin"),
        ("Sq.", "Square"),
        ("Mnt", "Montée"),
    ];
    const SPANISH_STARTS: [(&str, &str); 17] = [
        ("Av.", "Avenida"),
        ("Avda.", "Avenida"),
        ("Avda", "Avenida"),
        ("Pl.", "Plaza"),
        ("Pza.", "Plaza"),
        ("C.", "Calle"),
        ("C/", "Calle"),
        ("Ctra.", "Carretera"),
        ("P.º", "Paseo"),
        ("Pº", "Paseo"),
        ("Cam.", "Camino"),
        ("Urb.", "Urbanización"),
        ("Rda.", "Ronda"),
        ("Trav.", "Travesía"),
        ("Pol.", "Polígono"),
        ("Pg.", "Passeig"),
        ("Gta.", "Glorieta"),
    ];
    const ENDS: [(&str, &str); 4] = [
        ("Str.", "Straße"),
        ("str.", "straße"),
        ("Pl.", "Platz"),
        ("pl.", "platz"),
    ];
    let starts = if in_spain {
        &SPANISH_STARTS[..]
    } else {
        for (short, long) in ENDS {
            if let Some(start) = name.strip_suffix(short) {
                return format!("{start}{long}");
            }
        }
        &STARTS[..]
    };
    if let Some((first, rest)) = name.split_once(' ')
        && let Some((_, long)) = starts.iter().find(|(short, _)| *short == first)
    {
        return format!("{long} {rest}");
    }
    name.into()
}

/// Spanish names roads with an article: "la A3", "el boulevard Royal". Towns have none.
fn article(name: &str) -> &'static str {
    let numbered = name.len() <= 7
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.ends_with(|c: char| c.is_ascii_digit());
    match kind_of(name) {
        Some((article, _)) => article,
        None if numbered => "la ",
        None => "",
    }
}

fn name_language(name: &str) -> Option<&'static str> {
    kind_of(name)?.1
}
