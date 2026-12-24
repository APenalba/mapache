import Foundation

/// What happened, for when something goes wrong on the road. Two files of 1 MB: the older one is
/// dropped when the newer one is full.
final class LogFile: @unchecked Sendable {
    static let shared = LogFile()

    private static let limit: UInt64 = 1_000_000
    private let queue = DispatchQueue(label: "log", qos: .utility)
    private let current = Store.folder.appending(path: "log.txt")
    private let older = Store.folder.appending(path: "log-older.txt")
    private let stamp = Date.VerbatimFormatStyle(
        format: """
            \(year: .defaultDigits)-\(month: .twoDigits)-\(day: .twoDigits) \
            \(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased)):\(minute: .twoDigits):\
            \(second: .twoDigits).\(secondFraction: .fractional(3))
            """,
        timeZone: .current, calendar: .init(identifier: .gregorian))
    private var file: FileHandle?
    private var size: UInt64 = 0

    func add(_ topic: String, _ text: String) {
        let date = Date()
        queue.async { self.write("\(date.formatted(self.stamp)) \(topic): \(text)\n") }
    }

    /// The topic of what the voice says, which names streets.
    static let speech = "says"

    /// Both files in one, ready to share. Without places, the streets that were spoken are left out.
    func export(withPlaces: Bool = true) async -> URL {
        await withCheckedContinuation { done in
            queue.async {
                var all = (try? Data(contentsOf: self.older)) ?? Data()
                all.append((try? Data(contentsOf: self.current)) ?? Data())
                if !withPlaces {
                    let lines = String(decoding: all, as: UTF8.self).split(separator: "\n")
                    let others = lines.filter { !$0.contains(" \(Self.speech): ") }
                    all = Data(others.joined(separator: "\n").utf8)
                }
                let url = URL.temporaryDirectory.appending(path: "mapache-log.txt")
                try? all.write(to: url)
                done.resume(returning: url)
            }
        }
    }

    private func write(_ line: String) {
        if file == nil || size > Self.limit { open() }
        let data = Data(line.utf8)
        try? file?.write(contentsOf: data)
        size += UInt64(data.count)
    }

    private func open() {
        let files = FileManager.default
        if size > Self.limit {
            try? file?.close()
            try? files.removeItem(at: older)
            try? files.moveItem(at: current, to: older)
        }
        if !files.fileExists(atPath: current.path) {
            files.createFile(atPath: current.path, contents: nil, attributes: Store.protection)
        }
        file = try? FileHandle(forWritingTo: current)
        size = (try? file?.seekToEnd()) ?? 0
    }
}
