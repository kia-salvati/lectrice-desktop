//! Against the real storage in a temporary folder: a removal takes the book's own files and nothing else.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use lectrice_domain::{
    Block, BlockKind, Document, DocumentMeta, DocumentWriter, EncodedImage, ExportRecordStore, FigureImage, ImageFormat, ImageId, ListOptions, SentenceId,
    Timestamp,
};
use lectrice_infra::{FsDocumentRepository, FsExportRecordStore};
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::test_support;

const BOOK: &str = "0000000000000000000000000000000000000000000000000000000000000001";
const OTHER: &str = "0000000000000000000000000000000000000000000000000000000000000002";
const PDF: &[u8] = b"%PDF-1.7 invented";
const AUDIO: &[u8] = b"not really audio";
const PICTURE: &[u8] = b"not really a picture";
const READING_PLACE: u32 = 3;

struct Setup {
    root: TempDir,
    removal: BookRemoval,
    library: PathBuf,
    cache: PathBuf,
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_timestamp(seconds, 0).unwrap()
}

fn write(path: PathBuf, bytes: &[u8]) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    path
}

fn picture() -> EncodedImage {
    EncodedImage { id: ImageId::from_digest(&[7; 32], ImageFormat::Png), width: 30, height: 20, bytes: PICTURE.to_vec() }
}

/// A book with one figure, whose picture is a file of its own.
fn save_book(library: &Path, id: &str) {
    let picture = picture();
    let figure = Block {
        id: 0,
        kind: BlockKind::Figure,
        level: None,
        page_index: 1,
        spoken: false,
        text: None,
        sentences: Vec::new(),
        cue: None,
        image: Some(FigureImage { id: picture.id.clone(), width: picture.width, height: picture.height, column_share: 1.0 }),
    };
    let document = Document {
        id: DocumentId::parse(id).unwrap(),
        title: "Notes on Gardens".into(),
        source_file_name: "notes.pdf".into(),
        page_count: 1,
        cleaner_version: 1,
        pages: Vec::new(),
        toc: Vec::new(),
        blocks: vec![figure],
    };
    // As `meta.json` has it: the fields a newer core adds are optional there.
    let meta: DocumentMeta = serde_json::from_value(json!({ "addedAt": at(1), "lastOpenedAt": at(2), "lastSentenceId": READING_PLACE })).unwrap();
    let repository = FsDocumentRepository::new(library);
    repository.save_image(&document.id, &picture).unwrap();
    repository.save(&document, PDF, &meta).unwrap();
}

fn save_export(library: &Path, export_id: &str, document_id: &str, status: &str, location: serde_json::Value) {
    let record = json!({
        "export": {
            "id": export_id, "documentId": document_id, "voiceId": "af_heart", "format": "m4b", "title": "Notes on Gardens",
            "status": status, "pausedBy": (status == "paused").then_some("user"), "sentencesDone": 4, "sentencesTotal": 4,
            "fileBytes": AUDIO.len(), "location": location
        },
        "readSkipped": false,
        "createdAt": "2026-12-20T10:00:00Z",
        "file": location["path"]
    });
    FsExportRecordStore::new(library).save(&serde_json::from_value(record).unwrap()).unwrap();
}

/// Two books, each with a picture, a cached clip and a finished export in Lectrice. The first also has an export saved outside and
/// an unfinished one with a part.
fn setup() -> Setup {
    let root = tempfile::tempdir().unwrap();
    let folders = test_support::folders(&root);
    let library = folders.library.clone();
    for id in [BOOK, OTHER] {
        save_book(&library, id);
        write(folders.cache.join("audio").join(id).join("c1/engine/af_heart/0.wav"), AUDIO);
        let file = write(library.join("exports").join(id).join("af_heart.m4b"), AUDIO);
        save_export(&library, &format!("done-{}", &id[63..]), id, "done", json!({ "kind": "appStorage", "path": file }));
    }
    let saved = write(root.path().join("Music/Gardens.m4b"), AUDIO);
    save_export(&library, "saved", BOOK, "done", json!({ "kind": "shared", "uri": saved }));
    save_export(&library, "unfinished", BOOK, "paused", json!(null));
    write(library.join("exports/parts/unfinished/part-0000.wav"), AUDIO);
    write(folders.models.join("some-model/model.onnx"), AUDIO);
    let removal = BookRemoval::new(test_support::host(&root, None, None));
    Setup { removal, library, cache: folders.cache, root }
}

impl Setup {
    /// Every file below the test's root but the logs.
    fn files(&self) -> BTreeSet<PathBuf> {
        let mut files = BTreeSet::new();
        let mut folders = vec![self.root.path().to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    files.insert(path.strip_prefix(self.root.path()).unwrap().to_path_buf());
                }
            }
        }
        files
    }

    fn listed(&self) -> Vec<String> {
        let page = self.removal.services().unwrap().documents.list_recent.run(&context(), ListOptions::default()).unwrap();
        let mut ids: Vec<String> = page.items.into_iter().map(|book| book.id.to_string()).collect();
        ids.sort();
        ids
    }

    fn relative(&self, path: PathBuf) -> PathBuf {
        path.strip_prefix(self.root.path()).unwrap().to_path_buf()
    }

    /// The files of [`BOOK`] a removal always takes.
    fn own_files(&self) -> BTreeSet<PathBuf> {
        let book = self.library.join("library").join(BOOK);
        [
            book.join("original.pdf"),
            book.join("document.json"),
            book.join("meta.json"),
            book.join("length.json"),
            book.join("images").join(picture().id.as_str()),
            self.cache.join("audio").join(BOOK).join("c1/engine/af_heart/0.wav"),
            self.library.join("exports/parts/unfinished/part-0000.wav"),
            self.library.join("exports/jobs/unfinished.json"),
        ]
        .into_iter()
        .map(|path| self.relative(path))
        .collect()
    }
}

