//! The shared contract with the watch: fixtures/protocol/vectors.json (made by
//! tools/make_fixtures.py) must come out byte for byte. WristcueKit's tests read the same
//! file.

use serde_json::Value;
use wristcue_proto::crypto;
use wristcue_proto::fragment::{split, Reassembler};
use wristcue_proto::frame::{Button, ButtonAction, Command, KeyCode, PcFrame, Status, WatchFrame};
use wristcue_proto::info::PcInfo;
use wristcue_proto::pairing::{CodeCheck, PcPairing};
use wristcue_proto::session::{PcSession, SessionError};
use wristcue_proto::watch::{WatchPairing, WatchSession};

fn vectors() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/protocol/vectors.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixtures/protocol/vectors.json")).unwrap()
}

fn bytes(v: &Value) -> Vec<u8> {
    hex::decode(v.as_str().expect("hex string")).unwrap()
}

fn array<const N: usize>(v: &Value) -> [u8; N] {
    bytes(v).try_into().expect("length")
}

#[test]
fn info_value() {
    let v = vectors();
    let info = PcInfo { pairing_open: true, diagnostics: false, pc_id: array(&v["info"]["pc_id"]), name: v["info"]["name"].as_str().unwrap().into() };
    assert_eq!(info.encode(), bytes(&v["info"]["value"]));
    assert_eq!(PcInfo::decode(&bytes(&v["info"]["value"])).unwrap(), info);

    let d = &v["info_diagnostics"];
    let info = PcInfo { pairing_open: false, diagnostics: true, pc_id: array(&d["pc_id"]), name: d["name"].as_str().unwrap().into() };
    assert_eq!(info.encode(), bytes(&d["value"]));
    assert_eq!(PcInfo::decode(&bytes(&d["value"])).unwrap(), info);
}

#[test]
fn fragments() {
    for case in vectors()["fragments"].as_array().unwrap() {
        let message = bytes(&case["message"]);
        let limit = case["limit"].as_u64().unwrap() as usize;
        let expected: Vec<Vec<u8>> = case["fragments"].as_array().unwrap().iter().map(bytes).collect();
        assert_eq!(split(&message, limit), expected, "limit {limit}");
        let mut r = Reassembler::default();
        let joined = expected.iter().filter_map(|f| r.push(f).unwrap()).last().unwrap();
        assert_eq!(joined, message);
    }
}

