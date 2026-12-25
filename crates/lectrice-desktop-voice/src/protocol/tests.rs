use super::*;

const NO_LIMIT: usize = usize::MAX;

fn load() -> Load {
    Load { model_dir: "/voices/ä b".into(), model_file: ModelFile::Int8, device: Device::Cpu, threads: 8 }
}

fn speak() -> Speak {
    Speak { number: 7, voice: "af_heart".into(), text: "A \"paper\"\nboat, 3 €. \u{0}".into() }
}

fn wire_of(answer: &Answer) -> Vec<u8> {
    let mut wire = Vec::new();
    write_answer(&mut wire, answer).unwrap();
    wire
}

fn read(wire: &[u8], expected: MessageKind) -> Result<Answer, MessageError> {
    read_answer(&mut &*wire, expected, NO_LIMIT)
}

fn header(kind: MessageKind, bytes: u32) -> Vec<u8> {
    let mut header = vec![VERSION, kind.byte()];
    header.extend_from_slice(&bytes.to_le_bytes());
    header
}

fn clip(samples: &[f32]) -> Answer {
    Answer::Clip(Clip { number: 7, samples: samples.to_vec() })
}

#[test]
fn every_message_arrives_as_it_was_sent() {
    let mut wire = Vec::new();
    write_order(&mut wire, &Order::Load(load())).unwrap();
    write_order(&mut wire, &Order::Speak(speak())).unwrap();
    let mut wire = wire.as_slice();
    assert_eq!(read_load(&mut wire).unwrap(), load());
    assert_eq!(read_speak(&mut wire).unwrap(), speak());
    assert!(matches!(read_speak(&mut wire), Err(MessageError::Closed)));

    let ready = Answer::Ready(Ready { sample_rate: 24_000, voices: 54, device: Device::Cpu, device_name: String::new() });
    assert_eq!(read(&wire_of(&ready), MessageKind::Ready).unwrap(), ready);
    let longer_than_a_block: Vec<f32> = (0..COPY_SAMPLES * 2 + 3).map(|index| index as f32).collect();
    for answer in [clip(&[]), clip(&[0.5, -1.0, f32::MIN_POSITIVE]), clip(&longer_than_a_block)] {
        assert_eq!(read(&wire_of(&answer), MessageKind::Clip).unwrap(), answer);
    }
    for task in [Task::Load, Task::Sentence(9)] {
        let failed = Answer::Failed(Failed { task, reason: FailureReason::NoSound });
        assert_eq!(read(&wire_of(&failed), MessageKind::Clip).unwrap(), failed, "a failure can come instead of any answer");
    }
}

#[test]
fn another_version_and_unknown_or_unexpected_kinds_are_refused() {
    let mut wire = wire_of(&clip(&[0.5]));
    assert!(matches!(read(&wire, MessageKind::Ready), Err(MessageError::UnexpectedKind(4))));
    wire[1] = 77;
    assert!(matches!(read(&wire, MessageKind::Clip), Err(MessageError::UnexpectedKind(77))));
    wire[0] = VERSION + 1;
    assert!(matches!(read(&wire, MessageKind::Clip), Err(MessageError::Version(version)) if version == VERSION + 1));
    let mut order = Vec::new();
    write_order(&mut order, &Order::Speak(speak())).unwrap();
    assert!(matches!(read_load(&mut order.as_slice()), Err(MessageError::UnexpectedKind(3))));
    assert!(matches!(read(&order, MessageKind::Clip), Err(MessageError::UnexpectedKind(3))), "the program doesn't give orders");
}

/// Nothing follows the header: a reader that believed the length would wait, or reserve it.
#[test]
fn a_length_over_its_limit_is_refused_before_the_payload_is_read() {
    for kind in MessageKind::ALL {
        let over = u32::try_from(kind.max_bytes() + 1).unwrap();
        for bytes in [over, u32::MAX] {
            let wire = header(kind, bytes);
            let refused = match kind {
                MessageKind::Load => read_load(&mut wire.as_slice()).map(drop),
                MessageKind::Speak => read_speak(&mut wire.as_slice()).map(drop),
                _ => read(&wire, kind).map(drop),
            };
            assert!(matches!(refused, Err(MessageError::TooLarge { kind: found, .. }) if found == kind), "{kind:?} {bytes}");
        }
    }
}

