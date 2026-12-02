import Combine
import CoreBluetooth
import Foundation
import WatchKit
import WristcueKit

enum BluetoothAvailability: Equatable {
    case unknown
    case ready
    case poweredOff
    case unauthorized
    case unsupported
}

/// The link to the current PC.
enum LinkPhase: Equatable {
    /// Nothing paired, or the app is off screen.
    case idle
    /// Scanning for a paired PC; it may not be running or in range.
    case searching
    case connecting
    /// Connected, proving the pairing to each other.
    case authenticating
    case ready
    /// The PC no longer has a key for this watch (unpaired there).
    case unknownToComputer
}

enum PairingFailure: Equatable {
    case wrongCode
    case timeout
    case cancelledOnComputer
    case notOpen
    case busy
    case protocolError
    case connectionLost
}

enum PairingPhase: Equatable {
    /// Looking for PCs whose "Pair watch" window is open.
    case searching
    case exchanging(name: String)
    case showingCode(name: String, code: Int, attemptsLeft: Int?)
    case paired(name: String)
    case failed(PairingFailure)
}

enum RemoteMode {
    case slides
    case mouse
    /// Arrow keys around Enter, and Backspace.
    case keys

    /// The mode the switch at the bottom right leads to. The arrow keys are a stop only
    /// when switched on in the settings (off by default).
    func next(keysEnabled: Bool) -> RemoteMode {
        switch self {
        case .slides: return .mouse
        case .mouse: return keysEnabled ? .keys : .slides
        case .keys: return .slides
        }
    }
}

/// A PC seen while pairing whose pairing window is open.
struct OpenComputer: Identifiable, Equatable {
    let id: UUID
    let name: String
}

/// A warning the PC sent back for a command, shown for a few seconds.
struct ComputerWarning: Equatable {
    let status: CommandStatus
    let time: Date
}

/// Owns the Bluetooth LE link to the PC: scanning for the Slidecue service, reading the
/// info characteristic to recognise paired PCs, pairing, the authenticated session,
/// commands, keep-alive and reconnects.
///
/// Everything runs on the main queue (the central manager is created with `queue: nil`).
/// Windows gives its advertisement a new random address each time, so PCs are recognised
/// by the PC id in their info characteristic, never by a remembered peripheral identifier.
final class RemoteCentral: NSObject, ObservableObject {
    // MARK: Published state

    @Published private(set) var bluetooth: BluetoothAvailability = .unknown
    @Published private(set) var link: LinkPhase = .idle
    @Published private(set) var computers: [PairedComputer] = []
    /// The PC the link is for (or being searched for). Only this one is connected to: other
    /// paired PCs in range are skipped until the user picks one in the list.
    @Published private(set) var current: PairedComputer? {
        didSet {
            if current?.id != oldValue?.id {
                store.selectedID = current?.id
                skipped.removeAll()
            }
        }
    }
    @Published private(set) var pairing: PairingPhase?
    @Published private(set) var openComputers: [OpenComputer] = []
    @Published private(set) var warning: ComputerWarning?
    @Published var mode: RemoteMode = .slides

    let diagnostics: DiagnosticsLog

    // MARK: Private state

    private enum Timing {
        static let keepAliveInterval: TimeInterval = 10
        /// No frame from the PC for this long: the link is dead even if not reported.
        static let deadLinkTimeout: TimeInterval = 25
        static let setupTimeout: TimeInterval = 15
        static let pairingTimeout: TimeInterval = 120
        static let resultTimeout: TimeInterval = 1.5
        static let mouseInterval: TimeInterval = 1.0 / 30
        /// CoreBluetooth reports each peripheral once per scan, so a PC that failed to
        /// connect or was skipped only shows up again in a fresh scan.
        static let scanRestart: TimeInterval = 10
        /// The 1 s housekeeping timer coming back this late means the app was suspended.
        static let notableTimerGap: TimeInterval = 3
        /// Diagnostics lines sent to the PC per second, and the most sent after a reconnect.
        static let logLinesPerTick = 4
        static let logBacklog = 150
        /// Older lines are not sent: they would only crowd the radio after an app start.
        static let logBacklogAge: TimeInterval = 15 * 60
        /// No diagnostics lines go out until the mouse pad has rested this long, so they
        /// don't take radio time from pointer movement.
        static let logPauseAfterMouse: TimeInterval = 2
        /// How long another paired PC is left alone before its info is read again.
        static let skipFor: TimeInterval = 120
    }

    private enum GATT {
        static let service = CBUUID(string: WristcueProtocol.serviceUUID)
        /// Some Windows drivers only advertise 16-bit service UUIDs; the PC then offers
        /// the same characteristics under this one.
        static let shortService = CBUUID(string: WristcueProtocol.shortServiceUUID)
        static let services = [service, shortService]
        static let info = CBUUID(string: WristcueProtocol.infoUUID)
        static let rx = CBUUID(string: WristcueProtocol.rxUUID)
        static let tx = CBUUID(string: WristcueProtocol.txUUID)
    }

    /// One connected peripheral and what is known about it.
    private final class Link {
        let peripheral: CBPeripheral
        var info: PCInfo?
        var infoCharacteristic: CBCharacteristic?
        var rx: CBCharacteristic?
        var tx: CBCharacteristic?
        var reassembler = Reassembler()

