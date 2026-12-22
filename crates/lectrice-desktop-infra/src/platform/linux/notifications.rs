//! Linux: the desktop's notification service (`org.freedesktop.Notifications`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use lectrice_domain::{AppError, AppResult, ErrorName};
use tracing::{debug, info, warn};
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::{Message, Type};
use zbus::zvariant::Value;
use zbus::{MatchRule, proxy};

use super::power::session_bus;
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
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;
}

type ShownIds = Arc<Mutex<HashSet<u32>>>;

struct Session {
    connection: Connection,
    reads_markup: bool,
    shown: ShownIds,
}

pub struct DesktopNotifier {
    pressed: NoticePressed,
    /// Opened with the first notice; stays open, because the presses come back over it.
    session: Mutex<Option<Session>>,
}

impl DesktopNotifier {
    pub fn new(pressed: NoticePressed) -> Self {
        Self { pressed, session: Mutex::new(None) }
    }

    fn open(&self) -> zbus::Result<Session> {
        let connection = session_bus()?;
        let reads_markup = NotificationsProxy::new(&connection)?.get_capabilities()?.iter().any(|capability| capability == MARKUP_CAPABILITY);
        let rule = MatchRule::builder().msg_type(Type::Signal).interface(INTERFACE)?.path(PATH)?.build();
        let signals = MessageIterator::for_match_rule(rule, &connection, None)?;
        let shown = ShownIds::default();
        let (ids, pressed) = (shown.clone(), self.pressed.clone());
        thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(move || listen(signals, &ids, &pressed))
            .map_err(|error| zbus::Error::InputOutput(error.into()))?;
        info!(service = SERVICE, reads_markup, "Notification service connected");
        Ok(Session { connection, reads_markup, shown })
    }
}

fn send(session: &Session, notice: &Notice) -> zbus::Result<u32> {
    let body = if session.reads_markup { escape_markup(&notice.body) } else { notice.body.clone() };
    let actions = [DEFAULT_ACTION, notice.button, OPEN_ACTION, notice.button];
    let hints = HashMap::from([(DESKTOP_ENTRY_HINT, Value::from(DESKTOP_ENTRY))]);
    let id =
        NotificationsProxy::new(&session.connection)?.notify(APP_NAME, NEW_NOTICE, ICON, &notice.title, &body, &actions, hints, SYSTEM_DECIDES_HOW_LONG)?;
    lock(&session.shown).insert(id);
    Ok(id)
}

impl Notifier for DesktopNotifier {
    fn show(&self, notice: &Notice) -> AppResult<()> {
        let mut slot = lock(&self.session);
        let sent = match slot.take() {
            Some(session) => Ok(session),
            None => self.open(),
        }
        .and_then(|session| send(&session, notice).map(|id| (session, id)));
        // After a failure the next notice connects again.
        let (session, notice_id) =
            sent.map_err(|error| AppError::new(ErrorName::Internal).with_detail("the notification service didn't take it").with_source(error))?;
        *slot = Some(session);
        debug!(service = SERVICE, notice_id, "Notification handed to the desktop");
        Ok(())
    }
}

/// Until the connection closes. The service tells every program about every notice, so only our ids count.
fn listen(signals: MessageIterator, shown: &ShownIds, pressed: &NoticePressed) {
    let mut token = None;
    for message in signals {
        let message = match message {
            Ok(message) => message,
            Err(error) => {
                warn!(service = SERVICE, error = %error, "Notification signals ended");
                return;
            }
        };
        let header = message.header();
        match header.member().map(|member| member.as_str()) {
            Some(TOKEN_SIGNAL) => token = ours::<String>(&message, shown).map(|(id, token)| (id, ActivationToken(token))),
            Some(PRESSED_SIGNAL) => {
                let Some((id, _action)) = ours::<String>(&message, shown) else { continue };
                info!(service = SERVICE, notice_id = id, "Notification pressed");
                pressed(token.take().filter(|(for_id, _)| *for_id == id).map(|(_, token)| token));
            }
            Some(CLOSED_SIGNAL) => {
                if let Some((id, _reason)) = ours::<u32>(&message, shown) {
                    lock(shown).remove(&id);
                }
            }
            _ => {}
        }
    }
}

/// The id and the second value of a signal about one of our notices.
fn ours<T>(message: &Message, shown: &ShownIds) -> Option<(u32, T)>
where
    T: serde::de::DeserializeOwned + zbus::zvariant::Type,
{
    let (id, value) = message.body().deserialize::<(u32, T)>().ok()?;
    lock(shown).contains(&id).then_some((id, value))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
