//! Speaks the messages of `lectrice-voice` and breaks as it is told by the "voice's folder": its file `lives` has a line for each
//! start (`works` when there is none left). `starts` in the same folder notes the process ids. It is of this build and has as many
//! voices as the real one, so the app itself takes it, too. A life `hang-at WORD` works, but hangs at a sentence with that word, and
//! leaves the file `hangs` when it does.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::abort;
use std::time::Duration;

use lectrice_desktop_voice::flags;
use lectrice_desktop_voice::protocol::{Answer, Clip, Ready, read_load, read_speak, write_answer};

const SAMPLE_RATE: u32 = 24_000;
const VOICES: u32 = 28;
const TEN_SECONDS: usize = SAMPLE_RATE as usize * 10;
const FOREVER: Duration = Duration::from_secs(600);
const HANG_AT: &str = "hang-at ";

fn main() {
    if std::env::args().nth(1).as_deref() == Some(flags::VERSION) {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    let Ok(load) = read_load(&mut input) else { return };
    let folder = Path::new(&load.model_dir);
    let life = next_life(folder);
    match life.as_str() {
        "abort-in-load" => abort(),
        "hang-in-load" => std::thread::sleep(FOREVER),
        _ => {}
    }
    write_answer(&mut output, &Answer::Ready(Ready { sample_rate: SAMPLE_RATE, voices: VOICES, device: load.device, device_name: String::new() })).unwrap();
    while let Ok(speak) = read_speak(&mut input) {
        match life.as_str() {
            "abort-in-sentence" => abort(),
            "hang-in-sentence" => std::thread::sleep(FOREVER),
            "half-a-clip" => {
                output.write_all(&[1, 4, 200, 0, 0, 0, 1, 2, 3]).unwrap();
                output.flush().unwrap();
                abort();
            }
            _ if life.strip_prefix(HANG_AT).is_some_and(|word| speak.text.contains(word)) => {
                fs::write(folder.join("hangs"), "").unwrap();
                std::thread::sleep(FOREVER);
            }
            _ => {}
        }
        let samples = if life == "ten-seconds" { TEN_SECONDS } else { speak.text.len() };
        write_answer(&mut output, &Answer::Clip(Clip { number: speak.number, samples: vec![0.5; samples] })).unwrap();
    }
}

/// One start at a time, so nobody else changes the files meanwhile.
fn next_life(folder: &Path) -> String {
    let mut starts = fs::OpenOptions::new().create(true).append(true).open(folder.join("starts")).unwrap();
    writeln!(starts, "{}", std::process::id()).unwrap();
    let nth = fs::read_to_string(folder.join("starts")).unwrap().lines().count();
    let lives = fs::read_to_string(folder.join("lives")).unwrap_or_default();
    lives.lines().nth(nth - 1).unwrap_or("works").to_string()
}
