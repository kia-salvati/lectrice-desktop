//! Started by the app once per PDF job, with the job on stdin and the answer on stdout. Its limits and its work are the
//! core's (`lectrice-pdf-worker`); this crate only gives the desktop bundle a program of its own.

use std::process::ExitCode;

fn main() -> ExitCode {
    lectrice_pdf_worker::run(std::env::args_os().skip(1))
}
