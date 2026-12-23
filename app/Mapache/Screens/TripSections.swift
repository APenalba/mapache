import MapKit
import SwiftUI

/// The trip under way: where it goes, what comes next, when it ends, other ways, and a big stop.
struct TripSections: View {
    @Environment(Engine.self) private var engine
    let trip: Trip
    let openMap: () -> Void

    var body: some View {
        Section {
            TripPreview(destination: trip.destination, open: openMap)
                .listRowInsets(EdgeInsets())
            if trip.hasOutlook {
                Text(trip.next).font(.title2.weight(.semibold))
            }
            TripOutlook(trip: trip)
            Button(role: .destructive) {
                engine.stopTrip()
            } label: {
                Label {
                    Text("Stop")
                } icon: {
                    // A list would give it the colour of its links.
                    Image(systemName: "xmark").foregroundStyle(.white)
                }
                .font(.title2.weight(.bold))
                .frame(maxWidth: .infinity, minHeight: 56)
            }
            .buttonStyle(.borderedProminent)
            .buttonBorderShape(.roundedRectangle(radius: 20))
            .tint(.red)
        } header: {
            Text(trip.destination.name)
                .font(.title2.weight(.bold))
                .foregroundStyle(Color.primary)
                .textCase(nil)
        }
        if trip.routes.count > 1 {
            Section {
                RouteCards(routes: trip.routes)
                    .listRowInsets(EdgeInsets(top: 12, leading: 12, bottom: 12, trailing: 12))
            }
        }
    }
}

/// The whole route at a glance. A tap opens the map to move it.
private struct TripPreview: View {
    @Environment(Engine.self) private var engine
    @State private var drawing = TripDrawing()
    let destination: PlaceInfo
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            Map(position: .constant(position), interactionModes: []) {
                UserAnnotation()
                TripMapContent(drawing: drawing, destination: destination)
            }
            .mapStyle(.standard(emphasis: .muted))
            // The sign of the destination stands over its place.
            .safeAreaPadding(.top, 32)
            .allowsHitTesting(false)
            .frame(height: 170)
            .overlay(alignment: .topTrailing) {
                Image(systemName: "arrow.up.left.and.arrow.down.right")
                    .font(.headline)
                    .padding(10)
                    .background(.regularMaterial, in: .circle)
                    .padding(10)
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityElement()
        .accessibilityLabel("Map of the route")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction(.default, open)
        .task(id: engine.overviewNews) {
            guard engine.overviewNews != nil else { return }
            drawing.show(await engine.overview())
        }
    }

    private var position: MapCameraPosition {
        drawing.frame.map(MapCameraPosition.rect) ?? .automatic
    }
}

/// When the trip ends, or why that is not known.
struct TripOutlook: View {
    let trip: Trip

    var body: some View {
        if trip.failed {
            Label("No route found. Trying again.", systemImage: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
                .frame(minHeight: 60)
        } else if trip.hasOutlook {
            HStack(alignment: .top) {
                figure("Arrival", TripFormat.time(trip.arrivalUnixS))
                figure("Time left", TripFormat.duration(trip.remainingS))
                figure("Distance", TripFormat.distance(trip.remainingM))
            }
        } else {
            HStack(spacing: 12) {
                ProgressView()
                Text("Looking for the best route")
            }
            .frame(minHeight: 60)
        }
    }

    private func figure(_ title: LocalizedStringKey, _ value: String) -> some View {
        VStack(alignment: .leading) {
            Text(title).font(.subheadline).foregroundStyle(.secondary)
            Text(value)
                .font(.title3.weight(.semibold).monospacedDigit())
                .minimumScaleFactor(0.7)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

/// The ways to go, side by side to leave room for the map.
struct RouteCards: View {
    @Environment(Engine.self) private var engine
    let routes: [RouteChoice]

    var body: some View {
        HStack(spacing: 8) {
            ForEach(Array(routes.enumerated()), id: \.offset) { index, route in
                Button {
                    engine.choose(route: index)
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(TripFormat.duration(route.durationS))
                            .font(.title3.weight(.bold).monospacedDigit())
                        Text(TripFormat.distance(route.lengthM)).font(.subheadline)
                        Text(route.summary).font(.footnote).lineLimit(1)
                    }
                    .foregroundStyle(route.chosen ? Color.route : .primary)
                    .padding(12)
                    .frame(maxWidth: .infinity, minHeight: 80, alignment: .leading)
                    .background(
                        route.chosen ? Color.routeEdge : Color(.secondarySystemFill),
                        in: .rect(cornerRadius: 16, style: .continuous))
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(route.chosen ? .isSelected : [])
            }
        }
    }
}

extension Trip {
    /// There is a route, and with it what comes next and when it ends.
    fileprivate var hasOutlook: Bool { !failed && !(calculating && routes.isEmpty) }
}

enum TripFormat {
    static func time(_ unixS: Int64) -> String {
        Date(timeIntervalSince1970: TimeInterval(unixS)).formatted(date: .omitted, time: .shortened)
    }

    static func duration(_ seconds: UInt32) -> String {
        Duration.seconds(max(60, Int(seconds)))
            .formatted(.units(allowed: [.hours, .minutes], width: .narrow))
    }

    static func distance(_ metres: UInt32) -> String {
        // Metric like the dash, whatever the region of the phone.
        let language = Locale.current.language.languageCode?.identifier ?? "en"
        return Measurement(value: Double(metres), unit: UnitLength.meters).formatted(
            .measurement(width: .abbreviated, usage: .road)
                .locale(Locale(identifier: "\(language)_ES")))
    }
}
