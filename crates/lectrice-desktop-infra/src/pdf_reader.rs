//! The PDF reader with the right blame when nothing can be read at all.

use lectrice_domain::{
    AppError, AppResult, Cancellation, Deadline, EncodedImage, ErrorName, FigureRegion, OriginalPdf, PdfContent, PdfFigureSource, PdfPageSource, PdfTextSource,
};
use tracing::error;

const SERVICE: &str = "pdf_reader";
/// Too little to be a PDF: a worker that works says so.
const NOT_REALLY_A_PDF: &[u8] = b"%PDF-1.4\n%%EOF\n";

/// A worker program of another build ends every job without an answer, which looks like a PDF that crashed it. So after
/// such a failure the worker is asked something that can't crash it. No answer again: it isn't the PDF, and the person is
/// told that Lectrice itself is incomplete.
pub struct BlamingPdfReader<R> {
    reader: R,
}

impl<R: PdfTextSource> BlamingPdfReader<R> {
    pub fn new(reader: R) -> Self {
        Self { reader }
    }

    fn blame<T>(&self, result: AppResult<T>, cancellation: &Cancellation) -> AppResult<T> {
        result.map_err(|failure| {
            if failure.primary() != ErrorName::PdfReadFailed || self.answers(cancellation) {
                return failure;
            }
            error!(service = SERVICE, "The PDF worker answers nothing at all; it doesn't belong to this build or can't run here");
            AppError::new(ErrorName::PdfReaderMissing).with_detail("the PDF worker answers nothing at all").with_source(failure)
        })
    }

    fn answers(&self, cancellation: &Cancellation) -> bool {
        !matches!(self.reader.read_runs(NOT_REALLY_A_PDF, cancellation), Err(error) if error.primary() == ErrorName::PdfReadFailed)
    }
}

impl<R: PdfTextSource> PdfTextSource for BlamingPdfReader<R> {
    fn read_runs(&self, pdf: &[u8], cancellation: &Cancellation) -> AppResult<PdfContent> {
        self.blame(self.reader.read_runs(pdf, cancellation), cancellation)
    }
}

impl<R: PdfTextSource + PdfFigureSource> PdfFigureSource for BlamingPdfReader<R> {
    fn render_figures(
        &self,
        pdf: &[u8],
        regions: &[FigureRegion],
        start: &mut dyn FnMut() -> AppResult<Deadline>,
        cancellation: &Cancellation,
        store: &mut dyn FnMut(usize, EncodedImage) -> AppResult<()>,
    ) -> AppResult<Vec<usize>> {
        self.reader.render_figures(pdf, regions, start, cancellation, store)
    }
}

impl<R: PdfTextSource + PdfPageSource> PdfPageSource for BlamingPdfReader<R> {
    fn render_page(
        &self,
        open_pdf: &dyn Fn() -> AppResult<OriginalPdf>,
        page_index: u32,
        max_side: u32,
        cancellation: &Cancellation,
    ) -> AppResult<EncodedImage> {
        self.blame(self.reader.render_page(open_pdf, page_index, max_side, cancellation), cancellation)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Fails on the book as told, and on anything else as `probe` says.
    struct Fake {
        book: ErrorName,
        probe: ErrorName,
        jobs: AtomicUsize,
    }

    const BOOK: &[u8] = b"a book";

    impl PdfTextSource for Fake {
        fn read_runs(&self, pdf: &[u8], _cancellation: &Cancellation) -> AppResult<PdfContent> {
            self.jobs.fetch_add(1, Ordering::SeqCst);
            Err(AppError::new(if pdf == BOOK { self.book } else { self.probe }))
        }
    }

    impl PdfPageSource for Fake {
        fn render_page(&self, _: &dyn Fn() -> AppResult<OriginalPdf>, _: u32, _: u32, _: &Cancellation) -> AppResult<EncodedImage> {
            Err(AppError::new(self.book))
        }
    }

    fn told(book: ErrorName, probe: ErrorName) -> (ErrorName, ErrorName, usize) {
        let reader = BlamingPdfReader::new(Fake { book, probe, jobs: AtomicUsize::new(0) });
        let cancellation = Cancellation::default();
        let text = reader.read_runs(BOOK, &cancellation).unwrap_err().primary();
        let page = reader.render_page(&|| unreachable!(), 1, 100, &cancellation).err().unwrap().primary();
        (text, page, reader.reader.jobs.load(Ordering::SeqCst))
    }

    #[test]
    fn a_worker_that_never_answers_is_a_missing_reader() {
        assert_eq!(told(ErrorName::PdfReadFailed, ErrorName::PdfReadFailed), (ErrorName::PdfReaderMissing, ErrorName::PdfReaderMissing, 3));
    }

    #[test]
    fn a_pdf_that_ends_a_working_worker_keeps_its_own_error() {
        assert_eq!(told(ErrorName::PdfReadFailed, ErrorName::PdfInvalid), (ErrorName::PdfReadFailed, ErrorName::PdfReadFailed, 3));
    }

    #[test]
    fn other_errors_cost_no_second_worker() {
        assert_eq!(told(ErrorName::PdfEncrypted, ErrorName::PdfReadFailed), (ErrorName::PdfEncrypted, ErrorName::PdfEncrypted, 1));
    }
}
