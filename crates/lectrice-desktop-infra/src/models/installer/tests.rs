//! The state machine against a fake source and fake free space, with a tiny fake archive (no network, no model).
//! [`over_http`] goes through the real HTTP client against a local server.

mod over_http;

use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use super::*;
use crate::models::source::{Answer, ModelStream, NetworkFault, Opened, SourceError};
use crate::models::test_fixtures::{BUNDLE_ID, Extra, FakeBundleFiles, fake_archive, manifest_for, write_archive};

const CHUNK_BYTES: usize = 4096;
const WAIT: Duration = Duration::from_secs(10);
const TRIES: usize = 8;
const PLENTY_OF_SPACE: u64 = u64::MAX / 2;
/// Long enough that a test acts during the wait.
const LONG_RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
enum Plan {
    Serve,
    IgnoreRange,
    /// Sends this many bytes from the offset, then the connection drops.
    CutAfter(usize),
    /// Every byte flipped.
    Corrupt,
    Status(u16),
    NetworkDown,
}

struct FakeSource {
    archive: Vec<u8>,
    plans: Mutex<VecDeque<Plan>>,
    offsets: Mutex<Vec<u64>>,
}

impl FakeSource {
    fn new(archive: Vec<u8>, plans: &[Plan]) -> Arc<Self> {
        Arc::new(Self { archive, plans: Mutex::new(plans.iter().copied().collect()), offsets: Mutex::default() })
    }

    fn offsets(&self) -> Vec<u64> {
        self.offsets.lock().unwrap().clone()
    }
}

impl ModelSource for FakeSource {
    fn open(&self, _url: &str, offset: u64) -> Result<Opened, SourceError> {
        self.offsets.lock().unwrap().push(offset);
        let plan = self.plans.lock().unwrap().pop_front().unwrap_or(Plan::Serve);
        let from = usize::try_from(offset).unwrap();
        let (resumed, mut bytes, cut) = match plan {
            Plan::Serve => (true, self.archive[from..].to_vec(), false),
            Plan::IgnoreRange => (false, self.archive.clone(), false),
            Plan::CutAfter(sent) => (true, self.archive[from..from + sent].to_vec(), true),
            Plan::Corrupt => (true, self.archive[from..].iter().map(|byte| !byte).collect(), false),
            Plan::Status(code) => return Err(SourceError::Status { code }),
            Plan::NetworkDown => return Err(network(NetworkFault::Unreachable)),
        };
        let chunks = bytes.chunks(CHUNK_BYTES).map(<[u8]>::to_vec).collect();
        bytes.clear();
        let answer = Answer { status: if resumed { 206 } else { 200 }, content_length: None, file_bytes: None, protocol: "fake".into() };
        Ok(Opened { resumed, answer, stream: Box::new(FakeStream { chunks, cut }) })
    }
}

fn network(fault: NetworkFault) -> SourceError {
    SourceError::Network { fault, os_error: None, detail: "fake".into() }
}

struct FakeStream {
    chunks: VecDeque<Vec<u8>>,
    cut: bool,
}

impl ModelStream for FakeStream {
    fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, SourceError> {
        match self.chunks.pop_front() {
            Some(chunk) => Ok(Some(chunk)),
            None if self.cut => Err(network(NetworkFault::Cut)),
            None => Ok(None),
        }
    }
}

struct FakeSpace(AtomicU64);

impl FreeSpace for FakeSpace {
    fn available_bytes(&self, _path: &Path) -> AppResult<u64> {
        Ok(self.0.load(Ordering::SeqCst))
    }
}

struct Recorder {
    states: Mutex<Sender<InstallState>>,
    installed: Mutex<Vec<String>>,
}

impl InstallObserver for Recorder {
    fn state_changed(&self, state: &InstallState) {
        let _ = self.states.lock().unwrap().send(state.clone());
    }

    fn installed(&self, bundle_id: &str) {
        self.installed.lock().unwrap().push(bundle_id.to_string());
    }
}

struct Setup {
    root: tempfile::TempDir,
    installer: ModelInstaller,
    source: Arc<FakeSource>,
    recorder: Arc<Recorder>,
    states: Receiver<InstallState>,
    store: Arc<BundleStore>,
    manifest: Manifest,
}

