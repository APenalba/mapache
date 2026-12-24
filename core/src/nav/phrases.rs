//! Sentences for the rider's ears, and short distances for the eyes.

use std::ops::{Range, RangeInclusive};

use super::plan::Step;
use super::warnings::{Warning, is_speed_camera};
use crate::alert::{Alert, AlertKind};
use crate::lang::Lang;
use crate::route::{Maneuver, Turn};
use crate::units::{METRES_IN_MILE, Units};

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

    /// `local` is the language of the streets around.
    fn naming(lang: Lang, text: String, name: &str, local: Option<&'static str>) -> Self {
        let mut said = Self::new(text);
        let letters = language_of_letters(name, local);
        if let Some(language) = letters.or_else(|| name_language(name))
            && !language.starts_with(lang.code())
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
pub fn short_distance(lang: Lang, units: Units, metres: f64) -> String {
    let metres = metres.max(0.0);
    if units != Units::Metric {
        let (number, unit) = units.distance(metres);
        let text = format!("{number} {unit}");
        return lang.pick(text.clone(), text.replace('.', ","));
    }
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
pub fn describe_step(lang: Lang, units: Units, step: &Step) -> String {
    let maneuver = step.maneuver;
    format!(
        "{} {}, {}{}",
        lang.pick("In", "En"),
        short_distance(lang, units, step.distance_m),
        action(lang, maneuver),
        towards(lang, maneuver, maneuver.road.trim())
    )
}

/// "Gira a la derecha por la rue de Hollerich", to read on the dash.
pub fn describe_maneuver(lang: Lang, maneuver: &Maneuver) -> String {
    let road = towards(lang, maneuver, maneuver.road.trim());
    Utterance::new(action(lang, maneuver) + &road).text
}

/// "Radar de 50 a 400 m", to read on the phone.
pub fn describe_alert(lang: Lang, units: Units, alert: &Warning) -> String {
    let distance = short_distance(lang, units, alert.distance_m);
    let what = with_limit(lang, units, alert.kind, alert.limit_kmh);
    Utterance::new(lang.pick(
        format!("{what} in {distance}"),
        format!("{what} a {distance}"),
    ))
    .text
}

/// "Radar de 50", for its sign on the phone's map.
pub fn name_alert(lang: Lang, units: Units, alert: &Alert) -> String {
    let limit = alert.limit_kmh.filter(|&limit| limit > 0);
    Utterance::new(with_limit(lang, units, alert.kind, limit)).text
}

fn spoken_distance(lang: Lang, units: Units, metres: f64) -> String {
    let (small, english, spanish) = match units {
        Units::Metric => return spoken_metres(lang, metres),
        Units::Feet => (metres / 0.3048, "feet", "pies"),
        Units::Yards => (metres / 0.9144, "yards", "yardas"),
    };
    let miles = metres / METRES_IN_MILE;
    let (english, spanish) = match miles {
        ..0.21 => {
            let step = if small < 400.0 { 50.0 } else { 100.0 };
            let number = (small / step).round().max(1.0) * step;
            return lang.pick(format!("{number} {english}"), format!("{number} {spanish}"));
        }
        ..0.375 => ("a quarter of a mile", "un cuarto de milla"),
        ..0.625 => ("half a mile", "media milla"),
        ..0.875 => ("three quarters of a mile", "tres cuartos de milla"),
        ..1.25 => ("one mile", "una milla"),
        ..1.75 => ("one and a half miles", "una milla y media"),
        _ => {
            let miles = miles.round();
            return lang.pick(format!("{miles} miles"), format!("{miles} millas"));
        }
    };
    lang.pick(english, spanish).into()
}

fn spoken_metres(lang: Lang, metres: f64) -> String {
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

/// Announces a manoeuvre that is still some way off. `name` is its road as [`in_full`] gives it, or
/// nothing.
pub(super) fn ahead(
    lang: Lang,
    units: Units,
    maneuver: &Maneuver,
    (name, local): (&str, Option<&'static str>),
    metres: f64,
) -> Utterance {
    let text = format!(
        "{} {}, {}{}",
        lang.pick("in", "en"),
        spoken_distance(lang, units, metres),
        action(lang, maneuver),
        towards(lang, maneuver, name)
    );
    Utterance::naming(lang, text, name, local)
}

/// The manoeuvre is here. The road is only worth naming if the rider has not heard it yet.
pub(super) fn now(
    lang: Lang,
    maneuver: &Maneuver,
    (name, local): (&str, Option<&'static str>),
    then: Option<&Maneuver>,
    announced: bool,
) -> Utterance {
    let mut text = match (side(lang, maneuver.turn), announced) {
        (Some(side), true) => format!("{}, {side}", lang.pick("now", "ahora")),
        _ => action(lang, maneuver),
    };
    let name = if announced || then.is_some() {
        ""
    } else {
        name
    };
    text += &towards(lang, maneuver, name);
    if let Some(then) = then {
        text += lang.pick(", and then ", ", y después, ");
        text += &side(lang, then.turn).unwrap_or_else(|| action(lang, then));
    }
    Utterance::naming(lang, text, name, local)
}

pub(super) fn arrived(lang: Lang) -> Utterance {
    Utterance::new(lang.pick("you have arrived", "has llegado").into())
}

pub(super) fn turn_round(lang: Lang) -> Utterance {
    let text = lang.pick("turn round when you can", "da la vuelta cuando puedas");
    Utterance::new(text.into())
}

pub(super) fn alert(lang: Lang, units: Units, alert: &Warning) -> Utterance {
    let distance = spoken_distance(lang, units, alert.distance_m);
    let what = with_limit(lang, units, alert.kind, alert.limit_kmh);
    Utterance::new(lang.pick(
        format!("{what} in {distance}"),
        format!("{what} a {distance}"),
    ))
}

fn with_limit(lang: Lang, units: Units, kind: AlertKind, limit_kmh: Option<u8>) -> String {
    let what = alert_name(lang, kind);
    let limit = limit_kmh.map(|kmh| units.speed(kmh.into()));
    match limit.filter(|_| is_speed_camera(kind)) {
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
        Turn::SlightLeft => ("slightly to the left", "ligeramente a la izquierda"),
        Turn::Left => ("to the left", "a la izquierda"),
        Turn::SharpLeft => ("sharply to the left", "bruscamente a la izquierda"),
        Turn::SlightRight => ("slightly to the right", "ligeramente a la derecha"),
        Turn::Right => ("to the right", "a la derecha"),
        Turn::SharpRight => ("sharply to the right", "bruscamente a la derecha"),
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
        // The route begins inside the circle.
        (None | Some(0), None) => {
            return lang
                .pick("leave the roundabout", "sal de la rotonda")
                .into();
        }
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
        (_, Some(-35..=35)) => lang.pick("go straight on", "sigue recto").into(),
        (_, Some(..=-150 | 150..)) => lang.pick("turn back", "da la vuelta").into(),
        (_, Some(..0)) => lang.pick("turn left", "sal a la izquierda").into(),
        (_, Some(_)) => lang.pick("turn right", "sal a la derecha").into(),
    };
    lang.pick("at the roundabout, ", "en la rotonda, ")
        .to_owned()
        + &leave
}

/// Joins the road's name to the action, or nothing when there is no name.
fn towards(lang: Lang, maneuver: &Maneuver, name: &str) -> String {
    if name.is_empty() || maneuver.turn == Turn::Arrive {
        return String::new();
    }
    let article = article(name);
    // Signs also name roads, and those one rides along.
    let is_place = maneuver.is_direction && article.is_empty();
    match maneuver.turn {
        Turn::Roundabout { .. }
        | Turn::ExitLeft
        | Turn::ExitRight
        | Turn::KeepLeft
        | Turn::KeepRight
        | Turn::Ferry => lang.pick(
            format!(", towards {name}"),
            format!(", hacia {article}{name}"),
        ),
        _ if is_place => lang.pick(format!(" towards {name}"), format!(" hacia {name}")),
        Turn::Merge => match article {
            "el " => lang.pick(format!(" onto {name}"), format!(" al {name}")),
            _ => lang.pick(format!(" onto {name}"), format!(" a {article}{name}")),
        },
        _ => lang.pick(format!(" onto {name}"), format!(" por {article}{name}")),
    }
}

/// Kinds of street, with their gender in Spanish and the language they give away.
const KINDS: &[(&str, &str, Option<&str>)] = &[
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
    ("porte", "la ", Some("fr-FR")),
    ("boulevard", "el ", Some("fr-FR")),
    ("chemin", "el ", Some("fr-FR")),
    ("cours", "el ", Some("fr-FR")),
    ("quai", "el ", Some("fr-FR")),
    ("sentier", "el ", Some("fr-FR")),
    ("passage", "el ", Some("fr-FR")),
    ("pont", "el ", Some("fr-FR")),
    ("square", "el ", Some("fr-FR")),
    ("rond-point", "el ", Some("fr-FR")),
    ("avenue", "la ", Some("fr-FR")),
    ("calle", "la ", Some("es-ES")),
    ("avenida", "la ", Some("es-ES")),
    ("carretera", "la ", Some("es-ES")),
    ("autopista", "la ", Some("es-ES")),
    ("autovía", "la ", Some("es-ES")),
    ("plaza", "la ", Some("es-ES")),
    ("glorieta", "la ", Some("es-ES")),
    ("cuesta", "la ", Some("es-ES")),
    ("travesía", "la ", Some("es-ES")),
    ("urbanización", "la ", Some("es-ES")),
    ("vía", "la ", Some("es-ES")),
    ("calzada", "la ", Some("es-ES")),
    ("camino", "el ", Some("es-ES")),
    ("paseo", "el ", Some("es-ES")),
    ("puente", "el ", Some("es-ES")),
    ("polígono", "el ", Some("es-ES")),
    ("bulevar", "el ", Some("es-ES")),
    ("callejón", "el ", Some("es-ES")),
    ("pasaje", "el ", Some("es-ES")),
    // In more than one language.
    ("via", "la ", None),
    ("ronda", "la ", None),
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
    ("estrada", "la ", Some("pt-PT")),
    ("praça", "la ", Some("pt-PT")),
    ("travessa", "la ", Some("pt-PT")),
    ("viale", "el ", Some("it-IT")),
    ("corso", "el ", Some("it-IT")),
    ("piazza", "la ", Some("it-IT")),
    ("strada", "la ", Some("it-IT")),
    ("op", "", Some("de-DE")),
    ("um", "", Some("de-DE")),
];

/// Endings of street names. There is no Luxembourgish voice, and a German one comes close.
const ENDINGS: &[(&str, &str, &str)] = &[
    ("straße", "la ", "de-DE"),
    ("strasse", "la ", "de-DE"),
    ("strooss", "la ", "de-DE"),
    ("gaass", "la ", "de-DE"),
    ("gasse", "la ", "de-DE"),
    ("allee", "la ", "de-DE"),
    ("platz", "la ", "de-DE"),
    ("weg", "el ", "de-DE"),
    ("wee", "el ", "de-DE"),
    ("straat", "la ", "nl-NL"),
    ("laan", "la ", "nl-NL"),
    (" street", "", "en-US"),
    (" road", "", "en-US"),
    (" avenue", "", "en-US"),
    (" boulevard", "", "en-US"),
    (" drive", "", "en-US"),
    (" lane", "", "en-US"),
    (" highway", "", "en-US"),
    (" parkway", "", "en-US"),
    (" way", "", "en-US"),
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
                .find(|(ending, ..)| name.ends_with(ending))
                .map(|&(_, article, language)| (article, Some(language)))
        })
}

/// Whose letters they are. The voice for one language has nothing to say for those of another.
const LETTERS: &[(RangeInclusive<char>, &str)] = &[
    ('\u{370}'..='\u{3ff}', "el-GR"),
    ('\u{400}'..='\u{52f}', "ru-RU"),
    ('\u{590}'..='\u{5ff}', "he-IL"),
    ('\u{600}'..='\u{6ff}', "ar"),
    ('\u{900}'..='\u{97f}', "hi-IN"),
    ('\u{e00}'..='\u{e7f}', "th-TH"),
    ('\u{3040}'..='\u{30ff}', JAPANESE),
    ('\u{ac00}'..='\u{d7af}', "ko-KR"),
    ('\u{4e00}'..='\u{9fff}', CHINESE),
];
const JAPANESE: &str = "ja-JP";
const CHINESE: &str = "zh-CN";

fn language_of_letters(name: &str, local: Option<&str>) -> Option<&'static str> {
    let has = |letters: &RangeInclusive<char>| name.chars().any(|c| letters.contains(&c));
    let (_, language) = LETTERS.iter().find(|(letters, _)| has(letters))?;
    // Many names in Japan have Chinese letters alone.
    match (*language, local) {
        (CHINESE, Some(JAPANESE)) => Some(JAPANESE),
        (language, _) => Some(language),
    }
}

/// Small words that only one of the languages with shared abbreviations has.
const WORDS: &[(&str, &str)] = &[
    ("du", "fr-FR"),
    ("des", "fr-FR"),
    ("aux", "fr-FR"),
    ("los", "es-ES"),
    ("las", "es-ES"),
    ("dels", "ca-ES"),
    ("do", "pt-PT"),
    ("dos", "pt-PT"),
];

fn language_of_words(name: &str) -> Option<&'static str> {
    name.split_whitespace().find_map(|word| {
        let known = WORDS.iter().find(|(known, _)| *known == word)?;
        Some(known.1)
    })
}

/// The language that most of these streets are named in.
pub(super) fn language_of<'a>(names: impl Iterator<Item = &'a str>) -> Option<&'static str> {
    let mut found: Vec<(&str, u32)> = vec![];
    let language = |name| {
        let letters = language_of_letters(name, None);
        letters.or(name_language(name)).or(language_of_words(name))
    };
    for language in names.filter_map(language) {
        // One name with letters of its own is enough to tell Japan from China.
        if language == JAPANESE {
            return Some(JAPANESE);
        }
        match found.iter_mut().find(|(known, _)| *known == language) {
            Some((_, times)) => *times += 1,
            None => found.push((language, 1)),
        }
    }
    let most = found.into_iter().max_by_key(|(_, times)| *times)?;
    Some(most.0)
}

