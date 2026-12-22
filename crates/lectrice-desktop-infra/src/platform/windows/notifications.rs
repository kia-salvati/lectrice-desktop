//! Windows: toast notifications. Windows knows the app by the id the installer puts on its shortcuts, so a program that
//! was never installed shows none.

use std::sync::{Mutex, PoisonError};

use lectrice_domain::{AppError, AppResult, ErrorName};
use tracing::{debug, info, warn};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastFailedEventArgs, ToastNotification, ToastNotificationManager};
use windows::core::{HSTRING, IInspectable, Result as WindowsResult};

use crate::platform::notice::{Notice, NoticePressed, Notifier, escape_markup};

const SERVICE: &str = "notifications";

pub struct ToastNotifier {
    app_id: HSTRING,
    pressed: NoticePressed,
    /// A toast that is let go no longer tells about its press.
    shown: Mutex<Vec<ToastNotification>>,
}

impl ToastNotifier {
    /// `app_id`: the identifier in `tauri.conf.json`.
    pub fn new(app_id: &str, pressed: NoticePressed) -> Self {
        Self { app_id: app_id.into(), pressed, shown: Mutex::default() }
    }

    fn toast(&self, notice: &Notice) -> WindowsResult<ToastNotification> {
        let xml = XmlDocument::new()?;
        xml.LoadXml(&toast_xml(notice).into())?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        let pressed = self.pressed.clone();
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
            info!(service = SERVICE, "Notification pressed");
            pressed(None);
            Ok(())
        }))?;
        toast.Failed(&TypedEventHandler::<ToastNotification, ToastFailedEventArgs>::new(|_, failure| {
            let code = failure.as_ref().and_then(|failure| failure.ErrorCode().ok());
            warn!(service = SERVICE, code = ?code, "Windows didn't show the notification");
            Ok(())
        }))?;
        Ok(toast)
    }
}

impl Notifier for ToastNotifier {
    fn show(&self, notice: &Notice) -> AppResult<()> {
        let shown = self.toast(notice).and_then(|toast| {
            ToastNotificationManager::CreateToastNotifierWithId(&self.app_id)?.Show(&toast)?;
            Ok(toast)
        });
        let toast = shown.map_err(|error| AppError::new(ErrorName::Internal).with_detail("Windows didn't take the notification").with_source(error))?;
        self.shown.lock().unwrap_or_else(PoisonError::into_inner).push(toast);
        debug!(service = SERVICE, "Notification handed to Windows");
        Ok(())
    }
}

fn toast_xml(notice: &Notice) -> String {
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><actions><action content="{}" arguments="open"/></actions></toast>"#,
        escape_markup(&notice.title),
        escape_markup(&notice.body),
        escape_markup(notice.button)
    )
}