impl Setup {
    fn new(plans: &[Plan]) -> Self {
        Self::with(fake_archive(&[]), plans, PLENTY_OF_SPACE, Duration::from_millis(1))
    }

    fn with(archive: Vec<u8>, plans: &[Plan], free: u64, retry: Duration) -> Self {
        let root = tempfile::tempdir().unwrap();
        Self::in_folder(root, archive, plans, free, retry)
    }

    fn in_folder(root: tempfile::TempDir, archive: Vec<u8>, plans: &[Plan], free: u64, retry: Duration) -> Self {
        let manifest = manifest_for(&archive);
        let store = Arc::new(BundleStore::new(root.path().join("models")));
        fs::create_dir_all(store.root()).unwrap();
        let source = FakeSource::new(archive, plans);
        let (sender, states) = channel();
        let recorder = Arc::new(Recorder { states: Mutex::new(sender), installed: Mutex::default() });
        let settings = InstallerSettings {
            first_retry_delay: retry,
            max_retry_delay: retry,
            progress_interval: Duration::ZERO,
            estimate_after: Duration::ZERO,
            ..InstallerSettings::default()
        };
        let installer = ModelInstaller::new(InstallerDeps {
            manifest: manifest.clone(),
            store: store.clone(),
            source: source.clone(),
            space: Arc::new(FakeSpace(AtomicU64::new(free))),
            observer: recorder.clone(),
            settings,
        })
        .unwrap();
        Self { root, installer, source, recorder, states, store, manifest }
    }

    fn bundle(&self) -> &Bundle {
        &self.manifest.bundles[0]
    }

    /// Every state up to the first that matches.
    fn until(&self, done: impl Fn(&InstallState) -> bool) -> Vec<InstallState> {
        let mut seen = Vec::new();
        loop {
            let state = self.states.recv_timeout(WAIT).unwrap_or_else(|_| panic!("timed out; saw {seen:?}"));
            let matched = done(&state);
            seen.push(state);
            if matched {
                return seen;
            }
        }
    }

    fn until_settled(&self) -> Vec<InstallState> {
        self.until(|state| matches!(state, InstallState::Idle | InstallState::Failed { .. } | InstallState::NoSpace { .. }))
    }

    fn installed(&self) -> Vec<String> {
        self.recorder.installed.lock().unwrap().clone()
    }

    fn assert_installed(&self, source: InstallSource) {
        assert_eq!(self.installed(), [BUNDLE_ID]);
        assert_eq!(self.store.installed(self.bundle()).map(|record| record.source), Some(source));
        assert!(self.store.bundle_dir(BUNDLE_ID).join("model.onnx").is_file());
        assert_eq!(self.store.partial_bytes(BUNDLE_ID), 0);
        assert_eq!(self.installer.state(), InstallState::Idle);
    }
}

fn failed_with(states: &[InstallState]) -> Option<ErrorName> {
    match states.last() {
        Some(InstallState::Failed { error, .. }) => Some(*error),
        _ => None,
    }
}

#[test]
fn downloads_checks_unpacks_and_installs() {
    let setup = Setup::new(&[]);

    setup.installer.download(BUNDLE_ID).unwrap();
    let states = setup.until_settled();

    setup.assert_installed(InstallSource::Download);
    assert!(matches!(states[0], InstallState::Starting { bytes_done: 0, .. }));
    assert!(states.iter().any(|state| matches!(state, InstallState::Downloading { retrying: false, bytes_per_second: Some(_), .. })));
    assert!(states.iter().any(|state| matches!(state, InstallState::Unpacking { source: InstallSource::Download, .. })));
    assert_eq!(setup.source.offsets(), [0]);
}

#[test]
fn a_cut_resumes_where_it_stopped() {
    let setup = Setup::new(&[Plan::CutAfter(10_000)]);

    setup.installer.download(BUNDLE_ID).unwrap();
    let states = setup.until_settled();

    setup.assert_installed(InstallSource::Download);
    assert_eq!(setup.source.offsets(), [0, 10_000]);
    assert!(states.iter().any(|state| matches!(state, InstallState::WaitingForNetwork { bytes_done: 10_000, .. })));
}

#[test]
fn a_server_answering_200_to_a_range_restarts_the_file() {
    let setup = Setup::new(&[Plan::CutAfter(10_000), Plan::IgnoreRange]);

    setup.installer.download(BUNDLE_ID).unwrap();
    setup.until_settled();

    setup.assert_installed(InstallSource::Download);
    assert_eq!(setup.source.offsets(), [0, 10_000]);
}

