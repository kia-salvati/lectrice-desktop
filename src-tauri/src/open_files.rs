//! PDFs opened from outside: "Open with Lectrice", at the first start or while the app runs, or dropped on the window where
//! the web view keeps dropped files from the page. Anyone can start the app with any arguments, so only names of existing
//! normal files get in, each file is checked again when it is read, and the page gets a token and a name, never a path.
//! Paths and names are never logged.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use lectrice_desktop_infra::platform::notice::one_line;
use lectrice_desktop_infra::platform::{may_name_a_file, open_without_waiting};
use lectrice_domain::{AppError, AppResult, ErrorName};
use serde::Serialize;
use tracing::info;

const SERVICE: &str = "open_files";
const OPTION_PREFIX: u8 = b'-';
/// Files that wait for the page or, there, for their turn. The page takes 50 at a time and gives the others back.
const MAX_FILES: usize = 1000;
/// Where the core looks for it, too: some files start with other bytes.
const PDF_HEADER: &[u8] = b"%PDF-";
const PDF_HEADER_SEARCH_BYTES: u64 = 1024;

/// What the page gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedFile {
    pub token: String,
    pub name: String,
    pub size_bytes: u64,
}

/// The answer to one [`OpenFiles::take`].
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedFiles {
    pub files: Vec<OpenedFile>,
    /// Files there was no room for since the last answer. The page tells about them.
    pub left_out: usize,
}

struct Opened {
    path: PathBuf,
    /// The name it is shown by.
    name: String,
    size_bytes: u64,
    is_folder: bool,
}

impl Opened {
    fn for_page(&self, token: u64) -> OpenedFile {
        OpenedFile { token: token.to_string(), name: self.name.clone(), size_bytes: self.size_bytes }
    }
}

#[derive(Default)]
pub struct OpenFiles {
    state: Mutex<State>,
}

/// By token; a later file has a higher one.
#[derive(Default)]
struct State {
    last_token: u64,
    /// Not asked for by the page yet.
    waiting: BTreeMap<u64, Opened>,
    /// The page has the token, and will read the file or give it back.
    with_page: BTreeMap<u64, Opened>,
    left_out: usize,
    /// The last drop on the window, until the page asks for it.
    dropped: Vec<PathBuf>,
}

impl State {
    /// Takes away what there is no room for, and says how many files that were.
    fn cut_to_room(&self, files: &mut Vec<Opened>) -> usize {
        let room = MAX_FILES - self.waiting.len() - self.with_page.len();
        files.split_off(files.len().min(room)).len()
    }

    fn next_token(&mut self) -> u64 {
        self.last_token += 1;
        self.last_token
    }
}

impl OpenFiles {
    /// Takes the files among `arguments` (without the program's own name); relative names are looked up in `folder`.
    /// Answers whether the page has something to ask for. Touches the disk, maybe a slow one: not for the main thread.
    pub fn accept<A: AsRef<OsStr>>(&self, arguments: impl IntoIterator<Item = A>, folder: &Path) -> bool {
        let mut given = 0;
        let mut files: Vec<Opened> =
            arguments.into_iter().inspect(|_| given += 1).filter_map(|argument| checked(argument.as_ref(), folder)).filter(|file| !file.is_folder).collect();
        let mut state = self.lock();
        let left_out = state.cut_to_room(&mut files);
        let accepted = files.len();
        for file in files {
            let token = state.next_token();
            state.waiting.insert(token, file);
        }
        state.left_out += left_out;
        if given > 0 {
            info!(service = SERVICE, given, accepted, left_out, "Files opened from outside");
        }
        accepted + left_out > 0
    }

    /// The files that came since the last call; each is handed out once.
    pub fn take(&self) -> OpenedFiles {
        let mut state = self.lock();
        let taken = std::mem::take(&mut state.waiting);
        let files = taken.iter().map(|(token, file)| file.for_page(*token)).collect();
        state.with_page.extend(taken);
        OpenedFiles { files, left_out: std::mem::take(&mut state.left_out) }
    }

    /// Dropped on the window. Whether they are wanted, only the page knows. A later drop takes the place of an earlier one.
    pub fn dropped(&self, paths: Vec<PathBuf>) {
        self.lock().dropped = paths;
    }

    /// The last drop, once. A folder gets in, too: the page tells why it isn't added, as it does where it gets the files itself.
    /// Touches the disk.
    pub fn take_dropped(&self) -> OpenedFiles {
        let paths = std::mem::take(&mut self.lock().dropped);
        let given = paths.len();
        let mut files: Vec<Opened> = paths.iter().filter_map(|path| checked(path.as_os_str(), Path::new(""))).collect();
        let mut state = self.lock();
        let left_out = state.cut_to_room(&mut files);
        let with_tokens: Vec<(u64, Opened)> = files.into_iter().map(|file| (state.next_token(), file)).collect();
        let files = with_tokens.iter().map(|(token, file)| file.for_page(*token)).collect::<Vec<_>>();
        state.with_page.extend(with_tokens);
        info!(service = SERVICE, given, accepted = files.len(), left_out, "Files dropped on the window");
        OpenedFiles { files, left_out }
    }

