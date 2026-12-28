use std::fs;

use tempfile::TempDir;

use super::*;

const PDF: &[u8] = b"%PDF-1.7 not really";
const MAX_BYTES: u64 = 4096;

fn file(root: &TempDir, name: &str, content: &[u8]) -> PathBuf {
    let path = root.path().join(name);
    fs::write(&path, content).unwrap();
    path
}

fn accepted(arguments: &[&OsStr], folder: &Path) -> Vec<String> {
    let files = OpenFiles::default();
    files.accept(arguments, folder);
    files.take().files.into_iter().map(|file| file.name).collect()
}

fn read(files: &OpenFiles, token: &str) -> Result<Vec<u8>, ErrorName> {
    files.read(token, MAX_BYTES, |_| b"<".to_vec(), b">").map_err(|error| error.primary())
}

/// Opens `name` and answers its token.
fn open(files: &OpenFiles, root: &TempDir, name: &str) -> String {
    assert!(files.accept([name], root.path()));
    files.take().files.pop().unwrap().token
}

#[test]
fn names_are_taken_as_file_managers_and_shells_give_them() {
    let root = tempfile::tempdir().unwrap();
    for name in ["Garden Plans.pdf", "Bücher ü 本.PDF", "100 % sure.pdf", "a'b;c$(d).pdf"] {
        let path = file(&root, name, PDF);
        assert_eq!(accepted(&[path.as_os_str()], Path::new("")), [name], "an absolute name needs no folder");
        assert_eq!(accepted(&[OsStr::new(name)], root.path()), [name], "a relative one is looked up in the caller's");
    }
    fs::create_dir(root.path().join("sub")).unwrap();
    assert_eq!(accepted(&[OsStr::new("../100 % sure.pdf")], &root.path().join("sub")), ["100 % sure.pdf"]);
}

#[test]
fn what_is_no_existing_normal_file_is_left_out() {
    let root = tempfile::tempdir().unwrap();
    file(&root, "--option", PDF);
    file(&root, "book.pdf", PDF);
    fs::create_dir(root.path().join("folder.pdf")).unwrap();
    let address = format!("file://{}/book.pdf", root.path().display());
    let refused = ["", "--option", "-", "missing.pdf", "folder.pdf", ".", "https://example.com/book.pdf", &address, "book.pdf/", "book.pdf\0"];

    assert_eq!(accepted(&refused.map(OsStr::new), root.path()), Vec::<String>::new());
    assert_eq!(accepted(&[OsStr::new("book.pdf")], Path::new("")), Vec::<String>::new(), "a relative name without a folder");
}

/// The page names it as "not a PDF"; it doesn't disappear without a word.
#[test]
fn a_file_that_is_no_pdf_gets_in_and_fails_when_it_is_read() {
    let root = tempfile::tempdir().unwrap();
    let files = OpenFiles::default();
    for (name, content, expected) in [
        ("notes.txt", &b"just text"[..], ErrorName::PdfInvalid),
        ("empty.pdf", b"", ErrorName::UploadMissingFile),
        ("huge.pdf", &[PDF, &[b'x'; MAX_BYTES as usize]].concat(), ErrorName::UploadTooLarge),
    ] {
        file(&root, name, content);
        let token = open(&files, &root, name);
        assert_eq!(read(&files, &token), Err(expected), "{name}");
        assert_eq!(read(&files, &token), Err(ErrorName::FileUnreadable), "{name}: the token is used up");
    }
}

#[test]
fn each_file_is_handed_out_and_read_once() {
    let root = tempfile::tempdir().unwrap();
    file(&root, "a.pdf", PDF);
    file(&root, "b.pdf", &[&[b' '; 900], PDF, &[b'x'; 2000]].concat());
    let files = OpenFiles::default();

    assert!(files.accept(["a.pdf", "missing.pdf", "b.pdf"], root.path()));
    assert!(files.accept(["a.pdf"], root.path()));
    let taken = files.take().files;

    assert_eq!(taken.iter().map(|file| (file.name.as_str(), file.size_bytes)).collect::<Vec<_>>(), [("a.pdf", 19), ("b.pdf", 2919), ("a.pdf", 19)]);
    assert_eq!(files.take(), OpenedFiles::default());
    assert_eq!(read(&files, &taken[0].token).unwrap(), b"<%PDF-1.7 not really>");
    assert_eq!(read(&files, &taken[1].token).unwrap().len(), 2921, "all of a file longer than the part with the header");
    assert_eq!(read(&files, &taken[0].token), Err(ErrorName::FileUnreadable));
    assert_eq!(read(&files, "nonsense"), Err(ErrorName::FileUnreadable));
}