#[test]
fn a_damaged_copy_is_fetched_again_once() {
    let setup = Setup::new(&[Plan::Corrupt]);

    setup.installer.download(BUNDLE_ID).unwrap();
    let states = setup.until_settled();

    setup.assert_installed(InstallSource::Download);
    assert_eq!(setup.source.offsets(), [0, 0]);
    assert!(states.iter().any(|state| matches!(state, InstallState::Downloading { retrying: true, .. })));
}

#[test]
fn damaged_twice_fails_and_keeps_nothing() {
    let setup = Setup::new(&[Plan::Corrupt, Plan::Corrupt]);

    setup.installer.download(BUNDLE_ID).unwrap();
    let states = setup.until_settled();

    assert_eq!(failed_with(&states), Some(ErrorName::ModelChecksumMismatch));
    assert_eq!(setup.store.partial_bytes(BUNDLE_ID), 0);
    assert!(setup.installed().is_empty());
}

#[test]
fn a_parent_dir_entry_fails_the_install() {
    let setup = Setup::with(fake_archive(&[Extra::ParentDir]), &[], PLENTY_OF_SPACE, Duration::from_millis(1));

    setup.installer.download(BUNDLE_ID).unwrap();
    let states = setup.until_settled();

    assert_eq!(failed_with(&states), Some(ErrorName::ModelChecksumMismatch));
    assert!(setup.installed().is_empty() && setup.store.installed(setup.bundle()).is_none());
    assert!(!setup.root.path().join("escaped").exists() && !setup.store.root().join("escaped").exists());
}

#[test]
fn a_symlink_entry_fails_the_install() {
    let setup = Setup::with(fake_archive(&[Extra::Symlink]), &[], PLENTY_OF_SPACE, Duration::from_millis(1));

    setup.installer.download(BUNDLE_ID).unwrap();
    let states = setup.until_settled();

    assert_eq!(failed_with(&states), Some(ErrorName::ModelChecksumMismatch));
    assert!(setup.installed().is_empty());
}

#[test]
fn not_enough_space_downloads_nothing_and_gives_the_numbers() {
    let setup = Setup::with(fake_archive(&[]), &[], 1000, Duration::from_millis(1));

    setup.installer.download(BUNDLE_ID).unwrap();
    let states = setup.until_settled();

    let bundle = setup.bundle();
    let needed = bundle.archive_bytes + bundle.installed_bytes + InstallerSettings::default().space_margin_bytes;
    assert_eq!(
        states.last(),
        Some(&InstallState::NoSpace { bundle_id: BUNDLE_ID.into(), source: InstallSource::Download, needed_bytes: needed, free_bytes: 1000 })
    );
    assert!(setup.source.offsets().is_empty());
}

#[test]
fn a_client_error_fails_at_once() {
    let setup = Setup::new(&[Plan::Status(404)]);

    setup.installer.download(BUNDLE_ID).unwrap();

    assert_eq!(failed_with(&setup.until_settled()), Some(ErrorName::ModelDownloadFailed));
}

#[test]
fn a_failure_names_its_step_and_a_wait_its_reason() {
    let refused = Setup::new(&[Plan::Status(404)]);
    refused.installer.download(BUNDLE_ID).unwrap();
    assert!(matches!(refused.until_settled().last(), Some(InstallState::Failed { step: InstallStep::Request, .. })));

    let damaged = Setup::new(&[Plan::Corrupt, Plan::Corrupt]);
    damaged.installer.download(BUNDLE_ID).unwrap();
    assert!(matches!(damaged.until_settled().last(), Some(InstallState::Failed { step: InstallStep::Check, .. })));

    let unsafe_archive = Setup::with(fake_archive(&[Extra::Symlink]), &[], PLENTY_OF_SPACE, Duration::from_millis(1));
    unsafe_archive.installer.download(BUNDLE_ID).unwrap();
    assert!(matches!(unsafe_archive.until_settled().last(), Some(InstallState::Failed { step: InstallStep::Unpack, .. })));

    for (plan, expected) in [(Plan::Status(503), WaitReason::Server), (Plan::NetworkDown, WaitReason::Unreachable), (Plan::CutAfter(10_000), WaitReason::Cut)] {
        let waiting = Setup::new(&[plan]);
        waiting.installer.download(BUNDLE_ID).unwrap();
        let states = waiting.until_settled();
        assert!(states.iter().any(|state| matches!(state, InstallState::WaitingForNetwork { reason, .. } if *reason == expected)), "{expected:?}");
    }
}

