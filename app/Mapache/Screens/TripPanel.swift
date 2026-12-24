import SwiftUI

/// The trip under way: when it ends, other ways, and how to change or end it.
struct TripPanel: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dynamicTypeSize) private var typeSize
    let trip: Trip
    let change: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 0) {
                Text(trip.destination.name)
                    .font(.title3.weight(.bold))
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityAddTraits(.isHeader)
                StarButton(place: trip.destination)
            }
            .padding(.leading, 6)
            TripOutlook(trip: trip).padding(.horizontal, 6)
            if trip.routes.count > 1, trip.remainingS != nil, trip.phase != .arrived {
                RouteCards(trip: trip)
            }
            let sides =
                typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 10))
            sides {
                Button(action: change) { Text("Change").panelAction(.quiet, .primary) }
                Button { engine.stopTrip() } label: {
                    Text("End route").panelAction(.ending, .white)
                }
            }
            .buttonStyle(.press)
        }
    }
}

/// When the trip ends, or why that is not known.
private struct TripOutlook: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dynamicTypeSize) private var typeSize
    let trip: Trip

    var body: some View {
        switch trip.phase {
        case .arrived:
            state("You have arrived", symbol: "flag.checkered")
        case .waitingForPosition where engine.permission == .denied:
            state("Mapache may not see where you are", symbol: "location.slash.fill")
        case .waitingForPosition:
            state("Waiting for the GPS. Go out under the open sky.")
        case .failed:
            state("No route found. Trying again.", symbol: "exclamationmark.triangle.fill")
        default:
            if let seconds = trip.remainingS, let metres = trip.remainingM {
                figures(seconds, metres)
            } else if trip.phase == .wrongWay {
                state(
                    "The times come back when you follow the route",
                    symbol: "arrow.uturn.backward")
            } else {
                state("Calculating the route")
            }
        }
    }

    private func figures(_ seconds: UInt32, _ metres: UInt32) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            let sides =
                typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
                : AnyLayout(HStackLayout(alignment: .lastTextBaseline, spacing: 20))
            sides {
                if let arrival = trip.arrivalUnixS {
                    figure("arrival", TripFormat.time(arrival), .largeTitle)
                }
                figure("left", TripFormat.duration(seconds), .title3)
                figure("distance", TripFormat.distance(metres), .title3)
            }
            if !trip.hasTraffic {
                Label("Without live traffic", systemImage: "car.2")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func figure(
        _ title: LocalizedStringKey, _ value: String, _ style: Font.TextStyle
    ) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(value)
                .font(.system(style, design: .rounded, weight: .bold).monospacedDigit())
                .contentTransition(.numericText())
                .lineLimit(1)
                .minimumScaleFactor(0.6)
            Text(title).font(.footnote).foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
    }

    /// With a symbol it stays like that. Without one, something is under way.
    private func state(_ text: LocalizedStringKey, symbol: String? = nil) -> some View {
        HStack(spacing: 12) {
            if let symbol {
                Image(systemName: symbol).foregroundStyle(Color.brand)
            } else {
                ProgressView()
            }
            Text(text).font(.headline)
        }
        .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

/// The ways to go. The one of now shows what is left of it, the others what they would add.
private struct RouteCards: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dynamicTypeSize) private var typeSize
    let trip: Trip

    var body: some View {
        let sides =
            typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(spacing: 8)) : AnyLayout(HStackLayout(spacing: 8))
        sides {
            ForEach(Array(trip.routes.prefix(3).enumerated()), id: \.offset) { index, route in
                Button {
                    if !route.chosen { engine.choose(route: index, of: trip.routesId) }
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(time(route))
                            .font(.system(.headline, design: .rounded, weight: .bold).monospacedDigit())
                        Text(route.summary).font(.footnote)
                    }
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .foregroundStyle(route.chosen ? Color.route : .primary)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
                    .background(
                        route.chosen ? Color.ink : .quiet,
                        in: .rect(cornerRadius: 18, style: .continuous))
                    .contentShape(.rect(cornerRadius: 18))
                }
                .buttonStyle(.press)
                .accessibilityAddTraits(route.chosen ? .isSelected : [])
            }
        }
    }

    private func time(_ route: RouteChoice) -> String {
        route.chosen
            ? TripFormat.duration(trip.remainingS ?? route.durationS)
            : TripFormat.difference(route.extraS)
    }
}

@MainActor
enum TripFormat {
    static func time(_ unixS: Int64) -> String {
        Date(timeIntervalSince1970: TimeInterval(unixS)).formatted(date: .omitted, time: .shortened)
    }

    static func duration(_ seconds: UInt32) -> String {
        Duration.seconds(max(60, Int(seconds)))
            .formatted(.units(allowed: [.hours, .minutes], width: .abbreviated))
    }

    /// "+6 min", against the route of now.
    static func difference(_ seconds: Int32) -> String {
        let minutes = Int((Double(seconds) / 60).rounded())
        guard minutes != 0 else { return String(localized: "Same time") }
        let time = Duration.seconds(abs(minutes) * 60)
            .formatted(.units(allowed: [.hours, .minutes], width: .abbreviated))
        return (minutes > 0 ? "+" : "−") + time
    }

    /// In the units of the dash. The language stays that of the phone.
    static func distance(_ metres: UInt32) -> String {
        let language = Locale.current.language.languageCode?.identifier ?? "en"
        let region =
            switch Engine.shared.options.units {
            case .metric: "ES"
            case .feet: "US"
            case .yards: "GB"
            }
        return Measurement(value: Double(metres), unit: UnitLength.meters).formatted(
            .measurement(width: .abbreviated, usage: .road)
                .locale(Locale(identifier: "\(language)_\(region)")))
    }
}
