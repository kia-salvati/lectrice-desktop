# Round 6 test build (2026-12-21)

Built from this branch with the core at the end of round 6 (`feature/cleaner-order-images`), through the local link and `LECTRICE_MAIN_DIR`.
`Cargo.lock` and the pins are unchanged. It has the fix for a read-aloud switch changed while playing (the web page's player), cleaner version 10,
powers read in words and the cleaning fixes of report 5 (the core's `docs/progress/cleaner-order-images.md`, "Round 6").

Checked: fmt, clippy, 219 tests; the AppImage in a sandbox of its own: book G imported in 23.3 to 23.8 s (the round 5 build: 23.3 to 23.8 s), and the
two switches flipped seven times while playing without the sound stopping.
Not checked: anything on Windows.
