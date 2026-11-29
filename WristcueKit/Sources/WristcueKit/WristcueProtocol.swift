import Foundation

/// Identifiers shared with the PC companion (desktop/proto). See docs/PROTOCOL.md.
public enum WristcueProtocol {
    /// Version byte at the start of every frame and of the info characteristic.
    public static let version: UInt8 = 1

    /// The PC advertises this 128-bit service.
    public static let serviceUUID = "D5B8E34B-30D4-4B2F-ADD0-6EC11AEC7513"
    /// The same service under a 16-bit UUID, for Windows drivers that abort advertising the
    /// 128-bit one. Not assigned by the Bluetooth SIG; the watch scans for both and checks
    /// the characteristics and the info value, so a stranger using it is simply skipped.
    public static let shortServiceUUID = "D5B8"
    /// Read: protocol version, "pairing open" flag, PC id and the PC's chosen name.
    public static let infoUUID = "D5B8E34C-30D4-4B2F-ADD0-6EC11AEC7513"
    /// Write (with and without response): frames from the watch.
    public static let rxUUID = "D5B8E34D-30D4-4B2F-ADD0-6EC11AEC7513"
    /// Notify: frames from the PC.
    public static let txUUID = "D5B8E34E-30D4-4B2F-ADD0-6EC11AEC7513"

    /// Longest name either side shows, in bytes of UTF-8.
    public static let maxNameLength = 40
    /// Length of the truncated tag on command, ready and result frames.
    public static let tagLength = 16
    /// Wrong codes the PC accepts before it ends a pairing.
    public static let pairingAttempts = 3
}
