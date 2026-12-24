//! Started by the app once per PDF job, with the job on stdin and the answer on stdout. Its limits and its work are the
//! core's (`lectrice-pdf-worker`); this crate only gives the desktop bundle a program of its own.

use std::process::ExitCode;

/// How the app finds out whether this program is of its own build (`composition/worker_build.rs`).
const VERSION_FLAG: &str = "--version";

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_some_and(|flag| flag == VERSION_FLAG) {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    lectrice_pdf_worker::run(args)
}
