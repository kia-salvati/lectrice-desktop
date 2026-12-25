//! With made-up bundles imported from folders (no network, no real model). Their espeak folder lacks the files the
//! engine checks first, so the engine load fails cleanly before sherpa-onnx sees them.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use lectrice_desktop_infra::models::files::copy_kept_files;
use lectrice_desktop_infra::models::{ModelVariant, NetworkFault, Opened, SourceError};
use lectrice_desktop_infra::voice::VoiceTrouble;
use lectrice_domain::ExportRecordStore;
use lectrice_infra::FsExportRecordStore;
use tempfile::TempDir;

use super::*;
use crate::test_support;

const FULL: &str = "fake-fp32";
const SMALL: &str = "fake-int8";
/// Retired, with the same model file name as SMALL.
const OLD: &str = "fake-old-int8";
const WAIT: Duration = Duration::from_secs(20);
const VOICE_COUNT: usize = 3;

struct NoNetwork;

impl ModelSource for NoNetwork {
    fn open(&self, _url: &str, _offset: u64) -> Result<Opened, SourceError> {
        Err(SourceError::Network { fault: NetworkFault::Unreachable, os_error: None, detail: "offline".into() })
    }
}

struct Recorder(Mutex<Sender<ModelOverview>>);

impl StatusSink for Recorder {
    fn publish(&self, overview: &ModelOverview) {
        let _ = self.0.lock().unwrap().send(overview.clone());
    }
}

struct Setup {
    root: TempDir,
    models: Arc<VoiceModels>,
    overviews: Receiver<ModelOverview>,
    folders: Vec<PathBuf>,
}

/// A bundle folder with made-up files, and the bundle that pins exactly them.
fn fake_bundle(root: &Path, id: &str, variant: ModelVariant, model_file: &str) -> (Bundle, PathBuf) {
    let builtin = Manifest::builtin().unwrap();
    let folder = root.join(format!("{id}-source"));
    for name in builtin.shared_files.iter().map(String::as_str).chain([model_file, "espeak-ng-data/voices-en"]) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("fake {id} {name}")).unwrap();
    }
    let mut bundle = builtin.bundles[0].clone();
    bundle.id = id.into();
    bundle.engine_id = engine_id(id);
    bundle.variant = variant;
    bundle.model_file = model_file.into();
    bundle.extra_files = Vec::new();
    let single = Manifest { bundles: vec![bundle.clone()], ..builtin };
    let copied = copy_kept_files(&folder, &single, &bundle, &root.join(format!("{id}-digest")), &|| false).unwrap();
    bundle.files_sha256 = copied.digest;
    bundle.installed_bytes = copied.bytes;
    (bundle, folder)
}

fn engine_id(bundle_id: &str) -> String {
    format!("{bundle_id}-engine")
}

impl Setup {
    fn new() -> Self {
        Self::with_exports(&[])
    }

    /// `exports`: (title, engine id) of unfinished exports saved before the start.
    fn with_exports(exports: &[(&str, &str)]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let folders = test_support::folders(&root);
        let records = FsExportRecordStore::new(&folders.library);
        for (index, (title, engine_id)) in exports.iter().enumerate() {
            records.save(&paused_export(index, title, engine_id)).unwrap();
        }
        let (full, full_folder) = fake_bundle(root.path(), FULL, ModelVariant::Fp32, "model.onnx");
        let (small, small_folder) = fake_bundle(root.path(), SMALL, ModelVariant::Small, "model.int8.onnx");
        let (mut old, old_folder) = fake_bundle(root.path(), OLD, ModelVariant::Int8, "model.int8.onnx");
        old.retired = true;
        old.url = None;
        let builtin = Manifest::builtin().unwrap();
        let manifest = Manifest { bundles: vec![full, small, old], ..builtin };

        let engine = test_support::host(&root, None, None);
        let (sender, overviews) = channel();
        let models = VoiceModels::start(VoiceModelsDeps {
            manifest,
            store: Arc::new(BundleStore::new(&folders.models)),
            prefs: PrefsStore::open(&folders.models),
            source: Arc::new(NoNetwork),
            space: Arc::new(lectrice_desktop_infra::models::DiskFreeSpace),
            engine,
            sink: Arc::new(Recorder(Mutex::new(sender))),
            settings: InstallerSettings::default(),
            voice_count: VOICE_COUNT,
        })
        .unwrap();
        Self { root, models, overviews, folders: vec![full_folder, small_folder, old_folder] }
    }

    fn import(&self, index: usize) {
        self.models.import(self.folders[index].clone()).unwrap();
        self.until(|overview| overview.download == InstallState::Idle && !matches!(overview.engine, EngineStatus::Loading { .. }));
    }

    fn until(&self, done: impl Fn(&ModelOverview) -> bool) -> ModelOverview {
        loop {
            let overview = self.overviews.recv_timeout(WAIT).expect("no model status in time");
            if done(&overview) {
                return overview;
            }
        }
    }
}

fn paused_export(index: usize, title: &str, engine_id: &str) -> lectrice_domain::ExportRecord {
    serde_json::from_value(serde_json::json!({
        "export": {
            "id": format!("export-{index}"),
            "documentId": "a".repeat(64),
            "voiceId": "af_heart",
            "format": "m4b",
            "engineId": engine_id,
            "title": title,
            "status": "paused",
            "pausedBy": "user",
            "sentencesDone": 1,
            "sentencesTotal": 10,
            "estimatedSecondsLeft": null
        },
        "readSkipped": false,
        "createdAt": "2026-10-24T00:00:00Z"
    }))
    .unwrap()
}

