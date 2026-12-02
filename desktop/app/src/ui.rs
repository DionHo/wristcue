//! The window: status, problems with what helps, paired watches, pairing with the code,
//! recent activity and settings. It only shows `UiState` and sends `UiCommand`s; the
//! controller thread does the work, so closing the window to the tray changes nothing.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, Color32, RichText};
use wristcue_ble::BleError;
use wristcue_input::{Backend, InputError};

use crate::config::{Config, Keys};
use crate::controller::{BleState, InputState, PairingFailure, PairingStage, UiCommand, UiState};
use crate::strings::{tr, trf};
use crate::system::{self, InstanceGuard};
use crate::tray::{Tray, TrayAction, TrayState};

pub struct SlidecueApp {
    shared: Arc<Mutex<UiState>>,
    commands: Sender<UiCommand>,
    /// Settings as edited; sent to the controller when they change.
    draft: Option<Config>,
    code: String,
    confirm_unpair: Option<String>,
    tray: Option<Tray>,
    tray_actions: Receiver<TrayAction>,
    quitting: bool,
    _instance: InstanceGuard,
}

impl SlidecueApp {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: Arc<Mutex<UiState>>, commands: Sender<UiCommand>, instance: InstanceGuard) -> Self {
        let (tray_tx, tray_actions) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        let wake = move || ctx.request_repaint();
        let tray = Tray::new(tray_tx.clone(), wake.clone());

        // Linux: a second start asks this one to show its window.
        #[cfg(target_os = "linux")]
        if let Some(listener) = instance.listener.as_ref().and_then(|l| l.try_clone().ok()) {
            let wake = wake.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stream.is_ok() {
                        let _ = tray_tx.send(TrayAction::Open);
                        wake();
                    }
                }
            });
        }

        let mut visuals = egui::Visuals::light();
        if cc.egui_ctx.system_theme() == Some(egui::Theme::Dark) {
            visuals = egui::Visuals::dark();
        }
        cc.egui_ctx.set_visuals(visuals);

        Self { shared, commands, draft: None, code: String::new(), confirm_unpair: None, tray, tray_actions, quitting: false, _instance: instance }
    }

    fn send(&self, command: UiCommand) {
        let _ = self.commands.send(command);
    }

    fn show_window(ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }
}

impl eframe::App for SlidecueApp {
    /// Runs also while the window is hidden in the tray (eframe calls it on every
    /// `request_repaint`), so tray actions and state changes are handled here.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(action) = self.tray_actions.try_recv() {
            match action {
                TrayAction::Open => Self::show_window(ctx),
                TrayAction::Pair => {
                    Self::show_window(ctx);
                    self.code.clear();
                    self.send(UiCommand::OpenPairing);
                }
                TrayAction::Quit => {
                    self.quitting = true;
                    self.send(UiCommand::Quit);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        let tray_on_close = self.shared.lock().map(|s| s.config.tray_on_close).unwrap_or(false);
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if tray_on_close && self.tray.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                self.quitting = true;
                self.send(UiCommand::Quit);
            }
        }

        if let Some(tray) = &mut self.tray {
            let state = self.shared.lock().map(|s| tray_state(&s)).unwrap_or(TrayState::Idle);
            tray.set_state(state);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let state = match self.shared.lock() {
            Ok(s) => s.clone(),
            Err(_) => return,
        };
        if self.draft.is_none() {
            self.draft = Some(state.config.clone());
        }
        // Keep the editable copy in step with what the controller learned (new watches).
        if let Some(draft) = &mut self.draft {
            draft.watches = state.config.watches.clone();
        }

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                self.status(ui, &state);
                self.banners(ui, &state);
                if state.pairing.is_some() {
                    self.pairing(ui, &state);
                } else {
                    self.watches(ui, &state);
                }
                self.activity(ui, &state);
                self.settings(ui);
            });
        });

        if state.pairing.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}

fn tray_state(state: &UiState) -> TrayState {
    if matches!(state.ble, BleState::Error(_) | BleState::Aborted(_)) || matches!(state.input, InputState::Error(_)) {
        TrayState::Error
    } else if !state.connected.is_empty() {
        TrayState::Connected
    } else {
        TrayState::Idle
    }
}

