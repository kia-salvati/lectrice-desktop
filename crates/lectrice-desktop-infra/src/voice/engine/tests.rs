//! The program is a thread here that breaks as it is told; the same over real processes is in `lectrice-desktop-voice/tests`.

use std::collections::VecDeque;
use std::io::{PipeReader, PipeWriter, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use lectrice_desktop_voice::protocol::{Clip, Device, MessageError, ModelFile, read_load, read_speak, write_answer};
use lectrice_domain::{VoiceGender, VoiceId, VoiceLanguage};

use super::*;
use crate::voice::launcher::{Ending, StartProblem, VoiceControl, VoicePipes};

const SAMPLE_RATE: u32 = 24_000;
const VOICE: &str = "af_heart";
const TEXT: &str = "A paper boat.";
const LIMITS: VoiceLimits =
    VoiceLimits { load: Duration::from_secs(5), sentence: Duration::from_millis(300), per_char: Duration::ZERO, deaths_within: Duration::from_secs(600) };

enum Act {
    Answer(Answer),
    /// Written as they are; then the program ends.
    Bytes(Vec<u8>),
    End,
    KilledOutside,
    Hang,
}

type OnLoad = fn() -> Act;
type OnSpeak = fn(&Speak) -> Act;

/// How one start of the program behaves. The starts after the last one that is told work.
#[derive(Clone, Copy)]
struct Life {
    on_load: OnLoad,
    on_speak: OnSpeak,
}

const WORKS: Life = Life { on_load: ready, on_speak: clip };

fn ready() -> Act {
    Act::Answer(Answer::Ready(Ready { sample_rate: SAMPLE_RATE, voices: 1, device: Device::Cpu, device_name: String::new() }))
}

/// One sample per byte.
fn clip(speak: &Speak) -> Act {
    Act::Answer(Answer::Clip(Clip { number: speak.number, samples: vec![0.5; speak.text.len()] }))
}

#[derive(Default)]
struct FakeLauncher {
    lives: Mutex<VecDeque<Result<Life, StartProblem>>>,
    starts: AtomicUsize,
    running: Arc<AtomicUsize>,
    last: Mutex<Option<Arc<FakeControl>>>,
}

struct FakeControl {
    /// By somebody else than the app.
    is_killed_outside: AtomicBool,
    is_killed: AtomicBool,
    has_ended: AtomicBool,
    running: Arc<AtomicUsize>,
}

impl FakeControl {
    fn finish(&self) {
        if !self.has_ended.swap(true, Ordering::SeqCst) {
            self.running.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl VoiceControl for FakeControl {
    fn has_ended(&self) -> bool {
        self.has_ended.load(Ordering::SeqCst)
    }

    fn end(&self, _grace: Duration) -> Ending {
        self.is_killed.store(true, Ordering::SeqCst);
        self.finish();
        Ending { text: "fake".into(), is_killed: self.is_killed_outside.load(Ordering::SeqCst) }
    }
}

impl VoiceLauncher for FakeLauncher {
    fn start(&self) -> Result<VoicePipes, StartProblem> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        let life = self.lives.lock().unwrap().pop_front().unwrap_or(Ok(WORKS))?;
        let before = self.running.fetch_add(1, Ordering::SeqCst);
        assert_eq!(before, 0, "never two programs at once");
        let control = Arc::new(FakeControl {
            is_killed_outside: AtomicBool::new(false),
            is_killed: AtomicBool::new(false),
            has_ended: AtomicBool::new(false),
            running: self.running.clone(),
        });
        *self.last.lock().unwrap() = Some(control.clone());
        let (orders, to_voice) = std::io::pipe().unwrap();
        let (from_voice, answers) = std::io::pipe().unwrap();
        std::thread::spawn({
            let control = control.clone();
            move || {
                live(life, orders, answers, &control);
                control.finish();
            }
        });
        Ok(VoicePipes { to_voice: Box::new(to_voice), from_voice: Box::new(from_voice), control })
    }
}

fn live(life: Life, mut orders: PipeReader, mut answers: PipeWriter, control: &FakeControl) {
    if read_load(&mut orders).is_err() || !perform((life.on_load)(), &mut answers, control) {
        return;
    }
    while let Ok(speak) = read_speak(&mut orders) {
        if !perform((life.on_speak)(&speak), &mut answers, control) {
            return;
        }
    }
}

/// Whether the program goes on.
fn perform(act: Act, answers: &mut PipeWriter, control: &FakeControl) -> bool {
    match act {
        Act::Answer(answer) => write_answer(answers, &answer).is_ok(),
        Act::Bytes(bytes) => {
            let _ = answers.write_all(&bytes);
            false
        }
        Act::End => false,
        Act::KilledOutside => {
            control.is_killed_outside.store(true, Ordering::SeqCst);
            false
        }
        Act::Hang => {
            while !control.is_killed.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            false
        }
    }
}

struct Setup {
    launcher: Arc<FakeLauncher>,
    has_room: Arc<AtomicBool>,
    lost: Arc<Mutex<Vec<VoiceTrouble>>>,
    quit: Cancellation,
    limits: VoiceLimits,
}

impl Setup {
    fn new(lives: &[Life]) -> Self {
        let launcher = FakeLauncher { lives: Mutex::new(lives.iter().copied().map(Ok).collect()), ..FakeLauncher::default() };
        Self { launcher: Arc::new(launcher), has_room: Arc::new(AtomicBool::new(true)), lost: Arc::default(), quit: Cancellation::default(), limits: LIMITS }
    }

    fn load(&self) -> Result<IsolatedSpeechEngine, VoiceTrouble> {
        let (has_room, lost) = (self.has_room.clone(), self.lost.clone());
        let voice = Voice { id: VoiceId::new(VOICE), name: "Heart".into(), language: VoiceLanguage::EnUs, gender: VoiceGender::Female };
        IsolatedSpeechEngine::load(VoiceDeps {
            launcher: self.launcher.clone(),
            load: Load { model_dir: "/voice".into(), model_file: ModelFile::Int8, device: Device::Cpu, threads: 2 },
            facts: VoiceFacts { engine_id: "bundle".into(), revision: "rev-1".into(), sample_rate: SAMPLE_RATE, voices: vec![voice] },
            has_room: Box::new(move || has_room.load(Ordering::SeqCst)),
            on_lost: Box::new(move |trouble| lost.lock().unwrap().push(trouble)),
            quit: self.quit.clone(),
            limits: self.limits,
        })
    }

    fn starts(&self) -> usize {
        self.launcher.starts.load(Ordering::SeqCst)
    }

    fn running(&self) -> usize {
        self.launcher.running.load(Ordering::SeqCst)
    }

    fn lost(&self) -> Vec<VoiceTrouble> {
        self.lost.lock().unwrap().clone()
    }
}

fn speak(engine: &IsolatedSpeechEngine, text: &str) -> Result<usize, ErrorName> {
    engine.synthesize(SpeechRequest { text: text.into(), voice_id: VoiceId::new(VOICE) }).map(|audio| audio.samples.len()).map_err(|error| error.primary())
}

const SPOKEN: Result<usize, ErrorName> = Ok(TEXT.len());
const LEFT_OUT: Result<usize, ErrorName> = Err(ErrorName::SpeechSynthesisFailed);
const NO_VOICE: Result<usize, ErrorName> = Err(ErrorName::SpeechEngineUnavailable);

#[test]
fn it_speaks_and_says_what_it_was_told_about_itself() {
    let setup = Setup::new(&[]);
    let engine = setup.load().unwrap();

    assert_eq!((engine.id(), engine.revision(), engine.sample_rate(), engine.voices().len()), ("bundle", "rev-1", SAMPLE_RATE, 1));
    assert!(engine.is_loaded());
    for text in [TEXT, "", "Two.", TEXT] {
        assert_eq!(speak(&engine, text), Ok(text.len()));
    }
    assert_eq!((setup.starts(), setup.running()), (1, 1));
    drop(engine);
    assert_eq!(setup.running(), 0, "the program has ended when the engine is gone");
}

#[test]
fn a_program_that_breaks_while_it_loads_is_tried_twice() {
    let dies = Life { on_load: || Act::End, ..WORKS };
    let setup = Setup::new(&[dies]);
    assert_eq!(speak(&setup.load().unwrap(), TEXT), SPOKEN);
    assert_eq!(setup.starts(), 2);

    let hangs = Life { on_load: || Act::Hang, ..WORKS };
    let refuses = Life { on_load: || Act::Answer(Answer::Failed(Failed { task: Task::Load, reason: FailureReason::VoiceFiles })), ..WORKS };
    let other_voices = Life {
        on_load: || Act::Answer(Answer::Ready(Ready { sample_rate: SAMPLE_RATE, voices: 9, device: Device::Cpu, device_name: String::new() })),
        ..WORKS
    };
    let other_rate =
        Life { on_load: || Act::Answer(Answer::Ready(Ready { sample_rate: 44_100, voices: 1, device: Device::Cpu, device_name: String::new() })), ..WORKS };
    for (life, trouble) in [
        (dies, VoiceTrouble::VoiceFiles),
        (refuses, VoiceTrouble::VoiceFiles),
        (hangs, VoiceTrouble::Unknown),
        (other_voices, VoiceTrouble::Program),
        (other_rate, VoiceTrouble::Program),
    ] {
        let mut setup = Setup::new(&[life, life]);
        setup.limits.load = Duration::from_millis(200);
        assert_eq!(setup.load().err(), Some(trouble));
        assert_eq!((setup.starts(), setup.running()), (2, 0));
        assert_eq!(setup.lost(), [], "whoever loads it gets the answer");
    }
}

#[test]
fn a_program_that_cant_be_started_is_said() {
    let problem = StartProblem { trouble: VoiceTrouble::Program, detail: "not there".into() };
    let setup = Setup::new(&[]);
    *setup.launcher.lives.lock().unwrap() = [Err(problem.clone()), Err(problem)].into();

    assert_eq!(setup.load().err(), Some(VoiceTrouble::Program));
    assert_eq!(setup.starts(), 2);
}

/// Everything a broken or hostile program can do in the middle of a sentence. Whoever listens gets the sentence all the same.
#[test]
fn whatever_the_program_does_the_sentence_comes_from_the_next_one() {
    fn wire(answer: Answer) -> Vec<u8> {
        let mut wire = Vec::new();
        write_answer(&mut wire, &answer).unwrap();
        wire
    }
    let cases: [(&str, OnSpeak); 12] = [
        ("ends", |_| Act::End),
        ("hangs", |_| Act::Hang),
        ("another number", |speak| Act::Answer(Answer::Clip(Clip { number: speak.number + 1, samples: vec![0.5] }))),
        ("a failure of another number", |speak| Act::Answer(Answer::Failed(Failed { task: Task::Sentence(speak.number + 1), reason: FailureReason::NoSound }))),
        ("a failure to load", |_| Act::Answer(Answer::Failed(Failed { task: Task::Load, reason: FailureReason::VoiceFiles }))),
        ("ready again", |_| ready()),
        ("half a clip", |speak| {
            let mut half = wire(Answer::Clip(Clip { number: speak.number, samples: vec![0.5; 100] }));
            half.truncate(half.len() / 2);
            Act::Bytes(half)
        }),
        ("another version", |speak| {
            let mut other = wire(Answer::Clip(Clip { number: speak.number, samples: vec![0.5] }));
            other[0] += 1;
            Act::Bytes(other)
        }),
        ("no number", |speak| Act::Answer(Answer::Clip(Clip { number: speak.number, samples: vec![0.5, f32::NAN] }))),
        ("too long for the text", |speak| {
            Act::Answer(Answer::Clip(Clip { number: speak.number, samples: vec![0.5; SAMPLE_RATE as usize * MIN_CLIP_BOUND_SECONDS as usize + 1] }))
        }),
        ("a length it can't have", |_| Act::Bytes(vec![1, 4, 255, 255, 255, 255])),
        ("noise", |_| Act::Bytes(b"Hello from the speech library\n".to_vec())),
    ];
    for (name, on_speak) in cases {
        let setup = Setup::new(&[Life { on_speak, ..WORKS }]);
        let engine = setup.load().unwrap();

        assert_eq!(speak(&engine, TEXT), SPOKEN, "{name}");

        assert_eq!((setup.starts(), setup.running(), setup.lost()), (2, 1, vec![]), "{name}");
    }
}

#[test]
fn a_sentence_that_breaks_it_twice_is_left_out_and_the_others_are_spoken() {
    const BREAKS: &str = "break";
    let picky = Life { on_speak: |speak| if speak.text == BREAKS { Act::End } else { clip(speak) }, ..WORKS };
    let setup = Setup::new(&[picky; 50]);
    let engine = setup.load().unwrap();

    for _ in 0..5 {
        assert_eq!(speak(&engine, BREAKS), LEFT_OUT);
        assert_eq!(speak(&engine, TEXT), SPOKEN);
    }

    assert_eq!((setup.starts(), setup.lost()), (11, vec![]));
}

#[test]
fn a_program_that_breaks_three_times_is_not_started_again() {
    let dies = Life { on_speak: |_| Act::End, ..WORKS };
    let setup = Setup::new(&[dies, dies, dies, WORKS]);
    let engine = setup.load().unwrap();

    assert_eq!(speak(&engine, TEXT), LEFT_OUT);
    assert_eq!(speak(&engine, TEXT), NO_VOICE);

    assert_eq!((setup.starts(), setup.running(), setup.lost()), (3, 0, vec![VoiceTrouble::Unknown]));
    assert!(!engine.is_loaded());
    assert_eq!(speak(&engine, TEXT), NO_VOICE);
    assert_eq!((setup.starts(), setup.lost().len()), (3, 1), "no new try, and it is told once");
}

/// Killed from outside now and then: the listener hears waits and no hole.
#[test]
fn fifty_ends_far_apart_leave_no_hole() {
    let dies = Life { on_speak: |_| Act::End, ..WORKS };
    let lives: Vec<Life> = (0..100).map(|start| if start % 2 == 0 { dies } else { WORKS }).collect();
    let mut setup = Setup::new(&lives);
    setup.limits.deaths_within = Duration::ZERO;
    let engine = setup.load().unwrap();

    for _ in 0..50 {
        assert_eq!(speak(&engine, TEXT), SPOKEN);
        let program = setup.launcher.last.lock().unwrap().clone().unwrap();
        program.end(Duration::ZERO);
    }

    assert_eq!(setup.lost(), []);
}

#[test]
fn a_program_that_ended_between_two_sentences_is_started_for_the_next_one() {
    let setup = Setup::new(&[]);
    let engine = setup.load().unwrap();
    assert_eq!(speak(&engine, TEXT), SPOKEN);
    setup.launcher.last.lock().unwrap().as_ref().unwrap().finish();

    assert_eq!(speak(&engine, TEXT), SPOKEN);

    assert_eq!((setup.starts(), setup.running()), (2, 1));
}

#[test]
fn a_sentence_the_voice_cant_speak_doesnt_end_the_program() {
    fn failed(speak: &Speak, reason: FailureReason) -> Act {
        Act::Answer(Answer::Failed(Failed { task: Task::Sentence(speak.number), reason }))
    }
    let on_speak: OnSpeak = |speak| match speak.text.as_str() {
        "silent" => failed(speak, FailureReason::NoSound),
        "unknown" => failed(speak, FailureReason::UnknownVoice),
        _ => clip(speak),
    };
    let setup = Setup::new(&[Life { on_speak, ..WORKS }]);
    let engine = setup.load().unwrap();

    assert_eq!(speak(&engine, "silent"), Err(ErrorName::SpeechSynthesisFailed));
    assert_eq!(speak(&engine, "unknown"), Err(ErrorName::VoiceUnknown));
    assert_eq!(speak(&engine, &"a".repeat(MAX_TEXT_BYTES + 1)), Err(ErrorName::SpeechSynthesisFailed), "it isn't even sent");
    assert_eq!(speak(&engine, TEXT), SPOKEN);
    assert_eq!(setup.starts(), 1);
}

#[test]
fn without_memory_the_program_isnt_started_again() {
    let dies = Life { on_speak: |_| Act::End, ..WORKS };
    let setup = Setup::new(&[dies]);
    let engine = setup.load().unwrap();
    setup.has_room.store(false, Ordering::SeqCst);

    assert_eq!(speak(&engine, TEXT), NO_VOICE);

    assert_eq!((setup.starts(), setup.lost()), (1, vec![VoiceTrouble::Memory]));
}

/// Afterwards there is room again: it was the program that had taken it.
#[test]
fn a_program_that_the_system_kills_was_killed_for_want_of_memory() {
    let killed = Life { on_speak: |_| Act::KilledOutside, ..WORKS };
    let setup = Setup::new(&[killed; 3]);
    let engine = setup.load().unwrap();
    assert_eq!(speak(&engine, TEXT), LEFT_OUT);
    assert_eq!(speak(&engine, TEXT), NO_VOICE);
    assert_eq!(setup.lost(), [VoiceTrouble::Memory]);

    let while_loading = Setup::new(&[Life { on_load: || Act::KilledOutside, ..WORKS }; 2]);
    assert_eq!(while_loading.load().err(), Some(VoiceTrouble::Memory));
}

#[test]
fn a_load_that_fails_for_lack_of_memory_says_so() {
    let setup = Setup::new(&[Life { on_load: || Act::End, ..WORKS }]);
    setup.has_room.store(false, Ordering::SeqCst);

    assert_eq!(setup.load().err(), Some(VoiceTrouble::Memory));
    assert_eq!(setup.starts(), 1, "the first try was checked by the caller, the second is refused");
}

#[test]
fn quitting_ends_the_program_in_the_middle_of_a_sentence() {
    let mut setup = Setup::new(&[Life { on_speak: |_| Act::Hang, ..WORKS }]);
    setup.limits.sentence = Duration::from_secs(60);
    let engine = setup.load().unwrap();
    let quit = setup.quit.clone();
    let quitting = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        quit.cancel();
        Instant::now()
    });

    assert_eq!(speak(&engine, TEXT), NO_VOICE);

    assert!(quitting.join().unwrap().elapsed() < Duration::from_secs(2));
    assert_eq!((setup.starts(), setup.running(), setup.lost()), (1, 0, vec![]), "no second try, and nothing to tell");
    assert_eq!(speak(&engine, TEXT), NO_VOICE);
    assert!(setup.load().is_err());
    // A program is started on a thread of its own.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(setup.starts(), 1, "none is started while the app quits");
}

#[test]
fn quitting_ends_a_load() {
    let mut setup = Setup::new(&[Life { on_load: || Act::Hang, ..WORKS }]);
    setup.limits.load = Duration::from_secs(60);
    let quit = setup.quit.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        quit.cancel();
    });
    let started = Instant::now();

    assert!(setup.load().is_err());

    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!((setup.starts(), setup.running()), (1, 0));
}

