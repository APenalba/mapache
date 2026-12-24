//! What the rider chose in the settings.

use crate::alert::AlertKind;
use crate::link::Quality;
use crate::route::Avoid;
use crate::units::Units;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub avoid: Avoid,
    /// Minutes a quicker way must save for the route to change by itself. `None`: it never does.
    pub change_route_from_min: Option<u8>,
    pub units: Units,
    pub directions: Directions,
    /// Names of streets and roads in the spoken directions.
    pub speak_streets: bool,
    pub alert_cameras: bool,
    pub alert_police: bool,
    pub alert_hazards: bool,
    pub alert_jams: bool,
    pub alert_sound: AlertSound,
    pub alert_timing: AlertTiming,
    /// Close to a camera and this much over its limit, it beeps. `None`: it never does.
    pub beep_over_kmh: Option<u8>,
    pub quality: Quality,
    pub appearance: Appearance,
    /// Steps of zoom the map starts with, in (positive) or out.
    pub zoom: i8,
    /// Also show limits that come from the law and not from a sign.
    pub unconfirmed_limits: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            avoid: Avoid::default(),
            change_route_from_min: Some(3),
            units: Units::default(),
            directions: Directions::default(),
            speak_streets: true,
            alert_cameras: true,
            alert_police: true,
            alert_hazards: true,
            alert_jams: true,
            alert_sound: AlertSound::default(),
            alert_timing: AlertTiming::default(),
            beep_over_kmh: Some(5),
            quality: Quality::default(),
            appearance: Appearance::default(),
            zoom: 0,
            unconfirmed_limits: false,
        }
    }
}

impl Options {
    /// Nobody is asked for what the rider does not want to know.
    pub fn asks_waze(&self) -> bool {
        self.alert_police || self.alert_hazards || self.alert_jams
    }

    /// Kinds switched off are neither shown nor spoken.
    pub fn wants(&self, kind: AlertKind) -> bool {
        match kind {
            AlertKind::SpeedCamera
            | AlertKind::RedLightCamera
            | AlertKind::SectionStart
            | AlertKind::SectionEnd => self.alert_cameras,
            // Drivers report the mobile ones like any other police.
            AlertKind::Police | AlertKind::MobileCamera => self.alert_police,
            AlertKind::Jam => self.alert_jams,
            AlertKind::Accident
            | AlertKind::RoadClosed
            | AlertKind::RoadWorks
            | AlertKind::StoppedVehicle
            | AlertKind::ObjectOnRoad
            | AlertKind::BadSurface
            | AlertKind::Weather
            | AlertKind::Hazard => self.alert_hazards,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// Night colours from sunset to sunrise.
    #[default]
    Automatic,
    Day,
    Night,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Directions {
    #[default]
    All,
    /// One warning near the turn and one at it.
    Brief,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlertSound {
    #[default]
    VoiceAndTone,
    Tone,
    /// Only on the dash.
    Silent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlertTiming {
    Early,
    #[default]
    Normal,
    Late,
}
