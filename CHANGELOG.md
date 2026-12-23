# Changelog

What changed in each version of VeilForge, in plain words.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [1.4.0] - 2026-12-23

Everything protected with earlier versions stays protected and opens as before.

### Added

- **Look for a missing item.** A locked item can be renamed or moved on its drive, and VeilForge then lost track of it: it was "missing" for good, and nothing could unlock it any more. Its details, its right-click menu and the Health check now offer "Look for it": VeilForge searches the drive, recognises the item by its creation time and its protection, and carries on with it at its new place. On the command line: `--found <old path> <new path>`.
- **Take an item off the list.** An item that was deleted for good stayed in the list forever, and "Panic restore" and the uninstaller could never report success because of it. "Take off the list…" forgets it, after saying what that means. It is refused while the item is still there. On the command line: `--forget <path>`.

### Fixed

- **Exiting VeilForge left items open.** Items unlocked "for now" are locked again by timers, and those ended with the program, so after "Exit" they stayed open until VeilForge was started again. They are now locked before it closes (unless you switched both kinds of automatic locking off).
- **An older list could be used although the newest was fine.** When another program (a backup or a virus scanner) had the list open at the moment you unlocked VeilForge, an older backup was used instead, and what you had protected since was not in it. VeilForge now waits, and says so if the list stays blocked.
- **After a damaged list was replaced by its backup, some items were reported missing** although they were safely hidden: their place in the holding folder had changed since the backup. The recovery copy kept with each item now corrects this.
- **A failed change of the master password** (for example because the disk was full) could still switch this window to the new password while the list on the disk kept the old one. Now either everything changes or nothing does, and older backups that the old password could open are removed first.
- **Files chosen with "Lock with VeilForge" were dropped** when VeilForge was still busy after unlocking, for example looking for new pattern matches. They now wait for their turn.
- **One damaged value in the settings file reset every setting.** What is still readable is kept now, and a copy of the damaged file is saved beside it.
- An export is written completely before it replaces an older file of the same name, and settings survive a power cut.
- The small password window could stay on the screen as "Not responding" while a program opened from it was in use.

## [1.3.2] - 2026-12-19

Everything protected with earlier versions stays protected and opens as before.

### Changed

- Updated dependencies: security fixes (serde_json, url) and replacements for yanked crate versions (serde, pin-project-lite, owned_ttf_parser). VeilForge works exactly as before.

## [1.3.1] - 2026-12-06

Everything protected with earlier versions stays protected and opens as before.

### Fixed

