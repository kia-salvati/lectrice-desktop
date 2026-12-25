//! D-Bus calls to the desktop's own services, which answer in milliseconds or, when one hangs, not at all. All of them run
//! on one thread and have a time limit, so a frozen desktop costs the app a feature, never its responsiveness.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use async_io::Timer;
use futures_lite::future;
use lectrice_domain::{AppError, AppResult, ErrorName};
use zbus::blocking::Connection;
use zbus::connection::Builder;

use crate::bounded_worker::BoundedWorker;

const THREAD_NAME: &str = "desktop-services";
/// For connecting, and for each call.
const STEP_TIMEOUT: Duration = Duration::from_secs(2);
/// For everything one request does. More than two steps that hang, so that the third service can still answer.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

pub struct DesktopBus {
    worker: BoundedWorker,
    addresses: Addresses,
}

/// Where the buses are; `None` as the environment says.
#[derive(Clone, Default)]
pub(super) struct Addresses {
    session: Option<String>,
    system: Option<String>,
}

impl Addresses {
    pub(super) fn session(&self) -> zbus::Result<Connection> {
        connect(self.session.as_deref().map_or_else(Builder::session, Builder::address)?)
    }

    pub(super) fn system(&self) -> zbus::Result<Connection> {
        connect(self.system.as_deref().map_or_else(Builder::system, Builder::address)?)
    }
}

fn connect(builder: Builder<'_>) -> zbus::Result<Connection> {
    let too_long = async {
        Timer::after(STEP_TIMEOUT).await;
        Err(zbus::Error::InputOutput(Arc::new(io::ErrorKind::TimedOut.into())))
    };
    zbus::block_on(future::or(builder.method_timeout(STEP_TIMEOUT).build(), too_long)).map(Connection::from)
}

impl DesktopBus {
    pub fn start() -> AppResult<Arc<Self>> {
        Self::at(Addresses::default())
    }

    fn at(addresses: Addresses) -> AppResult<Arc<Self>> {
        let worker = BoundedWorker::start(THREAD_NAME)
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot start the thread for desktop services").with_source(error))?;
        Ok(Arc::new(Self { worker, addresses }))
    }

    /// `failed` says in the log what didn't work.
    pub(super) fn request<T: Send + 'static>(&self, failed: &'static str, work: impl FnOnce(&Addresses) -> zbus::Result<T> + Send + 'static) -> AppResult<T> {
        let addresses = self.addresses.clone();
        match self.worker.call(REQUEST_TIMEOUT, move || work(&addresses)) {
            Some(answer) => answer.map_err(|error| AppError::new(ErrorName::Internal).with_detail(failed).with_source(error)),
            None => Err(AppError::new(ErrorName::Internal).with_detail(format!("{failed}: the desktop's services don't answer"))),
        }
    }

    /// Work that nobody waits for and that says itself how it went.
    pub(super) fn request_later(&self, work: impl FnOnce(&Addresses) + Send + 'static) {
        let addresses = self.addresses.clone();
        self.worker.post(move || work(&addresses));
    }

    /// Drops `held` on the thread, because letting go of it is a call, too. Nobody waits for that.
    pub(super) fn drop_later(&self, held: impl Send + 'static) {
        self.worker.post(move || drop(held));
    }
}

/// A bus of its own for a test, with services that behave as told.
#[cfg(test)]
pub(super) mod testing;
