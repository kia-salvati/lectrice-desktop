//! With a real voice, by hand: `cargo test --release -p lectrice-desktop-voice --test real_voice -- --ignored --nocapture --test-threads=1`.
//! `LECTRICE_VOICE_DIR` is an unpacked voice with `model.int8.onnx`. The sentences are invented.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lectrice_desktop_infra::voice::{IsolatedSpeechEngine, VoiceDeps, VoiceFacts, VoiceLimits, VoiceProgram};
use lectrice_desktop_voice::protocol::{Device, Load, ModelFile};
use lectrice_domain::{Cancellation, SpeechEngine, SpeechRequest, VoiceId};
use lectrice_infra::{KokoroSettings, KokoroSpeechEngine, KokoroVariant};

const THREADS: u32 = 8;
const ROUNDS: usize = 5;
const SENTENCES: [&str; 8] = [
    "Yes.",
    "The ferry left at dawn.",
    "“It’s a naïve plan,” said Zoë, “but the café’s façade won’t paint itself.”",
    "On 3 March 1987 the harbour master counted 1,204 crates, 17 bicycles and one very cross goose.",
    "Open port 8080 on 192.168.100.254/30, then run it again; 2¹⁴ = 16,384 is the most it takes.",
    "Nobody in the valley could say who had built the clock tower, why its bell rang only when snow was falling, or where the key had gone.",
    "She packed a lantern, two maps, a tin of ginger biscuits and the letter that she had promised never to open, and then she walked down to the river without looking back at the house.",
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ, HTTPS, NASA, SQL & <ul> — € 5 #7 ±3 %",
];

fn model_dir() -> PathBuf {
    std::env::var_os("LECTRICE_VOICE_DIR").expect("LECTRICE_VOICE_DIR").into()
}

fn in_program(deaths_within: Duration) -> IsolatedSpeechEngine {
    IsolatedSpeechEngine::load(VoiceDeps {
        launcher: Arc::new(VoiceProgram::new(env!("CARGO_BIN_EXE_lectrice-voice"))),
        load: Load { model_dir: model_dir().to_str().unwrap().into(), model_file: ModelFile::Int8, device: Device::Cpu, threads: THREADS },
        facts: VoiceFacts {
            engine_id: "bundle".into(),
            revision: KokoroSpeechEngine::REVISION.into(),
            sample_rate: KokoroSpeechEngine::SAMPLE_RATE,
            voices: KokoroSpeechEngine::voice_catalog(),
        },
        has_room: Box::new(|| true),
        on_lost: Box::new(|trouble| panic!("lost: {trouble:?}")),
        quit: Cancellation::default(),
        limits: VoiceLimits { deaths_within, ..VoiceLimits::default() },
    })
    .unwrap()
}

fn in_app() -> KokoroSpeechEngine {
    KokoroSpeechEngine::load(&KokoroSettings { model_dir: model_dir(), variant: KokoroVariant::Int8, num_threads: THREADS, provider: "cpu".into() }).unwrap()
}

fn speak(engine: &dyn SpeechEngine, text: &str) -> Vec<f32> {
    engine.synthesize(SpeechRequest { text: text.into(), voice_id: VoiceId::new("af_heart") }).unwrap().samples
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn milliseconds(work: impl FnOnce()) -> f64 {
    let started = Instant::now();
    work();
    started.elapsed().as_secs_f64() * 1000.0
}

/// "VmHWM" or "VmRSS" in MB.
fn memory(process: &str, field: &str) -> u64 {
    let status = fs::read_to_string(Path::new("/proc").join(process).join("status")).unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix(field)).unwrap();
    line.trim_matches(|character: char| !character.is_ascii_digit()).parse::<u64>().unwrap() / 1024
}

fn program_id() -> Option<String> {
    let tasks = fs::read_dir("/proc/self/task").unwrap();
    let children: String = tasks.filter_map(|task| fs::read_to_string(task.ok()?.path().join("children")).ok()).collect();
    children.split_whitespace().next().map(str::to_string)
}

