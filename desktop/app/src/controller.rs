//! The part that does the work, on its own thread so the remote keeps working while the
//! window is hidden: Bluetooth events in, protocol (pairing, sessions, commands), input
//! out. The UI only reads `UiState` and sends `UiCommand`s.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use wristcue_ble::{AdvertisingState, BleError, BleEvent, ClientId, InfoValue, Peripheral, ServiceSpec};
use wristcue_input::{Backend, InputError, Injector, Key, OpenOptions};
use wristcue_proto::fragment::{split, Reassembler};
use wristcue_proto::frame::{FailReason, WatchFrame};
use wristcue_proto::info::PcInfo;
use wristcue_proto::pairing::{CodeCheck, PcPairing};
use wristcue_proto::session::PcSession;
use wristcue_proto::{uuids, Button, ButtonAction, Command, KeyCode, PcFrame, Status};

use crate::config::{self, Config, WatchEntry};
use crate::debuglog::DebugLog;
use crate::keystore::KeyStore;
use crate::smooth::Smoother;
use crate::strings::{tr, trf};

const PAIRING_WINDOW: Duration = Duration::from_secs(120);
/// A session without any frame for this long is gone (the watch pings every 10 s).
const CLIENT_TIMEOUT: Duration = Duration::from_secs(30);
const LOG_LENGTH: usize = 8;
/// A watch frame this long after the previous one is worth a line in the debug log: the
/// watch pings every 10 s while idle.
const NOTABLE_GAP: Duration = Duration::from_secs(12);
/// A controller loop that comes back this late means the PC was asleep or frozen.
const NOTABLE_PAUSE: Duration = Duration::from_secs(3);
/// Pointer moves closer together than this belong to one stroke on the mouse pad.
const MOVES_IN_A_ROW: Duration = Duration::from_millis(250);
/// How often smoothed pointer movement is carried out. Windows wakes the thread only every
/// 15.6 ms by default, so there it ends up at about 64 steps a second.
const POINTER_STEP: Duration = Duration::from_millis(8);
/// How long the controller waits for an event when there is nothing else to do.
const IDLE_WAIT: Duration = Duration::from_millis(40);

