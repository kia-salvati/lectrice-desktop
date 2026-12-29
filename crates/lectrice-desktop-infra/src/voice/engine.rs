//! [`IsolatedSpeechEngine`]: a speech engine whose work is done by the voice program. A program that breaks or hangs is started
//! again and gets the same sentence once more, so whoever listens hears at most a wait.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use lectrice_desktop_voice::protocol::{Answer, Failed, FailureReason, Load, MAX_CLIP_SAMPLES, MAX_TEXT_BYTES, MessageKind, Order, Ready, Speak, Task};
use lectrice_domain::{AppError, AppResult, Audio, Cancellation, ErrorName, SpeechEngine, SpeechRequest, Voice};
use lectrice_link::limits::{CHARS_PER_SECOND_BOUND, MIN_CLIP_BOUND_SECONDS, spoken_length};
use tracing::{info, warn};

use super::VoiceTrouble;
use super::deaths::Deaths;
use super::launcher::VoiceLauncher;
use super::process::{NoAnswer, NotStarted, RunningVoice};
use crate::fs_util::elapsed_ms;

const SERVICE: &str = "voice_program";
const LOAD_TRIES: u32 = 2;
const SENTENCE_TRIES: u32 = 2;

/// What the engine says about itself. The program must agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceFacts {
    pub engine_id: String,
    pub revision: String,
    pub sample_rate: u32,
    pub voices: Vec<Voice>,
}

#[derive(Debug, Clone, Copy)]
pub struct VoiceLimits {
    pub load: Duration,
    /// A sentence may take this long, and `per_char` more for each of its characters.
    pub sentence: Duration,
    pub per_char: Duration,
    /// So long a program that broke is held against it.
    pub deaths_within: Duration,
}

impl Default for VoiceLimits {
    fn default() -> Self {
        Self {
            load: Duration::from_secs(60),
            sentence: Duration::from_secs(20),
            per_char: Duration::from_millis(500),
            deaths_within: Duration::from_secs(10 * 60),
        }
    }
}

pub struct VoiceDeps {
    pub launcher: Arc<dyn VoiceLauncher>,
    pub load: Load,
    pub facts: VoiceFacts,
    /// Whether there is enough free memory for the voice. Asked before each load but the first, which its caller has checked.
    pub has_room: Box<dyn Fn() -> bool + Send + Sync>,
    /// There is no voice any more, and no new try until an engine is loaded anew. Told once, on the thread that speaks.
    pub on_lost: Box<dyn Fn(VoiceTrouble) + Send + Sync>,
    /// Cancelled when the app quits: the program is ended at once, wherever it is.
    pub quit: Cancellation,
    pub limits: VoiceLimits,
}

pub struct IsolatedSpeechEngine {
    deps: VoiceDeps,
    state: Mutex<State>,
}

struct State {
    voice: Option<RunningVoice>,
    deaths: Deaths,
    lost: Option<VoiceTrouble>,
    next_number: u32,
}

/// Why a sentence has no sound.
enum Refusal {
    /// The program works and can't speak this one.
    Answered(FailureReason),
    /// It broke the program each time; the next ones may work.
    LeftOut,
    JustLost(VoiceTrouble),
    LostBefore(VoiceTrouble),
    Quit,
}

enum NotLoaded {
    Trouble(VoiceTrouble),
    Quit,
}

impl IsolatedSpeechEngine {
    /// Starts the program and waits until it has loaded the voice.
    pub fn load(deps: VoiceDeps) -> Result<Self, VoiceTrouble> {
        let voice = load_voice(&deps, true).map_err(|not_loaded| match not_loaded {
            NotLoaded::Trouble(trouble) => trouble,
            NotLoaded::Quit => VoiceTrouble::Unknown,
        })?;
        let state = State { voice: Some(voice), deaths: Deaths::new(deps.limits.deaths_within), lost: None, next_number: 0 };
        Ok(Self { deps, state: Mutex::new(state) })
    }