#[test]
fn pairing_exchange() {
    let v = vectors();
    let p = &v["pairing"];
    let i = &p["inputs"];
    let f = &p["frames"];
    let sid = array::<4>(&i["sid"]);
    let watch_id = array::<8>(&i["watch_id"]);
    let pc_id = array::<8>(&i["pc_id"]);
    let max_payload = i["max_payload"].as_u64().unwrap() as u16;
    let watch_name = i["watch_name"].as_str().unwrap();
    let pc_name = i["pc_name"].as_str().unwrap();

    let (mut watch, hello) = WatchPairing::hello(sid, watch_id, max_payload, watch_name, array(&i["watch_private"]), array(&i["watch_nonce"]));
    assert_eq!(hello.encode(), bytes(&f["pair_hello"]));
    let WatchFrame::PairHello { name, .. } = WatchFrame::decode(&bytes(&f["pair_hello"])).unwrap() else { panic!() };
    assert_eq!(name, watch_name);

    let (mut pc, commit) = PcPairing::start_with(sid, watch_id, max_payload, watch_name, array(&i["pc_private"]), array(&i["pc_nonce"]));
    assert_eq!(commit.encode(), bytes(&f["pair_commit"]));
    let PcFrame::PairCommit { commit, .. } = commit else { panic!() };
    assert_eq!(commit.to_vec(), bytes(&p["commit"]));

    let key = watch.on_commit(commit);
    assert_eq!(key.encode(), bytes(&f["pair_key"]));
    let WatchFrame::PairKey { public, nonce, .. } = WatchFrame::decode(&key.encode()).unwrap() else { panic!() };
    assert_eq!(public.to_vec(), bytes(&p["watch_public"]));

    let reveal = pc.on_key(sid, public, nonce).unwrap();
    assert_eq!(reveal.encode(), bytes(&f["pair_reveal"]));
    let PcFrame::PairReveal { public: pc_public, nonce: pc_nonce, .. } = reveal else { panic!() };
    assert_eq!(pc_public.to_vec(), bytes(&p["pc_public"]));

    let code = watch.on_reveal(pc_public, pc_nonce).unwrap();
    assert_eq!(format!("{code:06}"), p["code"].as_str().unwrap());
    assert_eq!(pc.code(), Some(code));

    // The intermediate values, so a mismatch points at the step that differs.
    let shared = crypto::KeyPair::from_private(array(&i["watch_private"])).shared(&pc_public).unwrap();
    assert_eq!(shared.to_vec(), bytes(&p["shared"]));
    let transcript = crypto::transcript(&sid, &watch_id, &commit, &public, &nonce, &pc_public, &pc_nonce);
    assert_eq!(transcript.to_vec(), bytes(&p["transcript"]));
    let keys = crypto::pairing_keys(&shared, &transcript);
    assert_eq!(keys.sas.to_vec(), bytes(&p["k_sas"]));
    assert_eq!(keys.confirm.to_vec(), bytes(&p["k_confirm"]));

    let Some(CodeCheck::Accepted(confirm)) = pc.check_code(&format!("{} {}", &p["code"].as_str().unwrap()[..3], &p["code"].as_str().unwrap()[3..]), pc_id, pc_name) else {
        panic!("code with a space in the middle must be accepted")
    };
    assert_eq!(confirm.encode(), bytes(&f["pair_confirm"]));
    let PcFrame::PairConfirm { mac, name, .. } = PcFrame::decode(&confirm.encode()).unwrap() else { panic!() };
    assert_eq!(name, pc_name);

    let (done, watch_key) = watch.on_confirm(pc_id, mac).unwrap();
    assert_eq!(done.encode(), bytes(&f["pair_done"]));
    assert_eq!(watch_key.to_vec(), bytes(&p["k_pair"]));
    let WatchFrame::PairDone { mac, .. } = done else { panic!() };
    let paired = pc.on_done(sid, mac).unwrap();
    assert_eq!(paired.key, watch_key);
    assert_eq!(paired.watch_id, watch_id);
}

#[test]
fn wrong_codes_retry_then_fail() {
    let v = vectors();
    let p = &v["pairing"];
    let i = &p["inputs"];
    let sid = array::<4>(&i["sid"]);
    let (mut pc, _) = PcPairing::start_with(sid, array(&i["watch_id"]), 182, "x", array(&i["pc_private"]), array(&i["pc_nonce"]));
    pc.on_key(sid, array(&p["watch_public"]), array(&i["watch_nonce"])).unwrap();
    let wrong = if p["code"].as_str().unwrap() == "000000" { "000001" } else { "000000" };
    let Some(CodeCheck::Retry(frame, 2)) = pc.check_code(wrong, [0; 8], "pc") else { panic!() };
    assert_eq!(frame.encode(), bytes(&p["frames"]["pair_retry"]));
    assert!(matches!(pc.check_code(wrong, [0; 8], "pc"), Some(CodeCheck::Retry(_, 1))));
    let Some(CodeCheck::Failed(frame)) = pc.check_code(wrong, [0; 8], "pc") else { panic!() };
    assert_eq!(frame.encode(), bytes(&p["frames"]["pair_fail"]));
    // Over: even the right code is no longer accepted.
    assert!(pc.check_code(p["code"].as_str().unwrap(), [0; 8], "pc").is_none());
}

