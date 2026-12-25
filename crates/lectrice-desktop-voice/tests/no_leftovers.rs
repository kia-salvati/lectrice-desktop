//! In a process of its own, because it counts what this process holds.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::Path;
use std::sync::Arc;

use lectrice_desktop_infra::voice::{IsolatedSpeechEngine, VoiceDeps, VoiceFacts, VoiceLimits, VoiceProgram};
use lectrice_desktop_voice::protocol::{Device, Load, ModelFile};
use lectrice_domain::{Cancellation, SpeechEngine, SpeechRequest, Voice, VoiceGender, VoiceId, VoiceLanguage};

const SWITCHES: usize = 100;
const VOICES: usize = 28;

fn count(folder: &str) -> usize {
    fs::read_dir(folder).unwrap().count()
}

fn children() -> String {
    let tasks = fs::read_dir("/proc/self/task").unwrap();
    tasks.filter_map(|task| fs::read_to_string(task.ok()?.path().join("children")).ok()).collect()
}

#[test]
fn a_hundred_model_switches_leave_no_handle_thread_or_program() {
    let folder = tempfile::tempdir().unwrap();
    let tests = std::env::current_exe().unwrap();
    let program = tests.ancestors().nth(2).unwrap().join("examples/breaking_voice");
    let load = || {
        let voice = Voice { id: VoiceId::new("af_heart"), name: "Heart".into(), language: VoiceLanguage::EnUs, gender: VoiceGender::Female };
        IsolatedSpeechEngine::load(VoiceDeps {
            launcher: Arc::new(VoiceProgram::new(&program)),
            load: Load { model_dir: folder.path().to_str().unwrap().into(), model_file: ModelFile::Int8, device: Device::Cpu, threads: 2 },
            facts: VoiceFacts { engine_id: "bundle".into(), revision: "rev-1".into(), sample_rate: 24_000, voices: vec![voice; VOICES] },
            has_room: Box::new(|| true),
            on_lost: Box::new(|_| panic!("lost")),
            quit: Cancellation::default(),
            limits: VoiceLimits::default(),
        })
        .unwrap()
    };
    let speak = |engine: &IsolatedSpeechEngine| engine.synthesize(SpeechRequest { text: "Hello.".into(), voice_id: VoiceId::new("af_heart") }).unwrap();
    speak(&load());
    std::thread::sleep(std::time::Duration::from_millis(200));
    let before = (count("/proc/self/fd"), count("/proc/self/task"));

    for _ in 0..SWITCHES {
        speak(&load());
    }

    // The last program's thread notices its end a moment later.
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!((count("/proc/self/fd"), count("/proc/self/task")), before);
    assert_eq!(children(), "");
    let starts = fs::read_to_string(folder.path().join("starts")).unwrap();
    assert_eq!(starts.lines().count(), SWITCHES + 1);
    assert!(starts.lines().all(|id| !Path::new("/proc").join(id).exists()));
}