    fn speak(&self, state: &mut State, SpeechRequest { text, voice_id }: SpeechRequest) -> Result<Vec<f32>, Refusal> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(Refusal::Answered(FailureReason::NoSound));
        }
        let number = state.next_number;
        state.next_number = number.wrapping_add(1);
        let limits = &self.deps.limits;
        let limit = limits.sentence + limits.per_char * u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
        let max_samples = max_clip_samples(&text, self.deps.facts.sample_rate);
        let speak = Speak { number, voice: voice_id.to_string(), text };
        for _ in 0..SENTENCE_TRIES {
            let voice = self.running(state)?;
            let why = match voice.ask(Order::Speak(speak.clone()), MessageKind::Clip, max_samples, limit) {
                Ok(Answer::Clip(clip)) if clip.number == number => {
                    state.deaths.worked();
                    return Ok(clip.samples);
                }
                Ok(Answer::Failed(Failed { task: Task::Sentence(answered), reason })) if answered == number => {
                    state.deaths.worked();
                    return Err(Refusal::Answered(reason));
                }
                Ok(_) => NoAnswer::Nonsense,
                Err(NoAnswer::Quit) => {
                    state.voice = None;
                    return Err(Refusal::Quit);
                }
                Err(why) => why,
            };
            self.broke(state, Some(number), &why)?;
        }
        state.deaths.leave_out(number);
        Err(Refusal::LeftOut)
    }

    /// The program, started again when it isn't there any more.
    fn running<'state>(&self, state: &'state mut State) -> Result<&'state RunningVoice, Refusal> {
        if let Some(trouble) = state.lost {
            return Err(Refusal::LostBefore(trouble));
        }
        if state.voice.as_ref().is_some_and(RunningVoice::has_ended) {
            self.broke(state, None, &NoAnswer::Gone)?;
        }
        let voice = match state.voice.take() {
            Some(voice) => voice,
            None => match load_voice(&self.deps, false) {
                Ok(voice) => voice,
                Err(NotLoaded::Quit) => return Err(Refusal::Quit),
                Err(NotLoaded::Trouble(trouble)) => return Err(lose(state, trouble)),
            },
        };
        Ok(state.voice.insert(voice))
    }

    /// Ends the program, which is useless now. An error when it broke once too often.
    fn broke(&self, state: &mut State, sentence: Option<u32>, why: &NoAnswer) -> Result<(), Refusal> {
        let exit = state.voice.take().map(|voice| voice.end(why)).unwrap_or_default();
        warn!(service = SERVICE, engine_id = %self.deps.facts.engine_id, sentence, why = %why, exit = exit.text, "The voice program broke");
        if !state.deaths.count(Instant::now(), sentence) {
            return Ok(());
        }
        Err(lose(state, if exit.is_killed || !(self.deps.has_room)() { VoiceTrouble::Memory } else { VoiceTrouble::Unknown }))
    }
}

fn lose(state: &mut State, trouble: VoiceTrouble) -> Refusal {
    state.lost = Some(trouble);
    Refusal::JustLost(trouble)
}

/// Twice, unless the app quits. `has_room`: the caller has just looked whether there is enough memory.
fn load_voice(deps: &VoiceDeps, has_room: bool) -> Result<RunningVoice, NotLoaded> {
    let mut last = VoiceTrouble::Unknown;
    for attempt in 1..=LOAD_TRIES {
        // The wait for the program would end at once, but the program would be started all the same.
        if deps.quit.is_cancelled() {
            return Err(NotLoaded::Quit);
        }
        let is_checked = has_room && attempt == 1;
        if !is_checked && !(deps.has_room)() {
            warn!(service = SERVICE, engine_id = %deps.facts.engine_id, attempt, "Not enough memory for the voice program");
            last = VoiceTrouble::Memory;
            continue;
        }
        let started = Instant::now();
        match try_to_load(deps) {
            Ok(voice) => {
                info!(service = SERVICE, engine_id = %deps.facts.engine_id, attempt, load_ms = elapsed_ms(started), "Voice program ready");
                return Ok(voice);
            }
            Err(LoadFailure::Quit) => return Err(NotLoaded::Quit),
            Err(LoadFailure::Trouble(trouble, detail)) => {
                warn!(service = SERVICE, engine_id = %deps.facts.engine_id, attempt, trouble = ?trouble, detail, "The voice program didn't load");
                last = trouble;
            }
        }
    }
    Err(NotLoaded::Trouble(last))
}

