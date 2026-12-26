//! Gives a speech engine the id of the model bundle it was loaded from, and makes the desktop's own speech take turns
//! with the phones.

use std::sync::{Arc, Weak};

use lectrice_app::speech::{SpeechPriority, SynthesisGate};
use lectrice_domain::{AppResult, Audio, SpeechEngine, SpeechRequest, Voice};
use lectrice_link::server::{CpuGate, GatePriority};

/// The core's Kokoro adapter names an engine after its model file slot, and several bundles share the
/// `model.int8.onnx` slot. Their clips and exports must never mix, so each bundle's engine reports the bundle's own id.
pub struct BundleSpeechEngine {
    // Dropped in this order: the life ends when the model is really gone.
    inner: Arc<dyn SpeechEngine>,
    engine_id: String,
    life: Arc<EngineLife>,
}

/// Exists as long as an engine's model is in memory. The last handle to an engine is gone a moment earlier: its program must end
/// first.
pub struct EngineLife;

impl BundleSpeechEngine {
    pub fn new(inner: Arc<dyn SpeechEngine>, engine_id: impl Into<String>) -> Self {
        Self { inner, engine_id: engine_id.into(), life: Arc::new(EngineLife) }
    }

    pub fn life(&self) -> Weak<EngineLife> {
        Arc::downgrade(&self.life)
    }
}

impl SpeechEngine for BundleSpeechEngine {
    fn id(&self) -> &str {
        &self.engine_id
    }

    fn voices(&self) -> Vec<Voice> {
        self.inner.voices()
    }

    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn synthesize(&self, request: SpeechRequest) -> AppResult<Audio> {
        self.inner.synthesize(request)
    }

    /// Phones compare it with their own, so it must be the adapter's, not the default.
    fn revision(&self) -> &str {
        self.inner.revision()
    }

    fn is_loaded(&self) -> bool {
        self.inner.is_loaded()
    }
}

/// One synthesis at a time on the computer, shared with the phones. The core's speech worker asks for each job's turn
/// with the job's own priority, ranked against the phones' items: own `Now` > phone urgent > own read-ahead > phone
/// fill > own exports.
pub struct CpuGateTurns {
    gate: Arc<CpuGate>,
}

impl CpuGateTurns {
    pub fn new(gate: Arc<CpuGate>) -> Self {
        Self { gate }
    }
}

const fn gate_priority(priority: SpeechPriority) -> GatePriority {
    match priority {
        SpeechPriority::Now => GatePriority::OwnNow,
        SpeechPriority::ReadAhead => GatePriority::OwnReadAhead,
        SpeechPriority::Export => GatePriority::OwnExport,
    }
}

impl SynthesisGate for CpuGateTurns {
    fn with_turn(&self, priority: SpeechPriority, synthesize: &mut dyn FnMut()) {
        let _turn = self.gate.acquire(gate_priority(priority));
        synthesize();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use lectrice_app::speech::{SpeechJob, SpeechWorker};
    use lectrice_domain::{AudioKey, DocumentId, SentenceId, VoiceId};

    use super::*;

    const SAMPLE_RATE: u32 = 24_000;

    #[derive(Default)]
    struct SlotEngine {
        spoken: Mutex<Vec<String>>,
    }

    impl SpeechEngine for SlotEngine {
        fn id(&self) -> &str {
            "slot"
        }

        fn voices(&self) -> Vec<Voice> {
            Vec::new()
        }

        fn sample_rate(&self) -> u32 {
            SAMPLE_RATE
        }

        fn synthesize(&self, request: SpeechRequest) -> AppResult<Audio> {
            self.spoken.lock().unwrap().push(request.text);
            Ok(Audio { samples: vec![0.0; 3], sample_rate: SAMPLE_RATE })
        }

        fn revision(&self) -> &str {
            "slot-rev"
        }
    }

    fn job(sentence: u32, priority: SpeechPriority) -> SpeechJob {
        let key = AudioKey {
            document_id: DocumentId::parse(&format!("{:064x}", 1)).unwrap(),
            cleaner_version: 1,
            engine_id: "slot".into(),
            voice_id: VoiceId::new("af_heart"),
            sentence_id: SentenceId(sentence),
            correction: None,
        };
        SpeechJob { key, request: SpeechRequest { text: format!("s{sentence}"), voice_id: VoiceId::new("af_heart") }, priority }
    }

    #[test]
    fn reports_the_bundle_id_and_passes_everything_else_through() {
        let engine = BundleSpeechEngine::new(Arc::new(SlotEngine::default()), "bundle-engine");

        assert_eq!(engine.id(), "bundle-engine");
        assert_eq!(engine.revision(), "slot-rev");
        assert_eq!(engine.sample_rate(), SAMPLE_RATE);
        let audio = engine.synthesize(SpeechRequest { text: "Hello.".into(), voice_id: VoiceId::new("af_heart") }).unwrap();
        assert_eq!(audio.samples.len(), 3);
    }

    #[test]
    fn its_life_ends_only_when_the_model_is_gone() {
        struct Slow(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Slow {
            fn drop(&mut self) {
                std::thread::sleep(Duration::from_millis(20));
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        impl SpeechEngine for Slow {
            fn id(&self) -> &str {
                "slow"
            }

            fn voices(&self) -> Vec<Voice> {
                Vec::new()
            }

            fn sample_rate(&self) -> u32 {
                SAMPLE_RATE
            }

            fn synthesize(&self, _request: SpeechRequest) -> AppResult<Audio> {
                unreachable!()
            }
        }
        let is_gone = Arc::<std::sync::atomic::AtomicBool>::default();
        let engine = BundleSpeechEngine::new(Arc::new(Slow(is_gone.clone())), "bundle");
        let life = engine.life();

        let letting_go = std::thread::spawn(move || drop(engine));
        while life.strong_count() > 0 {
            std::thread::yield_now();
        }

        assert!(is_gone.load(std::sync::atomic::Ordering::SeqCst));
        letting_go.join().unwrap();
    }

    #[test]
    fn each_kind_of_own_speech_has_its_place_among_the_phones_items() {
        assert_eq!(gate_priority(SpeechPriority::Now), GatePriority::OwnNow);
        assert_eq!(gate_priority(SpeechPriority::ReadAhead), GatePriority::OwnReadAhead);
        assert_eq!(gate_priority(SpeechPriority::Export), GatePriority::OwnExport);
        assert!(GatePriority::PhoneUrgent > GatePriority::OwnReadAhead && GatePriority::PhoneFill > GatePriority::OwnExport);
    }

    /// The worker asks the shared gate for each job's turn: while a phone's item holds it, the desktop's job waits.
    #[test]
    fn the_desktops_job_waits_while_a_phones_item_is_made() {
        let gate = Arc::new(CpuGate::new());
        let engine = Arc::new(SlotEngine::default());
        let worker = SpeechWorker::start_gated(engine.clone(), Some(Arc::new(CpuGateTurns::new(gate.clone())))).unwrap();
        let phone_turn = gate.acquire(GatePriority::PhoneFill);

        let export = worker.submit(job(1, SpeechPriority::Export));
        while !gate.own_active_within(Duration::ZERO) {
            std::thread::yield_now();
        }
        assert!(export.wait_timeout(Duration::from_millis(50)).is_none(), "waits while a phone's item is being made");
        drop(phone_turn);

        export.wait().unwrap();
        assert_eq!(*engine.spoken.lock().unwrap(), ["s1"]);
    }
}