/// Colours that read in both themes.
struct Palette {
    ok_fill: Color32,
    ok_text: Color32,
    warn_fill: Color32,
    warn_text: Color32,
    error_fill: Color32,
    error_text: Color32,
    accent: Color32,
    quiet: Color32,
}

fn palette(ui: &egui::Ui) -> Palette {
    if ui.visuals().dark_mode {
        Palette {
            ok_fill: Color32::from_rgb(22, 58, 34),
            ok_text: Color32::from_rgb(160, 230, 180),
            warn_fill: Color32::from_rgb(70, 48, 10),
            warn_text: Color32::from_rgb(255, 210, 140),
            error_fill: Color32::from_rgb(80, 24, 24),
            error_text: Color32::from_rgb(255, 180, 180),
            accent: Color32::from_rgb(255, 179, 64),
            quiet: Color32::from_rgb(170, 176, 186),
        }
    } else {
        Palette {
            ok_fill: Color32::from_rgb(230, 245, 234),
            ok_text: Color32::from_rgb(20, 83, 42),
            warn_fill: Color32::from_rgb(255, 244, 224),
            warn_text: Color32::from_rgb(107, 65, 0),
            error_fill: Color32::from_rgb(253, 236, 236),
            error_text: Color32::from_rgb(127, 29, 29),
            accent: Color32::from_rgb(138, 83, 0),
            quiet: Color32::from_rgb(91, 98, 112),
        }
    }
}

fn card(ui: &mut egui::Ui, fill: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn section(ui: &mut egui::Ui, title: &'static str) {
    ui.add_space(4.0);
    ui.label(RichText::new(tr(title)).small().strong().color(palette(ui).quiet));
}

fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let accent = palette(ui).accent;
    let text_color = if ui.visuals().dark_mode { Color32::BLACK } else { Color32::WHITE };
    ui.add(egui::Button::new(RichText::new(text).strong().color(text_color)).fill(accent).min_size(egui::vec2(0.0, 32.0)))
}

impl SlidecueApp {
    fn status(&self, ui: &mut egui::Ui, state: &UiState) {
        let p = palette(ui);
        let (fill, color, title, detail) = match (&state.ble, state.connected.first()) {
            (BleState::Ready, Some(name)) => (p.ok_fill, p.ok_text, trf("Connected with {}", &[name]), keys_line(state)),
            (BleState::Ready, None) => (ui.visuals().faint_bg_color, ui.visuals().text_color(), tr("Ready – waiting for the watch").to_owned(), keys_line(state)),
            (BleState::Starting, _) => (ui.visuals().faint_bg_color, ui.visuals().text_color(), tr("Starting Bluetooth …").to_owned(), String::new()),
            (BleState::Error(_) | BleState::Aborted(_), _) => {
                (ui.visuals().faint_bg_color, ui.visuals().text_color(), tr("Not ready").to_owned(), tr("The watch cannot find this PC.").to_owned())
            }
        };
        card(ui, fill, |ui| {
            ui.label(RichText::new(title).size(16.0).strong().color(color));
            if !detail.is_empty() {
                ui.label(RichText::new(detail).small().color(color));
            }
        });
    }