#[test]
fn a_download_ends_after_eight_tries_that_bring_nothing() {
    for plan in [Plan::Status(503), Plan::NetworkDown, Plan::CutAfter(0)] {
        let recovering = Setup::new(&[plan; TRIES - 1]);
        recovering.installer.download(BUNDLE_ID).unwrap();
        recovering.until_settled();
        recovering.assert_installed(InstallSource::Download);

        let failing = Setup::new(&[plan; TRIES]);
        failing.installer.download(BUNDLE_ID).unwrap();
        assert_eq!(failed_with(&failing.until_settled()), Some(ErrorName::ModelDownloadFailed));
        assert_eq!(failing.source.offsets().len(), TRIES);
    }
}

#[test]
fn a_try_that_brings_bytes_starts_the_count_again() {
    let failing = Setup::new(
        &[[Plan::CutAfter(10_000)].as_slice(), &[Plan::NetworkDown; TRIES - 2], &[Plan::CutAfter(10_000)], &[Plan::NetworkDown; TRIES - 2]].concat(),
    );

    failing.installer.download(BUNDLE_ID).unwrap();
    failing.until_settled();

    failing.assert_installed(InstallSource::Download);
}

#[test]
fn giving_up_keeps_the_bytes_and_another_try_goes_on_from_them() {
    let setup = Setup::new(&[[Plan::CutAfter(10_000)].as_slice(), &[Plan::NetworkDown; TRIES - 1]].concat());
    setup.installer.download(BUNDLE_ID).unwrap();
    let failed = setup.until_settled().pop();
    assert!(matches!(failed, Some(InstallState::Failed { step: InstallStep::Connection, .. })), "{failed:?}");
    assert_eq!(setup.store.partial_bytes(BUNDLE_ID), 10_000);

    setup.installer.download(BUNDLE_ID).unwrap();
    setup.until_settled();

    setup.assert_installed(InstallSource::Download);
    assert_eq!(setup.source.offsets().last(), Some(&10_000));
}

#[test]
fn the_waits_grow_from_one_second_to_thirty() {
    let InstallerSettings { first_retry_delay, max_retry_delay, tries_without_progress, .. } = InstallerSettings::default();
    let growing = std::iter::successors(Some(first_retry_delay), |delay| Some((*delay * 2).min(max_retry_delay)));
    let waits: Vec<u64> = growing.take(tries_without_progress as usize - 1).map(|delay| delay.as_secs()).collect();

    assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30]);
}

/// The page says that another try isn't likely to help for a file that is gone, and to wait for a server with a problem.
#[test]
fn a_refused_request_and_a_failing_server_are_told_apart() {
    for (code, tries, expected) in [(404, 1, InstallStep::Request), (403, 1, InstallStep::Request), (500, TRIES, InstallStep::Download)] {
        let setup = Setup::new(&vec![Plan::Status(code); tries]);
        setup.installer.download(BUNDLE_ID).unwrap();

        let failed = setup.until_settled().pop();

        let named = matches!(failed, Some(InstallState::Failed { step, error: ErrorName::ModelDownloadFailed, .. }) if step == expected);
        assert!(named, "{code}: {failed:?}");
        assert_eq!(setup.source.offsets().len(), tries, "{code}");
    }
}