#[test]
fn tampered_reveal_is_refused() {
    let v = vectors();
    let p = &v["pairing"];
    let i = &p["inputs"];
    let (mut watch, _) = WatchPairing::hello(array(&i["sid"]), array(&i["watch_id"]), 182, "w", array(&i["watch_private"]), array(&i["watch_nonce"]));
    watch.on_commit(array(&p["commit"]));
    let mut nonce: [u8; 16] = array(&i["pc_nonce"]);
    nonce[0] ^= 1;
    assert!(watch.on_reveal(array(&p["pc_public"]), nonce).is_err());
}

#[test]
fn session_exchange() {
    let v = vectors();
    let s = &v["session"];
    let i = &s["inputs"];
    let f = &s["frames"];
    let sid = array::<4>(&i["sid"]);
    let watch_id = array::<8>(&i["watch_id"]);
    let pc_id = array::<8>(&i["pc_id"]);
    let key = array::<32>(&i["k_pair"]);
    let max_payload = i["max_payload"].as_u64().unwrap() as u16;

    let keys = crypto::session_keys(&key, &array(&i["watch_nonce"]), &array(&i["pc_nonce"]), &watch_id, &pc_id);
    assert_eq!(keys.auth.to_vec(), bytes(&s["k_auth"]));
    assert_eq!(keys.cmd.to_vec(), bytes(&s["k_cmd"]));
    assert_eq!(keys.res.to_vec(), bytes(&s["k_res"]));

    let (mut watch, hello) = WatchSession::hello(sid, watch_id, pc_id, key, max_payload, array(&i["watch_nonce"]));
    assert_eq!(hello.encode(), bytes(&f["hello"]));
    let WatchFrame::Hello { nonce, .. } = WatchFrame::decode(&hello.encode()).unwrap() else { panic!() };

    let (mut pc, challenge) = PcSession::start_with(sid, watch_id, max_payload, nonce, &key, &pc_id, array(&i["pc_nonce"]));
    assert_eq!(challenge.encode(), bytes(&f["challenge"]));
    assert_eq!(PcSession::unknown(sid).encode(), bytes(&f["unknown"]));
    let PcFrame::Challenge { nonce: pc_nonce, mac, .. } = challenge else { panic!() };

    let auth = watch.on_challenge(pc_nonce, mac).unwrap();
    assert_eq!(auth.encode(), bytes(&f["auth"]));
    let WatchFrame::Auth { mac, .. } = auth else { panic!() };

    assert!(pc.open_command(&[1, 0x20]).is_err(), "no commands before Auth");
    let ready = pc.on_auth(sid, mac).unwrap();
    assert_eq!(ready.encode(), bytes(&f["ready"]));
    assert!(watch.on_ready(&ready.encode()));

    let expected = [
        Command::Next,
        Command::Previous,
        Command::MouseMove { dx: -12, dy: 340 },
        Command::MouseButton { button: Button::Left, action: ButtonAction::Down },
        Command::MouseButton { button: Button::Right, action: ButtonAction::Click },
        Command::Scroll { steps: -3 },
        Command::Ping,
        Command::Bye,
        Command::Key(KeyCode::Enter),
        Command::Key(KeyCode::Up),
        Command::Log("12:03:15.250 disconnected: Zeitüberschreitung (6)".into()),
    ];
    assert_eq!(s["commands"].as_array().unwrap().len(), expected.len());
    for (case, command) in s["commands"].as_array().unwrap().iter().zip(expected) {
        let frame = watch.command(command.clone()).encode();
        assert_eq!(frame, bytes(&case["frame"]), "{}", case["name"]);
        assert_eq!(pc.open_command(&frame).unwrap(), (case["counter"].as_u64().unwrap() as u32, command));
        // The same frame again is a replay.
        assert_eq!(pc.open_command(&frame), Err(SessionError::Replay));
    }

    for case in s["results"].as_array().unwrap() {
        let counter = case["counter"].as_u64().unwrap() as u32;
        let status = Status::from_byte(case["status"].as_u64().unwrap() as u8);
        let frame = pc.result(counter, status).encode();
        assert_eq!(frame, bytes(&case["frame"]));
        assert_eq!(watch.open_result(&frame), Some((counter, status)));
    }
}

