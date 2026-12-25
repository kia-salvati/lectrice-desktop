//! Where a voice is loaded: in the voice program beside the app, one process per loaded model.

use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Instant;

use lectrice_desktop_infra::BundleSpeechEngine;
use lectrice_desktop_infra::fs_util::elapsed_ms;
use lectrice_desktop_infra::speech::EngineLife;
use lectrice_desktop_infra::voice::{IsolatedSpeechEngine, VoiceDeps, VoiceFacts, VoiceLauncher, VoiceLimits, VoiceProgram, VoiceTrouble};
use lectrice_desktop_voice::PROGRAM_NAME;
use lectrice_desktop_voice::protocol::{Device, Load, ModelFile};
use lectrice_domain::{AppError, AppResult, Cancellation, ErrorName, MemoryProbe, SpeechEngine};
use lectrice_infra::pdf::worker::WorkerProgram;
use lectrice_infra::{KokoroSettings, KokoroSpeechEngine, KokoroVariant};
use tracing::{info, warn};

use super::platform::DesktopServices;
use super::worker_build::SameBuildVoice;
use super::{EngineChoice, MemoryShortage};

const SERVICE: &str = "voice_loader";
const CPU_PROVIDER: &str = "cpu";
const MIN_ENGINE_THREADS: usize = 2;
const MAX_ENGINE_THREADS: usize = 8;

/// Where the speech library works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceEngineChoice {
    /// The program beside the app: a voice that breaks can't take the app down.
    Program,
    InApp,
}

/// What the app ships with. `InApp` (and no voice program in the bundles) is the build without the separate process.
pub const VOICE_ENGINE: VoiceEngineChoice = VoiceEngineChoice::Program;

/// The desktop's own engine. It has no gate of its own: the speech worker takes each job's turn at the CPU gate
/// (`CpuGateTurns`), and the helper server takes the phones' turns, so the same engine is lent to phones as is.
pub struct LoadedEngine {
    pub engine: Arc<dyn SpeechEngine>,
    pub load_ms: u64,
    /// Gone once the model's memory is free, a moment after the last handle to the engine.
    pub life: Weak<EngineLife>,
    pub loss: Arc<LossSignal>,
}

/// Why there is no engine.
#[derive(Debug, Clone)]
pub struct EngineFailure {
    pub trouble: VoiceTrouble,
    /// Set when too little memory was the reason.
    pub shortage: Option<MemoryShortage>,
}

impl EngineFailure {
    pub const ERROR: ErrorName = ErrorName::SpeechEngineUnavailable;

    pub fn error(&self) -> AppError {
        AppError::new(Self::ERROR).with_detail(format!("no voice: {:?}", self.trouble))
    }
}

/// How a loaded engine says that it has no voice any more. Whoever uses the engine connects itself after the load; a loss before
/// that waits for it.
#[derive(Default)]
pub struct LossSignal(Mutex<Signal>);

#[derive(Default)]
enum Signal {
    #[default]
    Quiet,
    Connected(Box<dyn FnOnce(EngineFailure) + Send>),
    Lost(EngineFailure),
}

impl LossSignal {
    pub fn tell(&self, failure: EngineFailure) {
        let connected = {
            let mut signal = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            match std::mem::take(&mut *signal) {
                Signal::Connected(receiver) => receiver,
                _ => {
                    *signal = Signal::Lost(failure);
                    return;
                }
            }
        };
        connected(failure);
    }

    pub fn connect(&self, receiver: impl FnOnce(EngineFailure) + Send + 'static) {
        let lost = {
            let mut signal = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            match std::mem::take(&mut *signal) {
                Signal::Lost(failure) => failure,
                _ => {
                    *signal = Signal::Connected(Box::new(receiver));
                    return;
                }
            }
        };
        receiver(lost);
    }
}

enum Place {
    Program(Arc<dyn VoiceLauncher>),
    InApp,
}

/// Loads voices and ends them all when the app quits.
pub struct VoiceLoader {
    place: Place,
    memory: Arc<dyn MemoryProbe>,
    quit: Cancellation,
}

impl VoiceLoader {
    /// A missing program is logged here and is the reason of the first load that fails; the app still starts.
    pub fn open(choice: VoiceEngineChoice, memory: Arc<dyn MemoryProbe>, desktop: &DesktopServices) -> AppResult<Self> {
        match choice {
            VoiceEngineChoice::InApp => Ok(Self { place: Place::InApp, memory, quit: Cancellation::default() }),
            VoiceEngineChoice::Program => {
                let program = WorkerProgram::beside_current_exe(PROGRAM_NAME)?;
                if program.is_file() {
                    info!(service = SERVICE, voice = %program.display(), "The voice runs in its own program");
                } else {
                    warn!(service = SERVICE, voice = %program.display(), "The voice program is missing; nothing can be read aloud");
                }
                let program = VoiceProgram::new(program);
                let program = match desktop.separate_from_app(PROGRAM_NAME) {
                    Some(on_started) => program.with_on_started(on_started),
                    None => program,
                };
                Ok(Self::with_program(program, memory))
            }
        }
    }

    pub fn with_program(program: VoiceProgram, memory: Arc<dyn MemoryProbe>) -> Self {
        Self { place: Place::Program(Arc::new(SameBuildVoice::new(program))), memory, quit: Cancellation::default() }
    }

    /// Whether `choice` fits into the memory that is left once an engine that now holds `freed_bytes` is gone.
    pub fn check_memory(&self, choice: &EngineChoice, freed_bytes: u64) -> Result<(), MemoryShortage> {
        check_memory(self.memory.as_ref(), choice, freed_bytes)
    }

