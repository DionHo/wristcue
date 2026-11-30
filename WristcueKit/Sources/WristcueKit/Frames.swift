import Foundation

/// Frame type bytes, as in desktop/proto/src/frame.rs.
enum FrameKind {
    static let pairHello: UInt8 = 0x01
    static let pairCommit: UInt8 = 0x02
    static let pairKey: UInt8 = 0x03
    static let pairReveal: UInt8 = 0x04
    static let pairDone: UInt8 = 0x05
    static let pairConfirm: UInt8 = 0x06
    static let pairFail: UInt8 = 0x07
    static let pairRetry: UInt8 = 0x08
    static let hello: UInt8 = 0x10
    static let challenge: UInt8 = 0x11
    static let auth: UInt8 = 0x12
    static let unknown: UInt8 = 0x13
    static let ready: UInt8 = 0x14
    static let command: UInt8 = 0x20
    static let result: UInt8 = 0x21
}

public enum MouseButton: UInt8, Equatable {
    case left = 0
    case right = 1
}

/// Click is the usual case; down and up let the watch drag ("tap, then hold and move").
public enum ButtonAction: UInt8, Equatable {
    case click = 0
    case down = 1
    case up = 2
}

/// Keys of the arrow-key mode.
public enum KeyCode: UInt8, Equatable {
    case up = 0
    case down = 1
    case left = 2
    case right = 3
    case enter = 4
    case backspace = 5
}

public enum Command: Equatable {
    case next
    case previous
    /// One key of the arrow-key mode, pressed and released.
    case key(KeyCode)
    /// Relative pointer movement in points; the PC applies speed and acceleration.
    case mouseMove(dx: Int16, dy: Int16)
    case mouseButton(MouseButton, ButtonAction)
    /// Wheel steps, positive scrolls up (away from the user).
    case scroll(Int8)
    case ping
    case bye
    /// A diagnostics line for the PC's debug log; only sent when the PC asks for it (info
    /// flag), never answered.
    case log(String)

    /// Longest diagnostics line, in bytes of UTF-8.
    public static let maxLogLength = 400

    var encoded: Data {
        switch self {
        case .next: return Data([0x01])
        case .previous: return Data([0x02])
        case let .key(key): return Data([0x03, key.rawValue])
        case let .mouseMove(dx, dy):
            var data = Data([0x10])
            data.append(le: UInt16(bitPattern: dx))
            data.append(le: UInt16(bitPattern: dy))
            return data
        case let .mouseButton(button, action): return Data([0x11, button.rawValue, action.rawValue])
        case let .scroll(steps): return Data([0x12, UInt8(bitPattern: steps)])
        case .ping: return Data([0x30])
        case .bye: return Data([0x31])
        case let .log(text): return Data([0x32]) + Data(clippedUTF8(text, to: Command.maxLogLength))
        }
    }
}

/// What happened to a command on the PC.
public enum CommandStatus: UInt8, Equatable {
    case ok = 0
    /// Windows: the foreground window runs as administrator and ignores injected input.
    case blocked = 1
    /// Wayland: the remote desktop permission is missing on the PC.
    case permissionMissing = 2
    case inputUnavailable = 3
    case unsupported = 4
    case failed = 5

    init(byte: UInt8) {
        self = CommandStatus(rawValue: byte) ?? .failed
    }
}

public enum PairFailReason: UInt8, Equatable {
    case wrongCode = 1
    case timeout = 2
    case cancelled = 3
    case notOpen = 4
    case busy = 5
    case protocolError = 6

    init(byte: UInt8) {
        self = PairFailReason(rawValue: byte) ?? .protocolError
    }
}

/// Frames the watch sends.
public enum WatchFrame {
    static func header(_ kind: UInt8) -> Data {
        Data([WristcueProtocol.version, kind])
    }

    public static func pairHello(sid: Data, watchID: Data, maxPayload: UInt16, name: String) -> Data {
        var data = header(FrameKind.pairHello) + sid + watchID
        data.append(le: maxPayload)
        data.append(name: name)
        return data
    }

