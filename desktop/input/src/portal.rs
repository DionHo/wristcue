//! Wayland: the XDG RemoteDesktop portal, through its D-Bus `Notify*` methods.
//!
//! The first start shows the desktop's permission dialog. With persist mode
//! "until revoked", GNOME 45+ and KDE Plasma 6.1+ hand back a restore token; passing it
//! next time skips the dialog. Each token works once, so the new one must be stored.
//! (The portal's libei route, ConnectToEIS, would need more code for the same keys.)

use std::sync::mpsc;
use std::thread;

use ashpd::desktop::remote_desktop::{Axis, DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions};
use ashpd::desktop::PersistMode;

use crate::{button_steps, Backend, ButtonAction, InputError, Injector, Key, MouseButton};

// Keysyms from X11/keysymdef.h; the portal maps them through the active keymap.
const XK_PRIOR: i32 = 0xff55;
const XK_NEXT: i32 = 0xff56;
const XK_LEFT: i32 = 0xff51;
const XK_RIGHT: i32 = 0xff53;
const XK_UP: i32 = 0xff52;
const XK_DOWN: i32 = 0xff54;
const XK_RETURN: i32 = 0xff0d;
const XK_BACKSPACE: i32 = 0xff08;
// Button codes from linux/input-event-codes.h.
const BTN_LEFT: i32 = 0x110;
const BTN_RIGHT: i32 = 0x111;

enum Request {
    Key(i32),
    Move(f64, f64),
    Button(i32, bool),
    Scroll(i32),
}

type Reply = Result<(), InputError>;

pub(crate) struct PortalInjector {
    requests: mpsc::Sender<(Request, mpsc::Sender<Reply>)>,
}

impl PortalInjector {
    /// Starts a remote desktop session; blocks until the user answered the portal's dialog
    /// (or the restore token made it unnecessary).
    pub(crate) fn open(token: Option<String>) -> Result<(Self, Option<String>), InputError> {
        let (requests, request_rx) = mpsc::channel::<(Request, mpsc::Sender<Reply>)>();
        let (ready_tx, ready_rx) = mpsc::channel();
        thread::Builder::new()
            .name("input-portal".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(runtime) => runtime,
                    Err(e) => {
                        let _ = ready_tx.send(Err(InputError::Failed(format!("async runtime: {e}"))));
                        return;
                    }
                };
                runtime.block_on(async move {
                    let started = async {
                        let proxy = RemoteDesktop::new().await.map_err(unavailable)?;
                        let session = proxy.create_session(Default::default()).await.map_err(failed)?;
                        let mut options = SelectDevicesOptions::default()
                            .set_devices(DeviceType::KEYBOARD | DeviceType::POINTER)
                            .set_persist_mode(PersistMode::ExplicitlyRevoked);
                        if let Some(token) = token.as_deref() {
                            options = options.set_restore_token(token);
                        }
                        proxy.select_devices(&session, options).await.map_err(failed)?;
                        let selected = proxy.start(&session, None, Default::default()).await.map_err(failed)?.response().map_err(refused)?;
                        Ok::<_, InputError>((proxy, session, selected.restore_token().map(str::to_owned)))
                    };
                    let (proxy, session, new_token) = match started.await {
                        Ok(parts) => parts,
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    };
                    let _ = ready_tx.send(Ok(new_token));
                    // The session lives as long as this loop; dropping it ends the permission.
                    while let Ok((request, reply)) = request_rx.recv() {
                        let result = match request {
                            Request::Key(sym) => {
                                let down = proxy.notify_keyboard_keysym(&session, sym, KeyState::Pressed, Default::default()).await;
                                let up = proxy.notify_keyboard_keysym(&session, sym, KeyState::Released, Default::default()).await;
                                down.and(up)
                            }
                            Request::Move(dx, dy) => proxy.notify_pointer_motion(&session, dx, dy, Default::default()).await,
                            Request::Button(code, pressed) => {
                                let state = if pressed { KeyState::Pressed } else { KeyState::Released };
                                proxy.notify_pointer_button(&session, code, state, Default::default()).await
                            }
                            // The portal counts positive steps downwards; ours go up.
                            Request::Scroll(steps) => proxy.notify_pointer_axis_discrete(&session, Axis::Vertical, -steps, Default::default()).await,
                        };
                        let _ = reply.send(result.map_err(after_start));
                    }
                });
            })
            .map_err(|e| InputError::Failed(format!("could not start the portal thread: {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(token)) => Ok((Self { requests }, token)),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(InputError::Failed("the portal thread ended unexpectedly".into())),
        }
    }

    fn call(&self, request: Request) -> Result<(), InputError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.requests.send((request, reply_tx)).map_err(|_| InputError::PermissionMissing)?;
        reply_rx.recv().unwrap_or(Err(InputError::PermissionMissing))
    }
}

fn unavailable(e: ashpd::Error) -> InputError {
    InputError::Unavailable(format!("no RemoteDesktop portal ({e}); choose \"Ubuntu on Xorg\" at login"))
}

fn failed(e: ashpd::Error) -> InputError {
    InputError::Failed(format!("portal: {e}"))
}

/// The user declined (or closed) the dialog.
fn refused(e: ashpd::Error) -> InputError {
    match e {
        ashpd::Error::Response(_) => InputError::PermissionMissing,
        other => failed(other),
    }
}

/// Errors once the session runs mean it was closed, e.g. revoked in the settings.
fn after_start(e: ashpd::Error) -> InputError {
    let text = e.to_string();
    if text.contains("closed") || text.contains("not started") || text.contains("UnknownObject") {
        InputError::PermissionMissing
    } else {
        failed(e)
    }
}

impl Injector for PortalInjector {
    fn key(&mut self, key: Key) -> Result<(), InputError> {
        let sym = match key {
            Key::PageDown => XK_NEXT,
            Key::PageUp => XK_PRIOR,
            Key::Right => XK_RIGHT,
            Key::Left => XK_LEFT,
            Key::Up => XK_UP,
            Key::Down => XK_DOWN,
            Key::Enter => XK_RETURN,
            Key::Backspace => XK_BACKSPACE,
        };
        self.call(Request::Key(sym))
    }

    fn pointer_move(&mut self, dx: i32, dy: i32) -> Result<(), InputError> {
        self.call(Request::Move(dx as f64, dy as f64))
    }

    fn button(&mut self, button: MouseButton, action: ButtonAction) -> Result<(), InputError> {
        let code = match button {
            MouseButton::Left => BTN_LEFT,
            MouseButton::Right => BTN_RIGHT,
        };
        for &press in button_steps(action) {
            self.call(Request::Button(code, press))?;
        }
        Ok(())
    }

    fn scroll(&mut self, steps: i32) -> Result<(), InputError> {
        self.call(Request::Scroll(steps))
    }

    fn backend(&self) -> Backend {
        Backend::WaylandPortal
    }
}
