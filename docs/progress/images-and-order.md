# Images and the new reading order in the desktop app (2026-12-20)

Branch `feature/images` (local, not pushed), on top of `fix/desktop-qa`. It needs the main repo's `feature/cleaner-order-images`, which
has `fix/desktop-qa` merged in. Until that is in a tagged core, build with `.cargo/config.toml` pointing at that checkout and
`LECTRICE_MAIN_DIR` set to it. `Cargo.lock` and the pins are unchanged.

## What changed here
- The composition passes the PDF reader as `figure_source` too, so figures are rendered when a book is imported or cleaned again.
- Nothing else was needed: the page loads pictures through the `lectrice:` bridge and shows them from `blob:` URLs, which the CSP allows.
- The book-removal test now gives both books a picture file: the removed book's goes with it, the other book's stays, undo keeps it,
  and the freed size in the question counts it.

## Not checked
The test AppImage was built but not clicked through here (that is the tester's part), and nothing ran on Windows.