        init(peripheral: CBPeripheral) {
            self.peripheral = peripheral
        }

        var writeLimit: Int {
            max(20, min(peripheral.maximumWriteValueLength(for: .withoutResponse), Fragments.maxMessage))
        }
    }

    private let store = ComputerStore()
    private var central: CBCentralManager?
    private var demo: String?
    private lazy var runtime = RuntimeSessionKeeper { [weak self] in self?.diagnostics.add($0) }

    private var links: [UUID: Link] = [:]
    /// Peripherals that turned out not to be a paired PC during this scan.
    private var ignored: Set<UUID> = []
    /// Peripherals that turned out to be another PC than the selected one, and when. Kept
    /// across scans for a while, so the watch doesn't connect to them every 10 s to read
    /// their info again while it looks for the selected PC.
    private var skipped: [UUID: Date] = [:]
    /// The link used for the session or the pairing.
    private var active: Link?
    private var session: WatchSession?
    private var watchPairing: WatchPairing?
    private var pairingTarget: UUID?

    private var appIsActive = true
    private var housekeeping: Timer?
    private var mouseTimer: Timer?
    private var phaseSince = Date()
    private var pairingStarted = Date()
    private var lastSent = Date.distantPast
    private var lastReceived = Date.distantPast
    private var scanStarted = Date.distantPast
    private var lastPing = Date.distantPast
    private var lastTick = Date()
    private var lastScene = ""
    /// The PC of the current session keeps a debug log and wants our lines.
    private var diagnosticsWanted = false
    /// The last diagnostics entry sent to the PC.
    private var uploadedThrough = 0
    private var lastRSSI: Int?
    private var consecutiveFailures = 0
    private var reconnectScheduled = false
    /// Commands waiting for their result, for haptic confirmation and dead-link detection.
    private var pending: [UInt32: (command: Command, sent: Date)] = [:]
    private var pendingMove = (dx: 0.0, dy: 0.0)
    /// Pointer speed from the mouse pad's edge zone, in units per second, added every tick.
    private var edgeVelocity = (dx: 0.0, dy: 0.0)
    /// When the edge velocity was last added to the pending movement.
    private var lastEdgeStep: Date?
    private var lastMouseActivity = Date.distantPast
    private var mouseStats = MouseStats()

    /// What the mouse pad did over the last few seconds, for the diagnostics log: whether
    /// touch events and the 30 Hz timer come evenly (each frame should carry about two
    /// touch events), and how often the radio was not ready for the next frame.
    private struct MouseStats {
        var since = Date()
        var touches = 0
        var lastTouch: Date?
        var longestTouchGap: TimeInterval = 0
        var touchesSinceFrame = 0
        /// Frames sent, by how many touch events they carried: none (edge zone only), 1, 2, 3+.
        var framesByTouches = [0, 0, 0, 0]
        var lastTimerFire: Date?
        var lateTimerFires = 0
        var longestTimerGap: TimeInterval = 0
        var busy = 0

        var isEmpty: Bool {
            touches == 0 && framesByTouches.allSatisfy { $0 == 0 }
        }
    }

    var crownEnabled: Bool {
        UserDefaults.standard.object(forKey: "crown.enabled") as? Bool ?? true
    }

    /// The arrow-key screen, off unless switched on in the settings.
    var keysEnabled: Bool {
        UserDefaults.standard.bool(forKey: "keys.enabled")
    }

    var keepAwakeEnabled: Bool {
        UserDefaults.standard.object(forKey: "runtime.enabled") as? Bool ?? true
    }

    // MARK: Lifecycle