/// Within 20 ms.
fn is_alike(samples: usize, others: usize) -> bool {
    samples.abs_diff(others) <= KokoroSpeechEngine::SAMPLE_RATE as usize / 50
}

fn long_sentence(characters: usize) -> String {
    let clause = "and the wind carried the sound of the bell over the wet fields, past the mill and the empty road, ";
    clause.repeat(characters / clause.len() + 1)[..characters].trim_end().to_string() + "."
}

#[test]
#[ignore = "needs a real voice"]
fn the_same_sound_and_hardly_any_more_time() {
    let mut loads = (Vec::new(), Vec::new());
    for _ in 0..ROUNDS {
        loads.0.push(milliseconds(|| drop(in_app())));
        loads.1.push(milliseconds(|| drop(in_program(Duration::ZERO))));
    }
    println!("load, median: in the app {:.0} ms, in the program {:.0} ms", median(loads.0), median(loads.1));

    let (app, program) = (in_app(), in_program(Duration::ZERO));
    for (index, sentence) in SENTENCES.iter().enumerate() {
        // The model itself never makes a sentence twice exactly alike, so the lengths of several tries are compared.
        let lengths = |engine: &dyn SpeechEngine| -> Vec<usize> { (0..ROUNDS).map(|_| speak(engine, sentence).len()).collect() };
        let (here, there) = (lengths(&app), lengths(&program));
        println!("sentence {index}: samples in the app {here:?}, in the program {there:?}");
        assert!(there.iter().all(|length| here.iter().any(|other| is_alike(*length, *other))));
        let mut times = (Vec::new(), Vec::new());
        for _ in 0..ROUNDS {
            times.0.push(milliseconds(|| drop(speak(&app, sentence))));
            times.1.push(milliseconds(|| drop(speak(&program, sentence))));
        }
        println!("  median: in the app {:.1} ms, in the program {:.1} ms", median(times.0), median(times.1));
    }
}

#[test]
#[ignore = "needs a real voice"]
fn memory_with_ordinary_and_very_long_sentences() {
    let program = in_program(Duration::ZERO);
    let id = program_id().unwrap();
    let show = |when: &str| {
        println!(
            "{when}: app {} MB (most {}), program {} MB (most {})",
            memory("self", "VmRSS:"),
            memory("self", "VmHWM:"),
            memory(&id, "VmRSS:"),
            memory(&id, "VmHWM:")
        );
    };
    show("loaded");
    SENTENCES.iter().for_each(|sentence| drop(speak(&program, sentence)));
    show("after ordinary sentences");
    for characters in [2_434, 8_000] {
        let samples = speak(&program, &long_sentence(characters)).len();
        println!("{characters} characters: {} s of sound", samples / KokoroSpeechEngine::SAMPLE_RATE as usize);
        show("after it");
    }
}

/// More than three minutes apart in real life, which the rule for a lost voice lets pass.
#[test]
#[ignore = "needs a real voice"]
fn fifty_kills_during_a_chapter_leave_no_hole() {
    let program = in_program(Duration::ZERO);
    let expected: Vec<usize> = SENTENCES.iter().map(|sentence| speak(&program, sentence).len()).collect();
    let mut waits = Vec::new();
    for round in 0..50 {
        let index = round % SENTENCES.len();
        let id = program_id().unwrap();
        // Some die before the sentence and most in it.
        let killer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(round as u64 * 7 % 200));
            assert!(std::process::Command::new("kill").args(["-9", &id]).status().unwrap().success());
        });
        let started = Instant::now();
        let mut samples = speak(&program, SENTENCES[index]).len();
        killer.join().unwrap();
        // Killed only after the sentence: the next one finds it gone.
        if program_id().is_none() {
            samples = speak(&program, SENTENCES[index]).len();
        }
        waits.push(started.elapsed().as_secs_f64() * 1000.0);
        assert!(is_alike(samples, expected[index]), "{samples} samples instead of {}", expected[index]);
    }
    println!("50 kills, every sentence came; longest wait {:.0} ms, median {:.0} ms", waits.iter().copied().fold(0.0, f64::max), median(waits));
}