#[test]
fn cancel_during_a_network_wait_deletes_the_partial_download() {
    let setup = Setup::with(fake_archive(&[]), &[Plan::CutAfter(8192)], PLENTY_OF_SPACE, LONG_RETRY);
    setup.installer.download(BUNDLE_ID).unwrap();
    setup.until(|state| matches!(state, InstallState::WaitingForNetwork { bytes_done: 8192, .. }));

    setup.installer.cancel().unwrap();
    setup.until(|state| *state == InstallState::Idle);

    // The job's thread deletes the folder as it ends.
    let deadline = Instant::now() + WAIT;
    while setup.store.root().join(format!("{BUNDLE_ID}.download")).exists() {
        assert!(Instant::now() < deadline, "the .download folder stayed");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(setup.installed().is_empty());
}

#[test]
fn pause_keeps_the_bytes_and_download_resumes_them() {
    let setup = Setup::with(fake_archive(&[]), &[Plan::CutAfter(8192)], PLENTY_OF_SPACE, LONG_RETRY);
    setup.installer.download(BUNDLE_ID).unwrap();
    setup.until(|state| matches!(state, InstallState::WaitingForNetwork { .. }));

    setup.installer.pause();
    let paused = setup.until(|state| matches!(state, InstallState::Paused { .. }));
    assert!(matches!(paused.last(), Some(InstallState::Paused { bytes_done: 8192, .. })));
    setup.installer.download(BUNDLE_ID).unwrap();
    setup.until_settled();

    setup.assert_installed(InstallSource::Download);
    assert_eq!(setup.source.offsets(), [0, 8192]);
}

#[test]
fn a_partial_download_on_disk_shows_as_paused_and_resumes() {
    let root = tempfile::tempdir().unwrap();
    let archive = fake_archive(&[]);
    let part = root.path().join("models").join(format!("{BUNDLE_ID}.download")).join("archive.part");
    fs::create_dir_all(part.parent().unwrap()).unwrap();
    fs::write(&part, &archive[..5000]).unwrap();

    let setup = Setup::in_folder(root, archive, &[], PLENTY_OF_SPACE, Duration::from_millis(1));

    assert!(matches!(setup.installer.state(), InstallState::Paused { bytes_done: 5000, .. }));
    setup.installer.download(BUNDLE_ID).unwrap();
    setup.until_settled();
    setup.assert_installed(InstallSource::Download);
    assert_eq!(setup.source.offsets(), [5000]);
}

#[test]
fn a_second_job_is_refused_while_one_runs() {
    let setup = Setup::with(fake_archive(&[]), &[Plan::NetworkDown], PLENTY_OF_SPACE, LONG_RETRY);
    setup.installer.download(BUNDLE_ID).unwrap();
    setup.until(|state| matches!(state, InstallState::WaitingForNetwork { .. }));

    let error = setup.installer.import(setup.root.path().join("x")).unwrap_err();

    assert_eq!(error.primary(), ErrorName::RequestInvalid);
    setup.installer.cancel().unwrap();
}

#[test]
fn imports_the_archive_offline() {
    let setup = Setup::new(&[]);
    let archive = write_archive(setup.root.path(), &fake_archive(&[]));

    setup.installer.import(archive).unwrap();
    let states = setup.until_settled();

    setup.assert_installed(InstallSource::Import);
    assert!(setup.source.offsets().is_empty());
    assert!(states.iter().any(|state| matches!(state, InstallState::Checking { bundle_id: Some(_), .. })));
}

#[test]
fn imports_an_unpacked_folder() {
    let setup = Setup::new(&[]);
    let folder = FakeBundleFiles::write(setup.root.path().join("unpacked"));

    setup.installer.import(folder).unwrap();
    setup.until_settled();

    setup.assert_installed(InstallSource::Import);
}

#[test]
fn an_installed_model_imported_again_changes_nothing_and_says_so() {
    let setup = Setup::new(&[]);
    let archive = write_archive(setup.root.path(), &fake_archive(&[]));
    setup.installer.import(archive.clone()).unwrap();
    setup.until_settled();
    let folder = FakeBundleFiles::write(setup.root.path().join("unpacked"));

    for again in [archive, folder] {
        setup.installer.import(again).unwrap();
        let states = setup.until(|state| matches!(state, InstallState::AlreadyInstalled { .. }));
        assert_eq!(states.last(), Some(&InstallState::AlreadyInstalled { bundle_id: BUNDLE_ID.into() }));
        setup.installer.cancel().unwrap();
        assert_eq!(setup.installer.state(), InstallState::Idle, "the message is dismissed");
    }
    assert_eq!(setup.installed(), [BUNDLE_ID]);
}

#[test]
fn an_import_cancelled_while_it_runs_installs_nothing_or_had_finished() {
    let setup = Setup::new(&[]);
    let archive = write_archive(setup.root.path(), &fake_archive(&[]));

    setup.installer.import(archive).unwrap();
    setup.installer.cancel().unwrap();
    assert_eq!(setup.installer.state(), InstallState::Idle);
    setup.until_settled();

    // A cancel after the last step is too late; any other leaves nothing behind.
    let installed = setup.installed();
    assert!(installed.is_empty() || installed == [BUNDLE_ID], "{installed:?}");
    assert_eq!(setup.installer.state(), InstallState::Idle);
}

#[test]
fn a_changed_folder_is_not_a_model() {
    let setup = Setup::new(&[]);
    let folder = FakeBundleFiles::write(setup.root.path().join("unpacked"));
    fs::write(folder.join("espeak-ng-data/phontab"), b"changed").unwrap();

    setup.installer.import(folder).unwrap();

    assert_eq!(failed_with(&setup.until_settled()), Some(ErrorName::ModelChecksumMismatch));
    assert!(setup.store.installed(setup.bundle()).is_none());
}

#[test]
fn a_wrong_or_missing_file_is_refused() {
    let setup = Setup::new(&[]);
    let wrong = setup.root.path().join("notes.tar.bz2");
    fs::write(&wrong, b"not a model").unwrap();

    setup.installer.import(wrong).unwrap();
    assert_eq!(failed_with(&setup.until_settled()), Some(ErrorName::ModelChecksumMismatch));
    setup.installer.import(setup.root.path().join("missing.tar.bz2")).unwrap();
    assert_eq!(failed_with(&setup.until_settled()), Some(ErrorName::FileUnreadable));
}

/// A cut-off, longer or changed copy names the bundle it is a copy of, so the page can say it isn't whole.
#[test]
fn a_broken_copy_of_a_model_is_refused_as_that_model() {
    let archive = fake_archive(&[]);
    let changed_end = [&archive[..archive.len() - 1], b"?"].concat();
    for copy in [archive[..archive.len() - 100].to_vec(), [archive.as_slice(), b"more"].concat(), changed_end] {
        let setup = Setup::new(&[]);

        setup.installer.import(write_archive(setup.root.path(), &copy)).unwrap();

        let refused = setup.until_settled().pop();
        let expected = InstallState::Failed {
            bundle_id: Some(BUNDLE_ID.into()),
            source: InstallSource::Import,
            step: InstallStep::Check,
            error: ErrorName::ModelChecksumMismatch,
        };
        assert_eq!(refused, Some(expected), "{} of {} bytes", copy.len(), archive.len());
        assert!(setup.installed().is_empty());
    }
}

#[test]
fn a_refused_import_can_be_dismissed_and_keeps_a_paused_downloads_bytes() {
    let setup = Setup::with(fake_archive(&[]), &[Plan::CutAfter(8192)], PLENTY_OF_SPACE, LONG_RETRY);
    let wrong = setup.root.path().join("notes.tar.bz2");
    fs::write(&wrong, b"not a model").unwrap();

    setup.installer.import(wrong.clone()).unwrap();
    setup.until_settled();
    setup.installer.cancel().unwrap();
    assert_eq!(setup.installer.state(), InstallState::Idle);

    setup.installer.download(BUNDLE_ID).unwrap();
    setup.until(|state| matches!(state, InstallState::WaitingForNetwork { .. }));
    setup.installer.pause();
    // Once for the request, once when the job has ended.
    setup.until(|state| matches!(state, InstallState::Paused { .. }));
    setup.until(|state| matches!(state, InstallState::Paused { .. }));
    setup.installer.import(wrong).unwrap();
    setup.until(|state| matches!(state, InstallState::Failed { .. }));
    setup.installer.cancel().unwrap();

    assert!(matches!(setup.installer.state(), InstallState::Paused { bytes_done: 8192, .. }), "the paused download shows again");
}

/// The real bundles next to this repo (`../lectrice/models/`): their kept files must match the manifest's digests.
/// An installer over the built-in manifest, for the opt-in tests with the real bundles.
fn real_installer(
    root: &Path,
    source: Arc<dyn ModelSource>,
    space: Arc<dyn FreeSpace>,
) -> (ModelInstaller, Receiver<InstallState>, Arc<Recorder>, Arc<BundleStore>) {
    let store = Arc::new(BundleStore::new(root));
    let (sender, states) = channel();
    let recorder = Arc::new(Recorder { states: Mutex::new(sender), installed: Mutex::default() });
    let deps = InstallerDeps {
        manifest: Manifest::builtin().unwrap(),
        store: store.clone(),
        source,
        space,
        observer: recorder.clone(),
        settings: InstallerSettings::default(),
    };
    (ModelInstaller::new(deps).unwrap(), states, recorder, store)
}

fn next_settled(states: &Receiver<InstallState>, wait: Duration) -> InstallState {
    loop {
        let state = states.recv_timeout(wait).unwrap();
        if matches!(state, InstallState::Idle | InstallState::Failed { .. } | InstallState::NoSpace { .. }) {
            return state;
        }
    }
}

/// Copies ~900 MB, so it runs only on request: `cargo test -p lectrice-desktop-infra -- --ignored`.
#[test]
#[ignore = "copies the real model folders (~900 MB)"]
fn the_real_model_folders_import_against_the_builtin_manifest() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../lectrice/models");
    for bundle in Manifest::builtin().unwrap().bundles {
        let folder = models.join(&bundle.archive_root);
        if !folder.is_dir() {
            eprintln!("skipped: no {}", folder.display());
            continue;
        }
        let root = tempfile::tempdir().unwrap();
        let space = Arc::new(FakeSpace(AtomicU64::new(PLENTY_OF_SPACE)));
        let (installer, states, recorder, store) = real_installer(root.path(), FakeSource::new(Vec::new(), &[]), space);

        installer.import(folder).unwrap();

        assert_eq!(next_settled(&states, WAIT * 6), InstallState::Idle, "{}", bundle.id);
        assert_eq!(*recorder.installed.lock().unwrap(), vec![bundle.id.clone()]);
        assert!(store.bundle_dir(&bundle.id).join(&bundle.model_file).is_file());
    }
}

