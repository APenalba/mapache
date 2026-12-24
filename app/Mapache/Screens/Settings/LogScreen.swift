import SwiftUI

/// Says what is in the log before it leaves the phone.
struct LogScreen: View {
    @State private var log: Log?
    @State private var hasPlaces = false

    private struct Log {
        let url: URL
        let bytes: Int64
    }

    var body: some View {
        List {
            Section {
                if let log {
                    ShareLink(item: log.url) {
                        LabeledContent {
                            Text(log.bytes, format: .byteCount(style: .file))
                        } label: {
                            Label("Share log", systemImage: "square.and.arrow.up").font(.headline)
                        }
                    }
                } else {
                    ProgressView()
                }
            } footer: {
                Text("If something goes wrong on the road, this file says what the app was doing. It stays on the phone until you share it.")
            }
            Section {
                Label(
                    "Times, connection with the motorcycle and errors", systemImage: "list.bullet")
                Toggle("With what the voice said", isOn: $hasPlaces)
            } header: {
                Text("What it contains")
            } footer: {
                Text(
                    hasPlaces
                        ? "It names streets where you have been. Send it only to someone you trust."
                        : "The sentences with names of streets are left out.")
            }
        }
        .settingsRows()
        .navigationTitle("Log")
        .task(id: hasPlaces) { log = await Self.export(withPlaces: hasPlaces) }
    }

    private nonisolated static func export(withPlaces: Bool) async -> Log {
        let url = await LogFile.shared.export(withPlaces: withPlaces)
        let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
        return Log(url: url, bytes: Int64(size))
    }
}
