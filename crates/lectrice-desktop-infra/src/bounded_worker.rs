//! One thread for calls into other programs that may hang: the caller waits for a limited time, and however many calls hang,
//! it stays one thread.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

type Job = Box<dyn FnOnce() + Send>;

pub struct BoundedWorker {
    jobs: Sender<Job>,
    /// Calls nobody waits for any more that aren't finished yet.
    given_up: Arc<AtomicUsize>,
}

enum Slot<T> {
    Waiting,
    Answered(T),
    GivenUp,
}

struct Call<T> {
    slot: Mutex<Slot<T>>,
    answered: Condvar,
}

impl BoundedWorker {
    pub fn start(name: &str) -> io::Result<Self> {
        let (jobs, waiting) = mpsc::channel::<Job>();
        thread::Builder::new().name(name.into()).spawn(move || waiting.into_iter().for_each(|job| job()))?;
        Ok(Self { jobs, given_up: Arc::default() })
    }

    /// What `work` answers, or `None` when that takes longer than `limit`. While an earlier call hangs, `None` comes at once.
    /// An answer that comes too late is dropped on the worker's thread.
    pub fn call<T: Send + 'static>(&self, limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        if self.given_up.load(Ordering::SeqCst) > 0 {
            return None;
        }
        let call = Arc::new(Call { slot: Mutex::new(Slot::Waiting), answered: Condvar::new() });
        let (on_worker, given_up) = (call.clone(), self.given_up.clone());
        let job = move || {
            if !matches!(*lock(&on_worker.slot), Slot::GivenUp) {
                let answer = work();
                let mut slot = lock(&on_worker.slot);
                if matches!(*slot, Slot::Waiting) {
                    *slot = Slot::Answered(answer);
                    on_worker.answered.notify_all();
                    return;
                }
            }
            given_up.fetch_sub(1, Ordering::SeqCst);
        };
        self.jobs.send(Box::new(job)).ok()?;
        let waiting = |slot: &mut Slot<T>| matches!(slot, Slot::Waiting);
        let mut slot = call.answered.wait_timeout_while(lock(&call.slot), limit, waiting).unwrap_or_else(PoisonError::into_inner).0;
        match std::mem::replace(&mut *slot, Slot::GivenUp) {
            Slot::Answered(answer) => Some(answer),
            _ => {
                self.given_up.fetch_add(1, Ordering::SeqCst);
                None
            }
        }
    }

    /// Does it when its turn comes; nobody waits for it.
    pub fn post(&self, work: impl FnOnce() + Send + 'static) {
        // Without the thread it is done here: the box runs nothing, but what it holds is dropped.
        let _ = self.jobs.send(Box::new(work));
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    use super::*;

    const LONG: Duration = Duration::from_secs(20);
    const SHORT: Duration = Duration::from_millis(50);

    /// A call that hangs until the sender is dropped.
    fn hang(worker: &BoundedWorker) -> Sender<()> {
        let (release, released): (Sender<()>, Receiver<()>) = channel();
        assert_eq!(worker.call(SHORT, move || released.recv().is_ok()), None);
        release
    }

    #[test]
    fn answers_come_back_in_order() {
        let worker = BoundedWorker::start("test").unwrap();

        assert_eq!([1, 2, 3].map(|number| worker.call(LONG, move || number * 2)), [Some(2), Some(4), Some(6)]);
    }

    #[test]
    fn while_a_call_hangs_the_next_ones_are_refused_at_once_and_never_run() {
        let worker = BoundedWorker::start("test").unwrap();
        let release = hang(&worker);
        let started = Instant::now();

        for _ in 0..100 {
            assert_eq!(worker.call(LONG, || panic!("must not run")), None);
        }

        assert!(started.elapsed() < LONG / 2);
        drop(release);
        let end = Instant::now() + LONG;
        while worker.call(LONG, || ()).is_none() {
            assert!(Instant::now() < end, "works again once the call came back");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_late_answer_is_dropped_on_the_workers_thread() {
        struct Tells(Sender<Option<String>>);
        impl Drop for Tells {
            fn drop(&mut self) {
                let _ = self.0.send(thread::current().name().map(str::to_string));
            }
        }
        let worker = BoundedWorker::start("test-worker").unwrap();
        let (dropped, seen) = channel();
        let (release, released) = channel::<()>();

        let answer = worker.call(SHORT, move || {
            let _ = released.recv();
            Tells(dropped)
        });
        assert!(answer.is_none());
        drop(release);

        assert_eq!(seen.recv_timeout(LONG).unwrap().as_deref(), Some("test-worker"));
    }

    #[test]
    fn posted_work_waits_for_its_turn_and_holds_nobody_up() {
        let worker = BoundedWorker::start("test").unwrap();
        let release = hang(&worker);
        let (done, seen) = channel();

        worker.post(move || done.send(()).unwrap());

        assert!(seen.recv_timeout(SHORT).is_err());
        drop(release);
        seen.recv_timeout(LONG).unwrap();
    }
}