#[test]
fn a_file_that_changed_meanwhile_is_checked_again() {
    let root = tempfile::tempdir().unwrap();
    let files = OpenFiles::default();
    let path = file(&root, "book.pdf", PDF);

    let gone = open(&files, &root, "book.pdf");
    fs::remove_file(&path).unwrap();
    assert_eq!(read(&files, &gone), Err(ErrorName::FileUnreadable));

    file(&root, "book.pdf", PDF);
    let folder = open(&files, &root, "book.pdf");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(read(&files, &folder), Err(ErrorName::FileUnreadable));
}

#[test]
fn names_are_safe_to_show_and_to_send() {
    let root = tempfile::tempdir().unwrap();
    if cfg!(windows) {
        return;
    }
    file(&root, "a\"b\\c\nd\u{202e}fdp.pdf", PDF);

    assert_eq!(accepted(&[OsStr::new("a\"b\\c\nd\u{202e}fdp.pdf")], root.path()), ["a'b_c dfdp.pdf"]);
}

fn take(files: &OpenFiles) -> (Vec<String>, usize) {
    let OpenedFiles { files, left_out } = files.take();
    (files.into_iter().map(|file| file.token).collect(), left_out)
}

#[test]
fn a_flood_of_files_stops_at_the_limit_and_says_how_many_were_left_out() {
    let root = tempfile::tempdir().unwrap();
    file(&root, "a.pdf", PDF);
    let files = OpenFiles::default();

    files.accept([vec!["missing.pdf"; 10], vec!["a.pdf"; MAX_FILES + 5]].concat(), root.path());
    assert!(files.accept(["a.pdf"], root.path()), "the page is told, also when nothing got in");

    let (tokens, left_out) = take(&files);
    assert_eq!((tokens.len(), left_out), (MAX_FILES, 6));
    files.accept(["a.pdf"], root.path());
    assert_eq!(take(&files), (vec![], 1), "told once each");
}

#[test]
fn what_the_page_gives_back_or_reads_makes_room() {
    let root = tempfile::tempdir().unwrap();
    file(&root, "a.pdf", PDF);
    let files = OpenFiles::default();
    files.accept(vec!["a.pdf"; MAX_FILES], root.path());
    let (tokens, _) = take(&files);

    files.give_back(&tokens[50..]);
    files.give_back(&[tokens[50].clone(), "nonsense".into()]);
    read(&files, &tokens[0]).unwrap();

    files.accept(vec!["a.pdf"; MAX_FILES], root.path());
    let (more, left_out) = take(&files);
    assert_eq!((more.len(), left_out), (MAX_FILES - 49, 49));
    assert_eq!(read(&files, &tokens[50]), Err(ErrorName::FileUnreadable), "given back");
    assert!(read(&files, &tokens[1]).is_ok(), "still the page's");
}

#[test]
fn a_page_that_starts_anew_gets_what_the_old_one_had_not_read() {
    let root = tempfile::tempdir().unwrap();
    file(&root, "a.pdf", PDF);
    let files = OpenFiles::default();
    files.accept(["a.pdf"; 4], root.path());
    let (tokens, _) = take(&files);
    read(&files, &tokens[0]).unwrap();
    files.give_back(&tokens[2..3]);
    files.accept(["a.pdf"], root.path());

    files.page_started();

    assert_eq!(take(&files), (vec!["2".into(), "4".into(), "5".into()], 0), "in the order they came");
    assert!(read(&files, "2").is_ok());
}

