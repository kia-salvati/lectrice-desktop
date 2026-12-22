//! PDFs opened from outside: "Open with Lectrice", at the first start or while the app runs. Anyone can start the app
//! with any arguments, so only names of existing normal files get in, each file is checked again when it is read, and
//! the page gets a token and a name, never a path. Paths and names are never logged.

use std::collections::HashMap;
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
/// Files that wait for the page or for their turn. The page takes 50 at a time and says how many it left out.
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

#[derive(Default)]
pub struct OpenFiles {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    last_token: u64,
    /// Not asked for by the page yet.
    waiting: Vec<OpenedFile>,
    /// Every file until it is read, with the name it is shown by.
    paths: HashMap<String, (PathBuf, String)>,
}

impl OpenFiles {
    /// Takes the files among `arguments` (without the program's own name); relative names are looked up in `folder`.
    /// Answers whether there are any. Touches the disk, maybe a slow one: not for the main thread.
    pub fn accept<A: AsRef<OsStr>>(&self, arguments: impl IntoIterator<Item = A>, folder: &Path) -> bool {
        let mut given = 0;
        let files: Vec<(PathBuf, String, u64)> =
            arguments.into_iter().inspect(|_| given += 1).take(MAX_FILES).filter_map(|argument| checked(argument.as_ref(), folder)).collect();
        let mut state = self.lock();
        let room = MAX_FILES - state.paths.len();
        let accepted = files.len().min(room);
        for (path, name, size_bytes) in files.into_iter().take(room) {
            state.last_token += 1;
            let token = state.last_token.to_string();
            state.paths.insert(token.clone(), (path, name.clone()));
            state.waiting.push(OpenedFile { token, name, size_bytes });
        }
        if given > 0 {
            info!(service = SERVICE, given, accepted, "Files opened from outside");
        }
        accepted > 0
    }

    /// The files that came since the last call; each is handed out once.
    pub fn take(&self) -> Vec<OpenedFile> {
        std::mem::take(&mut self.lock().waiting)
    }

    /// The file's bytes between `head` (which gets its name) and `tail`, in one piece, so that a large file is in memory once.
    /// The token is used up, also by a failure.
    pub fn read(&self, token: &str, max_bytes: u64, head: impl FnOnce(&str) -> Vec<u8>, tail: &[u8]) -> AppResult<Vec<u8>> {
        let (path, name) = self.lock().paths.remove(token).ok_or_else(|| unreadable("no file waits under this token"))?;
        let file = open_without_waiting(&path).map_err(|error| unreadable("it can't be opened").with_source(error))?;
        read_pdf(file, max_bytes, head(&name), tail)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The real path, the name to show and the size, if `argument` names an existing normal file. Links are followed.
fn checked(argument: &OsStr, folder: &Path) -> Option<(PathBuf, String, u64)> {
    if argument.is_empty() || argument.as_encoded_bytes()[0] == OPTION_PREFIX {
        return None;
    }
    let named = folder.join(argument);
    if !named.is_absolute() || !may_name_a_file(&named) {
        return None;
    }
    let path = named.canonicalize().ok()?;
    let metadata = path.metadata().ok().filter(|metadata| metadata.is_file())?;
    Some((path, shown_name(&named), metadata.len()))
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