#[test]
fn the_first_imported_bundle_becomes_active_and_its_engine_is_loaded() {
    let setup = Setup::new();

    setup.import(0);

    let overview = setup.models.overview();
    assert_eq!(overview.active_bundle.as_deref(), Some(FULL));
    assert!(overview.bundles[0].installed && overview.bundles[0].active);
    assert_eq!(overview.engine, EngineStatus::Failed { bundle_id: Some(FULL.into()), trouble: VoiceTrouble::VoiceFiles, shortage: None });
    let prefs = PrefsStore::open(test_support::folders(&setup.root).models).get();
    assert_eq!(prefs.active_bundle.as_deref(), Some(FULL));
}

#[test]
fn a_second_bundle_is_installed_beside_and_only_it_can_be_deleted() {
    let setup = Setup::new();
    setup.import(0);
    setup.import(1);

    let overview = setup.models.overview();
    assert!(overview.bundles[1].installed && !overview.bundles[1].active);
    assert_eq!(setup.models.delete(FULL).unwrap_err().primary(), ErrorName::RequestInvalid);
    assert!(matches!(setup.models.delete(SMALL).unwrap(), DeleteOutcome::Deleted));
    assert!(!setup.models.overview().bundles[1].installed);
}

#[test]
fn a_bundle_that_unfinished_exports_use_is_not_deleted() {
    let setup = Setup::with_exports(&[("Designing Calm Software", &engine_id(SMALL))]);
    setup.import(0);
    setup.import(1);

    let outcome = setup.models.delete(SMALL).unwrap();

    let DeleteOutcome::InUse(exports) = outcome else { panic!("deleted") };
    assert_eq!(exports, [ExportUse { export_id: "export-0".into(), title: "Designing Calm Software".into() }]);
    assert!(setup.models.overview().bundles[1].installed);
    assert_eq!(setup.models.overview().bundles[1].exports.len(), 1);
}

#[test]
fn a_retired_bundle_is_listed_only_while_installed() {
    let setup = Setup::new();
    let listed = |overview: &ModelOverview| overview.bundles.iter().map(|listed| listed.bundle.id.clone()).collect::<Vec<_>>();
    assert_eq!(listed(&setup.models.overview()), [FULL, SMALL]);

    // SMALL is tried first (same model file name) and doesn't match.
    setup.import(2);

    let overview = setup.models.overview();
    assert_eq!(listed(&overview), [FULL, SMALL, OLD]);
    assert!(overview.bundles[2].installed && overview.bundles[2].active && !overview.bundles[1].installed);
}

#[test]
fn activating_a_bundle_that_isnt_installed_is_model_missing() {
    let setup = Setup::new();

    assert_eq!(setup.models.activate(SMALL).unwrap_err().primary(), ErrorName::ModelMissing);
}

#[test]
fn not_now_is_remembered() {
    let setup = Setup::new();

    setup.models.dismiss_setup().unwrap();

    assert!(setup.models.overview().setup_dismissed);
    assert!(PrefsStore::open(test_support::folders(&setup.root).models).get().setup_dismissed);
}

/// A kill while an engine loads leaves the mark; the second in a row must not keep the app from starting.
#[test]
fn a_load_that_ended_the_app_twice_is_left_out_at_the_next_start() {
    let setup = Setup::new();
    setup.import(0);
    let models = test_support::folders(&setup.root).models;
    let (manifest, store) = (setup.models.installer.manifest().clone(), BundleStore::new(&models));
    let prefs = PrefsStore::open(&models);
    assert_eq!(prefs.get().interrupted_loads, 0, "a load that came back, even with a failure, leaves no mark");
    let started_with = |interrupted| {
        prefs.update(|prefs| prefs.interrupted_loads = interrupted).unwrap();
        startup_target(&manifest, &store, &prefs).map(|target| target.bundle_id)
    };

    assert_eq!(started_with(1).as_deref(), Some(FULL));
    assert_eq!(started_with(2), None);

    let during = marked_load(&prefs, || PrefsStore::open(&models).get().interrupted_loads);
    assert_eq!((during, PrefsStore::open(&models).get().interrupted_loads), (3, 0));
}

#[test]
fn the_start_loads_the_active_bundle_or_else_the_first_installed_one() {
    let setup = Setup::new();
    setup.import(0);
    setup.import(1);
    let models = test_support::folders(&setup.root).models;
    let store = BundleStore::new(&models);
    let manifest = setup.models.installer.manifest().clone();

    let prefs = PrefsStore::open(&models);
    prefs.update(|prefs| prefs.active_bundle = Some(SMALL.into())).unwrap();
    assert_eq!(startup_target(&manifest, &store, &prefs).map(|target| target.bundle_id).as_deref(), Some(SMALL));

    prefs.update(|prefs| prefs.active_bundle = Some("gone".into())).unwrap();
    assert_eq!(startup_target(&manifest, &store, &prefs).map(|target| target.bundle_id).as_deref(), Some(FULL));
    assert_eq!(prefs.get().active_bundle.as_deref(), Some(FULL));
}
