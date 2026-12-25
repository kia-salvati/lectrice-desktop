//! The program: shuts itself in, loads the voice that the first message names, and then makes one clip per order until the app
//! closes its input. It never writes a word of a sentence anywhere but into the clip's sound.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use lectrice_domain::{AppResult, ErrorName, SpeechEngine, SpeechRequest, VoiceId};
use lectrice_infra::{KokoroSettings, KokoroSpeechEngine, KokoroVariant};

use crate::confine;
use crate::flags;
use crate::protocol::{
    Answer, Clip, Device, Failed, FailureReason, Load, MAX_CLIP_SAMPLES, MessageError, ModelFile, Ready, Speak, Task, read_load, read_speak, write_answer,
};

const CPU_PROVIDER: &str = "cpu";
const USAGE: &str = "usage: lectrice-voice --parent-pid <n> (the orders come on stdin)";

/// Exit codes the app's log shows.
mod exit {
    pub const USAGE: u8 = 2;
    pub const NOT_CONFINED: u8 = 3;
    pub const PIPE: u8 = 4;
}

/// The arguments after the program name; the orders on stdin, the answers on stdout.
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode {
    confine::close_inherited_handles();
    let args: Vec<OsString> = args.into_iter().collect();
    if args == [flags::VERSION] {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let Some(parent) = parent_of(&args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(exit::USAGE);
    };
    if let Err(error) = confine::confine(parent) {
        eprintln!("cannot set the limits: {error}");
        return ExitCode::from(exit::NOT_CONFINED);
    }
    match serve(&load_kokoro, &mut std::io::stdin().lock(), &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(exit::PIPE)
        }
    }
}

fn parent_of(args: &[OsString]) -> Option<u32> {
    match args {
        [flag, parent] if flag == flags::PARENT => parent.to_str()?.parse().ok(),
        _ => None,
    }
}

type LoadEngine<'a> = &'a dyn Fn(&Load) -> AppResult<Box<dyn SpeechEngine>>;

/// The silence between the parts of a sentence and everything else about the sound is the core's adapter's business, so a clip is
/// the same whether it is made here or in the app.
fn load_kokoro(load: &Load) -> AppResult<Box<dyn SpeechEngine>> {
    let provider = match load.device {
        Device::Cpu => CPU_PROVIDER,
    };
    let variant = match load.model_file {
        ModelFile::Fp32 => KokoroVariant::Fp32,
        ModelFile::Int8 => KokoroVariant::Int8,
    };
    let settings = KokoroSettings { model_dir: PathBuf::from(&load.model_dir), variant, num_threads: load.threads, provider: provider.into() };
    Ok(Box::new(KokoroSpeechEngine::load(&settings)?))
}

fn serve(load_engine: LoadEngine<'_>, input: &mut dyn Read, output: &mut dyn Write) -> Result<(), MessageError> {
    let load = read_load(input)?;
    // What isn't noticed about the files here ends the process inside the speech library.
    let Ok(engine) = load_engine(&load) else {
        return write_answer(output, &Answer::Failed(Failed { task: Task::Load, reason: FailureReason::VoiceFiles }));
    };
    let voices = u32::try_from(engine.voices().len()).unwrap_or(u32::MAX);
    write_answer(output, &Answer::Ready(Ready { sample_rate: engine.sample_rate(), voices, device: load.device, device_name: String::new() }))?;
    loop {
        match read_speak(input) {
            Ok(speak) => write_answer(output, &answer_to(engine.as_ref(), speak))?,
            Err(MessageError::Closed) => return Ok(()),
            Err(error) => return Err(error),
        }
    }
}

fn answer_to(engine: &dyn SpeechEngine, Speak { number, voice, text }: Speak) -> Answer {
    let failed = |reason| Answer::Failed(Failed { task: Task::Sentence(number), reason });
    match engine.synthesize(SpeechRequest { text, voice_id: VoiceId::new(voice) }) {
        Ok(audio) if audio.samples.len() <= MAX_CLIP_SAMPLES => Answer::Clip(Clip { number, samples: audio.samples }),
        Err(error) if error.primary() == ErrorName::VoiceUnknown => failed(FailureReason::UnknownVoice),
        _ => failed(FailureReason::NoSound),
    }
}

#[cfg(test)]
mod tests {
    use lectrice_domain::{AppError, Audio, Voice};

    use super::*;
    use crate::protocol::{MessageKind, Order, read_answer, write_order};

    const SAMPLE_RATE: u32 = 24_000;
    const SPEAKS: &str = "speaks";

