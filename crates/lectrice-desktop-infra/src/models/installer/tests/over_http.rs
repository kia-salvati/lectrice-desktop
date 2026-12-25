//! Download → checksum → unpack → file check → install through the real HTTP client, a redirect and a local server.

use super::*;
use crate::models::test_server::{Behaviour, Server, serve};
use crate::models::{HttpModelSource, HttpSettings};

const TIMEOUT: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_millis(1);

struct HttpSetup {
    root: tempfile::TempDir,
    installer: ModelInstaller,
    recorder: Arc<Recorder>,
    states: Receiver<InstallState>,
    store: Arc<BundleStore>,
    manifest: Manifest,
    server: Server,
}

impl HttpSetup {
    fn new(behaviour: Behaviour) -> Self {
        Self::with(behaviour, |_, _| ())
    }

    /// `before_start` changes the list of models or the models folder.
    fn with(behaviour: Behaviour, before_start: impl FnOnce(&mut Bundle, &BundleStore)) -> Self {
        let root = tempfile::tempdir().unwrap();
        let archive = fake_archive(&[]);
        let mut manifest = manifest_for(&archive);
        let server = serve(behaviour, archive);
        manifest.bundles[0].url = Some(server.redirect_url.clone());
        let store = Arc::new(BundleStore::new(root.path().join("models")));
        fs::create_dir_all(store.root()).unwrap();
        before_start(&mut manifest.bundles[0], &store);
        let (sender, states) = channel();
        let recorder = Arc::new(Recorder { states: Mutex::new(sender), installed: Mutex::default() });
        let http = HttpSettings { user_agent: "Lectrice/0.0.0-test".into(), connect_timeout: TIMEOUT, read_timeout: TIMEOUT };
        let installer = ModelInstaller::new(InstallerDeps {
            manifest: manifest.clone(),
            store: store.clone(),
            source: Arc::new(HttpModelSource::new(http).unwrap()),
            space: Arc::new(FakeSpace(AtomicU64::new(PLENTY_OF_SPACE))),
            observer: recorder.clone(),
            settings: InstallerSettings { first_retry_delay: RETRY, max_retry_delay: RETRY, ..InstallerSettings::default() },
        })
        .unwrap();
        Self { root, installer, recorder, states, store, manifest, server }
    }

    /// Downloads to the end; `while_unpacking` runs when the last byte has arrived and the install begins.
    fn download(&self, while_unpacking: impl FnOnce()) -> InstallState {
        self.installer.download(BUNDLE_ID).unwrap();
        let mut while_unpacking = Some(while_unpacking);
        loop {
            match self.states.recv_timeout(WAIT).unwrap() {
                InstallState::Unpacking { .. } => while_unpacking.take().unwrap()(),
                state @ (InstallState::Idle | InstallState::Failed { .. } | InstallState::NoSpace { .. }) => return state,
                _ => {}
            }
        }
    }

    fn assert_installed(&self) {
        let bundle = &self.manifest.bundles[0];
        assert_eq!(*self.recorder.installed.lock().unwrap(), [BUNDLE_ID], "the engine load was never asked for");
        assert!(self.store.installed(bundle).is_some());
        let copied = copy_kept_files(&self.store.bundle_dir(BUNDLE_ID), &self.manifest, bundle, &self.root.path().join("check"), &|| false).unwrap();
        assert_eq!(copied.digest, bundle.files_sha256);
    }
}

#[test]
fn a_redirected_download_is_installed() {
    let setup = HttpSetup::new(Behaviour::Ranges);

    assert_eq!(setup.download(|| ()), InstallState::Idle);

    setup.assert_installed();
    assert_eq!(setup.server.requests.lock().unwrap().len(), 2, "the redirect and the file");
}

#[test]
fn a_connection_cut_before_the_last_byte_resumes_and_installs() {
    let setup = HttpSetup::new(Behaviour::CutAfter(fake_archive(&[]).len() - 1));

    assert_eq!(setup.download(|| ()), InstallState::Idle);

    setup.assert_installed();
}

/// Every state from the press to the end.
fn states_of(setup: &HttpSetup) -> Vec<InstallState> {
    setup.installer.download(BUNDLE_ID).unwrap();
    let mut states = Vec::new();
    while !matches!(states.last(), Some(InstallState::Idle | InstallState::Failed { .. })) {
        states.push(setup.states.recv_timeout(WAIT).unwrap_or_else(|_| panic!("timed out; saw {states:?}")));
    }
    states
}

