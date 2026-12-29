//! The whole end of the app without its window: the real core, voice program, helper and link; the phone is `lectrice_link::client`.

use std::path::Path;
use std::time::{Duration, Instant};

use lectrice_app::{RequestContext, UseCase};
use lectrice_desktop_infra::models::{Bundle, Manifest};
use lectrice_domain::{
    AppResult, AudioExport, BackupSettings, DocumentReader, ErrorName, ExportId, ExportRecordStore, ExportStatus, PauseReason, SpeechEngine,
};
use lectrice_infra::{FsDocumentRepository, FsExportRecordStore, kokoro_facts};
use lectrice_link::client::ClosedReason;
use lectrice_link::{ByeReason, Item, Make};

use super::*;
use crate::composition::platform;
use crate::interrupted_exports::exports;
use crate::phone_helper::tests::{Desk, Phone, last_events};
use crate::phone_helper::{BundleEngineLoader, BundleEngineTraits, HELPER_ENGINE_IDLE, HelperEngines, HelperEnginesDeps};
use crate::test_support::{self, PAUSED_EXPORT, breaking_host, voice_folder, voice_programs, wait_until};

/// What a person takes for "at once" when a window closes. The voice would take 20 seconds and more until it is given up.
const PROMPTLY: Duration = Duration::from_secs(3);
const HANGS_AT_THE_PHONES: &str = "hang-at lighthouse";
const PHONES_SENTENCE: &str = "The keeper of the lighthouse counted the boats.";

struct NoOtherVoices;

impl BundleEngineLoader for NoOtherVoices {
    fn is_installed(&self, _bundle: &Bundle) -> bool {
        false
    }

    fn load(&self, _bundle: &Bundle) -> AppResult<Arc<dyn SpeechEngine>> {
        unreachable!("the phone uses the computer's own")
    }
}

/// The helper that lends the host's voice to phones.
fn desk_over(host: &Arc<EngineHost>) -> Desk {
    let engines = HelperEngines::new(HelperEnginesDeps {
        lender: host.clone(),
        loader: Arc::new(NoOtherVoices),
        memory: platform::system_memory(),
        manifest: Manifest::builtin().unwrap(),
        traits: BundleEngineTraits { frontend_revision: kokoro_facts::REVISION.into(), sample_rate: kokoro_facts::SAMPLE_RATE },
        idle_unload: HELPER_ENGINE_IDLE,
    });
    Desk::with_engines(Arc::new(engines), host.storage().cpu_gate().clone())
}

fn export_of(host: &EngineHost) -> AudioExport {
    exports(&host.services().unwrap()).remove(0)
}

#[test]
fn closing_doesnt_wait_for_a_phones_sentence_and_loses_nothing() {
    let root = tempfile::tempdir().unwrap();
    test_support::save_paused_export(&root, PauseReason::User);
    let removed = test_support::save_book(&root, 2);
    let library = test_support::folders(&root).library;
    let ffmpeg = || Arc::new(platform::ffmpeg_locator(root.path()));
    let (host, _) = breaking_host(&root, &[HANGS_AT_THE_PHONES], ffmpeg());
    let desk = desk_over(&host);
    let address = desk.enable();
    let session = Phone::pair(&desk, address, "0.4.0").0.open_session(address);
    let removal = Arc::new(BookRemoval::new(host.clone()));
    let backups = Arc::new(Backups::new(host.clone(), "0.4.0"));
    removal.remove(removed.as_str(), false).unwrap();

    let item = Item { item_id: 1, voice_id: "af_heart".into(), text: PHONES_SENTENCE.into(), urgent: true };
    session.make(Make { batch_id: 1, items: vec![item] }).unwrap();
    wait_until(|| voice_folder(&root).join("hangs").exists());
    let services = host.services().unwrap();
    services.exports.as_ref().unwrap().resume_one.run(&RequestContext::new("test"), ExportId::new(PAUSED_EXPORT)).unwrap();
    drop(services);
    wait_until(|| export_of(&host).status == ExportStatus::Running);

    let started = Instant::now();
    Closing { host, removal, helper: Some(desk.helper.clone()), backups: Some(backups.clone()) }.run();

    assert!(started.elapsed() < PROMPTLY, "{:?}", started.elapsed());
    assert_eq!(last_events(&session), (Vec::new(), ClosedReason::Bye(ByeReason::Quit)), "a goodbye, and no failure before it");
    assert!(desk.helper.wait_ended(Duration::ZERO), "nothing of the helper goes on");
    let voices = voice_programs(&root);
    assert_eq!(voices.len(), 1, "nothing was tried again");
    #[cfg(target_os = "linux")]
    assert!(!Path::new("/proc").join(&voices[0]).exists());
    let left = FsExportRecordStore::new(&library).load_all().unwrap().remove(0).export;
    assert_eq!((left.status, left.paused_by, left.error), (ExportStatus::Paused, Some(PauseReason::System), None));
    assert_eq!(FsDocumentRepository::new(&library).list_removed().unwrap(), [], "the removed book is deleted, not left for the next start");
    let too_late = backups.save(BackupSettings::default(), &root.path().join("late.lectrice-backup"));
    assert_eq!(too_late.unwrap_err().primary(), ErrorName::RequestCancelled);

    let (host, _) = breaking_host(&root, &[], ffmpeg());
    wait_until(|| export_of(&host).status == ExportStatus::Done);
}
