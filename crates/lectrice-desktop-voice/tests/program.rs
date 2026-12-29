//! The real program from outside: its command line, what it does with noise, and what it does to itself.

use std::io::Write;
use std::process::{Command, Stdio};

const PROGRAM: &str = env!("CARGO_BIN_EXE_lectrice-voice");

fn command(args: &[&str]) -> Command {
    let mut command = Command::new(PROGRAM);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    command
}

/// What it printed and its exit code, after `input` and the end of its input.
fn run(args: &[&str], input: &[u8]) -> (Vec<u8>, Option<i32>) {
    let mut child = command(args).spawn().unwrap();
    // It may have ended before it read anything.
    let _ = child.stdin.take().unwrap().write_all(input);
    let output = child.wait_with_output().unwrap();
    (output.stdout, output.status.code())
}

fn own_id() -> String {
    std::process::id().to_string()
}

#[test]
fn it_says_which_build_it_is() {
    let (printed, code) = run(&["--version"], b"");
    assert_eq!((String::from_utf8(printed).unwrap().trim(), code), (env!("CARGO_PKG_VERSION"), Some(0)));
}

#[test]
fn without_a_parent_it_does_nothing() {
    for args in [&[][..], &["--parent-pid"], &["--parent-pid", "x"], &["/some/folder"]] {
        assert_eq!(run(args, b""), (vec![], Some(2)), "{args:?}");
    }
    assert_eq!(run(&["--parent-pid", "1"], b""), (vec![], Some(3)), "not the process that started it");
}

#[test]
fn noise_ends_it_without_an_answer() {
    let parent = own_id();
    for noise in [&b""[..], b"GET / HTTP/1.1\r\n\r\n", &[1, 1, 255, 255, 255, 255], &[1, 3, 0, 0, 0, 0], &[1, 1, 4, 0, 0, 0, 9, 9, 9, 9]] {
        assert_eq!(run(&["--parent-pid", &parent], noise), (vec![], Some(4)), "{noise:?}");
    }
}

#[test]
fn a_folder_without_a_voice_is_answered_and_ends_it() {
    use lectrice_desktop_voice::protocol::{Answer, Device, Failed, FailureReason, Load, MessageKind, ModelFile, Order, Task, read_answer, write_order};
    let folder = tempfile::tempdir().unwrap();
    let load = Load { model_dir: folder.path().to_str().unwrap().into(), model_file: ModelFile::Int8, device: Device::Cpu, threads: 2 };
    let mut order = Vec::new();
    write_order(&mut order, &Order::Load(load)).unwrap();

    let (printed, code) = run(&["--parent-pid", &own_id()], &order);

    let answer = read_answer(&mut printed.as_slice(), MessageKind::Ready, 0).unwrap();
    assert_eq!(answer, Answer::Failed(Failed { task: Task::Load, reason: FailureReason::VoiceFiles }));
    assert_eq!(code, Some(0));
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;
    use std::io::Read;
    use std::path::Path;
    use std::process::Child;
    use std::time::{Duration, Instant};

    use super::*;

    const SOON: Duration = Duration::from_secs(5);

    fn end(mut child: Child) {
        let _ = child.kill();
        let _ = child.wait();
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + SOON;
        while !done() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn it_shuts_itself_in_before_it_reads_an_order() {
        let child = command(&["--parent-pid", &own_id()]).spawn().unwrap();
        let process = Path::new("/proc").join(child.id().to_string());

        // Its last step but one; nobody else may look into it from then on.
        wait_until("it stays open to others", || fs::read(process.join("environ")).is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied));
        wait_until("it can write files", || limit(&process, "Max file size") == ["0", "0"]);

        assert_eq!(limit(&process, "Max core file size"), ["0", "0"]);
        assert_eq!(fs::read_to_string(process.join("oom_score_adj")).unwrap().trim(), "1000", "the first to go when memory runs out");
        end(child);
    }

    fn limit(process: &Path, name: &str) -> Vec<String> {
        let limits = fs::read_to_string(process.join("limits")).unwrap();
        let line = limits.lines().find_map(|line| line.strip_prefix(name)).unwrap();
        line.split_whitespace().take(2).map(str::to_string).collect()
    }

    /// Handle 9 is the only way left to the test's pipe; when the program closes it, the test reads the end.
    #[test]
    fn it_closes_what_the_app_left_open() {
        let (mut left_open, handle) = std::io::pipe().unwrap();
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exec 9>&2 2>/dev/null; exec \"$0\" \"$@\"", PROGRAM, "--parent-pid", &own_id()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(handle)
            .spawn()
            .unwrap();

        let mut rest = Vec::new();
        left_open.read_to_end(&mut rest).unwrap();

        assert!(rest.is_empty());
        assert_eq!(child.try_wait().unwrap(), None, "it still runs, so it closed the handle itself");
        end(child);
    }

    /// Its input stays open here, so only the end of the app can end it.
    #[test]
    fn it_ends_with_the_app() {
        let (input, _kept_open) = std::io::pipe().unwrap();
        let mut app = Command::new("/bin/sh")
            .args(["-c", "exec 3<&0; \"$0\" --parent-pid $$ <&3 >/dev/null 2>&1 & echo $!; exec sleep 60", PROGRAM])
            .stdin(input)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut id = [0; 32];
        let read = app.stdout.as_mut().unwrap().read(&mut id).unwrap();
        let program = Path::new("/proc").join(std::str::from_utf8(&id[..read]).unwrap().trim());
        wait_until("the program doesn't start", || fs::read(program.join("oom_score_adj")).is_ok_and(|score| score.starts_with(b"1000")));
        wait_until("it isn't shut in", || limit(&program, "Max file size") == ["0", "0"]);
        std::thread::sleep(Duration::from_millis(100));
        assert!(program.exists());

        app.kill().unwrap();
        app.wait().unwrap();

        wait_until("the program outlives the app", || !program.exists());
    }
}