    public static func pairKey(sid: Data, publicKey: Data, nonce: Data) -> Data {
        header(FrameKind.pairKey) + sid + publicKey + nonce
    }

    public static func pairDone(sid: Data, mac: Data) -> Data {
        header(FrameKind.pairDone) + sid + mac
    }

    public static func hello(sid: Data, watchID: Data, maxPayload: UInt16, nonce: Data) -> Data {
        var data = header(FrameKind.hello) + sid + watchID
        data.append(le: maxPayload)
        return data + nonce
    }

    public static func auth(sid: Data, mac: Data) -> Data {
        header(FrameKind.auth) + sid + mac
    }
}

/// Frames the PC sends. Tagged frames stay raw; the session checks their tags.
public enum PCFrame: Equatable {
    case pairCommit(sid: Data, commit: Data)
    case pairReveal(sid: Data, publicKey: Data, nonce: Data)
    case pairConfirm(sid: Data, pcID: Data, name: String, mac: Data)
    case pairFail(sid: Data, reason: PairFailReason)
    case pairRetry(sid: Data, attemptsLeft: Int)
    case challenge(sid: Data, nonce: Data, mac: Data)
    case unknown(sid: Data)
    case ready(Data)
    case result(Data)

    public static func decode(_ data: Data) throws -> PCFrame {
        var reader = ByteReader(data)
        guard data.count >= 2 else { throw ProtocolError.empty }
        let version = try reader.u8()
        guard version == WristcueProtocol.version else { throw ProtocolError.version(version) }
        let kind = try reader.u8()
        let frame: PCFrame
        switch kind {
        case FrameKind.pairCommit:
            frame = .pairCommit(sid: try reader.take(4), commit: try reader.take(32))
        case FrameKind.pairReveal:
            frame = .pairReveal(sid: try reader.take(4), publicKey: try reader.take(32), nonce: try reader.take(16))
        case FrameKind.pairConfirm:
            frame = .pairConfirm(sid: try reader.take(4), pcID: try reader.take(8), name: try reader.name(), mac: try reader.take(32))
        case FrameKind.pairFail:
            frame = .pairFail(sid: try reader.take(4), reason: PairFailReason(byte: try reader.u8()))
        case FrameKind.pairRetry:
            frame = .pairRetry(sid: try reader.take(4), attemptsLeft: Int(try reader.u8()))
        case FrameKind.challenge:
            frame = .challenge(sid: try reader.take(4), nonce: try reader.take(16), mac: try reader.take(32))
        case FrameKind.unknown:
            frame = .unknown(sid: try reader.take(4))
        case FrameKind.ready:
            guard data.count == 2 + 4 + WristcueProtocol.tagLength else { throw ProtocolError.length }
            return .ready(Data(data))
        case FrameKind.result:
            guard data.count == 2 + 4 + 4 + 1 + WristcueProtocol.tagLength else { throw ProtocolError.length }
            return .result(Data(data))
        default:
            throw ProtocolError.unexpectedKind(kind)
        }
        try reader.end()
        return frame
    }

    /// The session tag: a watch drops frames meant for another watch on the same PC.
    public var sid: Data {
        switch self {
        case let .pairCommit(sid, _), let .pairReveal(sid, _, _), let .pairConfirm(sid, _, _, _),
             let .pairFail(sid, _), let .pairRetry(sid, _), let .challenge(sid, _, _), let .unknown(sid):
            return sid
        case let .ready(raw), let .result(raw):
            return Data([UInt8](raw)[2..<6])
        }
    }
}

/// The UTF-8 bytes of `text`, cut to at most `limit` without splitting a character.
func clippedUTF8(_ text: String, to limit: Int) -> [UInt8] {
    var utf8 = [UInt8](text.utf8)
    guard utf8.count > limit else { return utf8 }
    var cut = limit
    // Continuation bytes look like 10xxxxxx; don't end inside a character.
    while cut > 0, utf8[cut] & 0xC0 == 0x80 {
        cut -= 1
    }
    utf8 = Array(utf8[..<cut])
    return utf8
}
