use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use super::*;

const PATIENCE: Duration = Duration::from_secs(30);
const NO_PATIENCE: Duration = Duration::from_millis(200);

fn opened(name: &str) -> Opened {
    Opened { folder: "/somewhere".into(), arguments: vec![name.into()] }
}

fn owner(data_root: &Path) -> LibraryOwner {
    match claim(data_root, &opened("first.pdf"), PATIENCE).unwrap() {
        Claim::Owner(owner) => owner,
        _ => panic!("not the owner"),
    }
}

fn files_left(data_root: &Path) -> usize {
    fs::read_dir(data_root.join(HANDOVER_DIR)).map_or(0, Iterator::count)
}

#[test]
fn a_later_start_hands_over_what_it_was_opened_with() {
    let root = tempfile::tempdir().unwrap();
    let first = owner(root.path());
    assert!(first.is_locked());
    assert_eq!(first.take(), Some(vec![]), "its own files it has already");

    let handed_over = thread::scope(|scope| {
        let later = scope.spawn(|| claim(root.path(), &opened("ü 100 %.pdf"), PATIENCE).unwrap());
        let taken = loop {
            let taken = first.take().unwrap();
            if !taken.is_empty() {
                break taken;
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(taken, [opened("ü 100 %.pdf")]);
        later.join().unwrap()
    });

    assert!(matches!(handed_over, Claim::HandedOver));
    assert_eq!(files_left(root.path()), 0);
}

/// Ten files opened together start the program ten times, and the winner is still busy starting.
#[test]
fn of_many_starts_at_one_moment_one_becomes_the_app_and_gets_everything() {
    let root = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..10).map(|number| format!("book {number}.pdf")).collect();
    let owners = AtomicUsize::new(0);
    let handed_over = AtomicUsize::new(0);
    let files = Mutex::new(Vec::new());

    thread::scope(|scope| {
        for name in &names {
            scope.spawn(|| match claim(root.path(), &opened(name), PATIENCE).unwrap() {
                Claim::Owner(owner) => {
                    owners.fetch_add(1, Ordering::SeqCst);
                    files.lock().unwrap().push(opened(name));
                    thread::sleep(Duration::from_millis(100));
                    while handed_over.load(Ordering::SeqCst) < names.len() - 1 {
                        files.lock().unwrap().extend(owner.take().unwrap());
                        thread::sleep(Duration::from_millis(5));
                    }
                }
                Claim::HandedOver => {
                    handed_over.fetch_add(1, Ordering::SeqCst);
                }
                Claim::NoAnswer => panic!("no answer"),
            });
        }
    });

    assert_eq!(owners.into_inner(), 1);
    let mut files = files.into_inner().unwrap();
    files.sort_unstable_by(|one, other| one.arguments.cmp(&other.arguments));
    assert_eq!(files, names.iter().map(|name| opened(name)).collect::<Vec<_>>());
}

#[test]
fn a_start_during_quitting_waits_and_takes_the_place() {
    let root = tempfile::tempdir().unwrap();
    let quitting = owner(root.path());
    quitting.stop();
    let ended = AtomicBool::new(false);

    let next = thread::scope(|scope| {
        let later = scope.spawn(|| {
            let claimed = claim(root.path(), &opened("late.pdf"), PATIENCE).unwrap();
            assert!(ended.load(Ordering::SeqCst), "not beside the old one");
            claimed
        });
        while files_left(root.path()) == 0 {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(quitting.take(), None);
        ended.store(true, Ordering::SeqCst);
        drop(quitting);
        later.join().unwrap()
    });

    let Claim::Owner(next) = next else { panic!("not the owner") };
    assert_eq!(next.take(), Some(vec![]), "its own files are not there twice");
}

#[test]
fn an_app_that_hangs_is_told_and_gets_nothing_later() {
    let root = tempfile::tempdir().unwrap();
    let hangs = owner(root.path());

    assert!(matches!(claim(root.path(), &opened("book.pdf"), NO_PATIENCE).unwrap(), Claim::NoAnswer));

    assert_eq!(hangs.take(), Some(vec![]));
}

#[test]
fn what_makes_no_sense_is_put_away_and_the_order_is_kept() {
    let root = tempfile::tempdir().unwrap();
    let first = owner(root.path());
    let handover = root.path().join(HANDOVER_DIR);
    leave(&handover, &opened("a.pdf")).unwrap();
    fs::write(handover.join("000000000000001-0.json"), "nonsense").unwrap();
    fs::write(handover.join("half.tmp"), "{").unwrap();
    thread::sleep(Duration::from_millis(5));
    leave(&handover, &opened("b.pdf")).unwrap();

    assert_eq!(first.take(), Some(vec![opened("a.pdf"), opened("b.pdf")]));

    assert_eq!(files_left(root.path()), 1, "only the one still being written");
}

#[cfg(unix)]
#[test]
fn a_name_that_is_no_text_arrives_as_it_is() {
    use std::os::unix::ffi::OsStringExt;

    let root = tempfile::tempdir().unwrap();
    let first = owner(root.path());
    let odd = Opened { folder: OsString::from_vec(b"/b\xfccher".to_vec()), arguments: vec![OsString::from_vec(b"\xff.pdf".to_vec())] };

    leave(&root.path().join(HANDOVER_DIR), &odd).unwrap();

    assert_eq!(first.take(), Some(vec![odd]));
}
