//! Made-up states for screenshots (SLIDECUE_DEMO), so the layout can be checked and
//! documented on a machine without Bluetooth.

use std::time::{Duration, Instant};

use wristcue_input::Backend;

use crate::config::{now, WatchEntry};
use crate::controller::{BleState, InputState, PairingStage, PairingView, UiState};

pub fn apply(scenario: &str, state: &mut UiState) {
    state.ble = BleState::Ready;
    state.input = InputState::Ready(Backend::SendInput);
    state.config.pc_name = "DESKTOP-DION".into();
    state.config.watches = vec![
        WatchEntry { id: "0102030405060708".into(), name: "Dions Apple Watch".into(), paired_at: now(), last_seen: now() },
        WatchEntry { id: "1112131415161718".into(), name: "Apple Watch (Test)".into(), paired_at: now(), last_seen: now() - 17 * 86_400 },
    ];
    state.log.push_front(("10:41:02".into(), crate::strings::trf("{} connected", &["Dions Apple Watch"])));
    state.log.push_front(("10:41:50".into(), "Previous".into()));
    state.log.push_front(("10:42:05".into(), "Next".into()));
    state.log.push_front(("10:42:13".into(), "Next".into()));
    match scenario {
        "pairing" => {
            state.pairing = Some(PairingView {
                stage: PairingStage::EnterCode { watch: "Dions Apple Watch".into(), attempts_left: 3, wrong: false },
                deadline: Instant::now() + Duration::from_secs(102),
            });
        }
        _ => state.connected = vec!["Dions Apple Watch".into()],
    }
}
