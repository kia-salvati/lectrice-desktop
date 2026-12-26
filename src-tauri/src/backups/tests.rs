//! Over the real core with an empty library. What is restored into which book is the core's to test.

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::test_support;

const BOOK: &str = "00000000000000000000000000000000000000000000000000000000000000aa";
/// Invented for the test.
const TITLE: &str = "The Garden Path";

struct Desk {
    backups: Backups,
    folder: TempDir,
    root: TempDir,
}

impl Desk {
    fn start() -> Self {
        let root = tempfile::tempdir().unwrap();
        Self { backups: Backups::new(test_support::host(&root, None, None), "0.3.0"), folder: tempfile::tempdir().unwrap(), root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn file(&self, name: &str, content: &[u8]) -> PathBuf {
        fs::write(self.path(name), content).unwrap();
        self.path(name)
    }

    /// Of a phone, with one book that isn't here.
    fn phone_backup(&self) -> PathBuf {
        let backup = json!({
            "format": "lectrice-backup", "version": 1, "createdAt": "2026-12-01T10:00:00Z", "app": { "kind": "android", "version": "0.2.0" },
            "settings": { "speedPercent": 110, "theme": "black" },
            "books": [{ "id": BOOK, "title": TITLE, "customTitle": true, "lastOpenedAt": "2026-11-30T10:00:00Z" }]
        });
        self.file("phone.json", backup.to_string().as_bytes())
    }

    fn open_error(&self, path: &Path) -> ErrorName {
        self.backups.open(path).unwrap_err().primary()
    }
}

#[test]
fn a_backup_is_saved_with_the_app_and_its_settings_and_can_be_opened() {
    let desk = Desk::start();
    let target = desk.path("backup.json");
    let settings = BackupSettings { speed_percent: Some(125), theme: Some("dark".into()), ..BackupSettings::default() };

    let saved = desk.backups.save(settings, &target).unwrap();

    let file: Value = serde_json::from_slice(&fs::read(&target).unwrap()).unwrap();
    assert_eq!(file["app"], json!({ "kind": "desktop", "version": "0.3.0" }));
    assert_eq!(file["settings"], json!({ "speedPercent": 125, "theme": "dark", "corrections": { "off": [] } }));
    assert_eq!(
        serde_json::to_value(&saved).unwrap(),
        json!({ "savedAt": file["createdAt"], "books": 0, "booksLeftOut": 0, "waitingLeftOut": 0 }),
        "as the page gets it"
    );
    let opened = serde_json::to_value(desk.backups.open(&target).unwrap()).unwrap();
    assert_eq!((&opened["summary"]["device"], &opened["summary"]["hasSettings"]), (&json!("desktop"), &json!(true)));
}

/// Both ways, in the names the page uses: a switch that is off must not come back as one that was never said.
#[test]
fn every_setting_of_the_page_comes_back_as_it_was() {
    let desk = Desk::start();
    let page = json!({
        "voiceId": "af_heart", "speedPercent": 125, "readSkipped": true, "readFootnotes": false, "textSize": 19, "theme": "dark",
        "stepBack": false, "stayAwake": false, "letterKeys": false, "pauses": "long",
        "page": { "paper": "cream", "letters": "clear", "lines": "wide", "spacing": "usual", "width": "narrow", "quiet": true }
    });
    let target = desk.path("backup.json");

    desk.backups.save(serde_json::from_value(page.clone()).unwrap(), &target).unwrap();

    let token = desk.backups.open(&target).unwrap().token;
    let mut report = serde_json::to_value(desk.backups.restore(&token, true, &[]).unwrap()).unwrap();
    let corrections = report["settings"].as_object_mut().unwrap().remove("corrections");
    assert_eq!((&report["settings"], corrections), (&page, Some(json!({ "off": [] }))), "the core adds the corrections");
}

#[test]
fn a_restore_uses_the_bytes_that_were_read_and_lets_them_go() {
    let desk = Desk::start();
    let path = desk.phone_backup();
    let OpenedBackup { token, summary } = desk.backups.open(&path).unwrap();
    assert_eq!((summary.books_here, summary.books_missing, summary.device), (0, 1, BackupDevice::Android));
    fs::write(&path, "changed meanwhile").unwrap();

    let report = desk.backups.restore(&token, true, &[]).unwrap();

    assert_eq!((report.books_waiting, report.settings.unwrap().speed_percent), (1, Some(110)));
    assert_eq!(desk.backups.waiting().unwrap(), 1, "until its PDF is added");
    assert_eq!(desk.backups.restore(&token, true, &[]).unwrap_err().primary(), ErrorName::FileUnreadable, "let go");
    let again = desk.phone_backup();
    let token = desk.backups.open(&again).unwrap().token;
    assert_eq!(desk.backups.restore(&token, false, &[BOOK.into()]).unwrap().settings, None);
}

#[test]
fn waiting_books_are_forgotten_for_good() {
    let desk = Desk::start();
    let token = desk.backups.open(&desk.phone_backup()).unwrap().token;
    desk.backups.restore(&token, false, &[]).unwrap();

    assert_eq!((desk.backups.forget_waiting().unwrap(), desk.backups.waiting().unwrap()), (1, 0));

    let target = desk.path("later.json");
    desk.backups.save(BackupSettings::default(), &target).unwrap();
    let file: Value = serde_json::from_slice(&fs::read(&target).unwrap()).unwrap();
    assert_eq!(file["books"], json!([]), "and not passed on");
}

#[test]
fn a_failed_restore_can_be_tried_again() {
    let desk = Desk::start();
    let token = desk.backups.open(&desk.phone_backup()).unwrap().token;
    assert!(desk.backups.restore(&token, true, &[BOOK.into(), "../../etc".into()]).is_err(), "not the id of a book");
    // The waiting places can't be written where a folder has their name.
    let in_the_way = test_support::folders(&desk.root).library.join("waiting-places.json");
    fs::create_dir(&in_the_way).unwrap();
    assert_eq!(desk.backups.restore(&token, true, &[]).unwrap_err().primary(), ErrorName::StorageFailed);

    fs::remove_dir(&in_the_way).unwrap();

    assert_eq!(desk.backups.restore(&token, true, &[]).unwrap().books_waiting, 1);
}

#[test]
fn one_backup_is_held_and_a_token_only_fits_its_own() {
    let desk = Desk::start();
    let first = desk.backups.open(&desk.phone_backup()).unwrap().token;
    assert_eq!(desk.open_error(&desk.file("bad.json", b"{}")), ErrorName::BackupInvalid);
    assert!(desk.backups.held(&first).is_some(), "a file that is no backup changes nothing");

    let second = desk.backups.open(&desk.phone_backup()).unwrap().token;
    assert!(desk.backups.held(&first).is_none());
    desk.backups.discard(&first);
    desk.backups.discard("nonsense");
    assert!(desk.backups.held(&second).is_some());

    desk.backups.discard(&second);
    assert_eq!(desk.backups.restore(&second, true, &[]).unwrap_err().primary(), ErrorName::FileUnreadable);
}

#[test]
fn what_is_no_backup_is_refused_by_name() {
    let desk = Desk::start();
    let newer = json!({ "format": "lectrice-backup", "version": 99 }).to_string();
    assert_eq!(desk.open_error(&desk.file("newer.json", newer.as_bytes())), ErrorName::BackupTooNew);
    assert_eq!(desk.open_error(&desk.file("empty.json", b"")), ErrorName::BackupInvalid);
    assert_eq!(desk.open_error(&desk.path("missing.json")), ErrorName::FileUnreadable);
    assert_eq!(desk.open_error(desk.folder.path()), ErrorName::FileUnreadable);
}

/// Its size is looked at first: this file would be 100 GB in memory.
#[cfg(unix)]
#[test]
fn a_huge_file_is_refused_before_it_is_read() {
    let desk = Desk::start();
    let path = desk.file("huge.json", b"");
    fs::File::options().write(true).open(&path).unwrap().set_len(100 << 30).unwrap();

    assert_eq!(desk.open_error(&path), ErrorName::BackupInvalid);
    assert_eq!(desk.open_error(Path::new("/dev/zero")), ErrorName::FileUnreadable);
}

#[test]
fn quitting_ends_a_restore() {
    let desk = Desk::start();
    let token = desk.backups.open(&desk.phone_backup()).unwrap().token;

    desk.backups.stop();

    assert_eq!(desk.backups.restore(&token, true, &[]).unwrap_err().primary(), ErrorName::RequestCancelled);
}

#[test]
fn quitting_waits_for_a_file_being_written_and_no_new_one_is_begun() {
    let desk = Desk::start();
    let writes = &desk.backups.writes;
    let writing = writes.start();
    assert!(!writes.wait_ended(Duration::from_millis(20)));

    std::thread::scope(|scope| {
        let quitting = scope.spawn(|| writes.wait_ended(Duration::from_secs(20)));
        std::thread::sleep(Duration::from_millis(20));
        drop(writing);
        assert!(quitting.join().unwrap());
    });

    desk.backups.stop();
    let target = desk.path("backup.json");
    assert_eq!(desk.backups.write(&target, b"{}").unwrap_err().primary(), ErrorName::RequestCancelled);
    assert_eq!((target.exists(), writes.wait_ended(Duration::ZERO)), (false, true));
}

#[test]
fn a_backup_that_cant_be_written_is_told_and_leaves_nothing() {
    let desk = Desk::start();
    // A folder has the picked name, so the finished file can't take its place.
    let target = desk.path("backup.json");
    fs::create_dir(&target).unwrap();

    for _ in 0..3 {
        assert_eq!(desk.backups.save(BackupSettings::default(), &target).unwrap_err().primary(), ErrorName::StorageFailed);
    }

    assert_eq!(fs::read_dir(desk.folder.path()).unwrap().count(), 1);
}

#[test]
fn a_page_that_starts_anew_lets_go_of_the_opened_backup() {
    let desk = Desk::start();
    let token = desk.backups.open(&desk.phone_backup()).unwrap().token;

    desk.backups.page_started();

    assert_eq!(desk.backups.restore(&token, true, &[]).unwrap_err().primary(), ErrorName::FileUnreadable);
}