    override init() {
        let scenario = UserDefaults.standard.string(forKey: "SlidecueDemo")
        diagnostics = DiagnosticsLog(persistent: scenario == nil)
        super.init()
        computers = store.load()
        // The list is sorted by last use; a PC picked in the list wins even if it was not
        // reached since.
        current = computers.first { $0.id == store.selectedID } ?? computers.first
        if let scenario {
            demo = scenario
            startDemo(scenario)
            return
        }
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
        let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"
        let device = WKInterfaceDevice.current()
        diagnostics.add("app started: Slidecue \(version) (\(build)), watchOS \(device.systemVersion)")
        central = CBCentralManager(delegate: self, queue: nil)
        housekeeping = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            self?.tick()
        }
    }

    private var isPoweredOn: Bool {
        central?.state == .poweredOn
    }

    /// Called from the scene phase. The link exists while the app is active or shown dimmed
    /// with the wrist down (inactive); in the background it is closed and the PC told so.
    func setAppActive(_ active: Bool) {
        guard active != appIsActive else { return }
        appIsActive = active
        guard demo == nil else { return }
        if active {
            diagnostics.add("on screen")
            lastTick = Date()
            consecutiveFailures = 0
            resume()
        } else {
            diagnostics.add("off screen, closing link")
            send(.bye)
            runtime.stop()
            // A moment for Bye to go out before the connection is cancelled.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in
                guard let self, !self.appIsActive else { return }
                self.tearDown(reason: "background")
                self.setLink(.idle)
            }
            ProcessInfo.processInfo.performExpiringActivity(withReason: "Close the link") { expired in
                if !expired {
                    Thread.sleep(forTimeInterval: 0.5)
                }
            }
        }
    }

    /// Makes sure whatever should happen is happening: pairing scan, or the link to a PC.
    private func resume() {
        guard isPoweredOn, appIsActive else { return }
        if pairing != nil {
            scan()
        } else if active == nil, !computers.isEmpty, link != .unknownToComputer {
            setLink(.searching)
            scan()
        }
    }

    private func scan() {
        guard let central, isPoweredOn, !central.isScanning else { return }
        ignored.removeAll()
        scanStarted = Date()
        central.scanForPeripherals(withServices: GATT.services, options: nil)
        diagnostics.add(pairing != nil ? "scanning for PCs to pair" : "scanning for \(current?.name ?? "PC")")
    }

    private func stopScan() {
        if let central, isPoweredOn, central.isScanning {
            central.stopScan()
        }
    }

    private func setLink(_ phase: LinkPhase) {
        if link != phase {
            let held = Date().timeIntervalSince(phaseSince)
            // Only the steps that matter for a dropped link, not every scan.
            if link == .ready || phase == .ready || phase == .idle {
                diagnostics.add("link \(link) → \(phase) after \(Self.seconds(held))")
            }
            link = phase
            phaseSince = Date()
        }
    }

    /// The scene phase as SwiftUI reports it, for the log: the wrist going down or the screen
    /// being covered shows up as "inactive".
    func noteScene(_ phase: String) {
        guard phase != lastScene, demo == nil else { return }
        lastScene = phase
        if phase == "inactive" {
            diagnostics.add("scene inactive (wrist down or screen covered); keep-awake session \(runtime.isRunning ? "running" : "not running")")
        } else {
            diagnostics.add("scene \(phase)")
        }
    }

    private static func seconds(_ interval: TimeInterval) -> String {
        interval < 10 ? String(format: "%.1f s", interval) : "\(Int(interval.rounded())) s"
    }

    private static func ago(_ date: Date) -> String {
        date == .distantPast ? "never" : "\(seconds(Date().timeIntervalSince(date))) ago"
    }

    // MARK: Actions from the UI

    func startPairing() {
        guard demo == nil else { return }
        diagnostics.add("pairing started")
        skipped.removeAll()
        tearDown(reason: "pairing")
        pairing = .searching
        openComputers = []
        pairingStarted = Date()
        mode = .slides
        resume()
    }

    func cancelPairing() {
        guard pairing != nil else { return }
        diagnostics.add("pairing cancelled")
        tearDown(reason: "pairing cancelled")
        pairing = nil
        openComputers = []
        resume()
    }

    func pair(with computer: OpenComputer) {
        guard let link = links[computer.id] else { return }
        beginPairing(on: link)
    }

    /// Makes `computer` the one to connect to and reconnects.
    func select(_ computer: PairedComputer) {
        guard demo == nil, computer.id != current?.id || link != .ready else { return }
        diagnostics.add("\(computer.name) selected")
        current = computer
        tearDown(reason: "switching PC")
        setLink(.idle)
        resume()
    }

    func forget(_ computer: PairedComputer) {
        store.deleteKey(for: computer.id)
        computers.removeAll { $0.id == computer.id }
        store.save(computers)
        if current?.id == computer.id {
            tearDown(reason: "forgot PC")
            current = computers.max { $0.lastUsed < $1.lastUsed }
            setLink(computers.isEmpty ? .idle : .searching)
            resume()
        }
    }

    /// Back from "the PC doesn't know this watch": try again (maybe it was paired anew).
    func retryLink() {
        setLink(.idle)
        resume()
    }

    func next() {
        send(.next)
    }

    func previous() {
        send(.previous)
    }

    func key(_ key: KeyCode) {
        send(.key(key))
    }

    func cycleMode() {
        mode = mode.next(keysEnabled: keysEnabled)
    }

    func click(_ button: MouseButton = .left) {
        send(.mouseButton(button, .click))
    }

    func press(_ action: ButtonAction) {
        send(.mouseButton(.left, action))
    }

    func scroll(_ steps: Int) {
        guard steps != 0 else { return }
        send(.scroll(Int8(clamping: steps)))
    }

    /// Finger movement on the mouse pad, in units for the PC. Collected and sent 30 times a
    /// second.
    func move(dx: Double, dy: Double) {
        pendingMove.dx += dx
        pendingMove.dy += dy
        let now = Date()
        lastMouseActivity = now
        if let last = mouseStats.lastTouch, now.timeIntervalSince(last) < 0.25 {
            mouseStats.longestTouchGap = max(mouseStats.longestTouchGap, now.timeIntervalSince(last))
        }
        mouseStats.lastTouch = now
        mouseStats.touches += 1
        mouseStats.touchesSinceFrame += 1
        startMouseTimer()
    }

    /// Keeps the pointer moving at this speed (units per second) while the finger rests in
    /// the mouse pad's edge zone; zero stops it.
    func setEdgeVelocity(dx: Double, dy: Double) {
        let wasMoving = edgeVelocity.dx != 0 || edgeVelocity.dy != 0
        edgeVelocity = (dx, dy)
        if dx != 0 || dy != 0 {
            if !wasMoving {
                lastEdgeStep = Date()
            }
            lastMouseActivity = Date()
            startMouseTimer()
        } else {
            lastEdgeStep = nil
        }
    }

    private func startMouseTimer() {
        guard mouseTimer == nil else { return }
        mouseTimer = Timer.scheduledTimer(withTimeInterval: Timing.mouseInterval, repeats: true) { [weak self] _ in
            self?.mouseTimerFired()
        }
    }

    private func stopMouseTimer() {
        mouseTimer?.invalidate()
        mouseTimer = nil
        mouseStats.lastTimerFire = nil
    }

    private func mouseTimerFired() {
        let now = Date()
        if let last = mouseStats.lastTimerFire {
            let gap = now.timeIntervalSince(last)
            mouseStats.longestTimerGap = max(mouseStats.longestTimerGap, gap)
            if gap > 1.5 * Timing.mouseInterval {
                mouseStats.lateTimerFires += 1
            }
        }
        mouseStats.lastTimerFire = now
        flushMove()
    }

    private func reportMouseStats() {
        let stats = mouseStats
        let frames = stats.framesByTouches
        diagnostics.add("mouse pad \(Self.seconds(Date().timeIntervalSince(stats.since))): \(stats.touches) touch events (longest gap \(Int(stats.longestTouchGap * 1000)) ms), frames by touch events 0:\(frames[0]) 1:\(frames[1]) 2:\(frames[2]) 3+:\(frames[3]), timer late \(stats.lateTimerFires)× (longest gap \(Int(stats.longestTimerGap * 1000)) ms), radio busy \(stats.busy)×")
    }

    private func flushMove() {
        // By the time that passed, not per call: this also runs whenever the radio is ready
        // again, which made the edge speed depend on the radio (up to 2.5 times as fast).
        if edgeVelocity.dx != 0 || edgeVelocity.dy != 0 {
            let now = Date()
            let elapsed = min(now.timeIntervalSince(lastEdgeStep ?? now), 0.1)
            lastEdgeStep = now
            pendingMove.dx += edgeVelocity.dx * elapsed
            pendingMove.dy += edgeVelocity.dy * elapsed
            lastMouseActivity = now
        }
        let dx = pendingMove.dx.rounded(.towardZero)
        let dy = pendingMove.dy.rounded(.towardZero)
        guard dx != 0 || dy != 0 else {
            if edgeVelocity.dx == 0, edgeVelocity.dy == 0 {
                stopMouseTimer()
            }
            return
        }
        guard let active, let rx = active.rx, let session, link == .ready else {
            pendingMove = (0, 0)
            edgeVelocity = (0, 0)
            lastEdgeStep = nil
            stopMouseTimer()
            return
        }
        // Movement is the one thing sent without response: if the radio is busy, keep
        // collecting and send the sum with the next free slot.
        guard active.peripheral.canSendWriteWithoutResponse else {
            mouseStats.busy += 1
            return
        }
        pendingMove.dx -= dx
        pendingMove.dy -= dy
        guard let frame = try? session.commandFrame(.mouseMove(dx: Int16(clamping: Int(dx)), dy: Int16(clamping: Int(dy)))) else { return }
        for value in Fragments.split(frame, limit: active.writeLimit) {
            active.peripheral.writeValue(value, for: rx, type: .withoutResponse)
        }
        lastSent = Date()
        mouseStats.framesByTouches[min(mouseStats.touchesSinceFrame, 3)] += 1
        mouseStats.touchesSinceFrame = 0
    }

    // MARK: Sending

    private func send(_ command: Command) {
        if demo != nil {
            if command.isFelt {
                WKInterfaceDevice.current().play(.click)
            }
            return
        }
        guard let session, session.isAuthenticated, link == .ready, let frame = try? session.commandFrame(command) else {
            if command.isFelt {
                WKInterfaceDevice.current().play(.failure)
            }
            return
        }
        if command != .bye {
            pending[session.counter] = (command, Date())
        }
        write(frame)
        if command != .ping, command != .bye, keepAwakeEnabled, appIsActive {
            runtime.keepAlive()
        }
    }

    private func ping() {
        lastPing = Date()
        // Signal strength for the log; read from the radio, nothing goes over the air.
        active?.peripheral.readRSSI()
        send(.ping)
    }

    /// Sends diagnostics lines the PC has not had yet, a few per second, so they never crowd
    /// out commands. Not answered and not counted as pending.
    private func uploadDiagnostics() {
        guard diagnosticsWanted, let session, link == .ready,
              Date().timeIntervalSince(lastMouseActivity) > Timing.logPauseAfterMouse else { return }
        let cutoff = Date().addingTimeInterval(-Timing.logBacklogAge)
        let due = diagnostics.entries(after: uploadedThrough, limit: Timing.logBacklog).filter { $0.time > cutoff }
        for entry in due.prefix(Timing.logLinesPerTick) {
            guard let frame = try? session.commandFrame(.log(entry.line)) else { return }
            write(frame)
            uploadedThrough = entry.id
        }
    }

    /// Writes a frame with response, split into values the link can carry.
    private func write(_ frame: Data) {
        guard let active, let rx = active.rx else { return }
        for value in Fragments.split(frame, limit: active.writeLimit) {
            active.peripheral.writeValue(value, for: rx, type: .withResponse)
        }
        lastSent = Date()
    }

    // MARK: Connection management

    /// Closes every connection; the paired list stays.
    private func tearDown(reason: String) {
        stopScan()
        for link in links.values {
            central?.cancelPeripheralConnection(link.peripheral)
        }
        if !links.isEmpty {
            diagnostics.add("disconnect (\(reason))")
        }
        links.removeAll()
        active = nil
        session = nil
        diagnosticsWanted = false
        watchPairing = nil
        pairingTarget = nil
        pending.removeAll()
        pendingMove = (0, 0)
        edgeVelocity = (0, 0)
        lastEdgeStep = nil
        stopMouseTimer()
    }

    private func restart(_ reason: String) {
        diagnostics.add("restarting link: \(reason)")
        consecutiveFailures += 1
        tearDown(reason: reason)
        scheduleReconnect()
    }

    private func scheduleReconnect() {
        guard appIsActive, !reconnectScheduled else { return }
        if pairing == nil {
            setLink(computers.isEmpty ? .idle : .searching)
        }
        reconnectScheduled = true
        // 0.5 s normally, up to 4 s while attempts keep failing.
        let delay = min(4, 0.5 * pow(2, Double(min(consecutiveFailures, 3))))
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            self?.reconnectScheduled = false
            self?.resume()
        }
    }

    private func beginSession(on link: Link, computer: PairedComputer) {
        guard let key = store.key(for: computer.id), let tx = link.tx else { return }
        active = link
        stopScan()
        let sid = randomBytes(4)
        session = WatchSession(sid: sid, watchID: store.watchID, pcID: computer.pcID, pairingKey: key)
        setLink(.authenticating)
        diagnostics.add("authenticating with \(computer.name), write limit \(link.writeLimit) bytes")
        if tx.isNotifying {
            sendHello(on: link)
        } else {
            link.peripheral.setNotifyValue(true, for: tx)
        }
    }

    private func sendHello(on link: Link) {
        guard let session else { return }
        write(session.helloFrame(maxPayload: UInt16(link.writeLimit)))
    }

    private func beginPairing(on link: Link) {
        guard let info = link.info, let tx = link.tx else { return }
        active = link
        pairingTarget = link.peripheral.identifier
        stopScan()
        for other in links.values where other !== link {
            central?.cancelPeripheralConnection(other.peripheral)
        }
        links = [link.peripheral.identifier: link]
        watchPairing = WatchPairing(sid: randomBytes(4), watchID: store.watchID)
        pairing = .exchanging(name: info.name)
        pairingStarted = Date()
        diagnostics.add("pairing with \(info.name)")
        if tx.isNotifying {
            sendPairHello(on: link)
        } else {
            link.peripheral.setNotifyValue(true, for: tx)
        }
    }

    private func sendPairHello(on link: Link) {
        guard let watchPairing else { return }
        write(watchPairing.helloFrame(maxPayload: UInt16(link.writeLimit), name: WKInterfaceDevice.current().name))
    }

    /// Decides what to do with a PC once its info has been read.
    private func handleInfo(_ info: PCInfo, on link: Link) {
        if pairing != nil {
            if info.pairingOpen {
                let entry = OpenComputer(id: link.peripheral.identifier, name: info.name)
                if !openComputers.contains(entry) {
                    openComputers.append(entry)
                    diagnostics.add("pairing open on \(info.name)")
                }
                // With exactly one PC ready to pair, there is nothing to choose.
                DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [weak self] in
                    guard let self, self.pairing == .searching, self.openComputers.count == 1,
                          let only = self.openComputers.first, let link = self.links[only.id] else { return }
                    self.beginPairing(on: link)
                }
            } else {
                ignore(link)
            }
            return
        }
        guard active == nil, let index = computers.firstIndex(where: { $0.pcID == info.pcID }) else {
            ignore(link)
            return
        }
        // Only the selected PC. Taking any paired PC that answered first made the watch
        // jump to another PC in range whenever the link to the chosen one dropped, or right
        // after choosing it (whichever advertised first won).
        guard computers[index].id == current?.id else {
            if skipped[link.peripheral.identifier] == nil {
                diagnostics.add("skipping \(info.name): \(current?.name ?? "another computer") is selected")
            }
            skipped[link.peripheral.identifier] = Date()
            ignore(link)
            return
        }
        var computer = computers[index]
        if computer.name != info.name {
            computer.name = info.name
        }
        computer.lastUsed = Date()
        computers[index] = computer
        store.save(computers)
        current = computer
        beginSession(on: link, computer: computer)
    }

    private func ignore(_ link: Link) {
        ignored.insert(link.peripheral.identifier)
        links[link.peripheral.identifier] = nil
        central?.cancelPeripheralConnection(link.peripheral)
        // Back to searching, so the scan restarts and the PC is tried again (it may have
        // been in the middle of rebuilding its service) instead of waiting for the timeout.
        if pairing == nil, active == nil, links.isEmpty {
            setLink(.searching)
        }
    }

    // MARK: Frames from the PC

    private func handle(_ frame: PCFrame, from link: Link) {
        let sid = session?.sid ?? watchPairing?.sid
        guard frame.sid == sid else { return } // for another watch on the same PC
        lastReceived = Date()
        switch frame {
        case let .challenge(_, nonce, mac):
            guard let session else { return }
            do {
                write(try session.handleChallenge(nonce: nonce, mac: mac))
            } catch {
                // The PC does not hold our key: a different PC with the same id, or a fake.
                diagnostics.add("challenge refused: \(error)")
                restart("challenge refused")
            }
        case let .ready(raw):
            guard let session, session.verifyReady(raw) else {
                restart("bad ready")
                return
            }
            consecutiveFailures = 0
            setLink(.ready)
            lastPing = Date()
            diagnosticsWanted = link.info?.diagnostics == true
            if diagnosticsWanted {
                diagnostics.add("the PC keeps a debug log; sending these lines there")
            }
            WKInterfaceDevice.current().play(.success)
            if keepAwakeEnabled, appIsActive {
                runtime.keepAlive()
            }
        case .unknown:
            diagnostics.add("PC does not know this watch")
            tearDown(reason: "unknown to PC")
            setLink(.unknownToComputer)
        case let .result(raw):
            guard let opened = session?.openResult(raw) else { return }
            let counter = opened.counter
            let status = opened.status
            let entry = pending.removeValue(forKey: counter)
            if let entry, entry.command == .ping {
                let elapsed = Date().timeIntervalSince(entry.sent)
                // Every ping while the PC logs; otherwise only slow ones.
                if diagnosticsWanted || elapsed > 0.5 {
                    let rssi = lastRSSI.map { ", RSSI \($0) dBm" } ?? ""
                    diagnostics.add("ping answered after \(Int(elapsed * 1000)) ms\(rssi)")
                }
            }
            if status == .ok {
                if entry?.command.isFelt == true {
                    WKInterfaceDevice.current().play(.click)
                }
            } else {
                diagnostics.add("PC reports \(status) for #\(counter)")
                warning = ComputerWarning(status: status, time: Date())
                WKInterfaceDevice.current().play(.failure)
            }
        case let .pairCommit(_, commit):
            guard let watchPairing else { return }
            write(watchPairing.handleCommit(commit))
        case let .pairReveal(_, publicKey, nonce):
            guard let watchPairing, let name = link.info?.name else { return }
            do {
                let code = try watchPairing.handleReveal(publicKey: publicKey, nonce: nonce)
                pairing = .showingCode(name: name, code: code, attemptsLeft: nil)
                WKInterfaceDevice.current().play(.notification)
            } catch {
                diagnostics.add("pairing refused: \(error)")
                failPairing(.protocolError)
            }
        case let .pairRetry(_, attemptsLeft):
            if case let .showingCode(name, code, _) = pairing {
                pairing = .showingCode(name: name, code: code, attemptsLeft: attemptsLeft)
                WKInterfaceDevice.current().play(.retry)
            }
        case let .pairConfirm(_, pcID, name, mac):
            guard let watchPairing, pcID == link.info?.pcID else {
                failPairing(.protocolError)
                return
            }
            do {
                let (done, key) = try watchPairing.handleConfirm(pcID: pcID, mac: mac)
                write(done)
                completePairing(pcID: pcID, name: name, key: key, link: link)
            } catch {
                diagnostics.add("confirmation refused: \(error)")
                failPairing(.protocolError)
            }
        case let .pairFail(_, reason):
            let failure: PairingFailure
            switch reason {
            case .wrongCode: failure = .wrongCode
            case .timeout: failure = .timeout
            case .cancelled: failure = .cancelledOnComputer
            case .notOpen: failure = .notOpen
            case .busy: failure = .busy
            case .protocolError: failure = .protocolError
            }
            failPairing(failure)
        }
    }

    private func completePairing(pcID: Data, name: String, key: Data, link: Link) {
        let id = pcID.hexString
        guard store.storeKey(key, for: id) else {
            diagnostics.add("keychain refused the key")
            failPairing(.protocolError)
            return
        }
        let computer = PairedComputer(id: id, name: name, lastUsed: Date())
        computers.removeAll { $0.id == id }
        computers.insert(computer, at: 0)
        store.save(computers)
        current = computer
        pairing = .paired(name: name)
        watchPairing = nil
        diagnostics.add("paired with \(name)")
        WKInterfaceDevice.current().play(.success)
        // Straight into a session on the same connection, after a moment to read "Paired".
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [weak self] in
            guard let self, case .paired = self.pairing else { return }
            self.pairing = nil
            self.openComputers = []
            if self.links[link.peripheral.identifier] != nil, link.peripheral.state == .connected {
                self.beginSession(on: link, computer: computer)
            } else {
                self.tearDown(reason: "after pairing")
                self.resume()
            }
        }
    }

    private func failPairing(_ failure: PairingFailure) {
        diagnostics.add("pairing failed: \(failure)")
        tearDown(reason: "pairing failed")
        pairing = .failed(failure)
        WKInterfaceDevice.current().play(.failure)
    }

    // MARK: Watchdog

    private func tick() {
        let now = Date()
        let gap = now.timeIntervalSince(lastTick)
        lastTick = now
        guard isPoweredOn, appIsActive else { return }
        if gap > Timing.notableTimerGap {
            diagnostics.add("timer paused for \(Self.seconds(gap)) (app suspended?), link \(link), last frame from PC \(Self.ago(lastReceived))")
        }
        if now.timeIntervalSince(mouseStats.since) >= 5 {
            if !mouseStats.isEmpty {
                reportMouseStats()
            }
            mouseStats = MouseStats()
        }

        if let pairing {
            switch pairing {
            case .searching, .exchanging, .showingCode:
                if now.timeIntervalSince(pairingStarted) > Timing.pairingTimeout {
                    failPairing(.timeout)
                }
            case .paired, .failed:
                break
            }
            return
        }

        switch link {
        case .connecting, .authenticating:
            if now.timeIntervalSince(phaseSince) > Timing.setupTimeout {
                restart("setup took too long")
            }
        case .ready:
            let silence = now.timeIntervalSince(lastReceived)
            if silence > Timing.deadLinkTimeout {
                restart("no answer from PC for \(Self.seconds(silence)), last ping \(Self.ago(lastPing)), last write \(Self.ago(lastSent))")
                return
            }
            // Ping when nothing went out for a while (the PC drops silent sessions), and when
            // nothing came back for a while: pointer moves get no answer, so a mouse pad in
            // steady use never heard from the PC and ended the link as dead after 25 s.
            if now.timeIntervalSince(lastSent) > Timing.keepAliveInterval
                || (silence > Timing.keepAliveInterval && now.timeIntervalSince(lastPing) > Timing.keepAliveInterval) {
                ping()
            }
            // A felt command without a result: tell the presenter by touch.
            for (counter, entry) in pending where now.timeIntervalSince(entry.sent) > Timing.resultTimeout {
                pending[counter] = nil
                if entry.command.isFelt {
                    WKInterfaceDevice.current().play(.retry)
                    diagnostics.add("no result for #\(counter)")
                } else if entry.command == .ping {
                    diagnostics.add("no answer to ping #\(counter) within \(Self.seconds(Timing.resultTimeout))")
                }
            }
            uploadDiagnostics()
        case .searching:
            if links.isEmpty, central?.isScanning == true, now.timeIntervalSince(scanStarted) > Timing.scanRestart {
                stopScan()
            }
            resume()
        case .idle, .unknownToComputer:
            break
        }
        if let warning, now.timeIntervalSince(warning.time) > 8 {
            self.warning = nil
        }
    }

    // MARK: Demo (simulator screenshots; the simulator has no Bluetooth)

    private func startDemo(_ scenario: String) {
        bluetooth = .ready
        let desktop = PairedComputer(id: "f1f2f3f4f5f6f7f8", name: "DESKTOP-DION", lastUsed: Date())
        let ubuntu = PairedComputer(id: "a1a2a3a4a5a6a7a8", name: "ubuntu-arbeit", lastUsed: Date().addingTimeInterval(-86_400))
        computers = [desktop, ubuntu]
        current = desktop
        link = .ready
        switch scenario {
        case "mouse":
            mode = .mouse
        case "keys":
            mode = .keys
        case "pairing":
            pairing = .showingCode(name: "DESKTOP-DION", code: 482_913, attemptsLeft: nil)
        case "computers":
            break
        case "empty":
            computers = []
            current = nil
            link = .idle
        case "searching":
            link = .searching
        case "warning":
            warning = ComputerWarning(status: .blocked, time: Date().addingTimeInterval(3600))
        default:
            break
        }
        diagnostics.add("demo mode: \(scenario)")
    }
}