#[test]
fn tampered_command_is_refused() {
    let v = vectors();
    let s = &v["session"];
    let i = &s["inputs"];
    let sid = array::<4>(&i["sid"]);
    let key = array::<32>(&i["k_pair"]);
    let (mut pc, _) = PcSession::start_with(sid, array(&i["watch_id"]), 182, array(&i["watch_nonce"]), &key, &array(&i["pc_id"]), array(&i["pc_nonce"]));
    let WatchFrame::Auth { mac, .. } = WatchFrame::decode(&bytes(&s["frames"]["auth"])).unwrap() else { panic!() };
    pc.on_auth(sid, mac).unwrap();
    let mut frame = bytes(&s["commands"][0]["frame"]);
    frame[6] = 0x02; // Next becomes Previous
    assert_eq!(pc.open_command(&frame), Err(SessionError::BadTag));
    // A frame from another session (other nonces) does not verify either.
    let (mut other, _) = PcSession::start_with(sid, array(&i["watch_id"]), 182, [9; 16], &key, &array(&i["pc_id"]), array(&i["pc_nonce"]));
    assert!(other.on_auth(sid, mac).is_err());
}

#[test]
fn late_commands_are_accepted_once() {
    let v = vectors();
    let s = &v["session"];
    let i = &s["inputs"];
    let sid = array::<4>(&i["sid"]);
    let watch_id = array::<8>(&i["watch_id"]);
    let pc_id = array::<8>(&i["pc_id"]);
    let key = array::<32>(&i["k_pair"]);
    let (mut watch, hello) = WatchSession::hello(sid, watch_id, pc_id, key, 182, array(&i["watch_nonce"]));
    let WatchFrame::Hello { nonce, .. } = WatchFrame::decode(&hello.encode()).unwrap() else { panic!() };
    let (mut pc, challenge) = PcSession::start_with(sid, watch_id, 182, nonce, &key, &pc_id, array(&i["pc_nonce"]));
    let PcFrame::Challenge { nonce: pc_nonce, mac, .. } = challenge else { panic!() };
    let WatchFrame::Auth { mac, .. } = watch.on_challenge(pc_nonce, mac).unwrap() else { panic!() };
    assert!(watch.on_ready(&pc.on_auth(sid, mac).unwrap().encode()));

    let frames: Vec<Vec<u8>> = (0..100).map(|_| watch.command(Command::Ping).encode()).collect();
    // Counters 1..=100. Out of order: 3 first, then 1 and 2 late, each once.
    assert_eq!(pc.open_command(&frames[2]).unwrap().0, 3);
    assert_eq!(pc.highest_counter(), 3);
    assert_eq!(pc.open_command(&frames[0]).unwrap().0, 1);
    assert_eq!(pc.open_command(&frames[1]).unwrap().0, 2);
    for frame in &frames[0..3] {
        assert_eq!(pc.open_command(frame), Err(SessionError::Replay));
    }
    // A jump ahead; counters within the window below it still count once, older ones not.
    assert_eq!(pc.open_command(&frames[79]).unwrap().0, 80);
    assert_eq!(pc.open_command(&frames[16]).unwrap().0, 17, "63 behind");
    assert_eq!(pc.open_command(&frames[15]), Err(SessionError::Replay), "64 behind");
    assert_eq!(pc.open_command(&frames[16]), Err(SessionError::Replay));
    assert_eq!(pc.open_command(&frames[79]), Err(SessionError::Replay));
    assert_eq!(pc.open_command(&frames[99]).unwrap().0, 100);
    assert_eq!(pc.open_command(&frames[50]).unwrap().0, 51);
    assert_eq!(pc.open_command(&frames[30]), Err(SessionError::Replay), "70 behind");
}