/// Abbreviations at the start of a name, the language where they mean this, if they mean something
/// else in others, and the whole word.
const STARTS: &[(&str, &str, &str)] = &[
    ("avda", "", "Avenida"),
    ("ctra", "", "Carretera"),
    ("pza", "", "Plaza"),
    ("pº", "", "Paseo"),
    ("p.º", "", "Paseo"),
    ("urb", "", "Urbanización"),
    ("gta", "", "Glorieta"),
    ("rda", "", "Ronda"),
    ("rbla", "", "Rambla"),
    ("bd", "", "Boulevard"),
    ("blvd", "", "Boulevard"),
    ("rte", "", "Route"),
    ("chem", "", "Chemin"),
    ("mnt", "", "Montée"),
    ("leof", "", "Leoforos"),
    ("jl", "", "Jalan"),
    ("av", "es-ES", "Avenida"),
    ("pl", "es-ES", "Plaza"),
    ("c", "es-ES", "Calle"),
    ("cam", "es-ES", "Camino"),
    ("trav", "es-ES", "Travesía"),
    ("pol", "es-ES", "Polígono"),
    ("pte", "es-ES", "Puente"),
    ("av", "ca-ES", "Avinguda"),
    ("pl", "ca-ES", "Plaça"),
    ("c", "ca-ES", "Carrer"),
    ("pg", "ca-ES", "Passeig"),
    ("ptge", "ca-ES", "Passatge"),
    ("trav", "ca-ES", "Travessera"),
    ("av", "fr-FR", "Avenue"),
    ("pl", "fr-FR", "Place"),
    ("r", "fr-FR", "Rue"),
    ("pass", "fr-FR", "Passage"),
    ("imp", "fr-FR", "Impasse"),
    ("all", "fr-FR", "Allée"),
    ("ch", "fr-FR", "Chemin"),
    ("cr", "fr-FR", "Cours"),
    ("sq", "fr-FR", "Square"),
    ("pte", "fr-FR", "Porte"),
    ("av", "pt-PT", "Avenida"),
    ("r", "pt-PT", "Rua"),
    ("estr", "pt-PT", "Estrada"),
    ("tv", "pt-PT", "Travessa"),
    ("p.za", "it-IT", "Piazza"),
    ("v.le", "it-IT", "Viale"),
    ("c.so", "it-IT", "Corso"),
];