// MARK: - CBCentralManagerDelegate

extension RemoteCentral: CBCentralManagerDelegate {
    func centralManagerDidUpdateState(_ central: CBCentralManager) {
        switch central.state {
        case .poweredOn:
            bluetooth = .ready
            resume()
        case .poweredOff:
            bluetooth = .poweredOff
            tearDown(reason: "Bluetooth off")
            setLink(.idle)
        case .unauthorized:
            bluetooth = .unauthorized
        case .unsupported:
            bluetooth = .unsupported
        default:
            bluetooth = .unknown
        }
        diagnostics.add("Bluetooth: \(bluetooth)")
    }

    func centralManager(_ central: CBCentralManager, didDiscover peripheral: CBPeripheral, advertisementData: [String: Any], rssi RSSI: NSNumber) {
        let id = peripheral.identifier
        guard links[id] == nil, !ignored.contains(id) else { return }
        if pairing == nil, let since = skipped[id] {
            guard Date().timeIntervalSince(since) > Timing.skipFor else { return }
            skipped[id] = nil
        }
        guard pairing == .searching || (pairing == nil && active == nil) else { return }
        let link = Link(peripheral: peripheral)
        links[id] = link
        peripheral.delegate = self
        if pairing == nil {
            setLink(.connecting)
        }
        diagnostics.add("found a Slidecue service (RSSI \(RSSI) dBm), connecting")
        central.connect(peripheral, options: nil)
    }

