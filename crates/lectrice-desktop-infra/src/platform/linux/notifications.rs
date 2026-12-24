//! Linux: the desktop's notification service (`org.freedesktop.Notifications`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use lectrice_domain::AppResult;
use tracing::{debug, info};
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::{Message, Type};
use zbus::names::OwnedUniqueName;
use zbus::zvariant::Value;
use zbus::{MatchRule, proxy};

use super::desktop_bus::{Addresses, DesktopBus};
use crate::platform::notice::{ActivationToken, Notice, NoticePressed, Notifier, escape_markup};

const SERVICE: &str = "notifications";
const THREAD_NAME: &str = "notice-presses";
const APP_NAME: &str = "Lectrice";
/// The installed `.desktop` file and icon (Tauri's names).
const DESKTOP_ENTRY: &str = "Lectrice";
const ICON: &str = "lectrice";
const DESKTOP_ENTRY_HINT: &str = "desktop-entry";
const INTERFACE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// The text is read as markup by services that say so.
const MARKUP_CAPABILITY: &str = "body-markup";
/// A press on the notice itself.
const DEFAULT_ACTION: &str = "default";
const OPEN_ACTION: &str = "open";
const NEW_NOTICE: u32 = 0;
const SYSTEM_DECIDES_HOW_LONG: i32 = -1;
const TOKEN_SIGNAL: &str = "ActivationToken";
const NOTIFY_METHOD: &str = "Notify";
const PRESSED_SIGNAL: &str = "ActionInvoked";
const CLOSED_SIGNAL: &str = "NotificationClosed";

#[proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications",
    gen_async = false
)]
trait Notifications {
    fn get_capabilities(&self) -> zbus::Result<Vec<String>>;
}

/// Our notices that the desktop still knows, and the program that showed them. Any program can send a signal that looks like a
/// press, but the bus writes on each message who sent it and never gives that name to another program.
#[derive(Default)]
struct Shown {
    by: Option<OwnedUniqueName>,
    ids: HashSet<u32>,
}

impl Shown {
    fn add(&mut self, by: OwnedUniqueName, id: u32) {
        // A service that was started again counts from the beginning: the old numbers would be other programs' notices.
        if self.by.as_ref() != Some(&by) {
            self.ids.clear();
            self.by = Some(by);
        }
        self.ids.insert(id);
    }

    /// The id and the second value of a signal about one of our notices.
    fn about_ours<T>(&self, signal: &Message) -> Option<(u32, T)>
    where
        T: serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        let header = signal.header();
        if header.sender()? != self.by.as_ref()? {
            return None;
        }
        signal.body().deserialize::<(u32, T)>().ok().filter(|(id, _)| self.ids.contains(id))
    }
}

struct Session {
    connection: Connection,
    reads_markup: bool,
    shown: Arc<Mutex<Shown>>,
}

impl Session {
    fn open(buses: &Addresses, pressed: NoticePressed) -> zbus::Result<Self> {
        let connection = buses.session()?;
        let reads_markup = NotificationsProxy::new(&connection)?.get_capabilities()?.iter().any(|capability| capability == MARKUP_CAPABILITY);
        let rule = MatchRule::builder().msg_type(Type::Signal).sender(INTERFACE)?.interface(INTERFACE)?.path(PATH)?.build();
        let signals = MessageIterator::for_match_rule(rule, &connection, None)?;
        let shown = Arc::<Mutex<Shown>>::default();
        let ours = shown.clone();
        thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(move || listen(signals, &ours, &pressed))
            .map_err(|error| zbus::Error::InputOutput(error.into()))?;
        info!(service = SERVICE, reads_markup, "Notification service connected");
        Ok(Self { connection, reads_markup, shown })
    }

    fn send(&self, notice: &Notice) -> zbus::Result<u32> {
        let body = if self.reads_markup { escape_markup(&notice.body) } else { notice.body.clone() };
        let actions = [DEFAULT_ACTION, notice.button, OPEN_ACTION, notice.button];
        let hints = HashMap::from([(DESKTOP_ENTRY_HINT, Value::from(DESKTOP_ENTRY))]);
        let arguments = (APP_NAME, NEW_NOTICE, ICON, notice.title.as_str(), body.as_str(), &actions[..], hints, SYSTEM_DECIDES_HOW_LONG);
        // Not through the proxy: the answer also says who sent it.
        let answer = self.connection.call_method(Some(INTERFACE), PATH, Some(INTERFACE), NOTIFY_METHOD, &arguments)?;
        let id = answer.body().deserialize()?;
        let by = answer.header().sender().map(|name| name.to_owned().into());
        lock(&self.shown).add(by.ok_or(zbus::Error::MissingField)?, id);
        Ok(id)
    }

    /// Ends the thread that listens, too: it has the connection as well, and would keep it open.
    fn close(self) {
        if let Err(error) = self.connection.close() {
            debug!(service = SERVICE, error = %error, "The connection was closed already");
        }
    }
}

pub struct DesktopNotifier {
    bus: Arc<DesktopBus>,
    pressed: NoticePressed,
    /// Opened with the first notice; stays open, because the presses come back over it.
    session: Arc<Mutex<Option<Session>>>,
}

impl DesktopNotifier {
    pub fn new(bus: Arc<DesktopBus>, pressed: NoticePressed) -> Self {
        Self { bus, pressed, session: Arc::default() }
    }
}

impl Notifier for DesktopNotifier {
    fn show(&self, notice: &Notice) -> AppResult<()> {
        let (slot, notice, pressed) = (self.session.clone(), notice.clone(), self.pressed.clone());
        let notice_id = self.bus.request("the notification service didn't take it", move |buses| {
            let mut slot = lock(&slot);
            let session = match slot.take() {
                Some(session) => session,
                None => Session::open(buses, pressed)?,
            };
            match session.send(&notice) {
                Ok(id) => {
                    *slot = Some(session);
                    Ok(id)
                }
                Err(error) => {
                    // The next notice connects again.
                    session.close();
                    Err(error)
                }
            }
        })?;
        debug!(service = SERVICE, notice_id, "Notification handed to the desktop");
        Ok(())
    }
}

/// Until the connection closes. The service tells every program about every notice, so only ours count.
fn listen(signals: MessageIterator, shown: &Mutex<Shown>, pressed: &NoticePressed) {
    let mut token = None;
    for message in signals {
        let message = match message {
            Ok(message) => message,
            Err(error) => {
                debug!(service = SERVICE, error = %error, "Notification signals ended");
                return;
            }
        };
        let header = message.header();
        match header.member().map(|member| member.as_str()) {
            Some(TOKEN_SIGNAL) => token = lock(shown).about_ours::<String>(&message).map(|(id, token)| (id, ActivationToken(token))),
            Some(PRESSED_SIGNAL) => {
                let Some((id, _action)) = lock(shown).about_ours::<String>(&message) else { continue };
                info!(service = SERVICE, notice_id = id, "Notification pressed");
                pressed(token.take().filter(|(for_id, _)| *for_id == id).map(|(_, token)| token));
            }
            Some(CLOSED_SIGNAL) => {
                let mut shown = lock(shown);
                if let Some((id, _reason)) = shown.about_ours::<u32>(&message) {
                    shown.ids.remove(&id);
                }
            }
            _ => {}
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
