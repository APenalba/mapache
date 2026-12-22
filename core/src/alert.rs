//! Things worth a warning: fixed cameras and what other drivers report.

use crate::geo::World;

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    /// Stable across updates of the same source.
    pub id: u64,
    pub kind: AlertKind,
    pub position: World,
    /// Bearing of the traffic it concerns. `None` when unknown or for both directions.
    pub heading_deg: Option<f32>,
    pub limit_kmh: Option<u8>,
    /// Drivers who confirmed it. Zero for fixed cameras.
    pub confirmations: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlertKind {
    SpeedCamera,
    RedLightCamera,
    SectionStart,
    SectionEnd,
    Police,
    MobileCamera,
    Accident,
    Jam,
    RoadClosed,
    RoadWorks,
    StoppedVehicle,
    ObjectOnRoad,
    BadSurface,
    Weather,
    Hazard,
}