    func centralManager(_ central: CBCentralManager, didConnect peripheral: CBPeripheral) {
        guard links[peripheral.identifier] != nil else {
            central.cancelPeripheralConnection(peripheral)
            return
        }
        peripheral.discoverServices(GATT.services)
    }

    func centralManager(_ central: CBCentralManager, didFailToConnect peripheral: CBPeripheral, error: Error?) {
        diagnostics.add("connect failed: \(Self.describe(error))")
        links[peripheral.identifier] = nil
        if active == nil {
            stopScan() // only a fresh scan reports this PC again
            scheduleReconnect()
        }
    }

    func centralManager(_ central: CBCentralManager, didDisconnectPeripheral peripheral: CBPeripheral, error: Error?) {
        let id = peripheral.identifier
        let wasActive = active?.peripheral.identifier == id
        guard links.removeValue(forKey: id) != nil else { return }
        guard wasActive else {
            // Lost while reading its services or info: look again now, not after the timeout.
            if pairing == nil, active == nil, links.isEmpty {
                diagnostics.add("disconnected during setup: \(Self.describe(error))")
                stopScan()
                scheduleReconnect()
            }
            return
        }
        let rssi = lastRSSI.map { ", last RSSI \($0) dBm" } ?? ""
        diagnostics.add("disconnected: \(Self.describe(error)); last frame from PC \(Self.ago(lastReceived)), last write \(Self.ago(lastSent))\(rssi)")
        active = nil
        session = nil
        diagnosticsWanted = false
        pending.removeAll()
        if let pairing {
            switch pairing {
            case .exchanging, .showingCode:
                failPairing(.connectionLost)
            default:
                break
            }
            return
        }
        consecutiveFailures += 1
        scheduleReconnect()
    }
}

