//! The tray icon: shows the state at a glance and keeps Slidecue reachable while its
//! window is closed. On Linux it uses StatusNotifierItem over D-Bus (ksni), which Ubuntu's
//! AppIndicator extension displays; stock GNOME without the extension shows no tray.

use std::sync::mpsc::Sender;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::strings::tr;
use crate::system::{TRAY_CONNECTED, TRAY_ERROR, TRAY_IDLE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Pair,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayState {
    Idle,
    Connected,
    Error,
}

pub struct Tray {
    icon: TrayIcon,
    state: TrayState,
}

fn icon(state: TrayState) -> Option<Icon> {
    let rgba = match state {
        TrayState::Idle => TRAY_IDLE,
        TrayState::Connected => TRAY_CONNECTED,
        TrayState::Error => TRAY_ERROR,
    };
    Icon::from_rgba(rgba.to_vec(), 32, 32).ok()
}

fn tooltip(state: TrayState) -> &'static str {
    match state {
        TrayState::Idle => tr("Slidecue – waiting for the watch"),
        TrayState::Connected => tr("Slidecue – connected"),
        TrayState::Error => tr("Slidecue – problem"),
    }
}

impl Tray {
    /// `None` where the desktop offers no tray; the window then stays the only way in.
    pub fn new(actions: Sender<TrayAction>, wake: impl Fn() + Send + Sync + Clone + 'static) -> Option<Self> {
        let open = MenuItem::new(tr("Open Slidecue"), true, None);
        let pair = MenuItem::new(tr("Pair watch …"), true, None);
        let quit = MenuItem::new(tr("Quit"), true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &pair, &PredefinedMenuItem::separator(), &quit]).ok()?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tooltip(TrayState::Idle))
            .with_icon(icon(TrayState::Idle)?)
            .build()
            .ok()?;

        let (open_id, pair_id, quit_id) = (open.id().clone(), pair.id().clone(), quit.id().clone());
        let menu_actions = actions.clone();
        let menu_wake = wake.clone();
        // Handlers run on the event loop thread even while the window is hidden; the wake
        // makes egui process the action.
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            let action = if event.id == open_id {
                TrayAction::Open
            } else if event.id == pair_id {
                TrayAction::Pair
            } else if event.id == quit_id {
                TrayAction::Quit
            } else {
                return;
            };
            let _ = menu_actions.send(action);
            menu_wake();
        })));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                let _ = actions.send(TrayAction::Open);
                wake();
            }
        }));
        Some(Self { icon, state: TrayState::Idle })
    }

    pub fn set_state(&mut self, state: TrayState) {
        if state == self.state {
            return;
        }
        self.state = state;
        let _ = self.icon.set_icon(icon(state));
        let _ = self.icon.set_tooltip(Some(tooltip(state)));
    }
}
