//! One running program and the thread it belongs to. That thread starts it, writes to it and reads from it, all of which can take
//! for ever; whoever asks waits on a channel, with a limit, and ends the program when the limit is over.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use lectrice_desktop_voice::protocol::{Answer, MessageError, MessageKind, Order, read_answer, write_order};
use lectrice_domain::Cancellation;

use super::VoiceTrouble;
use super::launcher::{StartProblem, VoiceControl, VoiceLauncher, VoicePipes};

const THREAD_NAME: &str = "voice-program";
/// How soon a wait notices that the app quits.
const QUIT_POLL: Duration = Duration::from_millis(50);
/// For the exit code of a program that has closed its pipes by itself.
const EXIT_GRACE: Duration = Duration::from_millis(500);

pub struct RunningVoice {
    questions: Sender<Question>,
    answers: Receiver<Result<Answer, MessageError>>,
    control: Arc<dyn VoiceControl>,
    quit: Cancellation,
}

struct Question {
    order: Order,
    answer: MessageKind,
    max_samples: usize,
}

/// Why there is no use in the program any more.
#[derive(Debug)]
pub enum NoAnswer {
    /// It ended, or its message can't be read.
    Broken(MessageError),
    /// It answered something else than it was asked.
    Nonsense,
    /// It had ended before it was asked.
    Gone,
    OutOfTime,
    Quit,
}

impl fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Broken(error) => error.fmt(f),
            Self::Nonsense => f.write_str("an answer to something else"),
            Self::Gone => f.write_str("it had ended before"),
            Self::OutOfTime => f.write_str("no answer in time"),
            Self::Quit => f.write_str("the app quits"),
        }
    }
}

#[derive(Debug)]
pub enum NotStarted {
    Problem(StartProblem),
    Quit,
}

impl RunningVoice {
    /// The started program, which hasn't loaded anything yet.
    pub fn start(launcher: Arc<dyn VoiceLauncher>, limit: Duration, quit: Cancellation) -> Result<Self, NotStarted> {
        let (questions, asked) = mpsc::channel();
        let (answered, answers) = mpsc::channel();
        let (started, start) = mpsc::channel();
        let life = move || {
            let VoicePipes { mut to_voice, mut from_voice, control } = match launcher.start() {
                Ok(pipes) => pipes,
                Err(problem) => {
                    let _ = started.send(Err(problem));
                    return;
                }
            };
            // When nobody waits for it any more, the control is dropped here, and the program ends with it.
            if started.send(Ok(control)).is_err() {
                return;
            }
            for Question { order, answer, max_samples } in asked {
                let answer = write_order(&mut to_voice, &order).and_then(|()| read_answer(&mut from_voice, answer, max_samples));
                if answered.send(answer).is_err() {
                    return;
                }
            }
        };
        let program = |detail: String| NotStarted::Problem(StartProblem { trouble: VoiceTrouble::Program, detail });
        thread::Builder::new().name(THREAD_NAME.into()).spawn(life).map_err(|error| program(format!("no thread for the program: {error}")))?;
        match wait(&start, limit, &quit) {
            Ok(Ok(control)) => Ok(Self { questions, answers, control, quit }),
            Ok(Err(problem)) => Err(NotStarted::Problem(problem)),
            Err(NoWait::Quit) => Err(NotStarted::Quit),
            Err(NoWait::OutOfTime | NoWait::Gone) => Err(program("the system didn't start the program".into())),
        }
    }

    /// Sends `order` and waits for its answer, a message of the kind `answer` or a failure.
    pub fn ask(&self, order: Order, answer: MessageKind, max_samples: usize, limit: Duration) -> Result<Answer, NoAnswer> {
        // A thread that is gone is noticed by its missing answer.
        let _ = self.questions.send(Question { order, answer, max_samples });
        match wait(&self.answers, limit, &self.quit) {
            Ok(answer) => answer.map_err(NoAnswer::Broken),
            Err(NoWait::Gone) => Err(NoAnswer::Broken(MessageError::Closed)),
            Err(NoWait::OutOfTime) => Err(NoAnswer::OutOfTime),
            Err(NoWait::Quit) => Err(NoAnswer::Quit),
        }
    }

    pub fn has_ended(&self) -> bool {
        self.control.has_ended()
    }

    /// Ends it and says how it ended, for the log.
    pub fn end(self, why: &NoAnswer) -> String {
        self.control.end(if matches!(why, NoAnswer::Broken(_)) { EXIT_GRACE } else { Duration::ZERO })
    }
}

impl Drop for RunningVoice {
    /// Once this has returned, its memory is free.
    fn drop(&mut self) {
        self.control.end(Duration::ZERO);
    }
}

enum NoWait {
    OutOfTime,
    Quit,
    Gone,
}

fn wait<T>(from: &Receiver<T>, limit: Duration, quit: &Cancellation) -> Result<T, NoWait> {
    let deadline = Instant::now() + limit;
    loop {
        if quit.is_cancelled() {
            return Err(NoWait::Quit);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match from.recv_timeout(left.min(QUIT_POLL)) {
            Ok(value) => return Ok(value),
            Err(RecvTimeoutError::Disconnected) => return Err(NoWait::Gone),
            Err(RecvTimeoutError::Timeout) if left.is_zero() => return Err(NoWait::OutOfTime),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