extension RemoteCentral {
    /// A CoreBluetooth error with its code, so the log tells a lost radio link (6) from the
    /// PC closing the connection (7).
    static func describe(_ error: Error?) -> String {
        guard let error else { return "no error given" }
        guard let bluetooth = error as? CBError else {
            let ns = error as NSError
            return "\(ns.localizedDescription) (\(ns.domain) \(ns.code))"
        }
        let meaning: String
        switch bluetooth.code {
        case .connectionTimeout: meaning = "link lost: supervision timeout"
        case .peripheralDisconnected: meaning = "the PC closed the connection"
        case .connectionFailed: meaning = "connection failed"
        default: meaning = bluetooth.localizedDescription
        }
        return "\(meaning) (CBError \(bluetooth.code.rawValue))"
    }
}

private extension Command {
    /// Commands the presenter feels: a tap when the PC carried them out, a buzz when not.
    var isFelt: Bool {
        switch self {
        case .next, .previous, .key: return true
        default: return false
        }
    }
}

// MARK: - CBPeripheralDelegate

extension RemoteCentral: CBPeripheralDelegate {
    func peripheral(_ peripheral: CBPeripheral, didReadRSSI RSSI: NSNumber, error: Error?) {
        if error == nil {
            lastRSSI = RSSI.intValue
        }
    }

