<div align="center">

<img src="docs/assets/veilforge-icon.png" alt="VeilForge logo" width="128" height="128" />

# VeilForge

### Hide and lock files and folders behind one master password.

A file and folder locker for Windows, written in **Rust**.
Set a master password, add files and folders to the list, and they are hidden and locked: gone from File Explorer, from Windows Search and from listings that show hidden files. Or keep them in place as locked, read only, unable to run programs, or invisible. Nothing is encrypted or rewritten, so protecting is instant and unlocking puts everything back exactly as it was.

<p>
  <img alt="Platform" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=for-the-badge&logo=windows11&logoColor=white" />
  <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-B7410E?style=for-the-badge&logo=rust&logoColor=white" />
  <img alt="License" src="https://img.shields.io/badge/License-MIT-8B5CF6?style=for-the-badge" />
  <img alt="EXE size" src="https://img.shields.io/badge/EXE-7.5%20MB-475569?style=for-the-badge" />
</p>

<p>
  <img alt="Modes" src="https://img.shields.io/badge/modes-6-8B5CF6?style=flat-square" />
  <img alt="Command line" src="https://img.shields.io/badge/command%20line-full-8B5CF6?style=flat-square" />
  <img alt="No driver" src="https://img.shields.io/badge/kernel%20driver-none-10C98F?style=flat-square" />
  <img alt="Not encryption" src="https://img.shields.io/badge/files-never%20encrypted%20or%20rewritten-475569?style=flat-square" />
  <img alt="Setup and portable" src="https://img.shields.io/badge/setup%20%2B%20portable-no%20runtimes-10C98F?style=flat-square" />
  <img alt="Tests" src="https://img.shields.io/badge/tests-192%20passing-10C98F?style=flat-square" />
  <img alt="Made by Zheer Khalid" src="https://img.shields.io/badge/made%20by-Zheer%20Khalid-FF5A4E?style=flat-square" />
</p>