    fn banners(&self, ui: &mut egui::Ui, state: &UiState) {
        let p = palette(ui);
        let aborted;
        let shown = match &state.ble {
            BleState::Error(e) => Some(e),
            BleState::Aborted(reason) => {
                aborted = BleError::Other(reason.clone());
                Some(&aborted)
            }
            _ => None,
        };
        if let Some(e) = shown {
            let (title, detail) = if matches!(state.ble, BleState::Aborted(_)) {
                (
                    tr("Windows keeps stopping the Bluetooth advertising – Slidecue keeps trying.").to_owned(),
                    Some(tr("Known with some adapter drivers. Often helps: switch Bluetooth off and on, update the Bluetooth driver (Intel adapters), or restart the PC.")),
                )
            } else {
                ble_text(e)
            };
            card(ui, p.error_fill, |ui| {
                ui.label(RichText::new(title).strong().color(p.error_text));
                if let Some(detail) = detail {
                    ui.label(RichText::new(detail).small().color(p.error_text));
                }
                ui.horizontal(|ui| {
                    if primary_button(ui, tr("Check again")).clicked() {
                        self.send(UiCommand::RetryBluetooth);
                    }
                    if ui.button(tr("Copy details")).clicked() {
                        let status = wristcue_ble::adapter_status().map(|s| format!("{s:?}")).unwrap_or_else(|e| e.to_string());
                        let mut text = format!("Slidecue {}\n{}\n{e:?}\n{status}\n", env!("CARGO_PKG_VERSION"), system::os_version());
                        for line in &state.debug {
                            text.push_str(line);
                            text.push('\n');
                        }
                        ui.ctx().copy_text(text);
                    }
                });
            });
        }
        match &state.input {
            InputState::Error(InputError::PermissionMissing) => card(ui, p.warn_fill, |ui| {
                ui.label(RichText::new(tr("Portal permission missing – keys not allowed under Wayland.")).strong().color(p.warn_text));
                ui.label(RichText::new(tr("Ubuntu asks once whether Slidecue may send input. The permission is remembered afterwards.")).small().color(p.warn_text));
                if primary_button(ui, tr("Request permission")).clicked() {
                    self.send(UiCommand::RetryInput);
                }
            }),
            InputState::Error(InputError::Unavailable(detail)) => card(ui, p.error_fill, |ui| {
                ui.label(RichText::new(trf("This session cannot send key presses: {}", &[detail])).color(p.error_text));
                if ui.button(tr("Check again")).clicked() {
                    self.send(UiCommand::RetryInput);
                }
            }),
            InputState::Error(e) => card(ui, p.error_fill, |ui| {
                ui.label(RichText::new(trf("Sending input failed: {}", &[&e.to_string()])).color(p.error_text));
                if ui.button(tr("Check again")).clicked() {
                    self.send(UiCommand::RetryInput);
                }
            }),
            _ => {}
        }
        if let Some((InputError::TargetElevated, at)) = &state.warning {
            if at.elapsed().as_secs() < 30 {
                card(ui, p.warn_fill, |ui| {
                    ui.label(
                        RichText::new(tr("Target window runs as administrator – key presses are blocked. Start the presentation without admin rights."))
                            .strong()
                            .color(p.warn_text),
                    );
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        if state.keys_in_file {
            ui.label(RichText::new(tr("No keyring available – keys are kept in a protected file.")).small().color(p.quiet));
        }
    }

    fn watches(&mut self, ui: &mut egui::Ui, state: &UiState) {
        section(ui, "PAIRED WATCHES");
        let p = palette(ui);
        card(ui, ui.visuals().extreme_bg_color, |ui| {
            if state.config.watches.is_empty() {
                ui.label(RichText::new(tr("No watch paired yet.")).color(p.quiet));
            }
            for watch in &state.config.watches {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&watch.name).strong());
                        if state.connected.contains(&watch.name) {
                            ui.label(RichText::new(tr("connected")).small().color(p.ok_text));
                        } else {
                            ui.label(RichText::new(trf("last seen {}", &[&date(watch.last_seen)])).small().color(p.quiet));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.confirm_unpair.as_deref() == Some(watch.id.as_str()) {
                            if ui.button(tr("No")).clicked() {
                                self.confirm_unpair = None;
                            }
                            if ui.button(RichText::new(tr("Yes")).color(p.error_text)).clicked() {
                                self.send(UiCommand::Unpair(watch.id.clone()));
                                self.confirm_unpair = None;
                            }
                            ui.label(tr("Really unpair?"));
                        } else if ui.button(tr("Unpair")).clicked() {
                            self.confirm_unpair = Some(watch.id.clone());
                        }
                    });
                });
                ui.separator();
            }
        });
        let width = ui.available_width();
        ui.allocate_ui(egui::vec2(width, 34.0), |ui| {
            ui.centered_and_justified(|ui| {
                if primary_button(ui, tr("Pair watch …")).clicked() {
                    self.code.clear();
                    self.send(UiCommand::OpenPairing);
                }
            });
        });
    }

    fn pairing(&mut self, ui: &mut egui::Ui, state: &UiState) {
        let Some(view) = &state.pairing else { return };
        let p = palette(ui);
        let remaining = view.deadline.saturating_duration_since(Instant::now()).as_secs();
        ui.horizontal(|ui| {
            ui.heading(tr("Pair watch"));
            if matches!(view.stage, PairingStage::WaitingForWatch | PairingStage::WatchFound { .. } | PairingStage::EnterCode { .. }) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(trf("Pairing open · {}", &[&format!("{}:{:02}", remaining / 60, remaining % 60)])).small().color(p.quiet));
                });
            }
        });
        let pc_name = state.config.pc_name.clone();
        match &view.stage {
            PairingStage::WaitingForWatch => {
                ui.label(trf("On the watch: open Slidecue › Pair computer › {}", &[&pc_name]));
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tr("Waiting for the watch …")).color(p.quiet));
                });
                if ui.button(tr("Cancel")).clicked() {
                    self.send(UiCommand::CancelPairing);
                }
            }
            PairingStage::WatchFound { watch } => {
                ui.label(trf("Watch found: {}", &[watch]));
                ui.spinner();
            }
            PairingStage::EnterCode { watch, attempts_left, wrong } => {
                ui.label(trf("Watch found: {}", &[watch]));
                ui.label(RichText::new(tr("Enter the code from the watch")).strong());
                card(ui, ui.visuals().extreme_bg_color, |ui| {
                    ui.label(RichText::new(tr("6-digit code")).small().color(p.quiet));
                    let edit = egui::TextEdit::singleline(&mut self.code)
                        .font(egui::FontId::monospace(28.0))
                        .char_limit(7)
                        .hint_text("000 000")
                        .desired_width(f32::INFINITY);
                    let response = ui.add(edit);
                    if !response.has_focus() && self.code.is_empty() {
                        response.request_focus();
                    }
                    self.code.retain(|c| c.is_ascii_digit() || c == ' ');
                    let note = if *wrong { trf("Wrong code – {} attempts left", &[&attempts_left.to_string()]) } else { trf("{} attempts left", &[&attempts_left.to_string()]) };
                    ui.label(RichText::new(note).small().color(if *wrong { p.warn_text } else { p.quiet }));
                    let digits = self.code.chars().filter(char::is_ascii_digit).count();
                    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        let submit = ui.add_enabled_ui(digits == 6, |ui| primary_button(ui, tr("Pair"))).inner.clicked();
                        if (submit || (enter && digits == 6)) && digits == 6 {
                            self.send(UiCommand::SubmitCode(self.code.clone()));
                            self.code.clear();
                        }
                        if ui.button(tr("Cancel")).clicked() {
                            self.send(UiCommand::CancelPairing);
                        }
                    });
                });
                ui.label(
                    RichText::new(tr("The code only works for this pairing. It shows that watch and PC agreed on the same key and nobody sits in between."))
                        .small()
                        .color(p.quiet),
                );
            }
            PairingStage::Done { watch } => {
                card(ui, p.ok_fill, |ui| {
                    ui.label(RichText::new(trf("Paired with {}", &[watch])).strong().color(p.ok_text));
                });
                if ui.button(tr("Close")).clicked() {
                    self.close_pairing_view();
                }
            }
            PairingStage::Failed(failure) => {
                let text = match failure {
                    PairingFailure::WrongCode => tr("The code was wrong three times. Pairing cancelled; start again on the watch."),
                    PairingFailure::Timeout => tr("Pairing timed out."),
                    PairingFailure::ConnectionLost => tr("The watch disconnected."),
                    PairingFailure::Refused => tr("The watch's answer did not check out."),
                    PairingFailure::Storage => tr("The key could not be stored."),
                };
                card(ui, p.error_fill, |ui| {
                    ui.label(RichText::new(text).color(p.error_text));
                });
                ui.horizontal(|ui| {
                    if primary_button(ui, tr("Try again")).clicked() {
                        self.code.clear();
                        self.send(UiCommand::OpenPairing);
                    }
                    if ui.button(tr("Close")).clicked() {
                        self.close_pairing_view();
                    }
                });
            }
        }
    }

    fn close_pairing_view(&self) {
        if let Ok(mut s) = self.shared.lock() {
            s.pairing = None;
        }
    }

    fn activity(&self, ui: &mut egui::Ui, state: &UiState) {
        if state.log.is_empty() {
            return;
        }
        section(ui, "RECENT ACTIVITY");
        card(ui, ui.visuals().extreme_bg_color, |ui| {
            for (time, text) in &state.log {
                let shown = match text.as_str() {
                    "Next" => tr("Next"),
                    "Previous" => tr("Previous"),
                    "Right click" => tr("Right click"),
                    other => other,
                };
                ui.label(RichText::new(format!("{time}  {shown}")).monospace().small());
            }
        });
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        let Some(draft) = self.draft.as_mut() else { return };
        let before = draft.clone();
        section(ui, "SETTINGS");
        card(ui, ui.visuals().extreme_bg_color, |ui| {
            egui::Grid::new("settings").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
                ui.label(tr("Name for the watch"));
                ui.add(egui::TextEdit::singleline(&mut draft.pc_name).char_limit(40).desired_width(180.0));
                ui.end_row();

                ui.label(tr("Keys"));
                egui::ComboBox::from_id_salt("keys")
                    .selected_text(match draft.keys {
                        Keys::PageKeys => tr("Page Down / Page Up"),
                        Keys::Arrows => tr("Right / Left arrow"),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut draft.keys, Keys::PageKeys, tr("Page Down / Page Up"));
                        ui.selectable_value(&mut draft.keys, Keys::Arrows, tr("Right / Left arrow"));
                    });
                ui.end_row();

                ui.label(tr("Pointer speed"));
                ui.add(egui::Slider::new(&mut draft.mouse_speed, 1..=10));
                ui.end_row();
            });
            ui.checkbox(&mut draft.smooth_pointer, tr("Smooth pointer"))
                .on_hover_text(tr("Spreads the movement from the watch evenly; the pointer follows about 60 ms later."));
            let autostart_label = if cfg!(windows) { tr("Start with Windows") } else { tr("Start at login") };
            let mut autostart = draft.autostart;
            if ui.checkbox(&mut autostart, autostart_label).changed() {
                if system::set_autostart(autostart).is_ok() {
                    draft.autostart = autostart;
                } else {
                    draft.autostart = system::autostart_enabled();
                }
            }
            ui.checkbox(&mut draft.tray_on_close, tr("Keep running in the tray when closed"));
            ui.horizontal(|ui| {
                ui.checkbox(&mut draft.debug_log, tr("Debug log"));
                if draft.debug_log && ui.small_button(tr("Show file")).clicked() {
                    system::reveal(&crate::debuglog::DebugLog::path());
                }
            });
            if draft.debug_log {
                ui.label(
                    RichText::new(tr("Records every Bluetooth event with the time, to find out why a link drops. The watch adds its own lines from its next connection."))
                        .small()
                        .weak(),
                );
            }
        });
        if *draft != before {
            let update = draft.clone();
            self.send(UiCommand::SaveSettings(update));
        }
    }
}

