#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation

/// Every key derivation and MAC of the protocol, mirroring desktop/proto/src/crypto.rs.
/// Only CryptoKit primitives: X25519, SHA-256, HMAC-SHA256, HKDF-SHA256.
public enum ProtocolCrypto {
    static func sha256(_ parts: Data...) -> Data {
        var hasher = SHA256()
        for part in parts {
            hasher.update(data: part)
        }
        return Data(hasher.finalize())
    }

    static func hmac(_ key: Data, _ parts: Data...) -> Data {
        var mac = HMAC<SHA256>(key: SymmetricKey(data: key))
        for part in parts {
            mac.update(data: part)
        }
        return Data(mac.finalize())
    }

    static func hkdf96(ikm: Data, salt: Data, info: Data) -> (Data, Data, Data) {
        let key = HKDF<SHA256>.deriveKey(inputKeyMaterial: SymmetricKey(data: ikm), salt: salt, info: info, outputByteCount: 96)
        let bytes = key.withUnsafeBytes { [UInt8]($0) }
        return (Data(bytes[0..<32]), Data(bytes[32..<64]), Data(bytes[64..<96]))
    }

    /// Constant-time comparison for MACs and tags.
    public static func equal(_ a: Data, _ b: Data) -> Bool {
        guard a.count == b.count else { return false }
        var difference: UInt8 = 0
        for (x, y) in zip(a, b) {
            difference |= x ^ y
        }
        return difference == 0
    }

    static func label(_ text: String) -> Data {
        Data(text.utf8)
    }

    public static func commitment(pcPublic: Data, pcNonce: Data) -> Data {
        sha256(label("wristcue/v1/commit"), pcPublic, pcNonce)
    }

    public static func transcript(sid: Data, watchID: Data, commit: Data, watchPublic: Data, watchNonce: Data, pcPublic: Data, pcNonce: Data) -> Data {
        sha256(label("wristcue/v1/transcript"), sid, watchID, commit, watchPublic, watchNonce, pcPublic, pcNonce)
    }

    public struct PairingKeys {
        public let sas: Data
        public let confirm: Data
        public let pair: Data
    }

    public static func pairingKeys(shared: Data, transcript: Data) -> PairingKeys {
        let (sas, confirm, pair) = hkdf96(ikm: shared, salt: transcript, info: label("wristcue/v1/pairing"))
        return PairingKeys(sas: sas, confirm: confirm, pair: pair)
    }

    /// The six-digit code: a short authentication string over the exchange, not a key.
    public static func code(sas: Data) -> Int {
        let mac = [UInt8](hmac(sas, label("wristcue/v1/code")))
        var value: UInt64 = 0
        for byte in mac[0..<8] {
            value = value << 8 | UInt64(byte)
        }
        return Int(value % 1_000_000)
    }

    public static func confirmPCMAC(confirm: Data, transcript: Data, pcID: Data) -> Data {
        hmac(confirm, label("wristcue/v1/confirm/pc"), transcript, pcID)
    }

    public static func confirmWatchMAC(confirm: Data, transcript: Data, pcID: Data) -> Data {
        hmac(confirm, label("wristcue/v1/confirm/watch"), transcript, pcID)
    }

    public struct SessionKeys {
        public let auth: Data
        /// Tags frames from the watch.
        public let command: Data
        /// Tags frames from the PC; separate, so a frame can't be reflected back.
        public let result: Data
    }

    public static func sessionKeys(pairingKey: Data, watchNonce: Data, pcNonce: Data, watchID: Data, pcID: Data) -> SessionKeys {
        let (auth, command, result) = hkdf96(ikm: pairingKey, salt: watchNonce + pcNonce, info: label("wristcue/v1/session") + watchID + pcID)
        return SessionKeys(auth: auth, command: command, result: result)
    }

    public static func authPCMAC(auth: Data, sid: Data, watchNonce: Data, pcNonce: Data) -> Data {
        hmac(auth, label("wristcue/v1/auth/pc"), sid, watchNonce, pcNonce)
    }

    public static func authWatchMAC(auth: Data, sid: Data, watchNonce: Data, pcNonce: Data) -> Data {
        hmac(auth, label("wristcue/v1/auth/watch"), sid, watchNonce, pcNonce)
    }

    /// HMAC over every byte before the tag, truncated to 16 bytes, appended.
    static func seal(key: Data, body: Data) -> Data {
        body + hmac(key, body).prefix(WristcueProtocol.tagLength)
    }

    /// The body of a tagged frame if its tag is right.
    static func open(key: Data, frame: Data) -> Data? {
        let frame = Data(frame)
        guard frame.count >= WristcueProtocol.tagLength + 2 else { return nil }
        let body = frame.prefix(frame.count - WristcueProtocol.tagLength)
        let tag = frame.suffix(WristcueProtocol.tagLength)
        return equal(Data(hmac(key, Data(body)).prefix(WristcueProtocol.tagLength)), Data(tag)) ? Data(body) : nil
    }
}

/// An X25519 key pair for one pairing attempt.
public struct PairingKeyPair {
    private let privateKey: Curve25519.KeyAgreement.PrivateKey

    public init() {
        privateKey = Curve25519.KeyAgreement.PrivateKey()
    }

    /// Fixed keys are only for the test vectors.
    public init(privateKey raw: Data) throws {
        privateKey = try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: raw)
    }

    public var publicKey: Data {
        privateKey.publicKey.rawRepresentation
    }

    /// Throws for a low-order peer key, whose result would be predictable (all zeros).
    public func sharedSecret(with peer: Data) throws -> Data {
        let peerKey = try Curve25519.KeyAgreement.PublicKey(rawRepresentation: peer)
        let shared = try privateKey.sharedSecretFromKeyAgreement(with: peerKey)
        let bytes = shared.withUnsafeBytes { Data($0) }
        guard bytes.contains(where: { $0 != 0 }) else { throw ProtocolError.weakKey }
        return bytes
    }
}
