//! The app ends without telling the page. While a note is being written there, the window asks the page first: it saves what is typed, or
//! says that it couldn't and the window should stay.

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// One small write. A page that doesn't answer must not keep the window open.
pub const ANSWER_LIMIT: Duration = Duration::from_secs(2);

#[derive(Default)]
struct State {
    is_note_open: bool,
    asker: Option<Sender<bool>>,
}

#[derive(Default)]
pub struct WindowClose(Mutex<State>);

impl WindowClose {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn note_open(&self, is_open: bool) {
        self.state().is_note_open = is_open;
    }

    /// A new page has no note open.
    pub fn page_started(&self) {
        self.note_open(false);
    }

    pub fn answer(&self, may_close: bool) {
        if let Some(asker) = self.state().asker.take() {
            // Too late when nobody waits any more.
            let _ = asker.send(may_close);
        }
    }

    /// Whether the window may close. `ask` tells the page of the question. Waits for the answer, so never on the main thread.
    /// Asked again meanwhile, the question before is given up: the later one decides.
    pub fn may_close(&self, ask: impl FnOnce(), limit: Duration) -> bool {
        let answer = {
            let mut state = self.state();
            if !state.is_note_open {
                return true;
            }
            let (asker, answer) = channel();
            state.asker = Some(asker);
            answer
        };
        ask();
        match answer.recv_timeout(limit) {
            Ok(may_close) => may_close,
            Err(RecvTimeoutError::Timeout) => true,
            Err(RecvTimeoutError::Disconnected) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    const SOON: Duration = Duration::from_millis(50);

    #[test]
    fn without_an_open_note_the_page_is_not_asked() {
        let close = WindowClose::default();
        assert!(close.may_close(|| panic!("asked"), SOON));
        close.note_open(true);
        close.page_started();
        assert!(close.may_close(|| panic!("asked"), SOON));
    }

    #[test]
    fn the_page_decides_and_a_silent_one_lets_the_window_close() {
        let close = WindowClose::default();
        close.note_open(true);
        assert!(close.may_close(|| close.answer(true), ANSWER_LIMIT));
        assert!(!close.may_close(|| close.answer(false), ANSWER_LIMIT));
        assert!(close.may_close(|| {}, SOON));
        close.answer(false);
    }

    #[test]
    fn of_two_questions_the_later_one_decides() {
        let close = Arc::new(WindowClose::default());
        close.note_open(true);
        let (asked, is_asked) = channel();
        let first = std::thread::spawn({
            let close = close.clone();
            move || close.may_close(|| asked.send(()).unwrap(), ANSWER_LIMIT)
        });
        is_asked.recv().unwrap();
        assert!(close.may_close(|| close.answer(true), ANSWER_LIMIT));
        assert!(!first.join().unwrap());
    }
}
