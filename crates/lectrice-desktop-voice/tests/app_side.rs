//! The app's engine over real processes that break as they are told (`examples/breaking_voice.rs`). What happens in all the other
//! cases is in the engine's own tests.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lectrice_desktop_infra::voice::{IsolatedSpeechEngine, VoiceDeps, VoiceFacts, VoiceLimits, VoiceProgram, VoiceTrouble};
use lectrice_desktop_voice::protocol::{Device, Load, ModelFile};
use lectrice_domain::{Cancellation, ErrorName, SpeechEngine, SpeechRequest, Voice, VoiceGender, VoiceId, VoiceLanguage};

const VOICE: &str = "af_heart";
const TEXT: &str = "A paper boat.";
const SAMPLE_RATE: u32 = 24_000;
const VOICES: usize = 28;

/// Cargo builds the examples of a package together with its tests, into the folder beside theirs.
fn breaking_voice() -> PathBuf {
    let tests = std::env::current_exe().unwrap();
    let program = tests.ancestors().nth(2).unwrap().join("examples").join(format!("breaking_voice{}", std::env::consts::EXE_SUFFIX));
    assert!(program.is_file(), "{} is missing: run all tests of the package", program.display());
    program
}

struct Stage {
    folder: tempfile::TempDir,
    lost: Arc<Mutex<Vec<VoiceTrouble>>>,
}

impl Stage {
    fn new(lives: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("lives"), lives.join("\n")).unwrap();
        Self { folder, lost: Arc::default() }
    }

    fn load(&self) -> Result<IsolatedSpeechEngine, VoiceTrouble> {
        let voice = Voice { id: VoiceId::new(VOICE), name: "Heart".into(), language: VoiceLanguage::EnUs, gender: VoiceGender::Female };
        let lost = self.lost.clone();
        IsolatedSpeechEngine::load(VoiceDeps {
            launcher: Arc::new(VoiceProgram::new(breaking_voice())),
            load: Load { model_dir: self.folder.path().to_str().unwrap().into(), model_file: ModelFile::Int8, device: Device::Cpu, threads: 2 },
            facts: VoiceFacts { engine_id: "bundle".into(), revision: "rev-1".into(), sample_rate: SAMPLE_RATE, voices: vec![voice; VOICES] },
            has_room: Box::new(|| true),
            on_lost: Box::new(move |trouble| lost.lock().unwrap().push(trouble)),
            quit: Cancellation::default(),
            limits: VoiceLimits { sentence: Duration::from_secs(1), per_char: Duration::ZERO, ..VoiceLimits::default() },
        })
    }

    fn starts(&self) -> Vec<String> {
        fs::read_to_string(self.folder.path().join("starts")).unwrap_or_default().lines().map(str::to_string).collect()
    }
}

fn speak(engine: &IsolatedSpeechEngine) -> Result<usize, ErrorName> {
    engine.synthesize(SpeechRequest { text: TEXT.into(), voice_id: VoiceId::new(VOICE) }).map(|audio| audio.samples.len()).map_err(|error| error.primary())
}

#[test]
fn a_program_that_aborts_hangs_or_stops_halfway_is_replaced() {
    for life in ["abort-in-sentence", "hang-in-sentence", "half-a-clip", "abort-in-load"] {
        let stage = Stage::new(&[life]);
        let engine = stage.load().unwrap();

        assert_eq!(speak(&engine), Ok(TEXT.len()), "{life}");

        assert_eq!(stage.starts().len(), 2, "{life}");
        assert!(stage.lost.lock().unwrap().is_empty(), "{life}");
    }
}

#[test]
fn a_voice_that_aborts_each_load_isnt_there() {
    assert_eq!(Stage::new(&["abort-in-load"; 2]).load().err(), Some(VoiceTrouble::VoiceFiles));
}

/// What a program of its own adds to a sentence: the way there and back of ten seconds of sound.
#[test]
#[ignore = "a measurement: run it by hand, with --release and --nocapture"]
fn the_way_of_a_clip() {
    let engine = Stage::new(&["ten-seconds"]).load().unwrap();
    let mut times: Vec<Duration> = (0..200)
        .map(|_| {
            let started = std::time::Instant::now();
            assert_eq!(speak(&engine), Ok(SAMPLE_RATE as usize * 10));
            started.elapsed()
        })
        .collect();
    times.sort();
    println!("ten seconds of sound: median {:?}, slowest of 200 {:?}", times[100], times[199]);
}

/// Linux ends a program with the thread that started it, and the app loads its voice on threads that end at once.
#[test]
fn the_program_outlives_the_thread_that_loaded_it() {
    let stage = Stage::new(&["works", "abort-in-load", "abort-in-load"]);
    let engine = std::thread::scope(|scope| scope.spawn(|| stage.load().unwrap()).join().unwrap());
    std::thread::sleep(Duration::from_millis(300));

    assert_eq!(speak(&engine), Ok(TEXT.len()));
    assert_eq!(stage.starts().len(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_that_is_killed_from_outside_is_replaced_and_none_is_left() {
    let stage = Stage::new(&[]);
    let engine = stage.load().unwrap();
    assert_eq!(speak(&engine), Ok(TEXT.len()));
    let first = stage.starts()[0].clone();
    assert!(std::process::Command::new("kill").args(["-9", &first]).status().unwrap().success());

    assert_eq!(speak(&engine), Ok(TEXT.len()));

    drop(engine);
    let left: Vec<String> = stage.starts().into_iter().filter(|id| std::path::Path::new("/proc").join(id).exists()).collect();
    assert_eq!((stage.starts().len(), left), (2, vec![]));
}
