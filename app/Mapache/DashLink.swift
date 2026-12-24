import ExternalAccessory
import UIKit

/// Finds the dash and keeps a session with it. The core decides what is said.
@MainActor
final class DashLink {
    /// The dash was found or went away.
    var onPresence: () -> Void = {}
    private(set) var isPresent = false

    private static let dashProtocol = "com.garmin.navilite.data"
    private let core: Mapache
    private var session: DashSession?
    private var retryAt: UInt64 = 0
    /// Tries in a row in which iOS gave no session.
    private var refusals = 0

    init(core: Mapache) {
        self.core = core
    }

    func start() {
        let center = NotificationCenter.default
        for name in [Notification.Name.EAAccessoryDidConnect, .EAAccessoryDidDisconnect] {
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                let accessory = note.userInfo?[EAAccessoryKey] as? EAAccessory
                let name = accessory?.name ?? "accessory"
                let arrived = note.name == .EAAccessoryDidConnect
                MainActor.assumeIsolated {
                    LogFile.shared.add("link", "\(name) \(arrived ? "connected" : "disconnected")")
                    if arrived {
                        self?.retryAt = 0
                        self?.refusals = 0
                    }
                    self?.look()
                }
            }
        }
        EAAccessoryManager.shared().registerForLocalNotifications()
        look()
    }

    /// The list of iOS, to pair the motorcycle without leaving the app.
    func pair() {
        EAAccessoryManager.shared().showBluetoothAccessoryPicker(withNameFilter: nil) {
            @Sendable error in
            LogFile.shared.add("link", "pairing: \(error?.localizedDescription ?? "done")")
        }
    }

    /// Called on every notice and once a second as well, because iOS forgets some notices.
    func look() {
        let accessory = EAAccessoryManager.shared().connectedAccessories.first {
            $0.protocolStrings.contains(Self.dashProtocol)
        }
        if isPresent != (accessory != nil) {
            isPresent = accessory != nil
            LogFile.shared.add("link", isPresent ? "dash found" : "dash gone")
            onPresence()
        }
        guard let accessory else {
            session?.end("the dash is gone")
            return
        }
        guard session == nil, Clock.nowMs >= retryAt else { return }
        open(accessory)
    }

    private func open(_ accessory: EAAccessory) {
        if refusals == 0 {
            LogFile.shared.add(
                "link",
                "opening \(accessory.name), \(accessory.modelNumber), firmware \(accessory.firmwareRevision)")
        }
        core.dashOpened(nowMs: Clock.nowMs)
        guard let streams = EASession(accessory: accessory, forProtocol: Self.dashProtocol),
            let session = DashSession(
                streams, core: core,
                ended: { [weak self] in
                    self?.session = nil
                    self?.retry(afterMs: 1500)
                })
        else {
            // The dash is there but somebody else is talking to it. The core sees a session that
            // drops at once and works out that another app is in the way.
            // It may go on for hours, which would leave no room in the log for anything else.
            if refusals == 0 { LogFile.shared.add("link", "no session: another app has it") }
            core.dashClosed(nowMs: Clock.nowMs)
            retry(afterMs: min(1500 << UInt64(min(refusals, 4)), 15_000))
            refusals += 1
            return
        }
        if refusals > 0 { LogFile.shared.add("link", "session after \(refusals) refusals") }
        refusals = 0
        self.session = session
        session.start()
    }

    private func retry(afterMs delay: UInt64) {
        retryAt = Clock.nowMs + delay
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(Int(delay))) { [weak self] in
            MainActor.assumeIsolated { self?.look() }
        }
    }
}

/// One conversation with the dash, on a thread of its own.
private final class DashSession: NSObject, StreamDelegate, @unchecked Sendable {
    private let session: EASession
    private let input: InputStream
    private let output: OutputStream
    private let core: Mapache
    private let ended: @MainActor @Sendable () -> Void
    private let wake = Wake()

    private let lock = NSLock()
    private var reason: String?
    private var opened = 0

    init?(_ session: EASession, core: Mapache, ended: @escaping @MainActor @Sendable () -> Void) {
        guard let input = session.inputStream, let output = session.outputStream else { return nil }
        self.session = session
        self.input = input
        self.output = output
        self.core = core
        self.ended = ended
    }

    /// The thread holds on to the session until it has finished.
    func start() {
        let thread = Thread {
            self.run()
            DispatchQueue.main.async {
                self.core.dashClosed(nowMs: Clock.nowMs)
                LogFile.shared.add("link", "closed: \(self.reason ?? "")")
                MainActor.assumeIsolated { self.ended() }
            }
        }
        thread.name = "dash"
        thread.qualityOfService = .userInteractive
        thread.start()
    }