    /// One sample per byte of the text.
    struct Counter;

    impl SpeechEngine for Counter {
        fn id(&self) -> &str {
            "counter"
        }

        fn voices(&self) -> Vec<Voice> {
            Vec::new()
        }

        fn sample_rate(&self) -> u32 {
            SAMPLE_RATE
        }

        fn synthesize(&self, request: SpeechRequest) -> AppResult<Audio> {
            match (request.voice_id.as_str(), request.text.as_str()) {
                (SPEAKS, "too long") => Ok(Audio { samples: vec![0.0; MAX_CLIP_SAMPLES + 1], sample_rate: SAMPLE_RATE }),
                (SPEAKS, "") => Err(AppError::new(ErrorName::SpeechSynthesisFailed)),
                (SPEAKS, text) => Ok(Audio { samples: vec![0.5; text.len()], sample_rate: SAMPLE_RATE }),
                _ => Err(AppError::new(ErrorName::VoiceUnknown)),
            }
        }
    }

    fn load() -> Order {
        Order::Load(Load { model_dir: "/voice".into(), model_file: ModelFile::Fp32, device: Device::Cpu, threads: 2 })
    }

    fn speak(number: u32, voice: &str, text: &str) -> Order {
        Order::Speak(Speak { number, voice: voice.into(), text: text.into() })
    }

    /// What the program writes for these orders, with an engine that loads or doesn't.
    fn answers(orders: &[Order], loads: bool) -> (Vec<u8>, Result<(), MessageError>) {
        let mut input = Vec::new();
        orders.iter().for_each(|order| write_order(&mut input, order).unwrap());
        let mut output = Vec::new();
        let load_engine =
            |_: &Load| if loads { Ok(Box::new(Counter) as Box<dyn SpeechEngine>) } else { Err(AppError::new(ErrorName::SpeechEngineUnavailable)) };
        let served = serve(&load_engine, &mut input.as_slice(), &mut output);
        (output, served)
    }

    #[test]
    fn it_answers_each_sentence_with_its_own_number() {
        let orders = [load(), speak(3, SPEAKS, "four"), speak(4, "nobody", "four"), speak(5, SPEAKS, ""), speak(6, SPEAKS, "too long"), speak(7, SPEAKS, "ab")];

        let (output, served) = answers(&orders, true);

        served.unwrap();
        let mut output = output.as_slice();
        let ready = Answer::Ready(Ready { sample_rate: SAMPLE_RATE, voices: 0, device: Device::Cpu, device_name: String::new() });
        assert_eq!(read_answer(&mut output, MessageKind::Ready, 0).unwrap(), ready);
        let failed = |number, reason| Answer::Failed(Failed { task: Task::Sentence(number), reason });
        for expected in [
            Answer::Clip(Clip { number: 3, samples: vec![0.5; 4] }),
            failed(4, FailureReason::UnknownVoice),
            failed(5, FailureReason::NoSound),
            failed(6, FailureReason::NoSound),
            Answer::Clip(Clip { number: 7, samples: vec![0.5; 2] }),
        ] {
            assert_eq!(read_answer(&mut output, MessageKind::Clip, 100).unwrap(), expected);
        }
        assert!(output.is_empty());
    }

    #[test]
    fn a_voice_that_cant_be_loaded_is_said_and_ends_the_program() {
        let (output, served) = answers(&[load(), speak(1, SPEAKS, "four")], false);

        served.unwrap();
        let mut output = output.as_slice();
        let failed = Answer::Failed(Failed { task: Task::Load, reason: FailureReason::VoiceFiles });
        assert_eq!(read_answer(&mut output, MessageKind::Ready, 0).unwrap(), failed);
        assert!(output.is_empty());
    }

    #[test]
    fn orders_out_of_turn_end_the_program() {
        let (output, served) = answers(&[speak(1, SPEAKS, "four")], true);
        assert!(output.is_empty() && matches!(served, Err(MessageError::UnexpectedKind(_))));

        let (_, served) = answers(&[load(), load()], true);
        assert!(matches!(served, Err(MessageError::UnexpectedKind(_))));
    }

    #[test]
    fn only_the_parent_is_taken_from_the_command_line() {
        let parent = |args: &[&str]| parent_of(&args.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(parent(&[flags::PARENT, "42"]), Some(42));
        for broken in [&[][..], &[flags::PARENT], &[flags::PARENT, "x"], &["--other", "42"], &[flags::PARENT, "42", "more"]] {
            assert_eq!(parent(broken), None, "{broken:?}");
        }
    }
}