#[test]
fn a_clip_longer_than_the_sentence_allows_is_refused() {
    let wire = wire_of(&clip(&[0.0; 10]));
    assert!(read_answer(&mut wire.as_slice(), MessageKind::Clip, 10).is_ok());
    assert!(matches!(read_answer(&mut wire.as_slice(), MessageKind::Clip, 9), Err(MessageError::TooLarge { bytes: 44, .. })));
    let failed = wire_of(&Answer::Failed(Failed { task: Task::Load, reason: FailureReason::VoiceFiles }));
    assert!(read_answer(&mut failed.as_slice(), MessageKind::Ready, 0).is_ok(), "the clip's limit is no one else's");
}

#[test]
fn half_messages_are_errors() {
    let wire = wire_of(&clip(&[0.5; 100]));
    for length in 1..wire.len() {
        assert!(matches!(read(&wire[..length], MessageKind::Clip), Err(MessageError::Truncated)), "{length} bytes");
    }
}

#[test]
fn a_header_that_claims_more_than_comes_is_an_error() {
    let claimed = u32::try_from(MessageKind::Clip.max_bytes()).unwrap();
    let mut wire = header(MessageKind::Clip, claimed);
    wire.extend_from_slice(&[0; 8]);
    assert!(matches!(read(&wire, MessageKind::Clip), Err(MessageError::Truncated)));
}

#[test]
fn samples_that_are_no_numbers_or_not_whole_are_refused() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(matches!(read(&wire_of(&clip(&[0.5, bad, 0.5])), MessageKind::Clip), Err(MessageError::Undecodable(MessageKind::Clip))), "{bad}");
    }
    for bytes in [0, 3, 4 + 1, 4 + 7] {
        let mut wire = header(MessageKind::Clip, bytes);
        wire.resize(wire.len() + bytes as usize, 0);
        assert!(matches!(read(&wire, MessageKind::Clip), Err(MessageError::Undecodable(MessageKind::Clip))), "{bytes} bytes");
    }
}

#[test]
fn a_payload_with_something_left_over_is_refused() {
    let mut wire = Vec::new();
    write_order(&mut wire, &Order::Load(load())).unwrap();
    wire.push(0);
    let bytes = u32::try_from(wire.len() - HEADER_BYTES).unwrap();
    wire[2..HEADER_BYTES].copy_from_slice(&bytes.to_le_bytes());
    assert!(matches!(read_load(&mut wire.as_slice()), Err(MessageError::Undecodable(MessageKind::Load))));
}

#[test]
fn a_text_too_long_for_a_message_is_not_sent() {
    let long = Speak { text: "a".repeat(MessageKind::Speak.max_bytes()), ..speak() };
    let mut wire = Vec::new();
    assert!(matches!(write_order(&mut wire, &Order::Speak(long)), Err(MessageError::TooLarge { .. })));
    assert!(wire.is_empty());
}

/// Every single changed byte of a message, and pure noise: an answer or an error, never a panic, a long wait or much memory.
#[test]
fn noise_never_panics() {
    let mut orders = Vec::new();
    write_order(&mut orders, &Order::Speak(speak())).unwrap();
    let ready = wire_of(&Answer::Ready(Ready { sample_rate: 24_000, voices: 54, device: Device::Cpu, device_name: "x".into() }));
    for wire in [orders, ready, wire_of(&clip(&[0.5; 3]))] {
        for at in 0..wire.len() {
            for value in 0..=u8::MAX {
                let mut changed = wire.clone();
                changed[at] = value;
                for kind in [MessageKind::Ready, MessageKind::Clip] {
                    let _ = read(&changed, kind);
                }
                let _ = (read_load(&mut changed.as_slice()), read_speak(&mut changed.as_slice()));
            }
        }
    }
    let mut seed = 1_u32;
    for _ in 0..20_000 {
        let noise: Vec<u8> = (0..40)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        let mut wire = header(MessageKind::Speak, 40);
        wire.extend(noise);
        let _ = read_speak(&mut wire.as_slice());
    }
}

#[test]
fn neither_an_error_nor_a_debug_line_shows_the_text() {
    let secret = Speak { number: 1, voice: "af_heart".into(), text: "marmalade".into() };
    assert!(!format!("{secret:?}").contains("marmalade"));
    let mut wire = Vec::new();
    write_order(&mut wire, &Order::Speak(secret)).unwrap();
    for length in 1..wire.len() {
        let error = read_speak(&mut &wire[..length]).unwrap_err();
        assert!(!format!("{error} {error:?}").contains("marmalade"));
    }
    let undecodable = read_load(&mut [header(MessageKind::Load, 9), b"marmalade".to_vec()].concat().as_slice()).unwrap_err();
    assert!(!format!("{undecodable} {undecodable:?}").contains("marmalade"));
}
