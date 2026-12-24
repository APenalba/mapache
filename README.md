<img src="app/Mapache/Assets.xcassets/AppIcon.appiconset/icon.png" width="112" alt="A raccoon with a motorcycle helmet">

# Mapache

[![CI](https://github.com/APenalba/mapache/actions/workflows/ci.yml/badge.svg)](https://github.com/APenalba/mapache/actions/workflows/ci.yml)

Navigation on the dash of a Yamaha MT-07, anywhere in the world, with the iPhone locked in your pocket. *Mapache* is Spanish for raccoon, and has a map in it.

![Nine seconds of a simulated ride](docs/images/ride.webp)

The dash of this bike shows whatever picture the phone sends it. Mapache draws its own map for this one screen, 480×240 pixels, and sends up to 20 pictures a second of some 4 KB each.

| Day | Night, with a red-light camera ahead |
|---|---|
| ![Day map](docs/images/day.jpg) | ![Night map](docs/images/night.jpg) |

These are the pictures themselves, byte for byte as the dash gets them. The bike adds the street, the speed limit and a panel with the next turn and the arrival. On the phone there is little to do, and nothing while riding:

![The phone with the motorcycle connected at night, on a trip and in the settings](docs/images/phone.webp)

## What it does

- Starts by itself when you switch the bike on. If iOS has closed it, an automation of Shortcuts opens it again; the app shows how to make it.
- Routes with live traffic, a new one some seconds after a missed turn, and a change of road when that saves as many minutes as you say.
- Spoken directions in Spanish or English over your music, which goes down while it talks: all of them, only the ones at the turn, or none.
- Fixed cameras, average-speed sections and the alerts of Waze. You choose which ones, how early and with what sound. Those of the other side of the road stay out when the map knows which side they watch.
- Speed limits, day and night colours, zoom from the handlebar, favourites and petrol stations from the menus of the bike.
- Kilometres or miles, and roundabouts for traffic on either side of the road.
- A map on the phone for before you leave: the route and its alternatives, slow traffic, cameras and alerts.
- "Take me home with Mapache": Siri, shortcuts, and links shared from Google Maps, Apple Maps or Waze.
- The next turn also in the dash's own view with turns only, without the map.
- In a tunnel it goes on with the speed the bike reports.
- A map of the whole world made from OpenStreetMap. The app downloads what is around you and along your route, or a region or a country before you leave, and works without a connection there. It knows as much as volunteers have put in the map: where nobody has noted a speed limit, it shows none instead of guessing.

**Status:** in use on an MT-07 of 2025.

## Install

You need an iPhone with iOS 18 and [SideStore](https://sidestore.io) or AltStore.

1. Add this source: `https://github.com/APenalba/mapache/releases/latest/download/source.json`. Or download `Mapache.ipa` from the [latest release](https://github.com/APenalba/mapache/releases/latest) and open it with SideStore.
2. Open Mapache once and allow the location always.
3. Close any other app that uses the dash, such as StreetCross or Y-Connect: only one can hold it.
4. The first time, switch the bike on with Mapache open, press HOME on it and wait for the map.

## Build

The core is Rust and builds anywhere; `rustup` installs the version it needs by itself. The app needs Xcode, but not a Mac of your own: [the workflow](.github/workflows/ci.yml) makes the IPA.

```sh
cargo test                                           # the core, with a simulated ride
scripts/build-core.sh                                # the core for iOS, with its Swift bindings
scripts/build-ipa.sh                                 # the app, on a Mac
```

To see a ride without a bike, build an area of the map and give it to the simulator with a saved route. This one goes from Metz to Nancy. An area takes up to 3 GB of downloads and 6 GB of memory; the ready ones are in [the release of the map](https://github.com/APenalba/mapache/releases/tag/map-1).

```sh
scripts/build-map.sh map europe-7
cargo run --release -p mapache-sim -- map core/src/service/google_sample.json out seconds=120 tunnel=40..70
```

[How it works](docs/ARCHITECTURE.md) explains the parts and why they are the way they are.

## Credits

- [maxdash](https://github.com/lntvan166/maxdash) documented the protocol of these dashes.
- [SABRE Plus](https://github.com/nicglazkov/highway-radar-sabre-plus) and [waze-stuff](https://github.com/michei69/waze-stuff) worked out how to read Waze alerts.
- [Pillion](https://github.com/alexandrevega/pillion) showed that an iPhone can keep this dash fed.
- Map data © [OpenStreetMap](https://www.openstreetmap.org/copyright) contributors. Tiles by [OpenFreeMap](https://openfreemap.org), © OpenMapTiles.

Licences and data sources are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Mapache is a personal project under the MIT licence, and anybody is welcome to use it. It is not made, approved or supported by Yamaha, Garmin, Google or Waze, and it uses services of the last two that may change without notice. Look at the road first.
