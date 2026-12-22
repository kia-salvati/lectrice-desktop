//! Keeping the computer awake while it is plugged in, for an export ([`crate::export_watch`]) or for someone who listens
//! ([`ListeningWatch`]). Each reason has a hold of its own, so ending one never ends the other.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use lectrice_desktop_infra::platform::power::{AwakeReason, PowerSource, PowerState, SleepHold, SleepInhibitor};
use lectrice_domain::{AppError, AppResult, ErrorName};
use serde::Serialize;
use tracing::{info, warn};

const SERVICE: &str = "keep_awake";
const THREAD_NAME: &str = "listening-watch";
/// A pulled cable is seen within this time.
pub const POWER_CHECK: Duration = Duration::from_secs(10);

/// What the hold is doing for its reason, as the page gets it for exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AwakeStatus {
    /// The reason isn't there.
    #[default]
    NotNeeded,
    Awake,
    /// The reason is there, but the computer isn't plugged in.
    OnBattery,
    /// The reason is there, but the system can't be kept awake, or doesn't say whether it is plugged in.
    Unavailable,
}

/// The hold for one reason, there only while it is wanted and the computer is plugged in.
pub struct PoweredHold {
    reason: AwakeReason,
    sleep: Arc<dyn SleepInhibitor>,
    power: Arc<dyn PowerSource>,
    hold: Option<SleepHold>,
    status: AwakeStatus,
    told_no_hold: bool,
}

impl PoweredHold {
    pub fn new(reason: AwakeReason, sleep: Arc<dyn SleepInhibitor>, power: Arc<dyn PowerSource>) -> Self {
        Self { reason, sleep, power, hold: None, status: AwakeStatus::NotNeeded, told_no_hold: false }
    }

    /// Call it at every change, and every [`POWER_CHECK`] while wanted: nothing tells when the cable is pulled. Answers the
    /// new status when it changed.
    pub fn want(&mut self, wanted: bool) -> Option<AwakeStatus> {
        let power = wanted.then(|| self.power.state());
        let status = match power {
            None => AwakeStatus::NotNeeded,
            Some(power) if power.is_plugged_in() => self.take_hold(),
            Some(PowerState::Battery) => AwakeStatus::OnBattery,
            Some(_) => AwakeStatus::Unavailable,
        };
        if status != AwakeStatus::Awake {
            self.hold = None;
        }
        if status == std::mem::replace(&mut self.status, status) {
            return None;
        }
        info!(service = SERVICE, reason = ?self.reason, status = ?status, power = ?power, "Keeping the computer awake");
        Some(status)
    }

    /// Asked again at each look after a failure, but logged once.
    fn take_hold(&mut self) -> AwakeStatus {
        if self.hold.is_none() {
            match self.sleep.hold(self.reason) {
                Ok(hold) => self.hold = Some(hold),
                Err(error) if !self.told_no_hold => {
                    warn!(service = SERVICE, reason = ?self.reason, error = %error, "This system can't be kept awake; everything goes on without it");
                    self.told_no_hold = true;
                }
                Err(_) => {}
            }
        }
        if self.hold.is_some() { AwakeStatus::Awake } else { AwakeStatus::Unavailable }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ListeningTimes {
    /// A page that says nothing for this long is gone. It repeats "playing" every 20 s, and a slowed one every minute.
    pub silence: Duration,
    /// After "not playing", so that a short stop doesn't let go and hold again.
    pub linger: Duration,
    pub power_check: Duration,
}

impl Default for ListeningTimes {
    fn default() -> Self {
        Self { silence: Duration::from_secs(90), linger: Duration::from_secs(5), power_check: POWER_CHECK }
    }
}

/// Holds while the page says that a book is playing. The page's word only counts for a while, so the hold also ends when
/// the page's process dies or hangs.
pub struct ListeningWatch {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

struct Shared {
    times: ListeningTimes,
    state: Mutex<Listening>,
    changed: Condvar,
}

#[derive(Default)]
struct Listening {
    until: Option<Instant>,
    dirty: bool,
    stopped: bool,
}

impl ListeningWatch {
    pub fn start(hold: PoweredHold, times: ListeningTimes) -> AppResult<Arc<Self>> {
        let shared = Arc::new(Shared { times, state: Mutex::default(), changed: Condvar::new() });
        let watched = shared.clone();
        let thread = thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(move || watched.run(hold))
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot start the listening watch thread").with_source(error))?;
        Ok(Arc::new(Self { shared, thread: Mutex::new(Some(thread)) }))
    }

    /// What the page says at each change, and again and again while a book plays. `stay_awake`: the person's setting.
    pub fn report(&self, playing: bool, stay_awake: bool) {
        let now = Instant::now();
        self.shared.change(|state| {
            state.until = match (stay_awake, playing) {
                (false, _) => None,
                (true, true) => Some(now + self.shared.times.silence),
                (true, false) => state.until.map(|until| until.min(now + self.shared.times.linger)),
            }
        });
    }

    /// The page starts anew: what the old one said is over.
    pub fn page_started(&self) {
        self.shared.change(|state| state.until = None);
    }

    /// Before quitting. Waits for the thread to end.
    pub fn stop(&self) {
        self.shared.change(|state| state.stopped = true);
        let thread = lock(&self.thread).take();
        if thread.is_some_and(|thread| thread.join().is_err()) {
            warn!(service = SERVICE, "The listening watch had stopped with a panic");
        }
    }
}

impl Shared {
    fn change(&self, change: impl FnOnce(&mut Listening)) {
        let mut state = lock(&self.state);
        change(&mut state);
        state.dirty = true;
        self.changed.notify_all();
    }

    fn run(&self, mut hold: PoweredHold) {
        let mut state = lock(&self.state);
        while !state.stopped {
            let left = state.until.and_then(|until| until.checked_duration_since(Instant::now())).filter(|left| !left.is_zero());
            state.dirty = false;
            // Asking the desktop can take a moment; the page mustn't wait for it.
            drop(state);
            hold.want(left.is_some());
            state = lock(&self.state);
            let quiet = |state: &mut Listening| !state.dirty;
            state = match left {
                Some(left) => self.changed.wait_timeout_while(state, left.min(self.times.power_check), quiet).unwrap_or_else(PoisonError::into_inner).0,
                None => self.changed.wait_while(state, quiet).unwrap_or_else(PoisonError::into_inner),
            };
        }
        hold.want(false);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
