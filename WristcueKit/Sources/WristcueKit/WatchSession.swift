import Foundation

/// The watch's half of an authenticated connection (docs/PROTOCOL.md, "Session").
///
/// Hello → Challenge → Auth → Ready, then commands with a rising counter and a 16-byte tag
/// under keys that are new for every connection.
public final class WatchSession {
    public let sid: Data
    private let watchID: Data
    private let pcID: Data
    private let pairingKey: Data
    private let nonce: Data
    private var keys: ProtocolCrypto.SessionKeys?
    public private(set) var counter: UInt32 = 0

    public init(sid: Data, watchID: Data, pcID: Data, pairingKey: Data, nonce: Data = randomBytes(16)) {
        self.sid = sid
        self.watchID = watchID
        self.pcID = pcID
        self.pairingKey = pairingKey
        self.nonce = nonce
    }

    public func helloFrame(maxPayload: UInt16) -> Data {
        WatchFrame.hello(sid: sid, watchID: watchID, maxPayload: maxPayload, nonce: nonce)
    }

    /// Checks that the PC knows the pairing key and answers with our proof.
    public func handleChallenge(nonce pcNonce: Data, mac: Data) throws -> Data {
        let keys = ProtocolCrypto.sessionKeys(pairingKey: pairingKey, watchNonce: nonce, pcNonce: pcNonce, watchID: watchID, pcID: pcID)
        let expected = ProtocolCrypto.authPCMAC(auth: keys.auth, sid: sid, watchNonce: nonce, pcNonce: pcNonce)
        guard ProtocolCrypto.equal(expected, mac) else { throw ProtocolError.badMAC }
        self.keys = keys
        return WatchFrame.auth(sid: sid, mac: ProtocolCrypto.authWatchMAC(auth: keys.auth, sid: sid, watchNonce: nonce, pcNonce: pcNonce))
    }

    public func verifyReady(_ frame: Data) -> Bool {
        guard let keys, let body = ProtocolCrypto.open(key: keys.result, frame: frame) else { return false }
        return Data([UInt8](body)[2..<6]) == sid
    }

    public var isAuthenticated: Bool {
        keys != nil
    }

    /// A tagged command frame with the next counter value.
    public func commandFrame(_ command: Command) throws -> Data {
        guard let keys else { throw ProtocolError.notReady }
        counter &+= 1
        var body = WatchFrame.header(FrameKind.command)
        body.append(le: counter)
        body.append(command.encoded)
        return ProtocolCrypto.seal(key: keys.command, body: body)
    }

    public func openResult(_ frame: Data) -> (counter: UInt32, status: CommandStatus)? {
        guard let keys, let body = ProtocolCrypto.open(key: keys.result, frame: frame) else { return nil }
        let bytes = [UInt8](body)
        guard bytes.count == 11, bytes[1] == FrameKind.result, Data(bytes[2..<6]) == sid else { return nil }
        return (readLE32(Data(bytes[6..<10])), CommandStatus(byte: bytes[10]))
    }
}
