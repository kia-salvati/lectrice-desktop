//! The JSON the page receives: the contract in `docs/2026-10-24-desktop-model-contract.md`.

use lectrice_desktop_infra::models::Manifest;
use serde_json::{Value, json};

use super::*;
use crate::commands::CommandError;

fn overview(download: InstallState, engine: EngineStatus) -> ModelOverview {
    let bundle = Manifest::builtin().unwrap().bundle("kokoro-en-v1_0-fast").unwrap().clone();
    let exports = vec![ExportUse { export_id: "e1".into(), title: "Quarterly Notes".into() }];
    let bundles = vec![BundleOverview { bundle, installed: true, active: true, partial_bytes: 0, needed_bytes: 505, exports, voice_count: 28 }];
    ModelOverview {
        bundles,
        active_bundle: Some("kokoro-en-v1_0-fast".into()),
        engine,
        failed_switch: None,
        download,
        free_bytes: Some(1000),
        setup_dismissed: false,
    }
}

fn to_json(overview: ModelOverview) -> Value {
    serde_json::to_value(ModelStatusDto::from(overview)).unwrap()
}

#[test]
fn the_status_has_bundles_engine_and_download() {
    let downloading = InstallState::Downloading {
        bundle_id: "kokoro-en-v1_0-fast".into(),
        bytes_done: 10,
        bytes_total: 100,
        bytes_per_second: Some(5),
        seconds_left: Some(18),
        retrying: false,
    };

    let status = to_json(overview(downloading, EngineStatus::Ready { bundle_id: Some("kokoro-en-v1_0-fast".into()) }));

    assert_eq!(
        status,
        json!({
            "bundles": [{
                "id": "kokoro-en-v1_0-fast",
                "variant": "fast",
                "name": "Fast",
                "modelName": "Kokoro 82M v1.0",
                "buildName": "Lectrice build, runs partly in 8-bit",
                "archiveName": "kokoro-lectrice-q8-multi-lang-v1_0.tar.bz2",
                "downloadBytes": 140_395_500,
                "installedBytes": 169_233_154,
                "installed": true,
                "active": true,
                "partialBytes": 0,
                "neededBytes": 505,
                "usedByExports": [{ "exportId": "e1", "title": "Quarterly Notes" }],
                "voiceCount": 28,
                "folderName": "kokoro-lectrice-q8-multi-lang-v1_0"
            }],
            "activeBundleId": "kokoro-en-v1_0-fast",
            "engine": { "state": "ready", "bundleId": "kokoro-en-v1_0-fast" },
            "failedSwitch": null,
            "download": {
                "state": "downloading",
                "bundleId": "kokoro-en-v1_0-fast",
                "bytesDone": 10,
                "bytesTotal": 100,
                "bytesPerSecond": 5,
                "secondsLeft": 18,
                "retrying": false
            },
            "freeBytes": 1000,
            "setupDismissed": false
        })
    );
}

#[test]
fn every_bundle_reaches_the_page_with_its_model_and_build_name() {
    for bundle in Manifest::builtin().unwrap().bundles {
        let (model_name, build_name) = (bundle.model_name.clone(), bundle.build_name.clone());

        let dto = BundleDto::from(BundleOverview {
            bundle,
            installed: false,
            active: false,
            partial_bytes: 0,
            needed_bytes: 0,
            exports: Vec::new(),
            voice_count: 28,
        });

        let sent = serde_json::to_value(dto).unwrap();
        assert_eq!((&sent["modelName"], &sent["buildName"]), (&json!(model_name), &json!(build_name)));
    }
}

#[test]
fn failures_carry_the_registry_error() {
    let failed = InstallState::Failed { bundle_id: None, source: InstallSource::Import, step: InstallStep::Check, error: ErrorName::ModelChecksumMismatch };
    let engine =
        EngineStatus::Failed { bundle_id: None, trouble: VoiceTrouble::Memory, shortage: Some(MemoryShortage { needed_bytes: 650, available_bytes: 100 }) };

    let mut overview = overview(failed, engine);
    overview.failed_switch = Some(FailedSwitch { bundle_id: "b".into(), shortage: None });
    let status = to_json(overview);

    assert_eq!(
        status["download"],
        json!({ "state": "failed", "bundleId": null, "source": "import", "step": "check", "error": { "name": "ModelChecksumMismatch", "code": 4003, "message": "The downloaded voice model is damaged." } })
    );
    assert_eq!(status["engine"]["state"], "failed");
    assert_eq!((&status["engine"]["error"]["name"], &status["engine"]["reason"]), (&json!("SpeechEngineUnavailable"), &json!("memory")));
    assert_eq!(status["engine"]["memory"], json!({ "neededBytes": 650, "availableBytes": 100 }));
    assert_eq!(status["failedSwitch"], json!({ "bundleId": "b", "memory": null }));
}

#[test]
fn every_reason_for_no_voice_has_its_name() {
    for (trouble, name) in
        [(VoiceTrouble::Memory, "memory"), (VoiceTrouble::VoiceFiles, "voiceFiles"), (VoiceTrouble::Program, "program"), (VoiceTrouble::Unknown, "unknown")]
    {
        let status = to_json(overview(InstallState::Idle, EngineStatus::Failed { bundle_id: Some("b".into()), trouble, shortage: None }));
        assert_eq!((&status["engine"]["reason"], &status["engine"]["memory"]), (&json!(name), &json!(null)));
    }
}

#[test]
fn every_download_state_has_its_name() {
    let id = || "b".to_string();
    let states = [
        (InstallState::Idle, "idle"),
        (InstallState::Starting { bundle_id: id(), bytes_done: 0, bytes_total: 1 }, "starting"),
        (InstallState::Paused { bundle_id: id(), bytes_done: 0, bytes_total: 1 }, "paused"),
        (
            InstallState::WaitingForNetwork { bundle_id: id(), bytes_done: 0, bytes_total: 1, retry_in_seconds: 30, reason: WaitReason::Server },
            "waitingForNetwork",
        ),
        (InstallState::Checking { bundle_id: None, source: InstallSource::Import }, "checking"),
        (InstallState::Unpacking { bundle_id: id(), source: InstallSource::Download }, "unpacking"),
        (InstallState::NoSpace { bundle_id: id(), source: InstallSource::Download, needed_bytes: 2, free_bytes: 1 }, "noSpace"),
    ];

    for (state, name) in states {
        assert_eq!(to_json(overview(state, EngineStatus::Missing))["download"]["state"], name);
    }
    assert_eq!(to_json(overview(InstallState::Idle, EngineStatus::Missing))["engine"], json!({ "state": "missing" }));
}

#[test]
fn a_command_error_has_the_registry_shape() {
    let error = CommandError::from(AppError::new(ErrorName::RequestInvalid).with_detail("internal detail"));

    assert_eq!(serde_json::to_value(error).unwrap(), json!({ "error": { "name": "RequestInvalid", "code": 1000, "message": "This request isn't valid." } }));
}