enum LoadFailure {
    Trouble(VoiceTrouble, String),
    Quit,
}

fn try_to_load(deps: &VoiceDeps) -> Result<RunningVoice, LoadFailure> {
    let voice = RunningVoice::start(deps.launcher.clone(), deps.limits.load, deps.quit.clone()).map_err(|not_started| match not_started {
        NotStarted::Quit => LoadFailure::Quit,
        NotStarted::Problem(problem) => LoadFailure::Trouble(problem.trouble, problem.detail),
    })?;
    match voice.ask(Order::Load(deps.load.clone()), MessageKind::Ready, 0, deps.limits.load) {
        Ok(Answer::Ready(ready)) if is_expected(&ready, deps) => Ok(voice),
        Ok(Answer::Failed(Failed { task: Task::Load, .. })) => Err(LoadFailure::Trouble(VoiceTrouble::VoiceFiles, "a file is missing or unfit".into())),
        Ok(answer) => Err(LoadFailure::Trouble(VoiceTrouble::Program, format!("not the voice that was asked for: {answer:?}"))),
        Err(NoAnswer::Quit) => Err(LoadFailure::Quit),
        Err(why) => {
            let exit = voice.end(&why);
            let trouble = match why {
                _ if exit.is_killed || !(deps.has_room)() => VoiceTrouble::Memory,
                NoAnswer::OutOfTime => VoiceTrouble::Unknown,
                _ => VoiceTrouble::VoiceFiles,
            };
            Err(LoadFailure::Trouble(trouble, format!("{why} ({})", exit.text)))
        }
    }
}

fn is_expected(ready: &Ready, deps: &VoiceDeps) -> bool {
    let Ready { sample_rate, voices, device, device_name: _ } = ready;
    *sample_rate == deps.facts.sample_rate && *device == deps.load.device && usize::try_from(*voices).ok() == Some(deps.facts.voices.len())
}

/// The longest clip that is believed for a text, by the rule for phones. Longer sentences than theirs are read here, so this has a
/// ceiling of its own.
fn max_clip_samples(text: &str, sample_rate: u32) -> usize {
    let seconds = (spoken_length(text) / CHARS_PER_SECOND_BOUND as usize).max(MIN_CLIP_BOUND_SECONDS as usize);
    seconds.saturating_mul(sample_rate as usize).min(MAX_CLIP_SAMPLES)
}

impl SpeechEngine for IsolatedSpeechEngine {
    fn id(&self) -> &str {
        &self.deps.facts.engine_id
    }

    fn voices(&self) -> Vec<Voice> {
        self.deps.facts.voices.clone()
    }

    fn sample_rate(&self) -> u32 {
        self.deps.facts.sample_rate
    }

    fn synthesize(&self, request: SpeechRequest) -> AppResult<Audio> {
        let spoken = self.speak(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner), request);
        spoken.map(|samples| Audio { samples, sample_rate: self.sample_rate() }).map_err(|refusal| {
            let (name, detail) = match refusal {
                Refusal::Answered(FailureReason::UnknownVoice) => (ErrorName::VoiceUnknown, "the voice program doesn't have it".into()),
                Refusal::Answered(_) => (ErrorName::SpeechSynthesisFailed, "the voice program made no sound of it".into()),
                Refusal::LeftOut => (ErrorName::SpeechSynthesisFailed, "it broke the voice program each time".into()),
                Refusal::JustLost(trouble) => {
                    (self.deps.on_lost)(trouble);
                    (ErrorName::SpeechEngineUnavailable, format!("the voice is lost: {trouble:?}"))
                }
                Refusal::LostBefore(trouble) => (ErrorName::SpeechEngineUnavailable, format!("the voice was lost: {trouble:?}")),
                Refusal::Quit => (ErrorName::SpeechEngineUnavailable, "the app quits".into()),
            };
            AppError::new(name).with_detail(detail)
        })
    }

    fn revision(&self) -> &str {
        &self.deps.facts.revision
    }

    /// A voice that is being used counts as loaded.
    fn is_loaded(&self) -> bool {
        self.state.try_lock().map_or(true, |state| state.voice.is_some())
    }
}

#[cfg(test)]
mod tests;
