import Foundation
import XCTest
@testable import WristcueKit

/// The shared contract with the PC: fixtures/protocol/vectors.json (tools/make_fixtures.py)
/// must come out byte for byte. desktop/proto/tests/fixtures.rs reads the same file.
final class FixtureTests: XCTestCase {
    private var vectors: [String: Any] = [:]

    override func setUpWithError() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("../fixtures/protocol/vectors.json").standardized
        guard let data = try? Data(contentsOf: url) else {
            throw XCTSkip("fixtures/ not mounted (\(url.path))")
        }
        vectors = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    private func dict(_ any: Any?) -> [String: Any] {
        any as? [String: Any] ?? [:]
    }

    private func hex(_ any: Any?) -> Data {
        Data(hexString: any as? String ?? "") ?? Data()
    }

    func testInfo() throws {
        let info = dict(vectors["info"])
        let expected = PCInfo(pairingOpen: true, pcID: hex(info["pc_id"]), name: info["name"] as? String ?? "")
        XCTAssertEqual(expected.encoded, hex(info["value"]))
        XCTAssertEqual(try PCInfo.decode(hex(info["value"])), expected)

        let diagnostics = dict(vectors["info_diagnostics"])
        let flagged = PCInfo(pairingOpen: false, diagnostics: true, pcID: hex(diagnostics["pc_id"]), name: diagnostics["name"] as? String ?? "")
        XCTAssertEqual(flagged.encoded, hex(diagnostics["value"]))
        XCTAssertEqual(try PCInfo.decode(hex(diagnostics["value"])), flagged)
    }

    func testLogLinesAreClipped() {
        let long = Command.log(String(repeating: "ü", count: Command.maxLogLength))
        XCTAssertEqual(long.encoded.count, 1 + Command.maxLogLength)
        XCTAssertEqual(Command.key(.backspace).encoded, Data([0x03, 0x05]))
    }

    func testFragments() throws {
        for case let entry as [String: Any] in vectors["fragments"] as? [Any] ?? [] {
            let message = hex(entry["message"])
            let limit = entry["limit"] as? Int ?? 0
            let expected = (entry["fragments"] as? [String] ?? []).map { hex($0) }
            XCTAssertEqual(Fragments.split(message, limit: limit), expected, "limit \(limit)")
            var reassembler = Reassembler()
            let joined = expected.compactMap { reassembler.push($0) }
            XCTAssertEqual(joined, [message])
        }
    }

    func testPairing() throws {
        let pairing = dict(vectors["pairing"])
        let inputs = dict(pairing["inputs"])
        let frames = dict(pairing["frames"])
        let pcID = hex(inputs["pc_id"])

        let watch = WatchPairing(
            sid: hex(inputs["sid"]),
            watchID: hex(inputs["watch_id"]),
            keyPair: try PairingKeyPair(privateKey: hex(inputs["watch_private"])),
            nonce: hex(inputs["watch_nonce"])
        )
        XCTAssertEqual(watch.helloFrame(maxPayload: UInt16(inputs["max_payload"] as? Int ?? 0), name: inputs["watch_name"] as? String ?? ""),
                       hex(frames["pair_hello"]))

        guard case let .pairCommit(sid, commit) = try PCFrame.decode(hex(frames["pair_commit"])) else { return XCTFail("commit") }
        XCTAssertEqual(sid, hex(inputs["sid"]))
        XCTAssertEqual(commit, hex(pairing["commit"]))
        XCTAssertEqual(watch.handleCommit(commit), hex(frames["pair_key"]))

        guard case let .pairReveal(_, pcPublic, pcNonce) = try PCFrame.decode(hex(frames["pair_reveal"])) else { return XCTFail("reveal") }
        XCTAssertEqual(pcPublic, hex(pairing["pc_public"]))
        let code = try watch.handleReveal(publicKey: pcPublic, nonce: pcNonce)
        XCTAssertEqual(String(format: "%06d", code), pairing["code"] as? String)
        XCTAssertEqual(formatPairingCode(code).replacingOccurrences(of: " ", with: ""), pairing["code"] as? String)

        // Intermediate values, so a mismatch points at the step that differs.
        let shared = try PairingKeyPair(privateKey: hex(inputs["watch_private"])).sharedSecret(with: pcPublic)
        XCTAssertEqual(shared, hex(pairing["shared"]))
        XCTAssertEqual(try PairingKeyPair(privateKey: hex(inputs["watch_private"])).publicKey, hex(pairing["watch_public"]))
        let transcript = ProtocolCrypto.transcript(
            sid: hex(inputs["sid"]), watchID: hex(inputs["watch_id"]), commit: commit,
            watchPublic: hex(pairing["watch_public"]), watchNonce: hex(inputs["watch_nonce"]), pcPublic: pcPublic, pcNonce: pcNonce
        )
        XCTAssertEqual(transcript, hex(pairing["transcript"]))
        let keys = ProtocolCrypto.pairingKeys(shared: shared, transcript: transcript)
        XCTAssertEqual(keys.sas, hex(pairing["k_sas"]))
        XCTAssertEqual(keys.confirm, hex(pairing["k_confirm"]))

        guard case let .pairConfirm(_, confirmedID, name, mac) = try PCFrame.decode(hex(frames["pair_confirm"])) else { return XCTFail("confirm") }
        XCTAssertEqual(confirmedID, pcID)
        XCTAssertEqual(name, inputs["pc_name"] as? String)
        let (done, key) = try watch.handleConfirm(pcID: pcID, mac: mac)
        XCTAssertEqual(done, hex(frames["pair_done"]))
        XCTAssertEqual(key, hex(pairing["k_pair"]))

        XCTAssertEqual(try PCFrame.decode(hex(frames["pair_retry"])), .pairRetry(sid: hex(inputs["sid"]), attemptsLeft: 2))
        XCTAssertEqual(try PCFrame.decode(hex(frames["pair_fail"])), .pairFail(sid: hex(inputs["sid"]), reason: .wrongCode))
    }