    func peripheral(_ peripheral: CBPeripheral, didDiscoverServices error: Error?) {
        guard let service = peripheral.services?.first(where: { GATT.services.contains($0.uuid) }) else {
            if let link = links[peripheral.identifier] {
                ignore(link)
            }
            return
        }
        peripheral.discoverCharacteristics([GATT.info, GATT.rx, GATT.tx], for: service)
    }

    func peripheral(_ peripheral: CBPeripheral, didDiscoverCharacteristicsFor service: CBService, error: Error?) {
        guard let link = links[peripheral.identifier] else { return }
        for characteristic in service.characteristics ?? [] {
            switch characteristic.uuid {
            case GATT.info: link.infoCharacteristic = characteristic
            case GATT.rx: link.rx = characteristic
            case GATT.tx: link.tx = characteristic
            default: break
            }
        }
        guard let info = link.infoCharacteristic, link.rx != nil, link.tx != nil else {
            diagnostics.add("PC is missing a characteristic")
            ignore(link)
            return
        }
        peripheral.readValue(for: info)
    }

    func peripheral(_ peripheral: CBPeripheral, didUpdateValueFor characteristic: CBCharacteristic, error: Error?) {
        guard let link = links[peripheral.identifier], let value = characteristic.value, error == nil else { return }
        switch characteristic.uuid {
        case GATT.info:
            guard let info = try? PCInfo.decode(value) else {
                diagnostics.add("unreadable PC info")
                ignore(link)
                return
            }
            link.info = info
            handleInfo(info, on: link)
        case GATT.tx:
            guard link === active, let message = link.reassembler.push(value) else { return }
            do {
                handle(try PCFrame.decode(message), from: link)
            } catch {
                diagnostics.add("bad frame: \(error)")
            }
        default:
            break
        }
    }