/// One real download of the default Fast bundle (140 MB) from GitHub, paused after a while and resumed with a new
/// connection; the unpacked files must be exactly the manifest's. Needs the network, so only on request.
#[test]
#[ignore = "downloads 140 MB from GitHub"]
fn the_real_fast_archive_downloads_resumes_and_unpacks_to_the_pinned_files() {
    const PAUSE_AFTER_BYTES: u64 = 20 * 1024 * 1024;
    const DOWNLOAD_WAIT: Duration = Duration::from_secs(30 * 60);
    let manifest = Manifest::builtin().unwrap();
    let bundle = manifest.bundles.iter().find(|bundle| bundle.variant == crate::models::ModelVariant::Fast).unwrap().clone();
    let settings =
        crate::models::HttpSettings { user_agent: "Lectrice/0.1.0".into(), connect_timeout: Duration::from_secs(15), read_timeout: Duration::from_secs(10) };
    let root = tempfile::tempdir().unwrap();
    let (installer, states, recorder, store) =
        real_installer(root.path(), Arc::new(crate::models::HttpModelSource::new(settings).unwrap()), Arc::new(crate::models::DiskFreeSpace));

    installer.download(&bundle.id).unwrap();
    while !matches!(states.recv_timeout(DOWNLOAD_WAIT).unwrap(), InstallState::Downloading { bytes_done, .. } if bytes_done > PAUSE_AFTER_BYTES) {}
    installer.pause();
    // Once when asked, once when the job's thread has stopped.
    for _ in 0..2 {
        while !matches!(states.recv_timeout(DOWNLOAD_WAIT).unwrap(), InstallState::Paused { .. }) {}
    }
    let paused_bytes = store.partial_bytes(&bundle.id);
    installer.download(&bundle.id).unwrap();
    let first_progress = loop {
        if let InstallState::Downloading { bytes_done, .. } = states.recv_timeout(DOWNLOAD_WAIT).unwrap() {
            break bytes_done;
        }
    };

    assert!(first_progress >= paused_bytes, "the server ignored the range: {first_progress} < {paused_bytes}");
    assert_eq!(next_settled(&states, DOWNLOAD_WAIT), InstallState::Idle);
    assert_eq!(*recorder.installed.lock().unwrap(), vec![bundle.id.clone()]);
    let copied = copy_kept_files(&store.bundle_dir(&bundle.id), &manifest, &bundle, &root.path().join("check"), &|| false).unwrap();
    assert_eq!((copied.digest, copied.bytes), (bundle.files_sha256.clone(), bundle.installed_bytes));
    eprintln!("paused at {paused_bytes} bytes, resumed at {first_progress}");
}
