# Architecture

Mapache is a Rust core that does everything it can, and a thin Swift app that does what only iOS can.

```
 GPS, network, voice,          ┌────────── core (Rust) ──────────┐
 storage, screens              │ service   routes, places, links │
        │                      │ waze      alerts of other riders│
  app (Swift) ──── ffi ────────│ map       packs and tiles       │
        │                      │ nav       position, guidance    │
 ExternalAccessory             │ draw/jpeg pictures              │
        │                      │ link      the dash's protocol   │
     the dash                  └────────── engine joins them ────┘
```

## The core has no input or output

It never opens a socket, reads a clock or starts a thread. `Engine` is given bytes from the dash, a position once a second, answers from the network and the time. It gives back messages for the dash, requests to make and things to say. So a whole ride runs on a PC in seconds, and `tools/sim` does exactly that: it plays the part of the dash, checks every byte as strictly as the real one, and saves each picture.

`ffi` wraps the engine for Swift with UniFFI. The painter has its own lock, so that drawing never delays an answer to the dash.

## The dash

The bike shows whatever JPEG arrives, 480×240, over a Bluetooth accessory session. After a short handshake each picture is acknowledged with its number. Three travel at once: with fewer the link idles, with more the map runs late. When the link turns slow, as during a phone call, two or one do, because the others would only wait and show where the bike was.

A picture takes a fixed time plus a time per byte, and both change while riding. `link::pace` measures the rate the dash really achieves and moves the size of the next picture to reach the rate the rider prefers: 24, 20 or 15 a second. It never goes below 3 KB, where texts stop being readable, and one late answer does not count: the next ones will be as fast as before.

To fit there, the picture is designed for the encoder: few flat colours that survive quantisation exactly, panels aligned to its blocks, no detail that cannot be read while moving. `jpeg` then weighs every coefficient against its cost in bits. The road ahead and the cards on top get more of them than the edges. When the bike stops, one sharp picture replaces the last one.

## The position

A phone's GPS speaks once a second and late. `nav::Tracker` keeps the bike moving in between, along the route or the matched road, and corrects without jumps. In a tunnel it goes on with the speed the bike itself reports.

## The map

`tools/mapper` turns OpenStreetMap into one file of 11 MB, split in cells that decode in microseconds. Beyond it the same map comes in blocks of some 50 km a side and half a megabyte, rebuilt every month in a release of this repository: `map::Atlas` fetches those near the rider and along the route, and the phone keeps them. Where there is no block it asks OpenFreeMap for tiles and turns them into the same cells, which have no limits. Coordinates are Web Mercator in 32-bit integers, about a centimetre each.

The map on the phone's own screen is Apple's, with the trip on top. The core hands over the routes with a few hundred points each instead of thousands. The status, read once a second, only carries a number that changes when there is something new to fetch.

## Services that may fail

Google gives routes and places the way its own web page does, and Waze gives alerts. Neither is an official interface, so both can stop at any time. A refusal makes the next attempt wait longer, Valhalla and Photon take over from Google, and the map, the fixed cameras and the guidance do not need any of them.

## Finding out on the bike

The dash writes the street, the speed limit, the next turn and the arrival by itself, beside the picture, and has a view with turns only. The picture repeats none of it. `link::session` keeps all of that up to date, also while the map is hidden. What nobody has documented about it is tried by a guided test inside the app: it shows one thing after another, each with a number of its own, and writes down what the rider sees.