    func testTamperedRevealIsRefused() throws {
        let pairing = dict(vectors["pairing"])
        let inputs = dict(pairing["inputs"])
        let watch = WatchPairing(sid: hex(inputs["sid"]), watchID: hex(inputs["watch_id"]),
                                 keyPair: try PairingKeyPair(privateKey: hex(inputs["watch_private"])), nonce: hex(inputs["watch_nonce"]))
        _ = watch.handleCommit(hex(pairing["commit"]))
        var nonce = [UInt8](hex(inputs["pc_nonce"]))
        nonce[0] ^= 1
        XCTAssertThrowsError(try watch.handleReveal(publicKey: hex(pairing["pc_public"]), nonce: Data(nonce)))
        XCTAssertNil(watch.code)
    }

    func testSession() throws {
        let session = dict(vectors["session"])
        let inputs = dict(session["inputs"])
        let frames = dict(session["frames"])

        let keys = ProtocolCrypto.sessionKeys(pairingKey: hex(inputs["k_pair"]), watchNonce: hex(inputs["watch_nonce"]),
                                              pcNonce: hex(inputs["pc_nonce"]), watchID: hex(inputs["watch_id"]), pcID: hex(inputs["pc_id"]))
        XCTAssertEqual(keys.auth, hex(session["k_auth"]))
        XCTAssertEqual(keys.command, hex(session["k_cmd"]))
        XCTAssertEqual(keys.result, hex(session["k_res"]))

        let watch = WatchSession(sid: hex(inputs["sid"]), watchID: hex(inputs["watch_id"]), pcID: hex(inputs["pc_id"]),
                                 pairingKey: hex(inputs["k_pair"]), nonce: hex(inputs["watch_nonce"]))
        XCTAssertEqual(watch.helloFrame(maxPayload: UInt16(inputs["max_payload"] as? Int ?? 0)), hex(frames["hello"]))
        XCTAssertThrowsError(try watch.commandFrame(.next), "no commands before the challenge")

        guard case let .challenge(_, pcNonce, mac) = try PCFrame.decode(hex(frames["challenge"])) else { return XCTFail("challenge") }
        XCTAssertEqual(try watch.handleChallenge(nonce: pcNonce, mac: mac), hex(frames["auth"]))
        XCTAssertEqual(try PCFrame.decode(hex(frames["unknown"])), .unknown(sid: hex(inputs["sid"])))

        guard case let .ready(ready) = try PCFrame.decode(hex(frames["ready"])) else { return XCTFail("ready") }
        XCTAssertTrue(watch.verifyReady(ready))

        let commands: [Command] = [
            .next, .previous, .mouseMove(dx: -12, dy: 340), .mouseButton(.left, .down), .mouseButton(.right, .click),
            .scroll(-3), .ping, .bye, .key(.enter), .key(.up),
            .log("12:03:15.250 disconnected: Zeitüberschreitung (6)"),
        ]
        let expected = (session["commands"] as? [[String: Any]] ?? []).map { hex($0["frame"]) }
        XCTAssertEqual(expected.count, commands.count)
        for (command, frame) in zip(commands, expected) {
            XCTAssertEqual(try watch.commandFrame(command), frame, "\(command)")
        }

        for case let entry as [String: Any] in session["results"] as? [Any] ?? [] {
            let frame = hex(entry["frame"])
            guard case let .result(raw) = try PCFrame.decode(frame) else { return XCTFail("result") }
            let opened = watch.openResult(raw)
            XCTAssertEqual(opened?.counter, UInt32(entry["counter"] as? Int ?? -1))
            XCTAssertEqual(opened?.status.rawValue, UInt8(entry["status"] as? Int ?? -1))
            var tampered = [UInt8](raw)
            tampered[10] ^= 1
            XCTAssertNil(watch.openResult(Data(tampered)))
        }
    }

    func testChallengeFromAnotherKeyIsRefused() throws {
        let session = dict(vectors["session"])
        let inputs = dict(session["inputs"])
        let watch = WatchSession(sid: hex(inputs["sid"]), watchID: hex(inputs["watch_id"]), pcID: hex(inputs["pc_id"]),
                                 pairingKey: Data(repeating: 7, count: 32), nonce: hex(inputs["watch_nonce"]))
        guard case let .challenge(_, pcNonce, mac) = try PCFrame.decode(hex(dict(session["frames"])["challenge"])) else { return XCTFail() }
        XCTAssertThrowsError(try watch.handleChallenge(nonce: pcNonce, mac: mac))
    }
}