    func peripheral(_ peripheral: CBPeripheral, didUpdateNotificationStateFor characteristic: CBCharacteristic, error: Error?) {
        guard let link = links[peripheral.identifier], link === active, characteristic.uuid == GATT.tx else { return }
        if let error {
            diagnostics.add("subscribe failed: \(error.localizedDescription)")
            if pairing != nil {
                failPairing(.connectionLost)
            } else {
                restart("subscribe failed")
            }
            return
        }
        guard characteristic.isNotifying else { return }
        if watchPairing != nil {
            sendPairHello(on: link)
        } else if session != nil {
            sendHello(on: link)
        }
    }

    func peripheral(_ peripheral: CBPeripheral, didWriteValueFor characteristic: CBCharacteristic, error: Error?) {
        if let error {
            diagnostics.add("write failed: \(error.localizedDescription)")
        }
    }

    func peripheralIsReady(toSendWriteWithoutResponse peripheral: CBPeripheral) {
        flushMove()
    }

    func peripheral(_ peripheral: CBPeripheral, didModifyServices invalidatedServices: [CBService]) {
        // Windows reports changes to any app's GATT services on the PC; only ours matter.
        guard active?.peripheral.identifier == peripheral.identifier,
              invalidatedServices.contains(where: { GATT.services.contains($0.uuid) }) else { return }
        restart("the PC changed its Slidecue service")
    }
}
