import Foundation

/// The watch's half of pairing (docs/PROTOCOL.md, "Pairing").
///
/// The PC commits to its key first; the watch only shows the code after checking that the
/// revealed key matches that commitment. Whoever sits in the middle then cannot make the
/// codes on both sides match except by chance (1 in 10^6).
public final class WatchPairing {
    public let sid: Data
    private let watchID: Data
    private let keyPair: PairingKeyPair
    private let nonce: Data
    private var commit: Data?
    private var keys: ProtocolCrypto.PairingKeys?
    private var transcript: Data?

    /// The six-digit code once known, to show on the watch.
    public private(set) var code: Int?

    public init(sid: Data, watchID: Data, keyPair: PairingKeyPair = PairingKeyPair(), nonce: Data = randomBytes(16)) {
        self.sid = sid
        self.watchID = watchID
        self.keyPair = keyPair
        self.nonce = nonce
    }

    public func helloFrame(maxPayload: UInt16, name: String) -> Data {
        WatchFrame.pairHello(sid: sid, watchID: watchID, maxPayload: maxPayload, name: name)
    }

    /// The PC committed to its key; answer with ours.
    public func handleCommit(_ commit: Data) -> Data {
        self.commit = commit
        return WatchFrame.pairKey(sid: sid, publicKey: keyPair.publicKey, nonce: nonce)
    }

    /// The PC revealed its key: check it against the commitment and work out the code.
    @discardableResult
    public func handleReveal(publicKey pcPublic: Data, nonce pcNonce: Data) throws -> Int {
        guard let commit else { throw ProtocolError.notReady }
        guard ProtocolCrypto.equal(ProtocolCrypto.commitment(pcPublic: pcPublic, pcNonce: pcNonce), commit) else {
            throw ProtocolError.commitMismatch
        }
        let shared = try keyPair.sharedSecret(with: pcPublic)
        let transcript = ProtocolCrypto.transcript(
            sid: sid, watchID: watchID, commit: commit, watchPublic: keyPair.publicKey, watchNonce: nonce,
            pcPublic: pcPublic, pcNonce: pcNonce
        )
        let keys = ProtocolCrypto.pairingKeys(shared: shared, transcript: transcript)
        let code = ProtocolCrypto.code(sas: keys.sas)
        self.transcript = transcript
        self.keys = keys
        self.code = code
        return code
    }

    /// The PC accepted the code. Returns PairDone and the long-term key to store under `pcID`.
    public func handleConfirm(pcID: Data, mac: Data) throws -> (doneFrame: Data, pairingKey: Data) {
        guard let keys, let transcript else { throw ProtocolError.notReady }
        let expected = ProtocolCrypto.confirmPCMAC(confirm: keys.confirm, transcript: transcript, pcID: pcID)
        guard ProtocolCrypto.equal(expected, mac) else { throw ProtocolError.badMAC }
        let done = WatchFrame.pairDone(sid: sid, mac: ProtocolCrypto.confirmWatchMAC(confirm: keys.confirm, transcript: transcript, pcID: pcID))
        return (done, keys.pair)
    }
}

/// "482913" → "482 913": easier to read off the watch and type.
public func formatPairingCode(_ code: Int) -> String {
    let digits = String(code)
    let padded = String(repeating: "0", count: max(0, 6 - digits.count)) + digits
    return String(padded.prefix(3)) + " " + String(padded.suffix(3))
}
