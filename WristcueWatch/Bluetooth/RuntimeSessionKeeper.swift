import Foundation
import WatchKit

/// Keeps the app frontmost during a talk with an extended runtime session ("mindfulness":
/// frontmost, up to one hour, documented to let the app keep talking to a Bluetooth
/// device). None of the session types describes a remote control; fine for internal
/// TestFlight builds, not for App Store review. Switchable in the settings.
///
/// A session can only start while the app is active, so it is (re)started on interactions
/// and renewed when less than 15 minutes are left.
final class RuntimeSessionKeeper: NSObject, WKExtendedRuntimeSessionDelegate {
    private var session: WKExtendedRuntimeSession?
    private let log: (String) -> Void

    init(log: @escaping (String) -> Void) {
        self.log = log
    }

    var isRunning: Bool {
        session?.state == .running
    }

    /// Starts a session, or replaces one that runs out within 15 minutes.
    func keepAlive() {
        if let session, session.state == .running || session.state == .scheduled {
            guard let expiry = session.expirationDate, expiry.timeIntervalSinceNow < 15 * 60 else { return }
            session.invalidate()
        }
        let new = WKExtendedRuntimeSession()
        new.delegate = self
        session = new
        new.start()
    }

    func stop() {
        session?.invalidate()
        session = nil
    }

    func extendedRuntimeSessionDidStart(_ extendedRuntimeSession: WKExtendedRuntimeSession) {
        log("runtime session started")
    }

    func extendedRuntimeSessionWillExpire(_ extendedRuntimeSession: WKExtendedRuntimeSession) {
        log("runtime session expires soon")
    }

    func extendedRuntimeSession(
        _ extendedRuntimeSession: WKExtendedRuntimeSession,
        didInvalidateWith reason: WKExtendedRuntimeSessionInvalidationReason,
        error: Error?
    ) {
        log("runtime session ended (\(reason.rawValue))\(error.map { ": \($0.localizedDescription)" } ?? "")")
        if session === extendedRuntimeSession {
            session = nil
        }
    }
}
