use std::process::Command;

#[test]
fn the_worker_says_which_build_it_is() {
    let output = Command::new(env!("CARGO_BIN_EXE_lectrice-pdf-worker")).arg("--version").output().unwrap();

    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), env!("CARGO_PKG_VERSION"));
}
