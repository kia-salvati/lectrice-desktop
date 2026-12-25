//! Messages over the program's input and output: `[version][kind][length u32 LE][payload]`. Each kind has a size limit that is
//! checked before anything is reserved for the payload. Neither side believes the other: what doesn't fit is an error, and
//! errors never quote a payload, because it can be a sentence of a book.

use std::fmt;
use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const VERSION: u8 = 1;
/// Ten minutes at 24 kHz. The longest sentence in our test library takes under three.
pub const MAX_CLIP_SAMPLES: usize = 24_000 * 60 * 10;
/// The longest sentence that is sent: it fits a [`Speak`] message with its number and voice.
pub const MAX_TEXT_BYTES: usize = 60 * KIB;
const HEADER_BYTES: usize = 6;
const KIB: usize = 1024;
/// How much of a clip is there twice, as samples and as bytes, while it goes through the pipe.
const COPY_SAMPLES: usize = 16 * KIB;
const NUMBER_BYTES: usize = 4;
const SAMPLE_BYTES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    Load,
    Ready,
    Speak,
    Clip,
    Failed,
}

impl MessageKind {
    const ALL: [Self; 5] = [Self::Load, Self::Ready, Self::Speak, Self::Clip, Self::Failed];

    const fn byte(self) -> u8 {
        match self {
            Self::Load => 1,
            Self::Ready => 2,
            Self::Speak => 3,
            Self::Clip => 4,
            Self::Failed => 5,
        }
    }

    fn from_byte(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.byte() == byte)
    }

    /// The largest payload either side accepts.
    pub const fn max_bytes(self) -> usize {
        match self {
            Self::Load | Self::Speak => 64 * KIB,
            Self::Ready | Self::Failed => 4 * KIB,
            Self::Clip => NUMBER_BYTES + MAX_CLIP_SAMPLES * SAMPLE_BYTES,
        }
    }
}

/// What the voice runs on. The program's file is chosen by it, too: one that speaks on a graphics card is linked to another build
/// of the speech library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Device {
    Cpu,
}

/// Which file of the voice's folder is the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelFile {
    Fp32,
    Int8,
}

/// The first message to the program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Load {
    pub model_dir: String,
    pub model_file: ModelFile,
    pub device: Device,
    pub threads: u32,
}

/// The answer to [`Load`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    pub sample_rate: u32,
    pub voices: u32,
    pub device: Device,
    /// What the system calls the device; empty for the processor.
    pub device_name: String,
}

/// One sentence. `number` comes back with its clip.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Speak {
    pub number: u32,
    pub voice: String,
    pub text: String,
}

impl fmt::Debug for Speak {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Speak").field("number", &self.number).field("voice", &self.voice).field("text_bytes", &self.text.len()).finish()
    }
}

#[derive(Clone, PartialEq)]
pub struct Clip {
    pub number: u32,
    pub samples: Vec<f32>,
}

impl fmt::Debug for Clip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Clip").field("number", &self.number).field("samples", &self.samples.len()).finish()
    }
}

/// Why the program can't do what it was asked, although it works itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailureReason {
    /// A file of the voice is missing or isn't what it should be.
    VoiceFiles,
    UnknownVoice,
    /// The speech library made nothing of the sentence.
    NoSound,
}

/// What failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Task {
    Load,
    Sentence(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    pub task: Task,
    pub reason: FailureReason,
}

/// From the app to the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    Load(Load),
    Speak(Speak),
}

/// From the program to the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Ready(Ready),
    Clip(Clip),
    Failed(Failed),
}

#[derive(Debug)]
pub enum MessageError {
    Io(io::Error),
    /// The other side closed before a message began.
    Closed,
    /// It closed in the middle of one.
    Truncated,
    Version(u8),
    UnexpectedKind(u8),
    TooLarge {
        kind: MessageKind,
        bytes: usize,
    },
    Undecodable(MessageKind),
}

impl fmt::Display for MessageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "pipe: {error}"),
            Self::Closed => f.write_str("closed"),
            Self::Truncated => f.write_str("message cut short"),
            Self::Version(version) => write!(f, "protocol version {version}, expected {VERSION}"),
            Self::UnexpectedKind(kind) => write!(f, "unexpected message kind {kind}"),
            Self::TooLarge { kind, bytes } => write!(f, "{kind:?} message of {bytes} bytes is over its limit"),
            Self::Undecodable(kind) => write!(f, "undecodable {kind:?} message"),
        }
    }
}

impl std::error::Error for MessageError {}

impl From<io::Error> for MessageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub fn write_order(output: &mut dyn Write, order: &Order) -> Result<(), MessageError> {
    match order {
        Order::Load(load) => write_message(output, MessageKind::Load, &encode(MessageKind::Load, load)?),
        Order::Speak(speak) => write_message(output, MessageKind::Speak, &encode(MessageKind::Speak, speak)?),
    }
}

pub fn read_load(input: &mut dyn Read) -> Result<Load, MessageError> {
    let (kind, bytes) = read_header(input, &[MessageKind::Load])?;
    decode(kind, &read_payload(input, bytes)?)
}

/// `Closed` when the app has no more sentences.
pub fn read_speak(input: &mut dyn Read) -> Result<Speak, MessageError> {
    let (kind, bytes) = read_header(input, &[MessageKind::Speak])?;
    decode(kind, &read_payload(input, bytes)?)
}

pub fn write_answer(output: &mut dyn Write, answer: &Answer) -> Result<(), MessageError> {
    match answer {
        Answer::Ready(ready) => write_message(output, MessageKind::Ready, &encode(MessageKind::Ready, ready)?),
        Answer::Clip(clip) => write_clip(output, clip),
        Answer::Failed(failed) => write_message(output, MessageKind::Failed, &encode(MessageKind::Failed, failed)?),
    }
}