/// The longest sentence of our test library has 2,434 characters.
#[test]
fn a_clip_may_be_as_long_as_its_text_allows_up_to_ten_minutes() {
    let rate = SAMPLE_RATE as usize;
    assert_eq!(max_clip_samples("Hi.", SAMPLE_RATE), 10 * rate);
    assert_eq!(max_clip_samples(&"a".repeat(2_434), SAMPLE_RATE), 405 * rate);
    assert_eq!(max_clip_samples(&"a".repeat(60_000), SAMPLE_RATE), 600 * rate);

    let longest = |speak: &Speak| Act::Answer(Answer::Clip(Clip { number: speak.number, samples: vec![0.5; MAX_CLIP_SAMPLES] }));
    let mut setup = Setup::new(&[Life { on_speak: longest, ..WORKS }]);
    setup.limits.sentence = Duration::from_secs(30);
    let engine = setup.load().unwrap();
    assert_eq!(speak(&engine, &"a".repeat(3_600)), Ok(MAX_CLIP_SAMPLES));
    assert_eq!(setup.starts(), 1);
}

#[test]
fn no_error_shows_the_sentence() {
    let dies = Life { on_speak: |_| Act::End, ..WORKS };
    let setup = Setup::new(&[dies, dies, dies]);
    let engine = setup.load().unwrap();
    for _ in 0..3 {
        let error = engine.synthesize(SpeechRequest { text: "marmalade".into(), voice_id: VoiceId::new(VOICE) }).unwrap_err();
        assert!(!format!("{error} {error:?}").contains("marmalade"));
    }
    assert!(!NoAnswer::Broken(MessageError::Truncated).to_string().contains("marmalade"));
}
