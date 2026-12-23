# How VeilForge works, and its honest limits

VeilForge makes files and folders inaccessible or unfindable **for the Windows
that is running**, using ordinary NTFS features. It does **not** encrypt
anything. Read the limits below before you rely on it.

## The six modes

**Hide and lock** (the usual choice) is described under "Hide" below. The
other five are for when an item has to stay where it is.

**Lock (visible, no access).** The item stays where it is. VeilForge saves its
permissions, then replaces them with a protected permission list (one that no
longer inherits from the folder above) with two entries: "deny Everyone" for
reading, writing, listing, running, deleting and changing attributes, and one
entry that lets your own account see that the lock is there and take it off
again. For a folder, everything inside gets the same list, because Windows
would otherwise let a program open a file deep inside by its full path. The
owner is not changed. Opening, listing, copying or deleting the item gives
"Access is denied".

**Hide (shown as "Hide and lock").** The item is moved into a holding folder
on the same drive (`<drive>\$Store\`, or a per-user folder on the same drive
if the drive root cannot be written; versions before 1.2 used
`<drive>\VeilForge.sys\`, which is still found and used for what is already
in it) and renamed to a random name without an extension. The
move is a rename on the same drive: instant, no copy, the content is never
rewritten. The holding folder is access-denied, hidden + system, and excluded
from Windows indexing. Explorer, Explorer search, the Windows index and tools
that read the NTFS file table directly show at most a meaningless random entry
inside a protected folder. The original name, extension and place are stored
only inside the encrypted map.

For a hidden **folder**, the names of the files inside it would still sit in
the file table under their own names. "Also scramble names inside" renames
every child to a random name as well (and back again on restore). It is on by
default for folders of ordinary size; for huge trees it takes time, because
every entry is renamed once.

**Ask for password on open.** The item is hidden (or locked) as above and a
shortcut with the original name and icon is left in its place. Double-clicking
it asks for the master password, puts the item back, opens it with its normal
program and locks it again when that program exits or the folder window is
closed, after the idle time, when Windows locks, sleeps or you sign out, or
when you choose "Lock now" from the tray icon. The shortcut necessarily shows
the original name: that is the purpose of this mode.

**Read only.** The item stays where it is and can be opened, listed and
copied, but not changed. VeilForge keeps the item's own permissions and puts
one "deny Everyone" entry in front of them for: writing, appending, adding
files or folders, changing attributes and extended attributes, deleting and
deleting what is inside. On a folder the entry is inherited, and every file
and folder already inside gets it too (on top of its own permissions, which
are recorded first). The read-only attribute is also set on the item itself.
Programs that save by writing a new file and renaming it cannot save there
either; that is the point.

**Block programs.** The same technique with one right only: "execute". Windows
checks that right before it starts a program or loads a library from a file,
so programs inside the item cannot start, while everything can be read,
written and deleted as usual. On a folder the entry is "inherit only": it
reaches every file inside, including files added later, but not the folders
themselves (on a folder, "execute" means "pass through", which must keep
working). Scripts are a limit: a `.bat`, `.ps1` or `.vbs` file is *read* by an
interpreter that lives elsewhere, so it still runs; only real programs and
libraries are stopped.

**Invisible.** The item stays where it is with all its permissions and is
marked hidden + system + not content-indexed (with "also everything inside",
every file and folder in it as well; the old attribute bits are recorded and
put back exactly). File Explorer leaves it out unless someone switches on
"show protected operating system files", Windows Search leaves it out of the
index, and every program can still open it by its path. This is much weaker
than Hide and lock: the name is on the disk where it always was, `dir /a`
shows it, and so does any tool that lists everything. Use it for things that
programs need to keep using.

Unlocking any of these modes puts back the recorded permissions and attribute
bits of the item and of everything inside, and the dates. A file that was
added inside while it was protected loses the inherited entry again. With
Block programs and Invisible the item can be changed while it is protected;
whatever was written to then keeps its new "modified" date and its "archive"
mark, so that backup and sync programs still see the change. Only what the
mode itself added is taken off again.

## Changing the mode

"Change mode…" (Ctrl+M, the right-click menu, the details panel, the bar
under the list, or `--change-mode` on the command line) protects items that
are already in the list another way. The item keeps its entry: the same id,
group, pattern and date. Items are changed one at a time, and each change is
one journaled operation in three parts:

1. **Out of the old mode.** Exactly the steps of "unlock for now": a hidden
   item comes back from the holding folder to its place (names inside are
   put back first), a locked one gets its permissions back, a stand-in is
   removed, attribute bits and dates are restored. The recovery copy keeps
   describing the old mode.
2. **The plan.** The new mode is planned from the item as it now is, the same
   way as when it was first protected (permissions, attributes, dates, new
   random names), and the plan is written to the journal.
3. **Into the new mode**, and the list is saved with the item in its new mode.

After a crash, a journal without a plan is rolled back: the old mode is
applied again. A journal with a plan is finished: the new mode is applied.
If finishing does not work, the old mode is put back instead. So the item
always ends in its old or its new protected state and never leaves the list.
A change that fails with an ordinary error (a file inside is open in a
program, for example) is rolled back at once and the report says why.

A hidden item needs its original place only between the first and the last
part. If something else has its name there, nothing is touched and the item
stays hidden. Hiding is refused for items in cloud-synced folders (the sync
program would take the move for a delete). Items that are open for now are
locked first, or skipped, as you choose (`--lock-open` on the command line).
For a pattern, the rule's own mode changes too, so later matches get the new
mode; "Ask on open" is not offered for patterns. A long change can be stopped
between items: what is done stays done.

## Opening in File Explorer

Unlocking (for now or for good, one item or many) never opens anything by
itself. "Open in File Explorer" (Ctrl+E) does it when you ask: a folder is
opened, a file is shown selected in its folder. It works directly for items
that are open for now and for Read only, Block programs and Invisible items,
which stay readable at their place; for a locked or hidden item VeilForge
asks to unlock it for now first. The stand-in of an "Ask on open" item, and
"Unlock with VeilForge" in Explorer's right-click menu, still open the item
after the password: that is what they are for, and they lock it again when
it is closed.

## Patterns

A pattern protects everything in one folder (and, if you like, the folders
inside it) whose name matches, for example `*.docx; report-*.pdf`. `*` stands
for any characters and `?` for one; upper and lower case do not matter. Every
match becomes an ordinary item in the list, so it can be opened, locked again
and restored like any other. VeilForge looks for new matches each time it is
unlocked, when you choose "Look again now", and with
`VeilForge.exe --rescan`. It does not watch the folder while it is locked: a
file that appears in between is protected at the next look, not the moment it
appears. Unlocking one matched item for good keeps it out of later looks. A match
inside a folder that is already protected (also one that is open for now)
is left to that folder.
"Ask on open" cannot be used for patterns (it would leave a shortcut per file).

## Clearing traces

When asked (a box in the Protect dialog, a setting, "Clear traces now", or
`--clear-traces`), VeilForge removes the entries that point at a protected item
from: the Recent items folder, Explorer's recent-documents list (only entries
that belong to such a recent shortcut and carry the item's name), the paths
typed into Explorer's address bar and the Run box history. Nothing else in
those lists is touched. Jump lists (a program's recent files on its taskbar
button) are kept by each program in one file that cannot be edited entry by
entry, so they are only removed as a whole, and only if you switch that on.
The thumbnail cache is not cleaned: Windows stores those pictures under
numbers, not names, so the ones of a single item cannot be found, and emptying
the whole cache would remove everybody's pictures.

## Export and import

"Export the list" writes the list of protected items and patterns (and, if you
like, the settings) to one file, sealed with the master password the same way
as the map. It is a backup of VeilForge's own records, not of your files.
"Import" adds the entries of such a file that the list does not have yet;
nothing on the disk is changed, and the health check then shows which of them
are really on this PC. An entry for a place that the list already protects
under another entry (the same path, a folder around it or something inside
it, for example from an older export) is left out and named, because
unlocking it would put its old permissions over the current protection.

## The command line

Everything the main window does to items can also be done from a console or a
script: `--protect <path> [--mode hide|lock|ask|read-only|no-run|invisible]`,
`--protect <folder> --mask "*.docx"`, `--change-mode <path>|--all|--group
<name>|--from-mode <mode>|--pattern <folder> --mode <mode>`,
`--unlock <path> --for-good`, `--list`,
`--status`, `--lock-all`, `--rescan`, `--clear-traces`, `--export <file>`,
`--import <file>` (see `VeilForge.exe --help`). The master password is never an
argument, because other programs can read a process's arguments: it is asked
for in the small password window, or read from the first line of standard
input with `--password-stdin` (when standard input is a console rather than a
pipe, the password window is used instead, so that the password is never shown
on the screen). Wrong passwords there are noted in the wrong-password log like
everywhere else, and get the same growing pause as in the windows.

## Safe Mode

Every mode is stored in the file system itself: permissions, attributes and
the place of a hidden item are written on the disk, and nothing has to be
running for them to apply. So they stay in force in Safe Mode, and before
VeilForge has started after a reboot. This follows from how NTFS works; it was
not tested by starting a PC in Safe Mode. What does need VeilForge running are
the timers that lock "open for now" items again. And in Safe Mode, as always,
an administrator can take ownership and change permissions.

## Removing VeilForge

The uninstaller first offers to put everything back (it asks for the master
password). If that is cancelled or not everything could be restored, removing
VeilForge anyway still needs the master password (`--uninstall-check`). This
stops someone from simply uninstalling it to get at your items through the
normal uninstaller. It does not stop someone who deletes the program files by
hand; the items then simply stay protected until VeilForge is installed again.

## Locking again

Items you opened "for now" are protected again on their own: after the idle
time you chose, when Windows locks, sleeps or you sign out, and whenever you
ask. There are four ways to ask, and all of them lock every open item and
VeilForge itself at once:

- "Lock now" in the tray menu;
- the **lock hotkey**, if you set one in Settings (for example Ctrl+Alt+L);
- `VeilForge.exe --lock-now`, for a shortcut, a script or the Task Scheduler;
- "Lock them now" on the lock screen, which appears there whenever something
  is still open. Locking never needs the master password.

The automatic timers only run while VeilForge is running (in the tray is
enough). When you exit it, it locks open items first, unless both kinds of
automatic locking are switched off. An item that a program still has open cannot be locked; VeilForge
says so and leaves it open rather than forcing anything.

Closing the window to the tray also locks VeilForge itself (the list), unless
you switch that off. Ctrl+L does the same while the window is in front.

## The wrong-password log

Every wrong master password is noted in `attempts.json` in the data folder:
the time, and where it was typed (the VeilForge window, a protected item's
password prompt, "Restore everything"). **What was typed is never stored.**
After the next unlock, VeilForge tells you once if there were wrong tries
since your last unlock, leaving out the slips you just made yourself. The
waiting time after wrong passwords counts all of them together and is not
reset by closing the program.

The log has to be writable without the master password, so it is plain text:
someone who can write to your data folder can also empty it. Treat it as a
hint that somebody tried, not as proof that nobody did.

## The map and the master password

The only sensitive data VeilForge keeps is the **map**: original path, random
name, mode, saved permissions, owner, attributes, dates and the child rename
table. It is encrypted with a key derived from your master password (Argon2id,
then XChaCha20-Poly1305), written atomically, with rolling backups, in
`%APPDATA%\VeilForge`. A small encrypted copy of each item's own map entry is
also kept in the holding folder, so losing the app-data folder is not fatal:
"Rebuild from recovery copies" needs only the master password.

**There is no password recovery.** Without the master password nobody,
including the author, can read the map. Your files are still on the disk,
unencrypted, under random names in the holding folders, and an administrator
can get at their content, but the original names and places are gone.

Every step of every operation is written to a journal first, so a crash or
power cut in the middle is finished or undone the next time the map is opened.

## What it does not protect against

- **Administrators.** An administrator can take ownership of a locked item or
  of the holding folder and reset its permissions. VeilForge raises the bar for
  normal use of this Windows account; it is not a wall against someone with
  administrator rights and the knowledge to use them.
- **Another operating system.** Booting from a USB stick, moving the disk to
  another PC, or reading it from Linux ignores Windows permissions entirely.
- **Disk and forensic tools** that read the raw disk.
- **No encryption.** The content of your files is exactly as it was. If the
  content must stay secret from someone with physical or administrator access,
  use real encryption (BitLocker, an encrypted container) instead of, or in
  addition to, VeilForge.
- **Traces of names elsewhere.** "Clear traces" removes the entries in the
  places listed above. It cannot remove what other places and programs noted:
  thumbnail caches, jump lists (unless you let it remove them whole), the
  search index until it catches up, "open with" history, program logs, the
  NTFS change journal, and your **backups** or File History, which may still
  hold the item under its real name.
- **The holding folder can be seen.** With "show protected operating system
  files" switched on, Explorer shows one entry `$Store` (or `VeilForge.sys`
  from older versions) at the top of a drive that has hidden items. Its
  content cannot be listed, and its name says nothing about what is inside or
  which program made it, but that it exists is visible. Hiding it completely
  would need a driver, which VeilForge does not have.
- **No trusted programs.** Some commercial lockers let chosen programs (a
  backup tool, say) reach protected items while everything else is refused.
  That needs a file-system driver in the Windows kernel. VeilForge has no
  driver, so it cannot make that distinction: protection applies to every
  program alike. Unlock an item for now when a program needs it.
- **No remote control.** VeilForge cannot be managed from a web browser or
  another PC. Opening a network door into the tool that guards your files
  would be a risk of its own, so that is left out on purpose.
- **A locked item can still be renamed or moved.** Measured on NTFS: deleting
  a locked file or folder directly, overwriting it, and replacing it by
  renaming another file over it are all refused with "Access is denied". But
  NTFS lets the owner of the *containing* folder rename an entry in it even
  when the entry itself denies everything, so a locked file or folder can be
  renamed or moved elsewhere on the same drive. It stays locked wherever it
  goes and nothing in it can be read, but VeilForge then reports it as
  missing. **Look for it** (in the item's details) searches the same drive for
  it by its creation time and its protection, which a move does not change, and
  takes over the new place. Sending it to the Recycle Bin is such a move too
  (this follows from the measurement; it was not tested separately): restore it
  from there first. An item that is gone for good can be taken off the list. If
  that matters, use Hide: a hidden item sits inside the access-denied holding
  folder and cannot be reached at all.
- **FAT / exFAT drives** have no permissions. Only Hide is offered there, with
  reduced protection: the holding folder is merely hidden, not access-denied.
- **Network and cloud-synced folders.** Hiding moves the item away, so a sync
  client sees a deletion and may delete it from the cloud and your other
  devices. VeilForge warns before you do this.

## Safety rules

VeilForge refuses to protect the Windows folder, Program Files, ProgramData,
your profile folder itself, other users' profiles, drive roots, its own program
and data folders, and anything that contains one of those. Items never move
across drives. Files that are open in a program are reported, not forced.

## If something goes wrong

- **Health check** verifies that every item is where the map says, and repairs
  what it can.
- **Panic restore** (Health check page, or `VeilForge.exe --restore-all`) asks
  for the master password and puts every item back exactly as it was: place,
  name, permissions, owner, attributes and dates.
- **Uninstalling** runs the same restore first. If you uninstall anyway, items
  stay protected; install VeilForge again and enter the password to restore.

VeilForge is made by Zheer Khalid (zheer.dev) and released under the MIT License.