/// The next answer: `expected` or a failure. A clip has at most `max_samples`, and each of them is a number.
pub fn read_answer(input: &mut dyn Read, expected: MessageKind, max_samples: usize) -> Result<Answer, MessageError> {
    let (kind, bytes) = read_header(input, &[expected, MessageKind::Failed])?;
    match kind {
        MessageKind::Ready => decode(kind, &read_payload(input, bytes)?).map(Answer::Ready),
        MessageKind::Failed => decode(kind, &read_payload(input, bytes)?).map(Answer::Failed),
        MessageKind::Clip => read_clip(input, bytes, max_samples).map(Answer::Clip),
        MessageKind::Load | MessageKind::Speak => Err(MessageError::UnexpectedKind(kind.byte())),
    }
}

fn write_message(output: &mut dyn Write, kind: MessageKind, payload: &[u8]) -> Result<(), MessageError> {
    write_header(output, kind, payload.len())?;
    output.write_all(payload)?;
    output.flush()?;
    Ok(())
}

fn write_header(output: &mut dyn Write, kind: MessageKind, bytes: usize) -> Result<(), MessageError> {
    let length = u32::try_from(bytes).ok().filter(|_| bytes <= kind.max_bytes()).ok_or(MessageError::TooLarge { kind, bytes })?;
    let mut header = [0; HEADER_BYTES];
    header[0] = VERSION;
    header[1] = kind.byte();
    header[2..].copy_from_slice(&length.to_le_bytes());
    output.write_all(&header)?;
    Ok(())
}

/// The next message's kind and size, which is within the limit of its kind.
fn read_header(input: &mut dyn Read, expected: &[MessageKind]) -> Result<(MessageKind, usize), MessageError> {
    let mut header = [0; HEADER_BYTES];
    let mut filled = 0;
    while filled < HEADER_BYTES {
        match input.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Err(MessageError::Closed),
            Ok(0) => return Err(MessageError::Truncated),
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    if header[0] != VERSION {
        return Err(MessageError::Version(header[0]));
    }
    let kind = MessageKind::from_byte(header[1]).filter(|kind| expected.contains(kind)).ok_or(MessageError::UnexpectedKind(header[1]))?;
    let bytes = usize::try_from(u32::from_le_bytes([header[2], header[3], header[4], header[5]])).unwrap_or(usize::MAX);
    if bytes > kind.max_bytes() { Err(MessageError::TooLarge { kind, bytes }) } else { Ok((kind, bytes)) }
}

fn read_payload(input: &mut dyn Read, bytes: usize) -> Result<Vec<u8>, MessageError> {
    let mut payload = vec![0; bytes];
    read_all(input, &mut payload)?;
    Ok(payload)
}

fn read_all(input: &mut dyn Read, buffer: &mut [u8]) -> Result<(), MessageError> {
    input.read_exact(buffer).map_err(|error| if error.kind() == io::ErrorKind::UnexpectedEof { MessageError::Truncated } else { error.into() })
}

fn encode<T: Serialize>(kind: MessageKind, message: &T) -> Result<Vec<u8>, MessageError> {
    postcard::to_stdvec(message).map_err(|_| MessageError::Undecodable(kind))
}

/// The whole payload is the message: what is left over means the sides don't understand each other.
fn decode<T: DeserializeOwned>(kind: MessageKind, payload: &[u8]) -> Result<T, MessageError> {
    match postcard::take_from_bytes(payload) {
        Ok((message, [])) => Ok(message),
        _ => Err(MessageError::Undecodable(kind)),
    }
}

fn write_clip(output: &mut dyn Write, clip: &Clip) -> Result<(), MessageError> {
    write_header(output, MessageKind::Clip, NUMBER_BYTES + clip.samples.len() * SAMPLE_BYTES)?;
    output.write_all(&clip.number.to_le_bytes())?;
    let mut block = Vec::with_capacity(COPY_SAMPLES.min(clip.samples.len()) * SAMPLE_BYTES);
    for samples in clip.samples.chunks(COPY_SAMPLES) {
        block.clear();
        block.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        output.write_all(&block)?;
    }
    output.flush()?;
    Ok(())
}

fn read_clip(input: &mut dyn Read, bytes: usize, max_samples: usize) -> Result<Clip, MessageError> {
    let kind = MessageKind::Clip;
    let samples_bytes = bytes.checked_sub(NUMBER_BYTES).filter(|bytes| bytes.is_multiple_of(SAMPLE_BYTES)).ok_or(MessageError::Undecodable(kind))?;
    let count = samples_bytes / SAMPLE_BYTES;
    if count > max_samples {
        return Err(MessageError::TooLarge { kind, bytes });
    }
    let mut number = [0; NUMBER_BYTES];
    read_all(input, &mut number)?;
    let mut samples = Vec::with_capacity(count);
    let mut block = vec![0; count.min(COPY_SAMPLES) * SAMPLE_BYTES];
    while samples.len() < count {
        let block = &mut block[..(count - samples.len()).min(COPY_SAMPLES) * SAMPLE_BYTES];
        read_all(input, block)?;
        samples.extend(block.as_chunks::<SAMPLE_BYTES>().0.iter().map(|sample| f32::from_le_bytes(*sample)));
    }
    if samples.iter().all(|sample| sample.is_finite()) {
        Ok(Clip { number: u32::from_le_bytes(number), samples })
    } else {
        Err(MessageError::Undecodable(kind))
    }
}

#[cfg(test)]
mod tests;
