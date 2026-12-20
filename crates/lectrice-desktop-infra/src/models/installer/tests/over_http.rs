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
        let root = tempfile::tempdir().unwrap();
        let archive = fake_archive(&[]);
        let mut manifest = manifest_for(&archive);
        let server = serve(behaviour, archive);
        manifest.bundles[0].url = server.redirect_url.clone();
        let store = Arc::new(BundleStore::new(root.path().join("models")));
        fs::create_dir_all(store.root()).unwrap();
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
        let copied = copy_kept_files(&self.store.bundle_dir(BUNDLE_ID), &self.manifest, bundle, &self.root.path().join("check")).unwrap();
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

/// The server's file ends early: after two copies it is a wrong file, not a missing internet connection.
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
