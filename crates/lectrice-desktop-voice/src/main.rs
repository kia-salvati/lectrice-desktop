use std::process::ExitCode;

fn main() -> ExitCode {
    lectrice_desktop_voice::program::run(std::env::args_os().skip(1))
}