#[derive(Debug, Clone, PartialEq)]
pub enum BleState {
    Starting,
    Ready,
    Error(BleError),
    /// The service is registered but Windows keeps aborting the advertising; the backend
    /// keeps retrying.
    Aborted(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum InputState {
    Starting,
    Ready(Backend),
    Error(InputError),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PairingStage {
    /// Window open, no watch yet.
    WaitingForWatch,
    /// A watch started pairing; keys are being exchanged.
    WatchFound { watch: String },
    /// The watch shows the code.
    EnterCode { watch: String, attempts_left: u8, wrong: bool },
    Done { watch: String },
    Failed(PairingFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingFailure {
    WrongCode,
    Timeout,
    ConnectionLost,
    Refused,
    Storage,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PairingView {
    pub stage: PairingStage,
    pub deadline: Instant,
}

#[derive(Clone)]
pub struct UiState {
    pub ble: BleState,
    pub input: InputState,
    pub connected: Vec<String>,
    pub pairing: Option<PairingView>,
    pub config: Config,
    pub log: VecDeque<(String, String)>,
    pub warning: Option<(InputError, Instant)>,
    pub keys_in_file: bool,
    /// Bluetooth details (advertising status, retries) for "Copy details".
    pub debug: VecDeque<String>,
}

impl UiState {
    pub fn new(config: Config) -> Self {
        Self {
            ble: BleState::Starting,
            input: InputState::Starting,
            connected: Vec::new(),
            pairing: None,
            config,
            log: VecDeque::new(),
            warning: None,
            keys_in_file: false,
            debug: VecDeque::new(),
        }
    }
}

pub enum UiCommand {
    OpenPairing,
    CancelPairing,
    SubmitCode(String),
    Unpair(String),
    /// Name, keys, speed and window settings changed in the UI.
    SaveSettings(Config),
    RetryInput,
    RetryBluetooth,
    Quit,
}

enum ClientState {
    Idle,
    Pairing(Box<PcPairing>),
    Session(Box<PcSession>),
}

struct Client {
    reassembler: Reassembler,
    max_payload: usize,
    state: ClientState,
    last_seen: Instant,
    /// Pointer moves since the last debug log line about them.
    moves: u32,
    /// When the last pointer move came, and the gaps between moves in a row since the last
    /// debug log line (ms): each move is carried out as it comes, so uneven gaps are uneven
    /// pointer motion.
    last_move: Option<Instant>,
    move_gaps: Vec<u32>,
    /// Commands that arrived after a newer one (accepted once, see `REPLAY_WINDOW`).
    late: u32,
}

pub fn spawn(config: Config, shared: Arc<Mutex<UiState>>, commands: Receiver<UiCommand>, wake: Box<dyn Fn() + Send>) -> JoinHandle<()> {
    thread::Builder::new()
        .name("controller".into())
        .spawn(move || {
            let (events_tx, events) = mpsc::channel();
            let keys = KeyStore::open();
            let info = InfoValue::default();
            let mut controller = Controller {
                shared,
                wake,
                config,
                keys,
                info,
                events_tx,
                ble: None,
                injector: None,
                clients: HashMap::new(),
                pairing_until: None,
                pairing_client: None,
                remainder: (0.0, 0.0),
                smoother: Smoother::new(Instant::now()),
                move_error: None,
                last_move_error: Instant::now() - Duration::from_secs(10),
                debug_log: None,
                last_loop: Instant::now(),
                last_moves_line: Instant::now(),
            };
            controller.run(commands, events);
        })
        .expect("controller thread")
}

struct Controller {
    shared: Arc<Mutex<UiState>>,
    wake: Box<dyn Fn() + Send>,
    config: Config,
    keys: KeyStore,
    info: InfoValue,
    events_tx: Sender<BleEvent>,
    ble: Option<Peripheral>,
    injector: Option<Box<dyn Injector>>,
    clients: HashMap<ClientId, Client>,
    pairing_until: Option<Instant>,
    pairing_client: Option<ClientId>,
    /// Fractions of pixels left over from scaling pointer movement.
    remainder: (f64, f64),
    smoother: Smoother,
    /// A failed pointer move, to be answered with the next move from the watch.
    move_error: Option<Status>,
    last_move_error: Instant,
    debug_log: Option<DebugLog>,
    last_loop: Instant,
    last_moves_line: Instant,
}

impl Controller {
    fn run(&mut self, commands: Receiver<UiCommand>, events: Receiver<BleEvent>) {
        self.update_ui(|ui| ui.keys_in_file = false);
        let in_file = self.keys.uses_file();
        self.update_ui(|ui| ui.keys_in_file = in_file);
        self.set_debug_log(self.config.debug_log);
        self.refresh_info();
        self.start_bluetooth();
        self.open_input();
        loop {
            loop {
                match commands.try_recv() {
                    Ok(UiCommand::Quit) | Err(mpsc::TryRecvError::Disconnected) => {
                        self.ble = None;
                        return;
                    }
                    Ok(command) => self.command(command),
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            let pause = self.last_loop.elapsed();
            if pause > NOTABLE_PAUSE {
                self.trace(format!("the program was paused for {:.1} s (sleep?)", pause.as_secs_f64()));
            }
            self.last_loop = Instant::now();
            let wait = if self.smoother.is_idle() { IDLE_WAIT } else { POINTER_STEP };
            match events.recv_timeout(wait) {
                Ok(event) => self.ble_event(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {}
            }
            self.pump_pointer();
            self.housekeeping();
        }
    }

    // MARK: Setup

    fn start_bluetooth(&mut self) {
        self.ble = None;
        self.update_ui(|ui| ui.ble = BleState::Starting);
        let spec = ServiceSpec {
            service: uuids::SERVICE,
            short_service: Some(uuids::SHORT_SERVICE),
            info: uuids::INFO,
            rx: uuids::RX,
            tx: uuids::TX,
            local_name: Some("Slidecue"),
            diagnostic: false,
        };
        match Peripheral::start(spec, self.info.clone(), self.events_tx.clone()) {
            Ok(peripheral) => {
                self.ble = Some(peripheral);
                self.trace("Bluetooth service registered".into());
                self.log(tr("Bluetooth ready"));
            }
            // The banner explains it; the activity log is for what the watch does.
            Err(e) => {
                self.trace(format!("Bluetooth did not start: {e}"));
                self.update_ui(|ui| ui.ble = BleState::Error(e));
            }
        }
    }

    fn open_input(&mut self) {
        self.injector = None;
        self.update_ui(|ui| ui.input = InputState::Starting);
        match wristcue_input::open(OpenOptions { portal_token: self.config.portal_token.clone() }) {
            Ok(opened) => {
                let backend = opened.injector.backend();
                if opened.portal_token.is_some() && opened.portal_token != self.config.portal_token {
                    self.config.portal_token = opened.portal_token;
                    self.save_config();
                }
                self.injector = Some(opened.injector);
                self.trace(format!("input: {backend}"));
                self.update_ui(|ui| ui.input = InputState::Ready(backend));
            }
            Err(e) => {
                self.trace(format!("input not available: {e}"));
                if e == InputError::PermissionMissing {
                    // The old token no longer works; the next attempt asks again.
                    self.config.portal_token = None;
                    self.save_config();
                }
                self.update_ui(|ui| ui.input = InputState::Error(e));
            }
        }
    }

    fn refresh_info(&self) {
        let info = PcInfo {
            pairing_open: self.pairing_until.is_some(),
            diagnostics: self.debug_log.is_some(),
            pc_id: self.config.pc_id_bytes(),
            name: self.config.pc_name.clone(),
        };
        self.info.set(info.encode());
    }

    /// Opens or closes the debug log file. Watches pick up the change (and start or stop
    /// sending their lines) with their next connection, when they read the info again.
    fn set_debug_log(&mut self, on: bool) {
        if on == self.debug_log.is_some() {
            return;
        }
        if on {
            self.debug_log = DebugLog::open();
            if self.debug_log.is_none() {
                self.log(tr("Could not open the debug log file"));
            }
        } else if let Some(log) = self.debug_log.as_mut() {
            log.write("pc", "debug log off");
            self.debug_log = None;
        }
    }

    // MARK: UI commands

    fn command(&mut self, command: UiCommand) {
        match command {
            UiCommand::OpenPairing => {
                self.pairing_until = Some(Instant::now() + PAIRING_WINDOW);
                self.pairing_client = None;
                self.refresh_info();
                self.set_pairing(PairingStage::WaitingForWatch);
            }
            UiCommand::CancelPairing => {
                if let Some(client) = self.pairing_client.clone() {
                    self.abort_pairing(&client, FailReason::Cancelled);
                }
                self.close_pairing(None);
            }
            UiCommand::SubmitCode(code) => self.submit_code(&code),
            UiCommand::Unpair(id) => {
                self.keys.remove(&id);
                self.config.watches.retain(|w| w.id != id);
                self.save_config();
                // A connected session of that watch ends now.
                let ids: Vec<ClientId> = self
                    .clients
                    .iter()
                    .filter(|(_, c)| matches!(&c.state, ClientState::Session(s) if config::hex(&s.watch_id) == id))
                    .map(|(k, _)| k.clone())
                    .collect();
                for client in ids {
                    self.clients.remove(&client);
                }
                self.publish_connected();
            }
            UiCommand::SaveSettings(new) => {
                let name_changed = new.pc_name != self.config.pc_name;
                self.config.pc_name = wristcue_proto::clip_name(new.pc_name.trim()).to_owned();
                self.config.keys = new.keys;
                self.config.mouse_speed = new.mouse_speed.clamp(1, 10);
                self.config.autostart = new.autostart;
                self.config.tray_on_close = new.tray_on_close;
                let debug_changed = new.debug_log != self.config.debug_log;
                self.config.debug_log = new.debug_log;
                self.config.smooth_pointer = new.smooth_pointer;
                if !new.smooth_pointer {
                    self.flush_pointer();
                }
                self.save_config();
                if debug_changed {
                    self.set_debug_log(new.debug_log);
                }
                if name_changed || debug_changed {
                    self.refresh_info();
                }
            }
            UiCommand::RetryInput => self.open_input(),
            UiCommand::RetryBluetooth => self.start_bluetooth(),
            UiCommand::Quit => {}
        }
    }

    fn submit_code(&mut self, code: &str) {
        let Some(client_id) = self.pairing_client.clone() else { return };
        let pc_id = self.config.pc_id_bytes();
        let pc_name = self.config.pc_name.clone();
        let Some(client) = self.clients.get_mut(&client_id) else { return };
        let ClientState::Pairing(pairing) = &mut client.state else { return };
        let watch = pairing.watch_name.clone();
        match pairing.check_code(code, pc_id, &pc_name) {
            Some(CodeCheck::Accepted(frame)) => {
                self.reply(&client_id, &frame);
            }
            Some(CodeCheck::Retry(frame, left)) => {
                self.reply(&client_id, &frame);
                self.set_pairing(PairingStage::EnterCode { watch, attempts_left: left, wrong: true });
            }
            Some(CodeCheck::Failed(frame)) => {
                self.reply(&client_id, &frame);
                if let Some(client) = self.clients.get_mut(&client_id) {
                    client.state = ClientState::Idle;
                }
                self.close_pairing(Some(PairingStage::Failed(PairingFailure::WrongCode)));
            }
            None => {}
        }
    }

    fn abort_pairing(&mut self, client_id: &ClientId, reason: FailReason) {
        let frame = match self.clients.get_mut(client_id) {
            Some(Client { state: ClientState::Pairing(pairing), .. }) => Some(pairing.abort(reason)),
            _ => None,
        };
        if let Some(frame) = frame {
            self.reply(client_id, &frame);
        }
        if let Some(client) = self.clients.get_mut(client_id) {
            client.state = ClientState::Idle;
        }
    }

    fn close_pairing(&mut self, stage: Option<PairingStage>) {
        self.pairing_until = None;
        self.pairing_client = None;
        self.refresh_info();
        match stage {
            Some(stage) => self.set_pairing(stage),
            None => self.update_ui(|ui| ui.pairing = None),
        }
    }

    fn set_pairing(&self, stage: PairingStage) {
        let deadline = self.pairing_until.unwrap_or_else(Instant::now);
        self.update_ui(|ui| ui.pairing = Some(PairingView { stage, deadline }));
    }

    // MARK: Bluetooth events

    fn ble_event(&mut self, event: BleEvent) {
        match event {
            BleEvent::Advertising(AdvertisingState::Started | AdvertisingState::StartedPartially) => {
                self.update_ui(|ui| ui.ble = BleState::Ready);
            }
            BleEvent::Advertising(AdvertisingState::Aborted(reason)) => {
                self.trace(format!("advertising given up for now: {reason}"));
                self.update_ui(|ui| ui.ble = BleState::Aborted(reason));
            }
            BleEvent::Advertising(AdvertisingState::Stopped) => {}
            BleEvent::Subscribed { client } => self.debug(format!("subscribed: {}", short_id(client.as_deref()))),
            BleEvent::Unsubscribed { client: Some(client) } => {
                let silent = self.clients.get(&client).map(|c| format!(", last frame {:.1} s ago", c.last_seen.elapsed().as_secs_f64()));
                self.debug(format!("unsubscribed: {}{}", short_id(Some(&client)), silent.unwrap_or_default()));
                if self.pairing_client.as_ref() == Some(&client) && self.pairing_until.is_some() {
                    self.close_pairing(Some(PairingStage::Failed(PairingFailure::ConnectionLost)));
                }
                self.clients.remove(&client);
                self.publish_connected();
            }
            BleEvent::Unsubscribed { client: None } => {}
            BleEvent::Error(BleError::AdvertisingDisabled) => {
                self.update_ui(|ui| ui.ble = BleState::Error(BleError::AdvertisingDisabled));
            }
            BleEvent::Error(e) => {
                self.trace(format!("error: {e}"));
                self.log(&format!("Bluetooth: {e}"));
            }
            BleEvent::Log(text) => self.debug(text),
            BleEvent::Write { client, data, mtu } => {
                let mut first = false;
                let entry = self.clients.entry(client.clone()).or_insert_with(|| {
                    first = true;
                    Client {
                        reassembler: Reassembler::default(),
                        max_payload: mtu.map(|m| m.saturating_sub(3) as usize).unwrap_or(20).max(20),
                        state: ClientState::Idle,
                        last_seen: Instant::now(),
                        moves: 0,
                        last_move: None,
                        move_gaps: Vec::new(),
                        late: 0,
                    }
                });
                let gap = entry.last_seen.elapsed();
                entry.last_seen = Instant::now();
                if first {
                    self.trace(format!("{}: first write (ATT MTU {})", short_id(Some(&client)), mtu.map(|m| m.to_string()).unwrap_or("?".into())));
                } else if gap > NOTABLE_GAP {
                    self.trace(format!("{}: {:.1} s since its previous frame", short_id(Some(&client)), gap.as_secs_f64()));
                }
                let Some(entry) = self.clients.get_mut(&client) else { return };
                match entry.reassembler.push(&data) {
                    Ok(Some(message)) => self.frame(&client, &message),
                    Ok(None) => {}
                    Err(e) => self.log(&format!("dropped a broken frame ({e:?})")),
                }
            }
        }
    }

    fn frame(&mut self, client_id: &ClientId, message: &[u8]) {
        let frame = match WatchFrame::decode(message) {
            Ok(frame) => frame,
            Err(e) => {
                self.trace(format!("{}: unreadable frame: {e}", short_id(Some(client_id))));
                self.log(&format!("unreadable frame: {e}"));
                return;
            }
        };
        if !matches!(frame, WatchFrame::Command(_)) {
            self.trace(format!("{}: {}", short_id(Some(client_id)), frame_name(&frame)));
        }
        match frame {
            WatchFrame::PairHello { sid, watch_id, max_payload, name } => {
                self.set_max_payload(client_id, max_payload);
                if self.pairing_until.is_none() {
                    self.reply(client_id, &PcFrame::PairFail { sid, reason: FailReason::NotOpen });
                    return;
                }
                if self.pairing_client.as_ref().is_some_and(|c| c != client_id) {
                    self.reply(client_id, &PcFrame::PairFail { sid, reason: FailReason::Busy });
                    return;
                }
                let (pairing, commit) = PcPairing::start(sid, watch_id, max_payload, &name);
                self.reply(client_id, &commit);
                if let Some(client) = self.clients.get_mut(client_id) {
                    client.state = ClientState::Pairing(Box::new(pairing));
                }
                self.pairing_client = Some(client_id.clone());
                self.set_pairing(PairingStage::WatchFound { watch: name });
            }
            WatchFrame::PairKey { sid, public, nonce } => {
                let Some(Client { state: ClientState::Pairing(pairing), .. }) = self.clients.get_mut(client_id) else { return };
                let watch = pairing.watch_name.clone();
                match pairing.on_key(sid, public, nonce) {
                    Ok(reveal) => {
                        self.reply(client_id, &reveal);
                        self.set_pairing(PairingStage::EnterCode { watch, attempts_left: wristcue_proto::pairing::ATTEMPTS, wrong: false });
                    }
                    Err(e) => {
                        self.log(&format!("pairing refused: {e:?}"));
                        self.abort_pairing(client_id, FailReason::ProtocolError);
                        self.close_pairing(Some(PairingStage::Failed(PairingFailure::Refused)));
                    }
                }
            }
            WatchFrame::PairDone { sid, mac } => {
                let Some(Client { state: ClientState::Pairing(pairing), .. }) = self.clients.get_mut(client_id) else { return };
                let result = pairing.on_done(sid, mac);
                if let Some(client) = self.clients.get_mut(client_id) {
                    client.state = ClientState::Idle;
                }
                match result {
                    Ok(paired) => {
                        let id = config::hex(&paired.watch_id);
                        if let Err(e) = self.keys.set(&id, &paired.key) {
                            self.log(&format!("could not store the key: {e}"));
                            self.close_pairing(Some(PairingStage::Failed(PairingFailure::Storage)));
                            return;
                        }
                        self.config.watches.retain(|w| w.id != id);
                        self.config.watches.push(WatchEntry { id, name: paired.name.clone(), paired_at: config::now(), last_seen: config::now() });
                        self.save_config();
                        self.log(&trf("Paired with {}", &[&paired.name]));
                        self.close_pairing(Some(PairingStage::Done { watch: paired.name }));
                    }
                    Err(e) => {
                        self.log(&format!("pairing refused: {e:?}"));
                        self.close_pairing(Some(PairingStage::Failed(PairingFailure::Refused)));
                    }
                }
            }
            WatchFrame::Hello { sid, watch_id, max_payload, nonce } => {
                self.debug(format!("hello from {}", short_id(Some(client_id))));
                self.set_max_payload(client_id, max_payload);
                let id = config::hex(&watch_id);
                let known = self.config.watches.iter().any(|w| w.id == id);
                let key = if known { self.keys.get(&id) } else { None };
                let Some(key) = key else {
                    self.debug(format!("hello from an unknown watch {id}"));
                    self.log(tr("A watch this PC doesn't know tried to connect"));
                    self.reply(client_id, &PcSession::unknown(sid));
                    return;
                };
                let (session, challenge) = PcSession::start(sid, watch_id, max_payload, nonce, &key, &self.config.pc_id_bytes());
                self.reply(client_id, &challenge);
                if let Some(client) = self.clients.get_mut(client_id) {
                    client.state = ClientState::Session(Box::new(session));
                }
            }
            WatchFrame::Auth { sid, mac } => {
                let Some(Client { state: ClientState::Session(session), .. }) = self.clients.get_mut(client_id) else { return };
                let watch_id = config::hex(&session.watch_id);
                match session.on_auth(sid, mac) {
                    Ok(ready) => {
                        self.debug("session ready".into());
                        self.reply(client_id, &ready);
                        if let Some(watch) = self.config.watches.iter_mut().find(|w| w.id == watch_id) {
                            watch.last_seen = config::now();
                            let name = watch.name.clone();
                            self.save_config();
                            self.log(&trf("{} connected", &[&name]));
                        }
                        self.publish_connected();
                    }
                    Err(e) => {
                        self.debug(format!("authentication refused: {e:?}"));
                        self.log(&format!("authentication refused: {e:?}"));
                    }
                }
            }
            WatchFrame::Command(raw) => {
                let Some(Client { state: ClientState::Session(session), .. }) = self.clients.get_mut(client_id) else { return };
                let highest = session.highest_counter();
                let opened = session.open_command(&raw);
                if let Ok((counter, command)) = &opened {
                    if *counter < highest {
                        if let Some(client) = self.clients.get_mut(client_id) {
                            client.late += 1;
                        }
                        // Moves and log lines are summed up in the 5 s line.
                        if !matches!(command, Command::MouseMove { .. } | Command::Log(_)) {
                            self.trace(format!("{}: #{counter} {command:?} arrived {} late", short_id(Some(client_id)), highest - counter));
                        }
                    }
                }
                match opened {
                    Ok((_, Command::Log(text))) => {
                        // Diagnostics from the watch; it never waits for an answer.
                        if let Some(log) = self.debug_log.as_mut() {
                            log.write("watch", &text);
                        }
                    }
                    Ok((counter, Command::MouseMove { dx, dy })) => {
                        if let Some(client) = self.clients.get_mut(client_id) {
                            client.moves += 1;
                            let now = Instant::now();
                            if let Some(gap) = client.last_move.map(|last| now - last).filter(|gap| *gap < MOVES_IN_A_ROW) {
                                client.move_gaps.push(gap.as_millis() as u32);
                            }
                            client.last_move = Some(now);
                        }
                        if let Some(status) = self.pointer_command(dx, dy) {
                            self.trace(format!("{}: #{counter} pointer move: {status:?}", short_id(Some(client_id))));
                            self.answer(client_id, counter, status);
                        }
                    }
                    Ok((counter, command)) => {
                        let is_bye = command == Command::Bye;
                        let name = format!("{command:?}");
                        let status = self.execute(command);
                        self.trace(format!(
                            "{}: #{counter} {name}{}",
                            short_id(Some(client_id)),
                            status.map(|s| format!(" → {s:?}")).unwrap_or_default()
                        ));
                        if is_bye {
                            self.debug("the watch said bye".into());
                            if let Some(client) = self.clients.get_mut(client_id) {
                                client.state = ClientState::Idle;
                            }
                            self.publish_connected();
                            return;
                        }
                        if let Some(status) = status {
                            self.answer(client_id, counter, status);
                        }
                    }
                    Err(e) => {
                        self.trace(format!("{}: command refused: {e:?}", short_id(Some(client_id))));
                        self.log(&format!("command refused: {e:?}"));
                    }
                }
            }
        }
    }

    /// Sends the result of a command.
    fn answer(&self, client_id: &ClientId, counter: u32, status: Status) {
        let frame = match self.clients.get(client_id) {
            Some(Client { state: ClientState::Session(session), .. }) => session.result(counter, status),
            _ => return,
        };
        self.reply(client_id, &frame);
    }

    fn set_max_payload(&mut self, client_id: &ClientId, max_payload: u16) {
        if let Some(client) = self.clients.get_mut(client_id) {
            client.max_payload = (max_payload as usize).clamp(20, wristcue_proto::fragment::MAX_MESSAGE);
        }
    }

    /// Carries out a command. `None` means no result frame (pointer movement that worked).
    fn execute(&mut self, command: Command) -> Option<Status> {
        if let Command::MouseMove { dx, dy } = command {
            return self.pointer_command(dx, dy);
        }
        if matches!(command, Command::MouseButton { .. } | Command::Scroll { .. }) {
            // A click lands where the pointer is headed, not where smoothing has got it to.
            self.flush_pointer();
        }
        let scheme: wristcue_input::KeyScheme = self.config.keys.into();
        let Some(injector) = self.injector.as_mut() else {
            return match command {
                Command::Ping | Command::Bye => Some(Status::Ok),
                Command::Log(_) => None,
                _ => Some(Status::InputUnavailable),
            };
        };
        let result = match command {
            Command::Next => injector.key(scheme.next()),
            Command::Previous => injector.key(scheme.previous()),
            Command::Key(key) => injector.key(match key {
                KeyCode::Up => Key::Up,
                KeyCode::Down => Key::Down,
                KeyCode::Left => Key::Left,
                KeyCode::Right => Key::Right,
                KeyCode::Enter => Key::Enter,
                KeyCode::Backspace => Key::Backspace,
            }),
            Command::MouseMove { .. } => unreachable!("handled above"),
            Command::MouseButton { button, action } => injector.button(
                match button {
                    Button::Left => wristcue_input::MouseButton::Left,
                    Button::Right => wristcue_input::MouseButton::Right,
                },
                match action {
                    ButtonAction::Click => wristcue_input::ButtonAction::Click,
                    ButtonAction::Down => wristcue_input::ButtonAction::Down,
                    ButtonAction::Up => wristcue_input::ButtonAction::Up,
                },
            ),
            Command::Scroll { steps } => injector.scroll(steps as i32),
            Command::Ping | Command::Bye => Ok(()),
            Command::Log(_) => return None,
            Command::Unsupported(_) => return Some(Status::Unsupported),
        };
        match (&command, &result) {
            (Command::Next, Ok(())) => self.log("Next"),
            (Command::Previous, Ok(())) => self.log("Previous"),
            (Command::MouseButton { button: Button::Right, .. }, Ok(())) => self.log("Right click"),
            _ => {}
        }
        Some(match result {
            Ok(()) => Status::Ok,
            Err(e) => self.input_failed(e),
        })
    }

    /// Shows an input error in the window and turns it into the status for the watch.
    fn input_failed(&mut self, e: InputError) -> Status {
        let status = match &e {
            InputError::TargetElevated => Status::Blocked,
            InputError::PermissionMissing => Status::PermissionMissing,
            InputError::Unavailable(_) => Status::InputUnavailable,
            InputError::Failed(_) => Status::Failed,
        };
        if e == InputError::PermissionMissing {
            self.injector = None;
            self.update_ui(|ui| ui.input = InputState::Error(InputError::PermissionMissing));
        }
        self.update_ui(|ui| ui.warning = Some((e, Instant::now())));
        status
    }

    /// A pointer move from the watch, carried out at once or handed to the smoother.
    /// Movement is not answered unless something went wrong, and then at most once a second.
    fn pointer_command(&mut self, dx: i16, dy: i16) -> Option<Status> {
        if self.injector.is_none() {
            return Some(Status::InputUnavailable);
        }
        // 5 = as sent; 1 = a fifth, 10 = double.
        let factor = self.config.mouse_speed as f64 / 5.0;
        let (x, y) = (dx as f64 * factor, dy as f64 * factor);
        if self.config.smooth_pointer {
            self.smoother.push(Instant::now(), x, y);
            self.pump_pointer();
        } else {
            self.inject_move(x, y);
        }
        let status = self.move_error.take()?;
        if self.last_move_error.elapsed() < Duration::from_secs(1) {
            return None;
        }
        self.last_move_error = Instant::now();
        Some(status)
    }

    /// Carries out the smoothed movement that is due.
    fn pump_pointer(&mut self) {
        if self.smoother.is_idle() {
            return;
        }
        let (x, y) = self.smoother.step(Instant::now());
        self.inject_move(x, y);
    }

    fn flush_pointer(&mut self) {
        let (x, y) = self.smoother.flush();
        self.inject_move(x, y);
    }

    /// Moves the pointer by whole pixels, keeping the fractions for the next move.
    fn inject_move(&mut self, x: f64, y: f64) {
        let x = x + self.remainder.0;
        let y = y + self.remainder.1;
        self.remainder = (x - x.trunc(), y - y.trunc());
        let (dx, dy) = (x.trunc() as i32, y.trunc() as i32);
        if dx == 0 && dy == 0 {
            return;
        }
        let Some(injector) = self.injector.as_mut() else { return };
        if let Err(e) = injector.pointer_move(dx, dy) {
            let status = self.input_failed(e);
            self.move_error = Some(status);
        }
    }

    /// Sends a frame to one watch, in pieces the link can carry.
    fn reply(&self, client_id: &ClientId, frame: &PcFrame) {
        let Some(ble) = &self.ble else { return };
        let payload = self.clients.get(client_id).map(|c| c.max_payload).unwrap_or(20);
        let limit = ble.notify_limit(client_id).map(|l| l.min(payload)).unwrap_or(payload).max(20);
        for value in split(&frame.encode(), limit) {
            ble.notify(client_id, &value);
        }
    }

    // MARK: Housekeeping

    fn housekeeping(&mut self) {
        if let Some(until) = self.pairing_until {
            if Instant::now() > until {
                if let Some(client) = self.pairing_client.clone() {
                    self.abort_pairing(&client, FailReason::Timeout);
                }
                self.close_pairing(Some(PairingStage::Failed(PairingFailure::Timeout)));
            }
        }
        if self.debug_log.is_some() && self.last_moves_line.elapsed() > Duration::from_secs(5) {
            self.last_moves_line = Instant::now();
            let counts: Vec<(ClientId, u32, Vec<u32>, u32)> = self
                .clients
                .iter_mut()
                .filter(|(_, c)| c.moves > 0 || c.late > 0)
                .map(|(id, c)| (id.clone(), std::mem::take(&mut c.moves), std::mem::take(&mut c.move_gaps), std::mem::take(&mut c.late)))
                .collect();
            let resyncs = self.injector.as_mut().map(|i| i.take_resyncs()).unwrap_or_default();
            let smoothing = if self.config.smooth_pointer {
                format!("smoothed over {} ms", self.smoother.spread().as_millis())
            } else {
                "not smoothed".to_string()
            };
            for (id, moves, gaps, late) in counts {
                self.trace(format!(
                    "{}: {moves} pointer moves{}; {late} commands arrived late; {smoothing}; pointer not where the last move put it: {} × not yet moved, {} × elsewhere",
                    short_id(Some(&id)),
                    gap_summary(gaps),
                    resyncs.stale,
                    resyncs.other
                ));
            }
        }
        let silent: Vec<ClientId> = self.clients.iter().filter(|(_, c)| c.last_seen.elapsed() >= CLIENT_TIMEOUT).map(|(id, _)| id.clone()).collect();
        if !silent.is_empty() {
            for id in &silent {
                self.clients.remove(id);
                self.debug(format!("{}: no frame for {} s; session dropped", short_id(Some(id)), CLIENT_TIMEOUT.as_secs()));
            }
            self.publish_connected();
        }
    }

    fn publish_connected(&self) {
        let names: Vec<String> = self
            .clients
            .values()
            .filter_map(|c| match &c.state {
                ClientState::Session(s) if s.is_ready() => {
                    let id = config::hex(&s.watch_id);
                    Some(self.config.watches.iter().find(|w| w.id == id).map(|w| w.name.clone()).unwrap_or_else(|| "Apple Watch".into()))
                }
                _ => None,
            })
            .collect();
        self.update_ui(|ui| ui.connected = names);
    }

    fn save_config(&self) {
        self.config.save();
        let config = self.config.clone();
        self.update_ui(|ui| ui.config = config);
    }

    /// A line for the debug log file only.
    fn trace(&mut self, text: String) {
        if let Some(log) = self.debug_log.as_mut() {
            log.write("pc", &text);
        }
    }

    /// A line for "Copy details" and the debug log, not for the activity list.
    fn debug(&mut self, text: String) {
        self.trace(text.clone());
        let line = format!("{} {text}", clock());
        self.update_ui(|ui| {
            ui.debug.push_back(line);
            while ui.debug.len() > 100 {
                ui.debug.pop_front();
            }
        });
    }

    fn log(&self, text: &str) {
        let time = clock();
        let text = text.to_owned();
        self.update_ui(|ui| {
            ui.log.push_front((time, text));
            ui.log.truncate(LOG_LENGTH);
        });
    }

    fn update_ui(&self, change: impl FnOnce(&mut UiState)) {
        if let Ok(mut ui) = self.shared.lock() {
            change(&mut ui);
        }
        (self.wake)();
    }
}

/// What a frame from the watch is, for the debug log (commands are logged once opened).
/// The gaps between pointer moves in a row, for the debug log. The watch sends at most every
/// 33 ms; under 10 ms means two came in one go, over 50 ms that a slot was missed.
fn gap_summary(mut gaps: Vec<u32>) -> String {
    if gaps.is_empty() {
        return String::new();
    }
    gaps.sort_unstable();
    let at = |q: f64| gaps[((gaps.len() - 1) as f64 * q).round() as usize];
    let bunched = gaps.iter().filter(|&&g| g < 10).count();
    let late = gaps.iter().filter(|&&g| g > 50).count();
    format!(
        ", gaps between them in ms: 10 % ≤ {}, median {}, 90 % ≤ {}, longest {}, {bunched} × under 10, {late} × over 50",
        at(0.1),
        at(0.5),
        at(0.9),
        gaps[gaps.len() - 1]
    )
}

fn frame_name(frame: &WatchFrame) -> &'static str {
    match frame {
        WatchFrame::PairHello { .. } => "pair hello",
        WatchFrame::PairKey { .. } => "pair key",
        WatchFrame::PairDone { .. } => "pair done",
        WatchFrame::Hello { .. } => "hello",
        WatchFrame::Auth { .. } => "auth",
        WatchFrame::Command(_) => "command",
    }
}

/// The end of a WinRT device id ("BluetoothLE#BluetoothLE<adapter>-<peer>"): the peer's
/// address, enough to tell connections apart in the details.
fn short_id(client: Option<&str>) -> String {
    client.map(|c| c.rsplit(['-', '#']).next().unwrap_or(c).to_owned()).unwrap_or_else(|| "?".into())
}

/// Local wall-clock time for the activity log.
fn clock() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::gap_summary;

    #[test]
    fn gap_summary_reads_percentiles() {
        assert_eq!(gap_summary(Vec::new()), "");
        let mut gaps = vec![33; 16];
        gaps.extend([2, 3, 64, 120]);
        assert_eq!(
            gap_summary(gaps),
            ", gaps between them in ms: 10 % ≤ 33, median 33, 90 % ≤ 33, longest 120, 2 × under 10, 2 × over 50"
        );
    }
}
