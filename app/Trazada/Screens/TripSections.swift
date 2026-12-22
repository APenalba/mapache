import SwiftUI

/// The trip under way: what comes next, when it ends, other ways to go, and a big stop.
struct TripSections: View {
    @Environment(Engine.self) private var engine
    let trip: Trip

    var body: some View {
        Section(trip.destination.name) {
            if trip.failed {
                Label("No route found. Trying again.", systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.orange)
                    .frame(minHeight: 60)
            } else if trip.calculating && trip.routes.isEmpty {
                HStack(spacing: 12) {
                    ProgressView()
                    Text("Looking for the best route")
                }
                .frame(minHeight: 60)
            } else {
                Text(trip.next).font(.title2.weight(.semibold))
                HStack(alignment: .top) {
                    figure("Arrival", Self.time(trip.arrivalUnixS))
                    figure("Time left", Self.duration(trip.remainingS))
                    figure("Distance", Self.distance(trip.remainingM))
                }
            }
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
        }
        if trip.routes.count > 1 {
            Section("Routes") {
                ForEach(Array(trip.routes.enumerated()), id: \.offset) { index, route in
                    Button {
                        engine.choose(route: index)
                    } label: {
                        row(route)
                    }
                    .foregroundStyle(.primary)
                    .accessibilityAddTraits(route.chosen ? .isSelected : [])
                }
            }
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

    private func row(_ route: RouteChoice) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 4) {
                Text(route.summary).font(.headline)
                Text(verbatim: "\(Self.duration(route.durationS)) · \(Self.distance(route.lengthM))")
                    .foregroundStyle(.secondary)
            }
            Spacer()
            if route.chosen {
                Image(systemName: "checkmark").fontWeight(.bold).foregroundStyle(.tint)
            }
        }
        .frame(minHeight: 60)
        .contentShape(.rect)
    }

    private static func time(_ unixS: Int64) -> String {
        Date(timeIntervalSince1970: TimeInterval(unixS)).formatted(date: .omitted, time: .shortened)
    }

    private static func duration(_ seconds: UInt32) -> String {
        Duration.seconds(max(60, Int(seconds)))
            .formatted(.units(allowed: [.hours, .minutes], width: .narrow))
    }

    private static func distance(_ metres: UInt32) -> String {
        // Metric like the dash, whatever the region of the phone.
        let language = Locale.current.language.languageCode?.identifier ?? "en"
        return Measurement(value: Double(metres), unit: UnitLength.meters).formatted(
            .measurement(width: .abbreviated, usage: .road)
                .locale(Locale(identifier: "\(language)_ES")))
    }
}