#[test]
fn the_facts_count_what_goes_and_the_audiobooks_still_in_lectrice() {
    let setup = setup();

    let facts = setup.removal.facts(BOOK).unwrap();

    let own = |name: &str| fs::metadata(setup.library.join("library").join(BOOK).join(name)).unwrap().len();
    let book_bytes = own("original.pdf") + own("document.json") + own("meta.json") + own("length.json") + PICTURE.len() as u64;
    let audio = AUDIO.len() as u64;
    assert_eq!(facts, RemovalFacts { freed_bytes: book_bytes + audio, has_unfinished_export: true, export_files: 1, export_bytes: audio });
    assert_eq!(setup.removal.facts("../library").unwrap_err().primary(), ErrorName::DocumentNotFound);
}

#[test]
fn a_removal_deletes_only_the_books_own_files_and_keeps_its_finished_exports() {
    let setup = setup();
    let before = setup.files();
    let own = setup.own_files();
    assert!(own.is_subset(&before), "{before:?}");

    setup.removal.remove(BOOK, false).unwrap();
    assert_eq!(setup.listed(), [OTHER]);
    assert_eq!(setup.files(), before, "nothing is deleted while it can be undone");

    setup.removal.purge().unwrap();

    assert_eq!(before.difference(&setup.files()).cloned().collect::<BTreeSet<_>>(), own);
    let kept = exports_of(&setup.removal.services().unwrap(), &DocumentId::parse(BOOK).unwrap()).unwrap();
    assert_eq!(kept.iter().map(|export| export.id.as_str()).collect::<Vec<_>>(), ["saved", "done-1"]);
}

#[test]
fn exports_in_lectrice_go_too_only_when_asked_and_saved_files_never() {
    let setup = setup();
    let before = setup.files();

    setup.removal.remove(BOOK, true).unwrap();
    setup.removal.purge().unwrap();

    let mut expected = setup.own_files();
    let exports = setup.library.join("exports");
    let finished = [exports.join(BOOK).join("af_heart.m4b"), exports.join("jobs/done-1.json"), exports.join("jobs/saved.json")];
    expected.extend(finished.map(|path| setup.relative(path)));
    assert_eq!(before.difference(&setup.files()).cloned().collect::<BTreeSet<_>>(), expected);
    assert!(setup.root.path().join("Music/Gardens.m4b").is_file());
}

#[test]
fn undo_brings_the_book_back_with_its_reading_place() {
    let setup = setup();
    let before = setup.files();

    setup.removal.remove(BOOK, true).unwrap();
    setup.removal.restore(BOOK).unwrap();
    setup.removal.purge().unwrap();

    assert_eq!(setup.listed(), [BOOK, OTHER]);
    assert_eq!(setup.files(), before);
    let services = setup.removal.services().unwrap();
    let page = services.documents.list_recent.run(&context(), ListOptions::default()).unwrap();
    assert!(page.items.iter().all(|book| book.last_sentence_id == Some(SentenceId(READING_PLACE))));
}

#[test]
fn each_removed_book_can_be_brought_back_until_the_purge() {
    let setup = setup();
    let before = setup.files();

    setup.removal.remove(BOOK, false).unwrap();
    setup.removal.remove(OTHER, false).unwrap();
    assert!(setup.listed().is_empty());
    assert_eq!(setup.files(), before, "nothing is deleted while it can be undone");

    setup.removal.restore(BOOK).unwrap();
    setup.removal.purge().unwrap();

    assert_eq!(setup.listed(), [BOOK]);
    assert!(!setup.library.join("library").join(OTHER).exists());
    assert_eq!(setup.removal.restore(OTHER).unwrap_err().primary(), ErrorName::DocumentNotFound);
}

#[test]
fn each_removed_book_keeps_its_own_answer_about_the_audiobooks() {
    let setup = setup();
    let audiobook = |id: &str| setup.library.join("exports").join(id).join("af_heart.m4b");

    setup.removal.remove(BOOK, true).unwrap();
    setup.removal.remove(OTHER, false).unwrap();
    setup.removal.purge().unwrap();

    assert!(!audiobook(BOOK).exists());
    assert!(audiobook(OTHER).is_file());
}

/// Added again and removed again while the undo time of another book kept the first removal from ending.
#[test]
fn the_last_answer_about_a_book_counts() {
    let setup = setup();

    setup.removal.remove(BOOK, true).unwrap();
    setup.removal.services().unwrap().library.restore.run(&context(), DocumentId::parse(BOOK).unwrap()).unwrap();
    setup.removal.remove(BOOK, false).unwrap();
    setup.removal.purge().unwrap();

    assert!(setup.library.join("exports").join(BOOK).join("af_heart.m4b").is_file());
}
