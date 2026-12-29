# Changelog

What changed in Lectrice for desktop, in plain words. Versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html); while in beta (0.x), a new
minor version can change saved data. The cleaning of PDFs and most of the page are made in the shared core: its
[changelog](https://github.com/kia-salvati/lectrice/blob/main/CHANGELOG.md) has the details.

## [0.4.0] - 2026-12-30

Uses the core and page 0.6.0.

### Added
- **The voice goes on wherever you go:** in the library, in the settings, and while you look at another book. A small player shows what is read, and its name leads back. "Listen to …" or a press on a sentence changes over to
  the book you look at. A PDF from the file manager is shown at once, and the reading goes on.
- **Natural pauses** after a sentence, a paragraph and a title, also in audiobooks. Short sounds as before; Natural, the start value, makes a book about 10 to 14 % longer, Long 18 to 24 %. "Hear it" lets you hear the choice.
- **"Aa": how the page looks.** Three ready pages, the text size in percent, seven papers, and letters, lines, spacing and width one by one. Two kinds of letters are new: Atkinson Hyperlegible and OpenDyslexic. "Quiet the other
  paragraphs" makes all but the one that is read paler.
- **"Words from Lectrice":** short forms and numbers such as “Henry VIII” or “$3.5 million” are read as people say them. Settings → Words shows the list, and each entry can be switched off.
- **Find a book** in the library by its name or file name. Every book says how much of it is left, or that it is finished.
- The sleep timer goes on into the next book, Space plays and pauses on every screen that shows the player, and the system's media controls show the chapter.

### Changed
- **The voice has a program of its own.** When a voice file is damaged, memory runs out or the speech library breaks, Lectrice stays open and your place is kept. The voice is started again and reads the
  same sentence; only when that fails again and again does the reading stop with a reason and "Try again".
- A sentence that can't be read is tried once more and then left out, with a message; the third in a row stops the reading or pauses the export. A finished audiobook says how many are missing.
- An export keeps its finished parts when the voice fails. When it loses the voice twice at the same place, it waits for you.
- **When the system ends the part that draws the page, the reading goes on by itself** after about two seconds, with the same sentence. That can happen on a very busy Linux computer; until now the page came back silent and waited for Play. What was paused stays paused.
- Closing Lectrice doesn't wait for the end of a sentence any more, also not of one that it makes for your phone. Turning off the help for phones doesn't wait for it either. The phone goes on with its own voice.
- A backup holds how the page looks, the pauses and the words, too. Restoring one keeps the place of the book that is heard and of the one on the screen.

### Fixed
- **Linux: the reading could stop without a word after a change of the speed** (the AppImage, Ubuntu 22.04 and Debian 12; 0.3.1 has it, too). The player said that it played, and Play didn't help. An older version of PulseAudio's library can lose the
  time when a sound is stopped and started again. You may hear a gap of about a tenth of a second when the speed changes now; no word is lost or said twice. And should a sound ever stop by itself, Lectrice notices it after three seconds and goes on.
- **Linux: PDFs dropped on the window are added.** The window said "Drop to add it to the library", and then nothing happened: since a safety fix of autumn 2025, WebKitGTK, which draws the page, gives no page the files of a
  drop. Lectrice now takes them itself, with the same checks as files opened from the file manager, wherever in the window you let go of them. Only the Linux app changes.
- **Linux, the AppImage, and probably the `.deb` on Ubuntu 22.04:** the voice could stay almost silent after the sleep timer had faded it out, the reading could, rarely, stop by itself at 1.5× or 2×, and small windows such as "Remove this book?" could
  be empty.
- **The voice fell silent for a second or two while a very long book was opened,** or got other letters or another width (Linux).
- "Preparing audio…" stayed for a long time after many quick jumps.
- With large letters or in a low window, the sentence that is read could be missing from the screen (Windows).
- A note is kept when the part that draws the page ends while it is written or saved.
- **Help for a phone:** no sentence is made twice for it, a fast computer no longer stops after 240 sentences, and a very long sentence of a phone keeps nobody at the computer waiting.
- A phone that lost the Wi-Fi for a moment and came back could be shown as not connected while the computer helped it, and the computer could fall asleep meanwhile.

## [0.3.1] - 2026-12-25

Uses the core and page 0.5.1, like 0.3.0.

### Fixed
- **The voice "Full quality" can be downloaded again.** On 26 October 2026 the project that offered the file replaced it with another one. Lectrice accepts only the exact file it knows, so since that day
  the download ended with an error in every version up to 0.3.0. The original file now lies in Lectrice's own releases. Fast and Small (since 0.2.0) were not affected, nor were voices that are already installed.
- When the server has another file than the one Lectrice wants, it says at once that the file isn't there. Before, it loaded everything twice and then blamed the connection.
- A download of "Full quality" that an older version began starts from zero, because its beginning may be from the replaced file.

### Changed
- The old model "Smaller", which was no longer offered, can't be downloaded again. Installed copies go on working.
- The sizes of the voices in the README are the true ones: 140, 140 and 350 MB.

### Added
- A check on GitHub looks every day whether all voices can still be downloaded.

## [0.3.0] - 2026-12-25

Uses the core and page 0.5.1.

### Added
- **Pictures and footnotes** of a book are kept, at their place.
- **Find** for words, bookmarks and chapters; **bookmarks**; the **original page** of the PDF; **Back** after a jump.
- **Sleep timer,** speeds in steps of 0.05, seven text sizes, a light, dark or system theme, and more keys. The voice and the speed picked last are used for every book.
- **Backup** of places, bookmarks with their notes, book names and settings, also between computer and phone.
- **Open with Lectrice** in the file manager, one or many PDFs at once, also while Lectrice runs. Lectrice never makes itself the default.
- **Stays awake** while an export runs or a book plays, as long as the computer is plugged in. A switch turns off the part for listening.
- A **notification** when an audiobook is ready and another window is in front.
- Books can be renamed, and removed with Undo. Opening a PDF, an import of a voice model and an update of a book can be cancelled.
- Exports can be paused and continued, and say before the start when the disk is too full.
- The voice models say which model and build they are.

### Changed
- **The Linux files run on many more systems:** glibc 2.35 is enough (Ubuntu 22.04, Debian 12, Fedora 43 and newer). The packages say what they need.
- PDFs are read in a program of its own beside the app. A PDF that breaks it ends in a message.
- One Lectrice for each library, also when it is started twice at the same moment.
- Saved books are cleaned again once, when you open them the first time. Places and bookmarks stay.

### Fixed
- **Voice downloads:** a download that was complete could end with an error, or hang at the end. It is now finished as soon as every byte is there. One that got stuck goes on by
  itself, and the messages name what happened.
- On Windows, a downloaded voice is installed also while another program, such as a virus scanner, holds its files.
- A voice that needs more memory than is free is refused with a message. Before, the app could vanish.
- When the part that draws the window ends or hangs, the page comes back at the same sentence. Before, the window froze (Linux).
- The window froze when a book was left, or a sentence skipped, while its sound was just being opened (Linux).
- **After a pause the computer comes to rest.** Speech went on being made for the next 10 minutes of the book, also with the window minimised or after a book was only opened. It now stops a minute after the last
  sentence and goes on when you listen again. Exports go on.
- A full disk no longer keeps a book from being opened, and what couldn't be saved is named.
- File dialogs open in your own folders, also from the AppImage.
- The log no longer has the name of your home folder.

### The newest parts
They answer a test of an earlier build on a real Windows PC. So far they have run only on Linux.
- **"Library" at the top left and Settings at the top right** of every open book, always there.
- **A bookmark sign beside the sentence that is read.** One press saves the sentence, another one opens a card for a **note**. Notes are found by "Find" and are in the backup.
- Closing the window while a note is being written saves it first.
- **An export no longer waits for books that you opened and left before,** and its time left no longer counts waiting. One that has to wait says so.
- A chapter title that the end of a page cut in two is one entry in the list.

### Safety
- Stricter checks of PDFs, backups, files opened from outside and the link to the phone. Please update the phone app, too.

### Known limits
- The AppImage carries its own web engine, which is older than the one your system keeps up to date. Take the `.deb` or `.rpm` where you can.
- The installers aren't signed, and there is no automatic update.
- On Windows, the detection of networks for the phone helper is little tested.
- Going back to 0.2.0 loses book names, bookmarks and the times of places.

## [0.2.0] - 2026-11-14

Uses the core and page 0.4.0.
- Three voice models: Fast (recommended), Full quality and Small. Downloads are checked and can be continued; a model can also be imported.
- The computer can make the speech for a paired phone in the same Wi-Fi.
- Exported audiobooks can be played by the phone app, sentence by sentence.
- The AppImage is back. Clearer errors, better use with the keyboard and screen readers, and stricter protection of the app's files.

## [0.1.0] - 2026-10-25

The first release, for Linux and Windows, with the core and page 0.3.0.

[0.4.0]: https://github.com/kia-salvati/lectrice-desktop/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/kia-salvati/lectrice-desktop/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/kia-salvati/lectrice-desktop/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/kia-salvati/lectrice-desktop/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/kia-salvati/lectrice-desktop/releases/tag/v0.1.0