    func end(_ reason: String) {
        lock.withLock { if self.reason == nil { self.reason = reason } }
        wake.signal()
    }

    private var isOver: Bool { lock.withLock { reason != nil } }
    private var isOpen: Bool { opened == 2 }

    private func run() {
        wake.attach()
        attach(input)
        attach(output)
        let start = Clock.nowMs
        while !isOver, !isOpen {
            if Clock.nowMs > start + 4000 { end("the streams did not open") }
            wake.wait(seconds: 0.5)
        }
        LogFile.shared.add("link", "streams open: \(isOpen), \(Clock.nowMs - start) ms")
        talk()
        // What is already on its way may leave: cutting it short can hang the dash.
        let drained = Clock.nowMs + 200
        while Clock.nowMs < drained { wake.wait(seconds: 0.05) }
        detach(input)
        detach(output)
    }

    private func talk() {
        var message = Data()
        var sent = 0
        var movedAt = Clock.nowMs
        var checkedAt = movedAt
        var smallest = Int.max
        while !isOver {
            // Acknowledgements first: they decide what is sent next.
            wake.wait(seconds: 0)
            let now = Clock.nowMs
            if now >= checkedAt + 500 {
                checkedAt = now
                if core.dashIsDead(nowMs: now) { return end("the dash is silent") }
            }
            if sent == message.count {
                let next = core.nextWrite(nowMs: now)
                guard let data = next.data, !data.isEmpty else {
                    wake.wait(seconds: Double(max(1, next.askAgainMs)) / 1000)
                    continue
                }
                message = data
                sent = 0
                movedAt = now
            }
            guard output.hasSpaceAvailable else {
                if now > movedAt + 8000 { return end("the dash takes no more data") }
                wake.wait(seconds: 0.1)
                continue
            }
            // This thread lasts for the whole ride, and so would what the stream leaves behind.
            let count = autoreleasepool {
                message.withUnsafeBytes { bytes in
                    output.write(
                        bytes.baseAddress!.assumingMemoryBound(to: UInt8.self) + sent,
                        maxLength: message.count - sent)
                }
            }
            if count < 0 { return end(failure(of: output)) }
            if count == 0 {
                // It said there was room. No event will come, so ask again shortly.
                if now > movedAt + 8000 { return end("the dash takes no more data") }
                wake.wait(seconds: 0.005)
                continue
            }
            if count < message.count - sent, count < smallest {
                smallest = count
                LogFile.shared.add("link", "took \(count) of \(message.count - sent) bytes at once")
            }
            sent += count
            movedAt = now
        }
    }

    func stream(_ stream: Stream, handle event: Stream.Event) {
        switch event {
        case .openCompleted:
            opened += 1
        case .hasBytesAvailable:
            receive()
        case .errorOccurred:
            end(failure(of: stream))
        case .endEncountered:
            end("the dash hung up")
        default:
            // Room to write: this event alone has already woken the thread.
            break
        }
    }

    private func receive() {
        var buffer = [UInt8](repeating: 0, count: 8192)
        while !isOver, input.hasBytesAvailable {
            let count = input.read(&buffer, maxLength: buffer.count)
            guard count > 0 else { break }
            core.dashReceived(nowMs: Clock.nowMs, data: Data(buffer[..<count]))
        }
    }

    private func failure(of stream: Stream) -> String {
        "stream failed: \(stream.streamError?.localizedDescription ?? "no reason given")"
    }

    private func attach(_ stream: Stream) {
        stream.delegate = self
        stream.schedule(in: .current, forMode: .default)
        stream.open()
    }

    private func detach(_ stream: Stream) {
        stream.close()
        stream.remove(from: .current, forMode: .default)
        stream.delegate = nil
    }
}

/// Lets a thread sleep in its run loop until a stream event, a signal or a deadline. A signal sent
/// while the thread was busy ends its next sleep, so none is lost.
private final class Wake: @unchecked Sendable {
    private let source: CFRunLoopSource
    private let lock = NSLock()
    private var loop: CFRunLoop?

    init() {
        var context = CFRunLoopSourceContext()
        context.perform = { _ in }
        source = CFRunLoopSourceCreate(nil, 0, &context)
    }

    /// Binds it to the thread that will wait.
    func attach() {
        lock.withLock { loop = CFRunLoopGetCurrent() }
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, .defaultMode)
    }

    func signal() {
        CFRunLoopSourceSignal(source)
        if let loop = lock.withLock({ loop }) { CFRunLoopWakeUp(loop) }
    }

    func wait(seconds: Double) {
        _ = autoreleasepool { CFRunLoopRunInMode(.defaultMode, seconds, true) }
    }
}