fn keys_line(state: &UiState) -> String {
    let keys = match state.config.keys {
        Keys::PageKeys => tr("Page Down / Page Up"),
        Keys::Arrows => tr("Right / Left arrow"),
    };
    let mut line = trf("Bluetooth ready · keys: {}", &[keys]);
    if let InputState::Ready(backend) = &state.input {
        if *backend != Backend::SendInput {
            line.push_str(" · ");
            line.push_str(&trf("Input: {}", &[&backend.to_string()]));
        }
    }
    line
}

fn ble_text(e: &BleError) -> (String, Option<&'static str>) {
    match e {
        BleError::PeripheralRoleUnsupported => (
            tr("This Bluetooth adapter does not support the peripheral role.").to_owned(),
            Some(tr("Windows reports that the adapter cannot advertise as a Bluetooth LE peripheral. A USB Bluetooth 5 adapter can help; restart Slidecue afterwards.")),
        ),
        BleError::NoAdapter => (tr("No Bluetooth adapter found.").to_owned(), None),
        BleError::LowEnergyUnsupported => (tr("This Bluetooth adapter does not support Bluetooth LE.").to_owned(), None),
        BleError::PoweredOff => (tr("Bluetooth is switched off. Switch it on in the settings.").to_owned(), None),
        BleError::AdvertisingDisabled => (tr("Bluetooth advertising is blocked by policy on this PC. Ask your IT.").to_owned(), None),
        BleError::ServiceUnavailable(_) => (tr("The Bluetooth service (bluetoothd) is not running.").to_owned(), None),
        BleError::Other(detail) => (trf("Bluetooth error: {}", &[detail]), None),
    }
}

fn date(unix: u64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(unix as i64, 0).single().map(|t| t.format("%d.%m.%Y").to_string()).unwrap_or_default()
}
