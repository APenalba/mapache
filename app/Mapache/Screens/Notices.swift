import SwiftUI

/// What the rider should know now, the most important first. It lies over the map, so that nothing
/// moves when it changes.
struct Notices: View {
    @Environment(Engine.self) private var engine
    @Environment(\.accessibilityReduceMotion) private var isStill
    let open: (SettingsPage) -> Void

    var body: some View {
        let notices = Array(all.prefix(2))
        VStack(spacing: 8) {
            ForEach(notices) { notice in
                NoticeView(notice: notice, open: open)
                    .transition(isStill ? .opacity : .move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(.snappy, value: notices)
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
    }

    private var all: [Notice] {
        let status = engine.status
        let isOffline = engine.connection == .offline
        var notices: [Notice] = []
        func add(_ kind: Notice.Kind, _ symbol: String, _ text: String, _ page: SettingsPage? = nil) {
            notices.append(Notice(kind: kind, symbol: symbol, text: text, page: page))
        }

        if let alert = status.alert { add(.alert, "exclamationmark.triangle.fill", alert) }
        if engine.permission != .authorizedAlways || !engine.seesWholePosition,
            engine.permission != .notDetermined
        {
            add(
                .problem, "location.slash.fill",
                String(localized: "Set Location to Always and turn on Precise Location"), .connection)
        }
        if status.openingLink {
            add(
                .busy, "link",
                isOffline
                    ? String(localized: "No signal to open the link. It goes on when it is back.")
                    : String(localized: "Looking for the place in the link"))
        }
        if let ends = engine.signatureEnds, ends.timeIntervalSinceNow < 2 * 86_400 {
            let when = ends.formatted(.relative(presentation: .named))
            add(
                .problem, "calendar.badge.exclamationmark",
                String(localized: "Mapache stops opening \(when). Renew it in SideStore."), .about)
        }
        if isOffline {
            add(
                .problem, "wifi.slash",
                String(localized: "No connection. The map on the phone goes on, without traffic."))
        }
        switch status.map {
        case .unknown:
            add(
                .problem, "map",
                String(localized: "There is no map of this area yet. It needs a connection."), .maps)
        case .roadsOnly:
            add(
                .problem, "map",
                String(localized: "Speed limits and fixed cameras are not known here"), .maps)
        case .coming where !isOffline:
            add(.busy, "arrow.down", String(localized: "Downloading the map of this area"))
        default: break
        }
        if !isOffline, status.waze == .failing {
            add(
                .problem, "person.2.slash",
                String(localized: "Waze is not answering: no police or accident alerts for now"))
        }
        if !isOffline, status.traffic == .failing {
            add(.problem, "car.2", String(localized: "No traffic information right now"))
        }
        return notices
    }
}

private struct Notice: Identifiable, Equatable {
    enum Kind { case alert, problem, busy }

    let kind: Kind
    let symbol: String
    let text: String
    let page: SettingsPage?

    /// The distance of an alert changes every second: it is still the same one.
    var id: String { kind == .alert ? "alert" : symbol }
}

private struct NoticeView: View {
    let notice: Notice
    let open: (SettingsPage) -> Void

    var body: some View {
        if let page = notice.page {
            Button { open(page) } label: { label }.buttonStyle(.press)
        } else {
            label.accessibilityElement(children: .combine)
        }
    }

    @ViewBuilder private var label: some View {
        let shape = RoundedRectangle(cornerRadius: 20, style: .continuous)
        let row = HStack(spacing: 10) {
            if notice.kind == .busy {
                ProgressView()
            } else {
                Image(systemName: notice.symbol)
                    .foregroundStyle(notice.kind == .alert ? Color.ink : .orange)
            }
            Text(notice.text)
                .multilineTextAlignment(.leading)
                .monospacedDigit()
                .frame(maxWidth: .infinity, alignment: .leading)
            if notice.page != nil {
                Image(systemName: "chevron.right").font(.footnote.weight(.semibold))
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: 46)
        if notice.kind == .alert {
            row.font(.headline).foregroundStyle(Color.ink).background(Color.warning, in: shape)
        } else {
            row.font(.subheadline.weight(.semibold)).foregroundStyle(.primary).floating(in: shape)
        }
    }
}