/// A VPN, a proxy or HTTP/2 can deliver everything and never say that it is over.
#[test]
fn a_connection_that_stays_open_after_the_last_byte_is_a_finished_download() {
    let setup = HttpSetup::new(Behaviour::HoldOpen);

    let states = states_of(&setup);

    setup.assert_installed();
    assert!(!states.iter().any(|state| matches!(state, InstallState::WaitingForNetwork { .. })), "{states:?}");
    let checking = states.iter().position(|state| matches!(state, InstallState::Checking { source: InstallSource::Download, .. }));
    let unpacking = states.iter().position(|state| matches!(state, InstallState::Unpacking { .. }));
    assert!(checking.is_some() && checking < unpacking, "{states:?}");
}

#[test]
fn last_bytes_that_hang_come_over_a_new_connection() {
    let setup = HttpSetup::new(Behaviour::HangBefore { missing: 500, requests: 1 });

    let states = states_of(&setup);

    setup.assert_installed();
    assert!(states.iter().any(|state| matches!(state, InstallState::WaitingForNetwork { reason: WaitReason::Stalled, .. })), "{states:?}");
    let ranges: Vec<_> = setup.server.requests.lock().unwrap().iter().filter_map(|headers| headers.iter().find(|(name, _)| name == "range").cloned()).collect();
    let resumed_at = format!("bytes={}-", fake_archive(&[]).len() - 500);
    assert_eq!(ranges, vec![("range".to_string(), resumed_at); 2], "the redirect and the file");
}

#[test]
fn last_bytes_that_never_come_end_the_download_and_keep_the_rest() {
    let archive_bytes = fake_archive(&[]).len() as u64;
    // The limit: the first try brought bytes, but not the last ones.
    let setup = HttpSetup::new(Behaviour::HangBefore { missing: 500, requests: 8 });

    let states = states_of(&setup);

    assert!(matches!(states.last(), Some(InstallState::Failed { step: InstallStep::Connection, .. })), "{states:?}");
    assert_eq!(setup.store.partial_bytes(BUNDLE_ID), archive_bytes - 500);
    assert!(!states.iter().any(|state| matches!(state, InstallState::Downloading { bytes_done, bytes_total, .. } if bytes_done == bytes_total)));

    assert_eq!(setup.download(|| ()), InstallState::Idle, "\"Try again\" goes on once the server does");
    setup.assert_installed();
}

fn refused_as_not_there(state: &InstallState) -> bool {
    matches!(state, InstallState::Failed { step: InstallStep::Request, error: ErrorName::ModelDownloadFailed, .. })
}

/// What happened on 2026-10-26: the server's file was replaced. Loading hundreds of megabytes of it, twice, helps nobody.
#[test]
fn another_file_at_the_address_is_refused_before_anything_is_loaded() {
    let archive_bytes = fake_archive(&[]).len();
    for bytes in [archive_bytes - 1000, archive_bytes + 1000] {
        let setup = HttpSetup::new(Behaviour::OtherFile(bytes));

        let states = states_of(&setup);

        assert!(refused_as_not_there(states.last().unwrap()), "{states:?}");
        assert_eq!(setup.store.partial_bytes(BUNDLE_ID), 0);
        assert_eq!(setup.server.requests.lock().unwrap().len(), 2, "the redirect and the file, once");
    }
}

#[test]
fn a_started_download_isnt_joined_with_another_file() {
    let start = b"the first bytes";
    let setup = HttpSetup::with(Behaviour::OtherFile(fake_archive(&[]).len() - 1000), |bundle, store| {
        store.begin_download(&bundle.id, bundle.url.as_deref().unwrap()).unwrap();
        fs::write(store.part_path(&bundle.id), start).unwrap();
    });

    let states = states_of(&setup);

    assert!(refused_as_not_there(states.last().unwrap()), "{states:?}");
    assert_eq!(fs::read(setup.store.part_path(BUNDLE_ID)).unwrap(), start);
}

