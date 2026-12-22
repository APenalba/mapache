import ExternalAccessory
import UIKit

/// Finds the dash and keeps a session with it. The core decides what is said.
@MainActor
final class DashLink {
    /// The dash was found or went away.
    var onPresence: () -> Void = {}
    private(set) var isPresent = false

    private static let dashProtocol = "com.garmin.navilite.data"
    private let core: Trazada
    private var session: DashSession?
    private var retryAt: UInt64 = 0

    init(core: Trazada) {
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
                    if arrived { self?.retryAt = 0 }
                    self?.look()
                }
            }
        }
        EAAccessoryManager.shared().registerForLocalNotifications()
        look()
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
        LogFile.shared.add(
            "link",
            "opening \(accessory.name), \(accessory.modelNumber), firmware \(accessory.firmwareRevision)")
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
            LogFile.shared.add("link", "no session: another app has it")
            core.dashClosed(nowMs: Clock.nowMs)
            retry(afterMs: 1500)
            return
        }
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

/// One conversation with the dash: a thread reads and another one writes, so that acknowledgements
/// are read while a picture is being drawn or sent.
private final class DashSession: NSObject, StreamDelegate, @unchecked Sendable {
    private let session: EASession
    private let input: InputStream
    private let output: OutputStream
    private let core: Trazada
    private let ended: @MainActor @Sendable () -> Void
    private let reader = Wake()
    private let writer = Wake()

    private let lock = NSLock()
    private var reason: String?
    private var opened = 0

    init?(_ session: EASession, core: Trazada, ended: @escaping @MainActor @Sendable () -> Void) {
        guard let input = session.inputStream, let output = session.outputStream else { return nil }
        self.session = session
        self.input = input
        self.output = output
        self.core = core
        self.ended = ended
    }

    /// The threads hold on to the session until both have finished.
    func start() {
        let threads = DispatchGroup()
        for (name, work) in [("dash.read", read), ("dash.write", write)] {
            threads.enter()
            let thread = Thread {
                work()
                threads.leave()
            }
            thread.name = name
            thread.qualityOfService = .userInteractive
            thread.start()
        }
        threads.notify(queue: .main) {
            self.core.dashClosed(nowMs: Clock.nowMs)
            LogFile.shared.add("link", "closed: \(self.reason ?? "")")
            MainActor.assumeIsolated { self.ended() }
        }
    }

    func end(_ reason: String) {
        lock.withLock { if self.reason == nil { self.reason = reason } }
        reader.signal()
        writer.signal()
    }

    private var isOver: Bool { lock.withLock { reason != nil } }
    private var isOpen: Bool { lock.withLock { opened == 2 } }

    private func read() {
        reader.attach()
        attach(input)
        while !isOver { reader.wait(seconds: 60) }
        detach(input)
    }

    private func write() {
        writer.attach()
        attach(output)
        let start = Clock.nowMs
        while !isOver, !isOpen {
            if Clock.nowMs > start + 4000 { end("the streams did not open") }
            writer.wait(seconds: 0.5)
        }
        LogFile.shared.add("link", "streams open: \(isOpen), \(Clock.nowMs - start) ms")
        sendMessages()
        // What is already on its way may leave: cutting it short can hang the dash.
        Thread.sleep(forTimeInterval: 0.2)
        detach(output)
    }

    private func sendMessages() {
        var message = Data()
        var sent = 0
        var movedAt = Clock.nowMs
        var checkedAt = movedAt
        var smallest = Int.max
        while !isOver {
            let now = Clock.nowMs
            if now >= checkedAt + 500 {
                checkedAt = now
                if core.dashIsDead(nowMs: now) { return end("the dash is silent") }
            }
            if sent == message.count {
                let next = core.nextWrite(nowMs: now)
                guard let data = next.data, !data.isEmpty else {
                    writer.wait(seconds: Double(max(1, next.askAgainMs)) / 1000)
                    continue
                }
                message = data
                sent = 0
                movedAt = now
            }
            guard output.hasSpaceAvailable else {
                if now > movedAt + 8000 { return end("the dash takes no more data") }
                writer.wait(seconds: 0.1)
                continue
            }
            let count = message.withUnsafeBytes { bytes in
                output.write(
                    bytes.baseAddress!.assumingMemoryBound(to: UInt8.self) + sent,
                    maxLength: message.count - sent)
            }
            if count < 0 { return end(failure(of: output)) }
            if count == 0 {
                // It said there was room. No event will come, so ask again shortly.
                if now > movedAt + 8000 { return end("the dash takes no more data") }
                writer.wait(seconds: 0.005)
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
            lock.withLock { opened += 1 }
            writer.signal()
        case .hasBytesAvailable:
            receive()
        case .errorOccurred:
            end(failure(of: stream))
        case .endEncountered:
            end("the dash hung up")
        default:
            // Room to write: this event alone has already woken the writer.
            break
        }
    }

    private func receive() {
        var buffer = [UInt8](repeating: 0, count: 8192)
        while !isOver, input.hasBytesAvailable {
            let count = input.read(&buffer, maxLength: buffer.count)
            guard count > 0 else { break }
            core.dashReceived(nowMs: Clock.nowMs, data: Data(buffer[..<count]))
            writer.signal()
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