/// The same at the end of a name.
const ENDS: &[(&str, &str, &str)] = &[
    ("st", "en-US", "Street"),
    ("rd", "en-US", "Road"),
    ("ave", "en-US", "Avenue"),
    ("blvd", "en-US", "Boulevard"),
    ("dr", "en-US", "Drive"),
    ("ln", "en-US", "Lane"),
    ("hwy", "en-US", "Highway"),
    ("pkwy", "en-US", "Parkway"),
    ("pl", "en-US", "Place"),
    ("cd", "", "Caddesi"),
    ("sk", "", "Sokak"),
    ("pl", "de-DE", "Platz"),
];

/// The name without the abbreviations of maps, which a voice would spell out. `local` is the
/// language of the streets around, taken for the rider's own as long as nothing tells.
pub(super) fn in_full(lang: Lang, name: &str, local: Option<&str>) -> String {
    let own = lang.pick("en-US", "es-ES");
    let local = language_of_words(name).or(local).or(Some(own));
    let long = |known: &[(&str, &str, &'static str)], word: &str| {
        let word = word.trim_end_matches('.').to_lowercase();
        known
            .iter()
            .find(|(short, language, _)| {
                *short == word && (language.is_empty() || Some(*language) == local)
            })
            .map(|(.., long)| *long)
    };
    let name = name.trim();
    if let Some(rest) = name.strip_prefix("C/") {
        return format!("Calle {}", rest.trim());
    }
    if let Some(start) = name.strip_suffix("tr.").filter(|n| n.ends_with(['S', 's'])) {
        return format!("{start}traße");
    }
    if let Some(start) = name.strip_suffix("pl.").filter(|n| !n.ends_with(' ')) {
        return format!("{start}platz");
    }
    if let Some((first, rest)) = name.split_once(' ')
        && let Some(long) = long(STARTS, first)
    {
        return format!("{long} {rest}");
    }
    if let Some((rest, last)) = name.rsplit_once(' ') {
        // "US-101 S", as signs in America tell one side of a road from the other.
        let side = match last {
            _ if !is_road_number(rest) => None,
            "N" => Some(lang.pick("North", "Norte")),
            "S" => Some(lang.pick("South", "Sur")),
            "E" => Some(lang.pick("East", "Este")),
            "W" => Some(lang.pick("West", "Oeste")),
            _ => None,
        };
        if let Some(long) = side.or_else(|| long(ENDS, last)) {
            return format!("{rest} {long}");
        }
    }
    // Signs list what lies ahead: "A-2/Lleida/Zaragoza".
    let places: Vec<_> = name.split('/').map(str::trim).collect();
    places.join(", ")
}

/// Spanish names roads with an article: "la A3", "el boulevard Royal". Towns have none.
fn article(name: &str) -> &'static str {
    let first = name.split(['/', ',']).next().unwrap_or_default().trim();
    let number = first.split(' ').next().unwrap_or_default();
    match kind_of(first) {
        Some((article, _)) => article,
        None if is_road_number(first) || is_road_number(number) => "la ",
        None => "",
    }
}