#[test]
fn dropped_files_go_to_the_page_once_and_only_when_it_asks() {
    let root = tempfile::tempdir().unwrap();
    let files = OpenFiles::default();
    files.dropped(vec![file(&root, "forgotten.pdf", PDF)]);
    files.dropped(vec![file(&root, "a.pdf", PDF), root.path().join("missing.pdf"), file(&root, "b.pdf", PDF)]);

    assert_eq!(files.take(), OpenedFiles::default(), "not among those from the file manager, which are shown at once");
    let taken = files.take_dropped().files;
    assert_eq!(taken.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["a.pdf", "b.pdf"], "the last drop, in its order");
    assert_eq!(files.take_dropped(), OpenedFiles::default());

    assert_eq!(read(&files, &taken[0].token).unwrap(), b"<%PDF-1.7 not really>");
    files.give_back(&[taken[1].token.clone()]);
    assert_eq!(read(&files, &taken[1].token), Err(ErrorName::FileUnreadable));
}

/// The page tells about each, as it does where the web view gives it the files.
#[test]
fn a_dropped_folder_or_other_file_is_refused_with_a_reason() {
    let root = tempfile::tempdir().unwrap();
    let files = OpenFiles::default();
    let folder = root.path().join("folder.pdf");
    fs::create_dir(&folder).unwrap();
    files.dropped(vec![folder, file(&root, "notes.txt", b"just text")]);

    let taken = files.take_dropped().files;
    assert_eq!(taken.iter().map(|file| read(&files, &file.token)).collect::<Vec<_>>(), [Err(ErrorName::PdfInvalid), Err(ErrorName::PdfInvalid)]);
}

#[test]
fn a_drop_shares_the_limit_with_the_files_that_wait() {
    let root = tempfile::tempdir().unwrap();
    let path = file(&root, "a.pdf", PDF);
    let files = OpenFiles::default();
    files.accept(["a.pdf"; 3], root.path());
    files.dropped(vec![path; MAX_FILES]);

    let OpenedFiles { files: taken, left_out } = files.take_dropped();
    assert_eq!((taken.len(), left_out), (MAX_FILES - 3, 3));
    assert_eq!(take(&files).0.len(), 3);
}

#[cfg(unix)]
mod unix {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::symlink;
    use std::process::Command;

    use super::*;

    #[test]
    fn a_link_is_followed_and_keeps_its_own_name() {
        let root = tempfile::tempdir().unwrap();
        file(&root, "real.pdf", PDF);
        symlink("real.pdf", root.path().join("link.pdf")).unwrap();
        symlink("nowhere.pdf", root.path().join("broken.pdf")).unwrap();
        symlink("/dev/zero", root.path().join("endless.pdf")).unwrap();

        assert_eq!(accepted(&["link.pdf", "broken.pdf", "endless.pdf", "/dev/null"].map(OsStr::new), root.path()), ["link.pdf"]);
    }

    /// A pipe would keep the reader waiting for ever, also when it takes the file's place after the first check.
    #[test]
    fn a_pipe_is_refused_without_waiting_for_it() {
        let root = tempfile::tempdir().unwrap();
        let path = file(&root, "book.pdf", PDF);
        let files = OpenFiles::default();
        let token = open(&files, &root, "book.pdf");
        fs::remove_file(&path).unwrap();
        assert!(Command::new("mkfifo").arg(&path).status().unwrap().success());

        assert_eq!(read(&files, &token), Err(ErrorName::FileUnreadable));
        assert!(!files.accept(["book.pdf"], root.path()));
    }

    #[test]
    fn a_name_that_is_no_text_still_opens() {
        let root = tempfile::tempdir().unwrap();
        let name = OsString::from_vec(b"b\xfcch.pdf".to_vec());
        if fs::write(root.path().join(&name), PDF).is_err() {
            return;
        }

        assert_eq!(accepted(&[name.as_os_str()], root.path()), ["b\u{fffd}ch.pdf"]);
    }
}

#[cfg(windows)]
#[test]
fn devices_and_pipes_are_refused_by_name() {
    for name in [
        r"\\.\pipe\x",
        r"\\.\PhysicalDrive0",
        r"\\?\GLOBALROOT\Device\Null",
        r"\\localhost\pipe\x",
        r"\\localhost\IPC$\x",
        "NUL",
        "CON",
        r"C:\Windows\COM1",
        r"C:\Windows\nul",
    ] {
        assert_eq!(accepted(&[OsStr::new(name)], Path::new(r"C:\")), Vec::<String>::new(), "{name}");
    }
}
