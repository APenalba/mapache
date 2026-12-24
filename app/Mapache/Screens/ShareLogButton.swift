import SwiftUI

/// Says what is in the log before it leaves the phone.
struct ShareLogButton: View {
    var isBig = false
    @State private var log: Log?

    private struct Log: Identifiable {
        let url: URL
        let hasPlaces: Bool
        var id: URL { url }
    }

    /// Two megabytes to read, so not on the main thread.
    private nonisolated static func export() async -> Log {
        let url = await LogFile.shared.export()
        let text = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
        // The oldest lines go first, so any of these tells that there was a ride.
        let signs = [" position: first one", " \(LogFile.speech): ", " core: trip"]
        return Log(url: url, hasPlaces: signs.contains { text.contains($0) })
    }

    var body: some View {
        Button {
            Task {
                log = await Self.export()
            }
        } label: {
            if isBig {
                Label("Share log", systemImage: "square.and.arrow.up")
                    .font(.title2.weight(.bold))
                    .frame(maxWidth: .infinity, minHeight: 60)
            } else {
                Label("Share log", systemImage: "square.and.arrow.up")
            }
        }
        .sheet(item: $log) { log in
            VStack(alignment: .leading, spacing: 16) {
                Text("Share log").font(.title2.weight(.bold))
                Text(
                    log.hasPlaces
                        ? "It says what the app did, and it may say where you have been: street names, destinations and times. Send it only to someone you trust."
                        : "It says what the app did. There are no places in it yet."
                )
                Spacer()
                ShareLink(item: log.url) {
                    Label("Share", systemImage: "square.and.arrow.up")
                        .font(.title2.weight(.bold))
                        .foregroundStyle(Color.onAccent)
                        .frame(maxWidth: .infinity, minHeight: 60)
                }
                .buttonStyle(.borderedProminent)
                .buttonBorderShape(.roundedRectangle(radius: 20))
            }
            .padding(24)
            .presentationDetents([.medium])
        }
    }
}