/// Versions up to 0.3.0 left the start of the replaced file, or all of it.
#[test]
fn a_download_begun_at_the_old_address_starts_again_at_the_new_one() {
    let archive_bytes = fake_archive(&[]).len();
    for left_bytes in [10, archive_bytes - 1000] {
        let setup = HttpSetup::with(Behaviour::Ranges, |bundle, store| {
            bundle.previous_url = Some("https://models.invalid/replaced".into());
            fs::create_dir_all(store.part_path(&bundle.id).parent().unwrap()).unwrap();
            fs::write(store.part_path(&bundle.id), vec![b'x'; left_bytes]).unwrap();
        });
        assert_eq!(setup.installer.state(), InstallState::Idle, "nothing to resume");

        let states = states_of(&setup);

        setup.assert_installed();
        assert!(!states.iter().any(|state| matches!(state, InstallState::Downloading { retrying: true, .. })), "{states:?}");
        assert_eq!(setup.server.requests.lock().unwrap().len(), 2, "the redirect and the file, once");
    }
}

/// Should such bytes ever get past the start: the checksum refuses the joined file, and a whole one is loaded.
#[test]
fn a_file_joined_from_two_is_never_installed() {
    let setup = HttpSetup::with(Behaviour::Ranges, |bundle, store| {
        store.begin_download(&bundle.id, bundle.url.as_deref().unwrap()).unwrap();
        fs::write(store.part_path(&bundle.id), vec![b'x'; 5000]).unwrap();
    });
    assert!(matches!(setup.installer.state(), InstallState::Paused { bytes_done: 5000, .. }));

    let states = states_of(&setup);

    setup.assert_installed();
    assert!(states.iter().any(|state| matches!(state, InstallState::Downloading { retrying: true, .. })), "{states:?}");
}

#[test]
fn a_model_without_an_address_says_that_the_server_doesnt_have_it() {
    let setup = HttpSetup::with(Behaviour::Ranges, |bundle, _| bundle.url = None);

    let states = states_of(&setup);

    assert!(refused_as_not_there(states.last().unwrap()), "{states:?}");
    assert!(setup.server.requests.lock().unwrap().is_empty());
}

/// The server's file ends early, and it didn't say how long it is: after two copies it is a wrong file, not a missing internet connection.
#[test]
fn a_file_that_is_too_short_ends_as_damaged() {
    let bytes = fake_archive(&[]).len() - 1000;
    for behaviour in [Behaviour::TooShort(bytes), Behaviour::AlwaysTooShort(bytes)] {
        let setup = HttpSetup::new(behaviour);

        let state = setup.download(|| ());

        assert!(matches!(state, InstallState::Failed { error: ErrorName::ModelChecksumMismatch, .. }), "{state:?}");
        assert_eq!(setup.store.partial_bytes(BUNDLE_ID), 0, "a retry starts from a clean file");
    }
}

/// File locks, played with folder permissions: what a virus scanner does on Windows to files just written.
#[cfg(unix)]
mod held_files {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const HELD_FOR: Duration = Duration::from_millis(700);

    /// Nothing inside `dir` can be removed until it is released.
    fn hold(dir: &Path) {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
    }

    fn release(dir: &Path) {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn an_archive_that_cant_be_deleted_yet_doesnt_fail_the_install() {
        let setup = HttpSetup::new(Behaviour::Ranges);
        let download_dir = setup.store.part_path(BUNDLE_ID).parent().unwrap().to_path_buf();

        let state = setup.download(|| hold(&download_dir));

        release(&download_dir);
        assert_eq!(state, InstallState::Idle);
        setup.assert_installed();
    }

    #[test]
    fn a_folder_held_for_a_moment_only_delays_the_install() {
        let setup = HttpSetup::new(Behaviour::Ranges);
        let held = setup.store.root().join(format!("{BUNDLE_ID}.old")).join("held");
        fs::create_dir_all(&held).unwrap();
        fs::write(held.join("file"), b"x").unwrap();
        hold(&held);

        let state = setup.download(|| {
            std::thread::spawn(move || {
                std::thread::sleep(HELD_FOR);
                release(&held);
            });
        });

        assert_eq!(state, InstallState::Idle);
        setup.assert_installed();
    }

    #[test]
    fn a_leftover_that_cant_be_removed_doesnt_stop_the_start() {
        let root = tempfile::tempdir().unwrap();
        let held = root.path().join("models").join(format!("{BUNDLE_ID}.unpack")).join("held");
        fs::create_dir_all(&held).unwrap();
        fs::write(held.join("file"), b"x").unwrap();
        hold(&held);

        let setup = Setup::in_folder(root, fake_archive(&[]), &[], PLENTY_OF_SPACE, RETRY);

        release(&held);
        assert_eq!(setup.installer.state(), InstallState::Idle);
    }
}
