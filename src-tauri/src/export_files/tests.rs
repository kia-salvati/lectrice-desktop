use std::fs;

use lectrice_domain::ExportRecordStore;
use lectrice_infra::FsExportRecordStore;
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::test_support;

const EXPORT_ID: &str = "export-1";
const DOCUMENT_ID: &str = "0000000000000000000000000000000000000000000000000000000000000001";
/// Invented for the test, not a book.
const TITLE: &str = "Notes: On Gardens?";
const AUDIO: &[u8] = b"not really audio";

/// A done export whose file is in the app's library folder, written before the core starts (it loads the records).
fn done_export(root: &TempDir) -> PathBuf {
    let library = test_support::folders(root).library;
    let file = library.join("exports").join("doc").join("af_heart.m4b");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, AUDIO).unwrap();
    let record = json!({
        "export": {
            "id": EXPORT_ID, "documentId": DOCUMENT_ID, "voiceId": "af_heart", "format": "m4b", "title": TITLE,
            "status": "done", "sentencesDone": 4, "sentencesTotal": 4, "fileBytes": AUDIO.len(),
            "location": { "kind": "appStorage", "path": file }
        },
        "readSkipped": false,
        "createdAt": "2026-10-25T10:00:00Z",
        "file": file
    });
    FsExportRecordStore::new(&library).save(&serde_json::from_value(record).unwrap()).unwrap();
    file
}

fn files(root: &TempDir) -> ExportFiles {
    ExportFiles::new(test_support::host(root, None, None))
}

#[test]
fn the_suggested_name_is_title_and_voice_without_forbidden_characters() {
    let root = tempfile::tempdir().unwrap();
    done_export(&root);

    // No engine here, so the voice keeps its id.
    assert_eq!(files(&root).suggested_name(EXPORT_ID).unwrap(), "Notes On Gardens - af_heart.m4b");
}

#[test]
fn save_as_moves_the_file_and_marks_the_export_saved() {
    let root = tempfile::tempdir().unwrap();
    let original = done_export(&root);
    let music = tempfile::tempdir().unwrap();
    let files = files(&root);

    let saved_at = files.save_to(EXPORT_ID, &music.path().join("Gardens")).unwrap();

    let target = music.path().join("Gardens.m4b");
    assert_eq!(saved_at, target.to_str().unwrap(), "the extension is added");
    assert_eq!(fs::read(&target).unwrap(), AUDIO);
    assert!(!original.exists(), "moved, not copied");
    let listed = files.list().unwrap();
    assert_eq!(listed[0].location, Some(ExportLocation::Shared { uri: saved_at }));
    assert_eq!(files.file_path(EXPORT_ID).unwrap(), target, "Show in folder follows the file");
    assert_eq!(files.suggested_name(EXPORT_ID).unwrap_err().primary(), ErrorName::RequestInvalid, "saved once");
}

#[test]
fn a_failed_move_keeps_the_export_in_lectrice() {
    let root = tempfile::tempdir().unwrap();
    let original = done_export(&root);
    let files = files(&root);

    let error = files.save_to(EXPORT_ID, &root.path().join("no-such-folder").join("Gardens.m4b")).unwrap_err();

    assert_eq!(error.primary(), ErrorName::StorageFailed);
    assert!(original.is_file());
    assert_eq!(files.file_path(EXPORT_ID).unwrap(), original);
}

#[test]
fn a_file_deleted_outside_lectrice_is_reported_as_gone() {
    let root = tempfile::tempdir().unwrap();
    fs::remove_file(done_export(&root)).unwrap();

    assert_eq!(files(&root).file_path(EXPORT_ID).unwrap_err().primary(), ErrorName::ExportNotFound);
}

#[test]
fn an_unknown_export_is_not_found() {
    let root = tempfile::tempdir().unwrap();

    assert_eq!(files(&root).suggested_name("nope").unwrap_err().primary(), ErrorName::ExportNotFound);
}

#[test]
fn a_typed_m4b_extension_is_kept_in_any_case() {
    assert_eq!(with_extension(Path::new("/m/Book.M4B"), ExportFormat::M4b), Path::new("/m/Book.M4B"));
    assert_eq!(with_extension(Path::new("/m/Book.v2"), ExportFormat::M4b), Path::new("/m/Book.v2.m4b"));
}

#[test]
fn an_added_extension_never_replaces_a_file_the_dialog_didnt_ask_about() {
    let music = tempfile::tempdir().unwrap();
    fs::write(music.path().join("Book.m4b"), AUDIO).unwrap();

    assert_eq!(with_extension(&music.path().join("Book"), ExportFormat::M4b), music.path().join("Book (2).m4b"));
    assert_eq!(with_extension(&music.path().join("Book.m4b"), ExportFormat::M4b), music.path().join("Book.m4b"), "typed in full: the dialog asked");
}