/// "A3", "I-95", "N-340a", "N-II".
fn is_road_number(name: &str) -> bool {
    let is_roman = |(letters, number): (&str, &str)| {
        letters.len() < 4 && !number.is_empty() && number.chars().all(|c| "IVX".contains(c))
    };
    name.len() <= 8
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " -.".contains(c))
        && (name.contains(|c: char| c.is_ascii_digit())
            || name.split_once(['-', ' ']).is_some_and(is_roman))
}

fn name_language(name: &str) -> Option<&'static str> {
    // "Route 3" is on signs all over the world.
    let number = name.strip_prefix("Route ").unwrap_or_default();
    let is_number = number.starts_with(|c: char| c.is_ascii_digit());
    kind_of(name)?.1.filter(|_| !is_number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_said_as_people_say_them() {
        let said = |name: &str, local, is_direction| {
            let maneuver = Maneuver {
                along_m: 0.0,
                turn: Turn::Right,
                road: String::new(),
                is_direction,
                exit: None,
            };
            towards(Lang::Es, &maneuver, &in_full(Lang::Es, name, local))
        };
        assert_eq!(said("Nancy", None, true), " hacia Nancy");
        assert_eq!(said("A31", None, true), " por la A31");
        assert_eq!(said("N-II", None, false), " por la N-II");
        assert_eq!(said("N-340a", None, false), " por la N-340a");
        assert_eq!(said("Main St", Some("en-US"), false), " por Main Street");
        assert_eq!(said("US-101 S", None, false), " por la US-101 Sur");
        let list = said("A-2/Lleida/Zaragoza", None, false);
        assert_eq!(list, " por la A-2, Lleida, Zaragoza");
        for (local, whole) in [
            ("es-ES", " por la Avenida de Roma"),
            ("ca-ES", " por la Avinguda de Roma"),
            ("fr-FR", " por la Avenue de Roma"),
        ] {
            assert_eq!(said("Av. de Roma", Some(local), false), whole);
        }
        let named_by_itself = said("Pl. du Marché", Some("de-DE"), false);
        assert_eq!(named_by_itself, " por la Place du Marché");
    }

    #[test]
    fn names_get_a_voice_that_knows_their_letters() {
        let streets_in_tokyo = ["首都高速中央環状線", "玉川通り"];
        let local = language_of(streets_in_tokyo.into_iter());
        for (name, local, language) in [
            ("首都高速中央環状線", local, Some("ja-JP")),
            ("长安街", None, Some("zh-CN")),
            ("Ленинский проспект", None, Some("ru-RU")),
            ("Rue de Metz", None, Some("fr-FR")),
            ("Route 3", local, None),
        ] {
            let said = Utterance::naming(Lang::En, format!("onto {name}"), name, local);
            assert_eq!(
                said.foreign.map(|(_, language)| language),
                language,
                "{name}"
            );
        }
    }

    #[test]
    fn miles_are_said_in_fractions_and_the_rest_in_feet() {
        let said = |lang, metres| spoken_distance(lang, Units::Feet, metres);
        assert_eq!(said(Lang::En, 300.0), "1000 feet");
        assert_eq!(said(Lang::Es, 150.0), "500 pies");
        assert_eq!(said(Lang::En, 400.0), "a quarter of a mile");
        assert_eq!(said(Lang::Es, 800.0), "media milla");
        assert_eq!(said(Lang::En, 3200.0), "2 miles");
    }
}
