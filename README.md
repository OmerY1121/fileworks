# FileWorks

FileWorks is a dual-pane file manager for Windows. The core also runs on Linux.

This repository contains the desktop app, command-line tools and tests.
All features in 0.10.5 are free without an account, activation or time limit.
File operations work offline. Checking for updates requires a connection.
Source builds do not include production credentials.

[Windows downloads and terms](https://github.com/OmerY1121/fileworks-releases)

## Current version

0.10.5

## Features

- Directory scanning and file metadata
- Extension, size and depth filters
- SHA-256 and BLAKE3 file hashing
- Byte-level file comparison
- Duplicate file detection
- Redundant logical size reporting
- Command-line interface
- Automation with local templates, folder monitoring and copy approval
- ZIP delivery packages, offline receipt verification and delta updates

The desktop workspace uses a new folder-and-paper FileWorks mark, shaded tool
icons, compact file lists and raised controls with a visible pressed state.
The same mark is used for the Windows application icon. Light, dark and
system themes remain available, and reduced-motion settings are respected.

FileWorks supports journaled file operations.

## Try Automation

1. Open **Automation** and choose **Watch a folder for new files**.
2. Select the folder to watch and a different folder for copies.
3. Click **Wait for the next file**. Within 60 seconds, add one small test file to the first folder.
4. Check the name and destination. Click **Review and copy** and confirm the paths in the desktop dialog.

This checks the next new file directly in the selected folder. It skips subfolders and never replaces an existing file. Click **Wait for the next file** again to repeat. For ongoing monitoring, timers or more than one action, choose **Custom rule**. Folder choices last for the current session and are kept out of exported rules.

## Build

Requires Rust and Cargo.

    cargo build --release

## Usage

    cargo run -- --help
    cargo run -- --version
    cargo run -- scan .
    cargo run -- hash document.pdf
    cargo run -- hash document.pdf --algorithm sha256
    cargo run -- compare first.zip second.zip
    cargo run -- duplicates .
    cargo run -- duplicates . --ext pdf

## Disk tools

Start with **File and folder sizes** and scan a folder. Use **Disk map** to
see what takes up space. **File changes** shows saved file records.
**Related files** shows links between copies and lets you check whether
a separate copy would remain after cleanup.

Review the selected duplicates in **Cleanup preview**. FileWorks checks
the copies again and asks for confirmation before moving files. Open
**Restore files** to review or recover them. Moving files to the recovery
folder may leave disk usage unchanged. Disk tools cannot permanently delete files.

Review similar photos yourself before deciding what to keep. Disk status
recommendations do not diagnose hardware faults.

See [Storage Intelligence](docs/storage-intelligence.md) for safety and scope.
This is a development prerelease, not a production-ready installer.

## Disk tools on the command line

Read-only JSON reports, with a bounded directory scan:

    fileworks storage --help
    fileworks storage volumes
    fileworks storage capacity <VOLUME_ROOT>
    fileworks storage analyze . --max-entries 100000
    fileworks storage treemap .
    fileworks storage duplicates .
    fileworks storage photos .
    fileworks storage health .

Exit codes: 0 for a complete report, 1 for a processing error or an
incomplete/unavailable report, and 2 for invalid arguments. Byte counts
are decimal strings. Duplicate and photo reports summarize the inventory;
health and capacity report independent scopes. These reports do not authorize
cleanup or diagnose physical disk health. No file is moved or deleted.

## Compare and merge

Compare files, binary content, folders, renames, text, JSON, CSV and images.
Review three-way text merge, multi-source merge and folder synchronization plans.
The development desktop execution path also permits explicitly approved replacement
and baseline-based file deletion, retaining originals on the checkpoint filesystem.
On Windows, merge file copies stage and verify source owner, DACL and supported
named NTFS data streams before publication. Unsupported metadata copies fail
closed; this is not a complete clone of all filesystem metadata and still needs
native Windows validation. Persistent baselines, checkpoints
and explicit single-original recovery are available subject to their validation
limits. Live rollback retains verified created file objects in the checkpoint
rather than unlinking them. Desktop cross-volume retention remains refused.
An opt-in Core API provides per-volume retention, live rollback and explicit
single-original or reviewed batch recovery. It requires trusted, idle filesystems
and is not exposed through desktop commands. This development
candidate is not approved for release.

The static product website is in `website/`.

## Development

See [development.md](docs/development.md) and
[architecture.md](docs/architecture.md).

## Status

Early development. Not intended for production use.

## License

Proprietary software. All rights reserved.

## File operations

- Verified file copying with BLAKE3
- Native file and directory moves without replacement
- Recursive directory copying and batch operations
- Reject, skip, rename and backup-based overwrite policies
- Copy progress, transfer speed and cancellation APIs
- Persistent local JSON operation journal
- File identity and content fingerprint verification
- Recovery inspection for interrupted operations
- Undo for supported copy, move and overwrite operations
- Recoverable cross-volume file move finalization
- Operations CLI with dry-run support

## Operations CLI

Run `fileworks ops --help` for available commands.

## Explorer in 0.10.2

- Open ZIP, 7Z and RAR files to navigate their folders. Select an entry to extract it into a new output folder. The Windows installer registers FileWorks under Open with and preserves the current default app.
- Use **Split into parts** on a file or archive. Choose the destination and part size. Repeat the same choices to resume a transfer using its .fwpartial directory. Select the completed .parts folder and use **Join parts**. Keep the manifest and every numbered part together. Joining checks the result before publishing it.
- Use **File actions** for optional thumbnails, completion notifications and keyboard shortcuts. Space previews a file, Ctrl+F filters the current directory, Ctrl+P opens properties and Ctrl+Shift+T reopens a closed tab. Ctrl+Shift+N creates a folder. Folder labels persist. **Search subfolders** filters by name, extension, size and dates and shows the first 500 results.
- Drop ordinary files into Explorer to review a copy, move or archive. On Windows, drag an item to the window edge or hold Alt and drag to offer a copy to another app. Drag between panes without Alt to review an internal copy.
- The verified portable CI artifact includes the standalone executable and its SHA-256 checksum. WebView2 must be present. Use **Portable preferences** to explicitly export or import favorites, labels, profiles, paths and selected settings beside the executable. Journals stay in the Windows profile. Keep the portable drive private.
- Use **Pause transfer** for copies to new destinations or during a backup-based overwrite. After closing FileWorks, choose the same source, target and backup again. Changing the original destination invalidates the checkpoint. A pause during backup verification restores the original if the target is still vacant. If another file appeared, inspect the retained backup. A request that arrives after the final check lets the current file finish and pauses pending jobs. Preserve the hidden .fileworks-resume- staging data and the app profile. Verification can take time before copying resumes. Free space on both drives after a disk-full error. Retry or skip unavailable queue items. Skipping a folder skips that job.
- Select a one-time action in the queue to reveal a result, sleep or shut down. Windows asks for confirmation before a power action.
- Use **Check archive** for a read-through check. Preview text or images up to 8 MiB. Use **Compression profiles** to save settings and sample the estimated payload. The estimate excludes headers and can differ from the final size.
- Select .001 for raw parts, .z01 for split ZIP with a final .zip, or .part1.rar for multipart RAR extraction. Keep every volume together. Standard numbered parts have no manifest, so a missing final part can go undetected. Joining supports standard ZIP64 records and password-protected entries supported by the ZIP reader. Enter the password when joining. Joining accepts tagged ZIP64 v1 extensions and rebuilds the directory without these optional tags. Encrypted or compressed ZIP central directories still require the originating application. Choose **Hide file names with 7Z** when creating a password-protected archive to keep names private.
- For a ZIP with a missing directory, choose **Recover readable ZIP files** and a new folder. Enter the password for protected entries. FileWorks uses the index to skip damaged entries when possible. Without an index, it reads consecutive local headers. A broken header, unsupported encryption or missing size may stop recovery early. Always retain the original. Solid archives still require intact earlier data in the same block.
- For a single RAR with an embedded recovery record, choose **Repair RAR**. FileWorks writes a separate archive only if repair changes it and all payloads pass verification. Damage beyond the available recovery data can prevent repair.
- Windows Explorer offers **Extract here** and **Extract to folder** for ZIP, 7Z and RAR. Review first. Existing entries block extraction. Publishing several top-level items in place can leave partial results if interrupted.

## Current limitations

- Windows Recycle Bin is available for regular files on local fixed drives, with native confirmation for each file.
- In Windows Explorer view, right-click one folder and choose **Recycle folder**. Delete remains file-only. Recycle support requires a fixed local drive and native approval.
- Moving a file or directory to another drive letter on Windows with recycling available starts with a tracked copy. Compare the two trees and confirm separately before recycling the original. Cancel to keep both. Permissions, timestamps and alternate streams are outside the content check. The CLI directory move remains same-volume only.
- Cross-volume file moves require separate finalization.
- Recovery backups are not automatically removed.
- Batch operations can retain partial results.
- Concurrent filesystem changes and sudden power loss
  are not fully protected against.
- Directory moves and batch operations do not support
  complete undo.
- Journal records are stored locally without encryption.

This version is intended for development and testing.

## Desktop application

FileWorks Desktop uses Tauri 2 and the existing Rust core.

### Features

- Single and dual-pane file explorer
- File and directory copy, move and rename
- Reject, skip, rename and backup-based overwrite policies
- Operation queue, copy progress and cancellation
- SHA-256 and BLAKE3 tools
- File comparison and duplicate detection
- Persistent operation history, undo and recovery
- Light, dark and system themes
- Windows Explorer context menu integration
- Windows x64 NSIS installer

### Development checks

Run `python3 scripts/check_all.py --ci --gui` for full validation, including the installed browser tests. See [CI validation](docs/ci-validation.md) for targeted runs and test reporting.

### Desktop limitations

- Recycle Bin is pending native Windows validation. Test only with disposable files. Select a file and press Delete, review its path and confirm in the native dialog. Never approve permanent deletion. Restore from the Windows Recycle Bin and verify the original contents.
- Explorer context menu integration requires manual registration.
- Windows GUI runtime validation remains pending.
- Desktop operations sharing the same journal are protected by a process lock. External applications and CLI operations are not covered.
- Windows executables are unsigned.

## Explorer shortcuts

- Use Ctrl+F to filter the current list. Click Name, Size or Modified to reverse the ordering.
- Ctrl+T opens another folder tab. Ctrl+W closes the current tab when there are at least two. Quick access shows Windows known folders and recent locations from this session.
- Ctrl+C, Ctrl+X and Ctrl+V work inside FileWorks. Review the destination and preview changes before adding the group to the queue. Drag to the opposite pane to copy, or hold Shift while dropping to move.
- Select multiple items and press F2 to number their names with a common prefix. Ctrl+Shift+N creates a folder. Ctrl+Z opens the latest eligible history action for review.
- Press Space on a selected file for a bounded local preview. Open common documents and media with the default Windows application. Use Show in Explorer for other types.

## Archives

You can work with local archives in the desktop app and on the command line.

Supported formats:

- ZIP
- TAR
- TAR.GZ
- GZIP

Features:

- Archive creation and extraction
- Inspection and integrity verification
- Content hashing and archive comparison
- Manifest creation and verification
- Archive risk checks
- Extraction simulation
- Compression recommendations
- Operation progress and cancellation

See [Archive documentation](docs/archive-studio.md)
for usage, safety controls and limitations.

## Scan settings and feedback

In **Settings**, you can exclude hidden entries and specific subfolder names.
Changes apply to the next desktop scan. Duplicate and photo searches use that
scan’s filters. Cleanup is disabled for filtered results. Command-line scans
keep their own defaults.

Open **File changes** to export or remove records. **Restore files** opens
the list of files moved during cleanup.

**Feedback drafts** creates a local Markdown draft. You can review and
copy it before sharing it yourself. FileWorks sends nothing automatically.