    /// Ends every loaded voice at once, also in the middle of a sentence. None can be loaded afterwards.
    pub fn quit(&self) {
        self.quit.cancel();
    }

    pub fn has_quit(&self) -> bool {
        self.quit.is_cancelled()
    }

    /// An installed voice: the desktop's own, or the second one that a phone with another model needs. The caller has checked the
    /// memory. Blocks for the load (seconds).
    pub fn load(&self, choice: &EngineChoice) -> Result<LoadedEngine, EngineFailure> {
        let started = Instant::now();
        let loss = Arc::<LossSignal>::default();
        let engine = match &self.place {
            Place::Program(launcher) => self.load_in_program(launcher.clone(), choice, loss.clone())?,
            Place::InApp => load_in_app(choice)?,
        };
        let engine = BundleSpeechEngine::new(engine, choice.engine_id.clone());
        let load_ms = elapsed_ms(started);
        info!(service = SERVICE, engine_id = engine.id(), voices = engine.voices().len(), num_threads = engine_threads(), load_ms, "Speech engine loaded");
        Ok(LoadedEngine { life: engine.life(), engine: Arc::new(engine), load_ms, loss })
    }

    fn load_in_program(&self, launcher: Arc<dyn VoiceLauncher>, choice: &EngineChoice, loss: Arc<LossSignal>) -> Result<Arc<dyn SpeechEngine>, EngineFailure> {
        let Some(model_dir) = choice.model_dir.to_str() else {
            warn!(service = SERVICE, engine_id = %choice.engine_id, "The voice's folder has a name that isn't UTF-8");
            return Err(EngineFailure { trouble: VoiceTrouble::VoiceFiles, shortage: None });
        };
        let model_file = match choice.variant {
            KokoroVariant::Fp32 => ModelFile::Fp32,
            KokoroVariant::Int8 => ModelFile::Int8,
        };
        let (room, reason) = ((self.memory.clone(), choice.clone()), (self.memory.clone(), choice.clone()));
        let engine = IsolatedSpeechEngine::load(VoiceDeps {
            launcher,
            load: Load { model_dir: model_dir.to_string(), model_file, device: Device::Cpu, threads: engine_threads() },
            facts: VoiceFacts {
                engine_id: choice.engine_id.clone(),
                revision: KokoroSpeechEngine::REVISION.into(),
                sample_rate: KokoroSpeechEngine::SAMPLE_RATE,
                voices: KokoroSpeechEngine::voice_catalog(),
            },
            has_room: Box::new(move || check_memory(room.0.as_ref(), &room.1, 0).is_ok()),
            on_lost: Box::new(move |trouble| loss.tell(failure(trouble, reason.0.as_ref(), &reason.1))),
            quit: self.quit.clone(),
            limits: VoiceLimits::default(),
        });
        engine.map(|engine| Arc::new(engine) as Arc<dyn SpeechEngine>).map_err(|trouble| failure(trouble, self.memory.as_ref(), choice))
    }
}

fn failure(trouble: VoiceTrouble, memory: &dyn MemoryProbe, choice: &EngineChoice) -> EngineFailure {
    let shortage = if trouble == VoiceTrouble::Memory { check_memory(memory, choice, 0).err() } else { None };
    EngineFailure { trouble, shortage }
}

fn load_in_app(choice: &EngineChoice) -> Result<Arc<dyn SpeechEngine>, EngineFailure> {
    let settings =
        KokoroSettings { model_dir: choice.model_dir.clone(), variant: choice.variant, num_threads: engine_threads(), provider: CPU_PROVIDER.into() };
    match KokoroSpeechEngine::load(&settings) {
        Ok(engine) => Ok(Arc::new(engine)),
        Err(error) => {
            warn!(service = SERVICE, engine_id = %choice.engine_id, error = %error, "The speech library didn't load the voice");
            Err(EngineFailure { trouble: VoiceTrouble::VoiceFiles, shortage: None })
        }
    }
}

/// Unknown memory counts as enough.
fn check_memory(memory: &dyn MemoryProbe, choice: &EngineChoice, freed_bytes: u64) -> Result<(), MemoryShortage> {
    let needed_bytes = choice.memory.needed_bytes;
    let available = memory.free_memory().map(|free| free.with_swap_bytes);
    info!(service = SERVICE, engine_id = choice.engine_id, needed_bytes, available_bytes = available, freed_bytes, "Memory before the speech engine");
    match available.map(|available| available + freed_bytes) {
        Some(available_bytes) if available_bytes < needed_bytes => Err(MemoryShortage { needed_bytes, available_bytes }),
        _ => Ok(()),
    }
}

fn engine_threads() -> u32 {
    threads_for(std::thread::available_parallelism().map_or(MIN_ENGINE_THREADS, usize::from))
}

fn threads_for(logical_cpus: usize) -> u32 {
    let threads = (logical_cpus / 2).clamp(MIN_ENGINE_THREADS, MAX_ENGINE_THREADS);
    u32::try_from(threads).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn engine_threads_are_half_the_cpus_within_limits() {
        assert_eq!([1, 12, 32].map(threads_for), [2, 6, 8]);
    }

    #[test]
    fn a_loss_is_told_whether_it_comes_before_or_after_the_connection() {
        let failure = EngineFailure { trouble: VoiceTrouble::Unknown, shortage: None };
        for is_early in [true, false] {
            let (sender, told) = mpsc::channel();
            let signal = LossSignal::default();
            if is_early {
                signal.tell(failure.clone());
            }
            signal.connect(move |failure| sender.send(failure.trouble).unwrap());
            if !is_early {
                assert!(told.try_recv().is_err());
                signal.tell(failure.clone());
            }
            assert_eq!(told.try_recv(), Ok(VoiceTrouble::Unknown));
        }
    }
}