    /// The page won't read these: over its own limit, or cancelled.
    pub fn give_back(&self, tokens: &[String]) {
        let mut state = self.lock();
        for token in tokens.iter().filter_map(|token| token.parse().ok()) {
            state.with_page.remove(&token);
        }
    }

    /// The page starts anew and knows no tokens: what the old one hadn't read yet waits again.
    pub fn page_started(&self) {
        let mut state = self.lock();
        let with_page = std::mem::take(&mut state.with_page);
        state.waiting.extend(with_page);
    }

    /// The file's bytes between `head` (which gets its name) and `tail`, in one piece, so that a large file is in memory once.
    /// The token is used up, also by a failure.
    pub fn read(&self, token: &str, max_bytes: u64, head: impl FnOnce(&str) -> Vec<u8>, tail: &[u8]) -> AppResult<Vec<u8>> {
        let opened = token.parse().ok().and_then(|token: u64| self.lock().with_page.remove(&token));
        let Opened { path, name, is_folder, .. } = opened.ok_or_else(|| unreadable("no file waits under this token"))?;
        if is_folder {
            return Err(AppError::new(ErrorName::PdfInvalid).with_detail("it is a folder"));
        }
        let file = open_without_waiting(&path).map_err(|error| unreadable("it can't be opened").with_source(error))?;
        read_pdf(file, max_bytes, head(&name), tail)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// With its real path, if `argument` names an existing normal file or folder. Links are followed.
fn checked(argument: &OsStr, folder: &Path) -> Option<Opened> {
    if argument.is_empty() || argument.as_encoded_bytes()[0] == OPTION_PREFIX {
        return None;
    }
    let named = folder.join(argument);
    if !named.is_absolute() || !may_name_a_file(&named) {
        return None;
    }
    // A link can lead anywhere, so the real path is looked at, too.
    let path = named.canonicalize().ok().filter(|path| may_name_a_file(path))?;
    let metadata = path.metadata().ok().filter(|metadata| metadata.is_file() || metadata.is_dir())?;
    Some(Opened { path, name: shown_name(&named), size_bytes: metadata.len(), is_folder: metadata.is_dir() })
}

/// The name as the person saw it, fit for one line of the page and for an upload's header.
fn shown_name(path: &Path) -> String {
    one_line(&path.file_name().unwrap_or_default().to_string_lossy()).replace('"', "'").replace('\\', "_")
}

/// Puts the PDF and `tail` behind what is in `bytes`. Looks at the opened file, not at its name, so nothing can be swapped in
/// between.
fn read_pdf(file: File, max_bytes: u64, mut bytes: Vec<u8>, tail: &[u8]) -> AppResult<Vec<u8>> {
    let failed = |error| unreadable("it can't be read").with_source(error);
    let metadata = file.metadata().map_err(failed)?;
    if !metadata.is_file() {
        return Err(unreadable("it is no normal file any more"));
    }
    let too_large = || AppError::new(ErrorName::UploadTooLarge).with_detail(format!("more than {max_bytes} bytes"));
    if metadata.len() > max_bytes {
        return Err(too_large());
    }
    let expected = usize::try_from(metadata.len()).unwrap_or_default();
    let head_bytes = bytes.len();
    bytes.reserve_exact(expected + tail.len());
    (&file).take(PDF_HEADER_SEARCH_BYTES).read_to_end(&mut bytes).map_err(failed)?;
    let start = &bytes[head_bytes..];
    if start.is_empty() {
        return Err(AppError::new(ErrorName::UploadMissingFile).with_detail("the file is empty"));
    }
    if !start.windows(PDF_HEADER.len()).any(|window| window == PDF_HEADER) {
        return Err(AppError::new(ErrorName::PdfInvalid).with_detail("no %PDF- header"));
    }
    // It may have grown since; one byte more than allowed is enough to know.
    let left = (max_bytes + 1).saturating_sub(start.len() as u64);
    file.take(left).read_to_end(&mut bytes).map_err(failed)?;
    if (bytes.len() - head_bytes) as u64 > max_bytes {
        return Err(too_large());
    }
    bytes.extend_from_slice(tail);
    Ok(bytes)
}

/// The detail goes to the log, so it never says which file.
fn unreadable(detail: &'static str) -> AppError {
    AppError::new(ErrorName::FileUnreadable).with_detail(detail)
}

#[cfg(test)]
mod tests;