[**Modes**](#-six-ways-to-protect) ·
[**Features**](#-features) ·
[**Command line**](#%EF%B8%8F-command-line) ·
[**Screenshots**](#%EF%B8%8F-screenshots) ·
[**Download**](#-download) ·
[**What it does not protect against**](#%EF%B8%8F-what-it-does-not-protect-against) ·
[**Changelog**](CHANGELOG.md) ·
[**Developer**](#-developer)

<img src="docs/screenshots/main.png" alt="VeilForge main window" width="900" />

</div>

---

> [!IMPORTANT]
> **VeilForge is not encryption.** It keeps files away from normal use of your Windows account: other people at your PC, searches, and curious clicks. It does not stop an administrator, another operating system started on the same PC, or someone who removes the drive. For that, use disk encryption. See [what it does not protect against](#%EF%B8%8F-what-it-does-not-protect-against).

## 🔐 Six ways to protect

The usual way is the first one, and it is what the Protect dialog picks unless you choose otherwise:
**master password → add to the list → hidden and locked.**

| Mode | What happens | Good for |
|---|---|---|
| **Hide and lock** (recommended) | The item is moved into a locked holding folder on the same drive under a random name. Its real name and location then appear nowhere on the disk in the clear: it is not in File Explorer, not in Windows Search, not in `dir /a` and not in Explorer with "show hidden files" on. Optionally the names of everything inside are scrambled too | Things nobody should know are there |
| **Lock** | The item stays where it is, but Windows refuses to open, list, overwrite or delete it | Keeping something visible but closed |
| **Ask for password on open** | A stand-in with the original name and icon is left in its place. Double-click it, type the master password, and it opens. It is protected again when you close it | Files you use often |
| **Read only** | Stays in place and can be opened, listed and copied, but nothing inside can be changed, added, renamed or deleted | Signed documents, finished projects, templates |
| **Block programs** | Stays in place and works as usual, except that no program inside it can start, including programs saved there later | A Downloads or USB-copy folder |
| **Invisible** | Stays in place and keeps working for every program, but is marked hidden + system, so Explorer and Windows Search leave it out. **Much weaker than Hide and lock:** `dir /a` and "show protected operating system files" still show it | Things programs must keep using by their path |

**Changed your mind?** Select any number of items and choose **Change mode…** (Ctrl+M): they switch to another way of protecting, one at a time and safely, and keep their place in the list, their group and their date. Patterns can change their mode too.

**Patterns** protect files by name inside a folder (for example `*.docx; report-*.pdf`), including new matches: VeilForge looks again each time it is unlocked, when you click "Look again now", or with `--rescan`.

## ✨ Features

<table>
<tr>
<td width="50%" valign="top">

### 🗂️ Easy to manage
- Add files and folders by button or drag and drop
- **Patterns** such as `*.docx` that also catch files added later, with the number of matches shown before you confirm
- One list: name, original location, mode, state, size, date
- **Change the mode of one item or many at once** (Ctrl+M), without taking them off the list: Hide and lock → Read only, Lock → Invisible, any pair. Crash-safe, can be stopped between items, with a report at the end
- Select with Ctrl+click, Shift+click, Ctrl+A, or **by protection or group**
- Unlock temporarily, unlock for good, lock all, unlock all. Unlocking never opens windows by itself; **Open in File Explorer** (Ctrl+E) does when you ask
- Groups and search
- **Kurdish, Arabic and other right-to-left names** shown properly
- Optional **Lock / Unlock with VeilForge** in the Explorer right-click menu
- **Clear traces:** removes the item's entries from Recent items, Explorer's recent documents, typed paths and the Run box history (jump lists too, if you allow it)
- **Export and import the list**, sealed with the master password
- **Everything from the command line**, for scripts

</td>
<td width="50%" valign="top">

### 🔑 One master password
- Strength meter when you set it
- VeilForge locks itself after a while, when its window is closed, and when you ask
- Items that are open for now are locked again on their own, also when you exit VeilForge
- **A hotkey that locks everything at once**, also as `VeilForge.exe --lock-now`
- Growing delay after wrong passwords, and a **wrong-password log** that tells you if someone tried while you were away
- Changing the master password asks for the current one
- An emergency sheet you can print

</td>
</tr>
<tr>
<td valign="top">

### 🛟 Built not to lose anything
- Every step is a rename or a permission change that can be undone; your files' contents are never touched
- A step-by-step journal, so a crash or power cut in the middle is recovered. A change of mode always ends in the old or the new mode, never unprotected
- The list of protected items is stored encrypted, with rolling backups
- A recovery copy for each item is kept with the item itself
- Unlocking restores location, name, permissions, attributes and dates exactly

</td>
<td valign="top">

### 🩺 Health check and panic restore
- Checks that every protected item is where it should be, and repairs what it can
- **Finds locked items that were renamed or moved**, and takes items that are gone for good off the list
- **Panic restore:** give the master password and everything is put back, also as `VeilForge.exe --restore-all`
- The uninstaller offers to restore everything first, and **removing VeilForge needs the master password**
- Refuses to protect Windows, Program Files, your whole user profile and drive roots

</td>
</tr>
</table>

## 🖼️ Screenshots

<table>
<tr>
<td width="50%" align="center"><b>Choose how to protect: Hide and lock is the default</b><br><img src="docs/screenshots/protect.png" alt="Protect dialog" /></td>
<td width="50%" align="center"><b>Read only, Block programs, Invisible</b><br><img src="docs/screenshots/protect-mode.png" alt="Protect dialog with Read only chosen" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Patterns</b><br><img src="docs/screenshots/patterns.png" alt="Patterns page" /></td>
<td width="50%" align="center"><b>Protect by pattern, with the match count</b><br><img src="docs/screenshots/pattern.png" alt="Protect by pattern dialog" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Change the mode of several items at once</b><br><img src="docs/screenshots/change-mode.png" alt="Change mode dialog with five items selected and Read only chosen" /></td>
<td width="50%" align="center"><b>Selecting several items</b><br><img src="docs/screenshots/selection.png" alt="Several items selected in the list" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Password prompt on open</b><br><img src="docs/screenshots/prompt.png" alt="Password prompt" /></td>
<td width="50%" align="center"><b>Health check</b><br><img src="docs/screenshots/health.png" alt="Health check" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Item details</b><br><img src="docs/screenshots/details.png" alt="Details" /></td>
<td width="50%" align="center"><b>Traces, export and import in Settings</b><br><img src="docs/screenshots/settings-tools.png" alt="Settings with traces and export" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Unlock VeilForge</b><br><img src="docs/screenshots/unlock.png" alt="Unlock" /></td>
<td width="50%" align="center"><b>Panic restore</b><br><img src="docs/screenshots/panic.png" alt="Panic restore" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Settings</b><br><img src="docs/screenshots/settings.png" alt="Settings" /></td>
<td width="50%" align="center"><b>Light theme</b><br><img src="docs/screenshots/light-theme.png" alt="Light theme" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Kurdish and Arabic names</b><br><img src="docs/screenshots/kurdish.png" alt="An item with a Kurdish name in the list and the details panel" /></td>
<td width="50%" align="center"><b>Lock screen with an item still open</b><br><img src="docs/screenshots/locked-open.png" alt="Lock screen offering to lock an open item" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Wrong passwords while you were away</b><br><img src="docs/screenshots/notice.png" alt="Notice about wrong master passwords" /></td>
<td width="50%" align="center"><b>Wrong-password log</b><br><img src="docs/screenshots/wrong-passwords.png" alt="Wrong-password log in Settings" /></td>
</tr>
</table>

<sub>Screenshots use the built-in demo mode (<code>VeilForge.exe --demo</code>), with invented files.</sub>

## 📥 Download

Get it from the [**latest release**](https://github.com/zheerkhalid/veilforge/releases/latest):

| File | What it is |
|---|---|
| `VeilForge-Setup.exe` | Per-user installer with shortcuts, the optional right-click menu and an uninstaller |
| `VeilForge-x.y.z-portable-x64.zip` | Portable: unzip and run. The list of protected items lives next to the EXE |
| `VeilForge.exe` | The bare 7.5 MB EXE |

**There is no password recovery.** Without the master password VeilForge cannot tell which hidden item is which. Print the emergency sheet, and unlock everything before you reinstall Windows or move a drive to another PC.

> [!NOTE]
> **Version 1.4** finds locked items that were renamed or moved, lets you take lost ones off the list, locks open items when you exit, and closes several ways in which a crash or a damaged file could cost you settings or the newest list entries. See the [changelog](CHANGELOG.md).
>
> **Version 1.3** lets you change how items are protected without taking them off the list, adds Ctrl/Shift selection and "Open in File Explorer", and stops opening File Explorer by itself after unlocking. See the [changelog](CHANGELOG.md).
>
> **Version 1.2** adds Read only, Block programs and Invisible, patterns, clearing traces, a full command line, export and import, and a password for uninstalling. See the [changelog](CHANGELOG.md). Items protected with 1.0 and 1.1 stay protected and open as before.
>
> **What has been tested, and how.** Every mode (protect, check that what should be refused is refused, restore exactly), crash recovery for every mode, changing every mode into every other one on files and folders with a crash at every step of the change (and restoring exactly afterwards), patterns, export and import, clearing traces (against a temporary folder and a temporary registry key) and the upgrade from 1.0.0 are tested by running them, in temporary folders. The command line was run against a temporary data folder. Not yet done by hand: clicking through the window with a mouse, locking or sleeping a real PC, starting in Safe Mode, and running the installer. Try it on copies of files first.

## ⌨️ Command line

Every command that needs it asks for the master password in a small password window. A script can instead pass `--password-stdin` and write the password as the first line of standard input. **The password is never a command-line argument**, because other programs can read those.

| Command | What it does |
|---|---|
| `VeilForge.exe --protect <path>... [--mode hide\|lock\|ask\|read-only\|no-run\|invisible]` | Protect files or folders (`hide`, which is Hide and lock, unless you choose) |
| `VeilForge.exe --protect <folder> --mask "*.docx;*.pdf" [--subfolders]` | Protect by pattern, now and at every later look |
| `VeilForge.exe --change-mode <path>... --mode <mode>` | Protect items already in the list another way; they keep their place, group and date |
| `VeilForge.exe --change-mode --all \| --group <name> \| --from-mode <mode> --mode <mode>` | The same for everything, a group or every item in one mode (combine to narrow it down). Items open for now are skipped unless you add `--lock-open` |
| `VeilForge.exe --change-mode --pattern <folder> --mode <mode>` | Change a pattern's mode and every item it found |
| `VeilForge.exe --unlock <path> --for-good` | Unlock and put back as it was, and take it off the list |
| `VeilForge.exe --found <old path> <new path>` | A locked item was renamed or moved: this is where it is now |
| `VeilForge.exe --forget <path>...` | Take items that are gone for good off the list (refused while they are still there) |
| `VeilForge.exe --list` | Show what is protected: mode, state, place |
| `VeilForge.exe --status` | How many items, how many open, problems found |
| `VeilForge.exe --lock-all` | Lock every item that is open for now. With VeilForge running, it does this without a password; otherwise it asks for it |
| `VeilForge.exe --rescan` | Look for new pattern matches and protect them |
| `VeilForge.exe --clear-traces [--jump-lists]` | Remove traces of protected items (see above) |
| `VeilForge.exe --export <file> [--with-settings]` / `--import <file>` | Export or import the list, sealed with the master password |
| `VeilForge.exe --restore-all` | Put everything back |
| `VeilForge.exe --uninstall-check` | Ask for the master password; used by the uninstaller |

Exit codes: `0` done, `1` cancelled or wrong password, `2` partly done (some items failed), `3` wrong usage, `4` nothing set up yet (no master password), or none of the paths is in the list. `VeilForge.exe --help` lists everything.

## ⚠️ What it does not protect against

- **Administrators** and anyone who knows how to reset a file's permissions.
- **Another operating system** started on the same PC, or the drive connected to another computer.
- **Disk tools** that read the drive directly can still read the contents; the files are not encrypted. A hidden item's original name is not on the disk in the clear, but its contents are.
- **A locked (not hidden) item can still be renamed or moved** to another folder on the same drive. It stays unreadable, and VeilForge reports it as missing until you let it look for the item. Use Hide where that matters.
- **Traces elsewhere:** "Clear traces" removes recent items, recent documents, typed paths and Run box entries. Backups, the thumbnail cache, other programs' own history and the file system's change journal may still mention a name.
- **The holding folder can be seen** by someone who turns on "show protected operating system files": one entry `$Store` at the top of a drive with hidden items (`VeilForge.sys` if it was made by an older version). It cannot be opened, and its name does not say what is in it or which program made it, but that it exists is visible.
- **Block programs** stops programs and libraries, not scripts: a `.bat` or `.ps1` file is read by an interpreter that lives elsewhere.
- **Invisible** only marks the item; anyone who lists everything sees it.
- **Safe Mode:** every mode is stored in the file system (permissions, attributes, location), so nothing has to run for it to apply, and it stays in force in Safe Mode too. As always, an administrator can take ownership there. (This follows from how NTFS works; it has not been tried by starting a PC in Safe Mode.)
- **Ask on open** leaves a stand-in that necessarily shows the original name.
- Needs NTFS for full protection; cloud-synced and network folders get a warning, because sync clients see a hidden file as deleted.

## 🚫 What it does not do

- **It never encrypts or rewrites your files.** Only VeilForge's own list (and an exported list) is encrypted.
- **No trusted programs.** Letting chosen programs reach protected items while everything else is refused needs a file-system driver in the Windows kernel. VeilForge has no driver, on purpose (nothing that can crash Windows or block an update), so protection applies to every program alike. Unlock an item for now when a program needs it.
- **No remote or web management.** VeilForge cannot be controlled from a browser or another PC. Opening a network door into the program that guards your files would be a risk of its own.
- **No password recovery.** See above.

More in [`docs/HOW-IT-WORKS.md`](docs/HOW-IT-WORKS.md).

## 🏗️ Build from source

Requires Rust (stable, MSVC toolchain) on Windows.

```powershell
git clone https://github.com/zheerkhalid/veilforge
cd veilforge
cargo build --release
# -> target\release\VeilForge.exe
cargo test
```

| Command | What it does |
|---|---|
| `VeilForge.exe --demo` | Invented items; nothing on the PC changes |
| `VeilForge.exe --lock-now` | Tell the running VeilForge to lock everything now |
| `VeilForge.exe --selftest` | Protect, check and restore generated files in a temp folder, in every mode |

The icon is drawn in code at build time. The C runtime is linked statically, so the EXE runs on a clean Windows install.

## 👨‍💻 Developer

<table>
<tr>
<td align="center" width="140">
  <a href="https://zheer.dev">
    <img src="docs/assets/zheer-logo.png" alt="Zheer Khalid logo" width="110" />
  </a>
</td>
<td>

**Designed and developed by [Zheer Khalid](https://zheer.dev)**

🌐 Website: **[zheer.dev](https://zheer.dev)**  
🐙 GitHub: **[@zheerkhalid](https://github.com/zheerkhalid)**  
🧩 All the Forge apps in one place: **[ForgeDock](https://github.com/zheerkhalid/forgedock)**

If VeilForge is useful to you, a ⭐ on the repo is appreciated.

</td>
</tr>
</table>

## 📄 License

MIT © 2026 [Zheer Khalid](https://zheer.dev). See [`LICENSE`](LICENSE).

<div align="center">
<sub>Built with 🦀 Rust and ❤️ by <a href="https://zheer.dev">zheer.dev</a></sub>
</div>