- **An ordinary unlock could open File Explorer.** When "Open in File Explorer" had to unlock a locked item first and that unlock did not work (for example because something else had taken the item's name at its place), or could not start because VeilForge was still busy, the request stayed behind. The next successful "Unlock temporarily" then opened File Explorer by itself. The request now belongs to that one unlock only and is forgotten when it does not work.
- **Ctrl+A now selects exactly the items that are shown.** Items ticked earlier under another filter or search stayed ticked, so a following "Change mode…" or "Unlock permanently" also reached items that were not on the screen.
- More tests for changing modes: a crash at every step for every pair of modes on files and folders, a name taken at the very moment a hidden item comes back to its place (neither file is lost), and a pattern whose matches cannot all be changed.

## [1.3.0] - 2026-12-05

Everything protected with earlier versions stays protected and opens as before. Nothing has to be unlocked before updating.

### Added

- **Change how items are protected, without taking them off the list.** Select one item or many, choose "Change mode…" and pick the new way, with the same cards as the Protect dialog (and the same options: scramble the names inside, lock or hide under a stand-in, make everything inside invisible). Each item keeps its place in the list, its group and its date; only the mode changes.
  - Before anything happens the dialog says what will happen, for example "12 items: 8 Hide and lock → Read only, 4 already Read only, skipped", and warns about what matters: hiding is refused in cloud-synced folders, Ask on open leaves a stand-in with the item's name, large folders take a while.
  - Items that are open for now: lock them first and then change them, or skip them. You choose.
  - Each item is changed on its own and safely: it is put back as it was for a moment and then protected the new way, with every step written down first. If the PC crashes or loses power in the middle, VeilForge finishes the change or puts the old mode back the next time it opens. An item is never left unprotected and never drops off the list. If something goes wrong with one item (a file that is open, for example), that item keeps its old mode.
  - A hidden item has to come back to its place for that moment. If something else now has its name there, the item is left as it is and the report says why.
  - You can stop after any item. Items already changed stay changed; the report lists every item.
  - "Change mode…" is in the bar under the list, in the right-click menu, in the details panel and on **Ctrl+M**. Patterns have it too: new matches and everything the pattern found get the new mode.
  - On the command line: `--change-mode <path>... --mode <mode>`, or `--all`, `--group <name>`, `--from-mode <mode>` (these can be combined) or `--pattern <folder>`. Items open for now are skipped unless you add `--lock-open`.
- **Selecting several items is easier.** Ctrl+click adds a row, Shift+click selects a range, Ctrl+A selects everything shown, and a new "Select" menu selects by protection, by group or the items that are open for now.
- **"Open in File Explorer"** in the details panel, in the right-click menu and on **Ctrl+E**. A folder is opened; a file is shown selected in its folder. It works right away for items that are open for now and for Read only, Block programs and Invisible items, which stay readable where they are. For a locked or hidden item VeilForge first asks whether to unlock it for now, then opens it.

### Changed

- **Unlocking no longer opens File Explorer by itself**, whether you unlock one item or many, for now or for good, from the window or the command line. Use "Open in File Explorer" when you want to go there. The setting "Show the item in File Explorer after unlocking it" was removed for that reason; an older settings file that had it on is simply ignored.
- The one exception stays as it was: double-clicking the stand-in of an "Ask on open" item and typing the password still opens the item with its program (or its folder), because that is what the stand-in is for. The same goes for "Unlock with VeilForge" in the Explorer right-click menu (`--unlock <path>`), which works like the stand-in: it opens the item and locks it again when you close it.

## [1.2.1] - 2026-12-05

Everything protected with earlier versions stays protected and opens as before.

### Fixed

- **Block programs and Invisible no longer take back changes when unlocking.** These modes leave an item usable, so files in it can be edited. Unlocking used to put the old "modified" date and attribute bits back on edited files, which removed the "archive" mark and the new date that backup and sync programs use to notice a change. Edited files now keep both; only what the mode added is taken off.
- **Import no longer adds a second entry for a place that is already protected.** Importing an older export could bring back an entry for an item that had since been unlocked and protected again, or for a folder around (or inside) a protected item. Unlocking that stale entry would have put its old permissions over the current protection. Such entries are now left out and named.
- **Patterns never hide files in a cloud-synced folder.** A pattern with "Hide and lock" in a OneDrive or Dropbox folder would have moved every new match away at the next look, without a warning, which the sync program takes for a delete. Such a pattern is now refused (choose Lock or Read only there), and one made with 1.2.0 says so instead of hiding.
- **A pattern no longer fails at every look on files inside a protected folder** (for example one that is open for now); those files are protected with their folder.
- **Clearing jump lists only removes the ones that really mention a protected item.** A protected `C:\Docs\a` also matched a jump list that only mentioned `C:\Docs\abc.txt`.
- **`--password-stdin` never shows the password.** When standard input is a console instead of a pipe, the password window is used. Nothing on standard input is no longer counted as a wrong password, and wrong passwords there get the same growing pause as in the windows.
- The Protect dialog says when making a very large folder invisible inside will take a while.

## [1.2.0] - 2026-12-05

Everything you protected with 1.0 or 1.1 stays protected and opens as before. Nothing has to be unlocked before updating.

### Added

- **Three new ways to protect, for things that have to stay where they are:**
  - **Read only:** the item can be opened, listed and copied, but nothing in it can be changed, added, renamed or deleted.
  - **Block programs:** everything works as usual, except that no program inside can start, including programs saved there later.
  - **Invisible:** the item is marked hidden and system and keeps working for every program. It is much weaker than Hide and lock, and the app says so.
- **Patterns.** Protect every file in a folder whose name matches, such as `*.docx; report-*.pdf`, optionally in the folders inside too. New matches are protected each time VeilForge is unlocked, with "Look again now", or with `--rescan`. The dialog shows how many files match before you confirm. A new "Patterns" page lists them.
- **Clear traces.** Removes the entries that point at a protected item from Recent items, Explorer's recent documents, the paths typed into Explorer and the Run box history. Nothing else in those lists is touched. Jump lists can be removed too, if you allow it. A box in the Protect dialog, a button in Settings, and `--clear-traces`.
- **A full command line:** `--protect` (with `--mode` or `--mask`), `--unlock <path> --for-good`, `--list`, `--status`, `--lock-all`, `--rescan`, `--clear-traces`, `--export`, `--import`. The master password is asked for in a small window or read from standard input, never taken as an argument. Clear exit codes for scripts.
- **Export and import the list**, sealed with the master password, optionally with the settings.
- **Removing VeilForge needs the master password.** If not everything was restored before uninstalling, uninstalling anyway asks for it (`--uninstall-check`).
- The self-test (`--selftest`) now also covers the three new modes.

### Changed

- **Hide and lock is the default** and is shown first, marked "Recommended", in the Protect dialog. The default can be any of the six modes in Settings.
- New holding folders are called `$Store`, a name that says nothing about what is in them or which program made them. Folders made by earlier versions (`VeilForge.sys`) are still found and used.
- The emergency sheet lists the full path of each holding folder.
- The README and HOW-IT-WORKS say plainly what stays visible (the holding folder, with system files shown), what Safe Mode means for protected items, and what VeilForge does not do.

### Fixed

- The emergency sheet could list the same holding folder twice when it was written with and without a trailing backslash.

## [1.1.0] - 2026-11-24

Everything you protected with 1.0.0 stays protected and opens as before. Nothing has to be unlocked before updating.

### Added

- **Kurdish, Arabic, Persian and Hebrew names are shown properly.** Letters are joined and the text runs in the right direction, the same way File Explorer shows it. This works in the list, the details panel, the dialogs, the messages and for group names.
- **A hotkey that locks everything.** Choose one in Settings (for example Ctrl+Alt+L). From anywhere, it locks every item you had opened for now and locks VeilForge itself.
- **`VeilForge.exe --lock-now`** does the same from a shortcut, a script or the Task Scheduler.
- **Ctrl+L** locks VeilForge while its window is in front.
- **Wrong-password log.** Every wrong master password is noted: when, and where it was typed (the VeilForge window, a protected item's password prompt, or "Restore everything"). What was typed is never stored. After you unlock, VeilForge tells you if someone tried while you were away. The list is in Settings, with a button to clear it.
- **The lock screen shows items that are still open.** If you opened items for now and VeilForge then locked itself, the lock screen says so and has a "Lock them now" button. Locking never needs the password.
- **Lock VeilForge when its window is closed** (a new setting, on by default).
- **The tray icon says what is going on** when the mouse rests on it: locked, unlocked, or how many items are open.
- **The details panel says when an open item locks again** on its own, following your settings.
- **Drop more files onto the open "Protect" dialog** to add them to its list. The drop hint also says how many items you are holding.

### Changed

- Closing the window to the tray now also locks VeilForge, so opening it again asks for the master password. You can switch this off in Settings, under "Locking again".
- "Lock now" in the tray menu now also reaches items that were opened through their stand-in shortcut while the main window was locked.
- The waiting time after wrong passwords is now shared by the window and the password prompts, and it carries on after VeilForge is closed and started again.
- The portable ZIP and the installer now include this changelog.

### Fixed

- A hotkey that Windows refused, because another program already uses it, was shown as "Active". It now says "Used by another program".
- Closing VeilForge and starting it again reset the waiting time after wrong passwords.
- Kurdish and Arabic file names appeared as separate letters in the wrong order.
- For developers: the packaging script now follows `CARGO_TARGET_DIR` instead of assuming the build is in `target`.

## [1.0.0] - 2026-11-17

First release.

### Added

- Three ways to protect a file or folder behind one master password: **Lock** (visible, but cannot be opened), **Hide** (moved into a protected holding folder under a random name) and **Ask on open** (a stand-in that asks for the password and locks the item again when you are done).
- One list of everything protected, with groups, search, temporary and permanent unlock, lock all and unlock all.
- A journal that finishes or undoes an interrupted operation after a crash or power cut, an encrypted list with rolling backups, and a recovery copy kept with every item.
- Health check with repair, and **Panic restore** that puts everything back, also as `VeilForge.exe --restore-all`.
- Automatic locking after idle time and when Windows locks, sleeps or signs out.
- Tray icon, a hotkey that opens the window, optional right-click entries in File Explorer, an emergency sheet to print.
- Installer (which restores everything before uninstalling) and a portable ZIP.

[1.3.1]: https://github.com/zheerkhalid/veilforge/releases/tag/v1.3.1
[1.3.0]: https://github.com/zheerkhalid/veilforge/releases/tag/v1.3.0
[1.2.1]: https://github.com/zheerkhalid/veilforge/releases/tag/v1.2.1
[1.2.0]: https://github.com/zheerkhalid/veilforge/releases/tag/v1.2.0
[1.1.0]: https://github.com/zheerkhalid/veilforge/releases/tag/v1.1.0
[1.0.0]: https://github.com/zheerkhalid/veilforge/releases/tag/v1.0.0
