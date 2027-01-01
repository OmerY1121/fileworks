# Changelog

## 1.0.0

FileWorks is now Fileonaut. Version 1.0.0 combines the changes from the 0.10.5 and 0.11.0 development branches. Users can upgrade directly from 0.10.4 once the stable release is available.

### Access and updates

- The GitHub edition is free. A one-time purchase on Microsoft Store supports development. The US list price is $1.99. Local pricing may vary. Both editions include all file tools without a subscription. Microsoft Store manages updates for its edition. The Store edition has separate settings and history.

- All desktop and command-line tools work offline without an account, activation or time limit. The upgrade removes device checks, plan selection and renewal reminders. Local settings, history and recovery records stay in the Windows profile.
- New installations of the standalone Windows edition check GitHub for signed updates at startup. Existing installations keep the saved channel and startup preference. The toolbar shows available updates. Downloading and installing each require confirmation.

### Files and navigation

- Both themes have curved folder tabs, shaded icons and a dual-pane switch. The Windows app, shortcuts, installer and uninstaller share the gold folder icon.
- Tabs can be pinned or dragged between panes. Fileonaut can reopen saved folders at startup and skips disconnected drives when switching away from a closed tab.
- Dock icons grow as the pointer approaches. Keyboard focus also magnifies icons. Settings control magnification, animation speed and reduced motion. Dropping files on an action opens a review before anything changes.
- Drive meters turn amber at 80% and red at 90%. The copy preview estimates remaining space for one or more files and can include folder sizes on request.
- Alt+Enter opens properties. Fileonaut can list the processes Windows reports as using a file without closing them.

### Transfers and automation

- The basket collects files from different folders for a single copy, move or archive job. Conflicting files can be reviewed side by side and compared on demand.
- Transfers show current and average speed, progress and time remaining. Copy speed is unlimited by default. The queue offers an optional cap and retains the last 50 local measurements without file paths.
- Automation has presets for copies, ZIP archives, checksums and folder monitoring. A watched file keeps its original name and an existing destination remains untouched. Custom rules still support conditions and timers.
- The help button opens the topic for the active tool. Turkish and English labels now match across tools, settings and dialogs.

### Large folders and previews

- Search results continue past the first 500 matches. Batch review supports more than 4,096 jobs. Explorer archive tools accept up to 250,000 entries.
- Large folders render only the visible range of rows. Filtering reuses sorted lists and normalized names. Windows folder notifications reduce repeated scans, with periodic checks for missed changes.
- The thumbnail cache holds up to 128 entries within 4 MiB. Large JPEG, PNG and WebP previews scale within a memory budget. Short transfers share directory refreshes, and hidden graphs skip redraws.

### Fixes

- Late file checks no longer overwrite a newer cut or copy command or a changed basket. Changing the destination or copy options invalidates the old preview and requires fresh confirmation.
- Sorting and automatic refresh preserve valid selections. Filtering updates the file count. Failed navigation restores the folder address, and recent tools appear in the order used.
- Folder analysis opens with the selected folder. Exclusion fields reject unsupported wildcards.
- Stalled transfers clear stale speed readings. Sampling stops when the job finishes.

## 0.10.4

Development. Windows validation and licensing safeguards.

- Show the shared 60-day beta countdown in Turkish and English, independently of activation and offline access.
- Sign the expected NSIS executable after Tauri's bundle marker substitution. Verify the actual extracted bytes and the detached signature.
- Check the validation issuer and separation of keys before compiling a private installer.
- Bind paid sandbox access to signed issue time. Show the offline deadline and renewal notice in Turkish and English. Keep Free and recovery available.
- Reject malformed requests before writing D1 rate counters. Check restored databases offline.
- Check the reviewed source identity and length before appending to paused transfers.
- Native Windows validation and commercial approval remain pending.

## 0.10.3

Development. Improve beta readiness, licensing, transfer safety and Explorer usability.

- Preserve multi-selection and keyboard modifiers, clear filters with Escape and use the drop target for archive extraction.
- Pause during transfer prefix verification and stop recycling if the reviewed copy was replaced.
- Recheck entitlements before delayed operations. Show shared beta deadlines and renewal reminders in Turkish and English.
- Bind private candidates to signing configuration and separate Windows validation artifacts from public packages.
- Add D1 sandbox orders, Paddle signature verification, first-month offers, delivery retries, upgrade reversals and refund review.

## 0.10.2

Development. Improve archive browsing, split transfers and everyday Explorer controls.

- Replace perpetual beta access with signed device grants for one shared 60-day campaign. Keep Free and licensed plans available in the same installation.
- Browse ZIP, 7Z and RAR folders, select individual entries, recover readable ZIP members and save a compression profile.
- Split files into resumable FileWorks parts and verify the joined output.
- Add a separate folder recycle action and a two-stage cross-drive folder move on Windows.
- Add clickable paths, conflict details, properties, persistent tags, optional thumbnails, shortcuts, notifications and tab reopening.
- Add Windows archive associations, external drag support and a standalone CI artifact.

- Pause and verify copies to new destinations, retry locked items and review file or folder recycling after a cross-drive copy.
- Add numbered parts, split ZIP joining with ZIP64 and password support, multipart RAR extraction, archive checks, encrypted browsing, previews, recent destinations, named profiles and size estimates.
- Add recursive filters, portable preference transfer, edge drag, Windows extraction verbs and optional queue completion actions.

- Resume staged overwrites with a verified backup and reject changes to the original destination. Recover intact local entries from ZIP files with missing directories.

- Handle pause requests during backup verification, restore the original without overwriting another writer and preserve interrupted transfers.
- Verify single-volume RAR repairs using embedded recovery data, recover password-protected ZIP entries, handle tagged ZIP64 v1 extensions and offer a 7Z shortcut for private file names.

## 0.10.1

Development. Improve Explorer layout, ZIP shortcuts, Windows context menus, folder selection and archive previews.

- Remove fixed storage quotas for streamed archives, FileFlow actions, DeliveryGuard packages and content comparisons.
- Support Windows Recycle Bin for selected files with per-file confirmation and fixed-drive checks.
- Add Explorer tabs, session locations, filtering, sorting, clipboard shortcuts, folder creation, previews, drag between panes, bulk rename, conflict review and undo review.
- Add an application-only Gingerbread pointer and built-in bounded RAR extraction, ZIP and 7Z creation and extraction with optional passwords.

- Stream large archives in Explorer, support ZIP64 and page through large text previews.

## 0.10.0

Development. Add offline license verification, activation and plan checks for desktop and CLI.

- Add English and Turkish desktop navigation, tools, feedback, accessibility labels, FileFlow approvals and installation language selection. Settings → Language takes effect throughout the workspace on next launch.
- Prepare manual signed Windows beta distribution and the first 30 days of Early Supporter pricing in the sandbox. Public distribution and live sales remain closed.
- Add Paddle Sandbox checkout, signed billing notifications, encrypted mail retries and upgrade/refund handling.
- Add opt-in signed GitHub updates, channel selection, release notes, progress and retry. See [downloads and verification](docs/release.md).

- Add paid licence refresh, email recovery, transfer limits, refund and abuse controls, and detached executable signatures.
- Add plan and activation settings, Turkish and English evaluation agreements and separate privacy notices.

- Reuse copy verification and duplicate scan buffers, bound small reads and preflight known free space for copies of at least 64 MiB.
- Reduce redundant progress rendering, load history on demand in 50-row pages and filter unresolved records.
- Add pause between queued jobs, a restart review reminder and opt-in local diagnostic text with aggregate counts only.
- Enable validation cache writes for manual 0.10.0 runs, share the Windows release build directory and compare per-job times.

## 0.9.0

Development candidate. Public beta approval and release validation are pending.

- Add DeliveryGuard review, local ZIP exports, offline receipt verification, interrupted publication recovery and baseline-checked delta packages.
- Add a Windows Explorer review verb and an offline updater for verified Windows x64 installers.
- Run reviewed FileFlow file actions in order, queue approvals and opt in to continuous monitoring or one-time execution on a matching trigger.
- Select additional checkpoint volumes for merge and sync, inspect interrupted sessions, and retain verified new outputs.
- Inspect nested ZIPs, binary credential markers and OBJ material library references within explicit local scan limits.
- Present bilingual beta terms and privacy drafts before the disabled installer control.

## 0.8.0

Development prerelease. FileFlow adds a block-based workflow builder, bounded
local workflow storage and read-only previews. Core supports one-shot,
journaled approval for a bounded copy. Desktop file-changing execution remains
unavailable while native validation is pending.

## 0.7.1

Development in progress; not approved for release.

### Changed

- Request descriptor read access alongside DACL write access on the verified Windows staging handle. Report which security operation fails. Native Windows confirmation is pending.
- Add checkpoint regressions for missing sources, missing destination roots and unreviewed destination collisions.
- Reconcile metadata disclosures and current release documentation with the implemented Core APIs.
- Skip unnecessary folder payload reads, bound comparison buffers, reuse sorted folder results and batch frontend syntax checks.
- Reject redirected comparison inputs and duplicate CSV keys. Validate merge plans and image results, and preserve UTF-8 boundaries in previews.
- Check archive staging identity, handle queue setup failures and reject redirected recovery paths.
- Bind duplicate cleanup reviews to file content, check recovery and journal directories, and validate overwrite sources before hashing.
- Recheck copy staging and move paths, reject redirected ancestors, and bind journal access to the original directory. Limit individual journal records to 8 MiB.
- Begin safe merge execution completion with read-only retention volume selection.
- Add opt-in core execution and live rollback using a verified retention directory on each destination volume.
- Support inspection and explicit recovery of one retained original after a multi-volume interruption. Preserve verified replacements on the target volume.
- Stage and verify source owner, DACL and named NTFS data streams for Windows merge file copies before moving an existing target. Reject stale metadata and unsupported copies.
- Add reviewed batch recovery for retained originals, with preflight and retry. New files and directories require separate review.
- Pin validation and build tools to the reviewed Rust release. Add lint policy checks and a fast local validation command.
- Native Windows validation and desktop multi-volume execution remain pending.

## 0.7.0

Development candidate; public beta not approved.

### Added

- Advanced file, binary, folder, rename, text, JSON, CSV and image comparisons.
- Three-way and multi-source merge, sync previews, persistent baseline and checkpoint inspection.
- Compare & Merge Studio, dashboard grouping and local tool search.
- Static product website.

### Safety and release gates

- Preserve replacement and newly created file objects during verified rollback.
- Bind live rollback receipts to target parent and checkpoint directory identities.
- Validate private checkpoint directory ancestors before creation.
- Desktop replacement and baseline-based deletion have an explicit original-retention approval path; native Windows validation remains required.
- Crash recovery is explicit and limited; comprehensive recovery and Windows runtime/installer validation remain required.
- No public release or download is authorized by this candidate metadata change.

## 0.6.0

Storage Studio development prerelease.

### Added

- Directory and volume analysis, paginated inventory and interactive treemaps.
- Exact duplicate groups based on file identity and BLAKE3, with hard-link-aware copy selection.
- Similar photo detection and local side-by-side comparison.
- Persistent File Passports, observed file history, recorded family relationships and Last Copy Guardian.
- Cleanup simulation, reviewed plans, cancellation, journaled quarantine moves and Recovery Center.
- Separate capacity and duplicate efficiency assessments, recommendations and privacy-conscious JSON reports.
- Read-only Storage CLI reports, scan preferences and manually shared feedback templates.

### Safety and performance

- Bounded scans, IPC requests and image previews; stale session and plan checks.
- Additional content verification, protected application paths and database checks.
- Shared validation build directory, parallel GUI tests and parallel Windows build with a separate verified artifact promotion gate.
- Combined test summaries for Rust, JavaScript, Python and browser tests, plus CI timing comparison.

### Known limitations

- Real Windows installation and desktop runtime validation are pending; executables are unsigned.
- Recovery Vault moves are not permanent deletion, do not guarantee physical space savings, and have no cross-volume copy-and-delete fallback.
- Incomplete or filtered inventories cannot authorize cleanup. Similar photo preferences are advisory only.
- Passport observations are not continuous monitoring; Guardian cannot eliminate external filesystem races.
- Storage Health does not diagnose hardware or report SMART data.
- No mandatory accounts, cloud file uploads, automatic posting or permanent Vault purge.
- CI performance improvements must be measured on actual completed runs.

## 0.5.0

### Added

- Archive Studio desktop workspace.
- ZIP, TAR, TAR.GZ and GZIP support.
- Archive creation and extraction.
- Archive inspection and integrity verification.
- Content hashing and deep archive comparison.
- Archive manifest generation and verification.
- Archive X-Ray safety analysis.
- Extraction simulation.
- Compression recommendations.
- Archive CLI with structured exit codes.
- Archive operation progress and cancellation.
- Archive integration with the operation queue and history.
- Native file and directory selection dialogs.
- Dedicated archive explorer and report interfaces.

### Security

- Archive path traversal protection.
- Unsafe filename and symbolic link validation.
- Archive entry and size limits.
- Source identity verification.
- No-overwrite archive publication.
- Cross-process archive operation locking.
- Temporary output cleanup on failure.
- Minimum disk-space reserve.
- Consistent cancellation and history outcomes.
- Restricted native dialog permissions.

### Improved

- Large archive report memory handling.
- Bounded completed operation queue.
- Buffered archive processing.
- Progress reporting during finalization.
- Preservation of original filesystem paths.
- Archive report pagination.
- Parallel GUI validation in CI.
- npm dependency caching.
- Direct release binary verification.
- CI validation timing summaries.

### Testing

- Archive unit and integration tests.
- Archive CLI end-to-end tests.
- Security and cancellation regression tests.
- Disk-space protection tests.
- JavaScript unit tests.
- Python frontend validation.
- Playwright GUI regression tests.
- Linux and Windows CI validation.

### Known limitations

- Real Windows desktop runtime validation is pending.
- Recycle Bin integration remains disabled.
- Encrypted archives and additional archive formats
  are not supported.
- External filesystem changes cannot be fully prevented.
- Archive reports are not fully streamed.
- Windows executables remain unsigned.

This is a development prerelease.


## 0.4.1

### Fixed

- Malformed HTML and duplicate element IDs.
- Missing Operation Queue interface and navigation.
- Missing History and Recovery interfaces.
- Missing frontend script integration.
- Source identity validation in copy plans.
- Source identity validation for queued operations.
- Duplicate operation submissions.
- Concurrent desktop operations using the same journal.

### Improved

- Rust build caching for Linux and Windows.
- Separate validation and release build caches.
- Prebuilt Tauri CLI installation.
- Reduced duplicate CI execution.
- Cancellation of obsolete pull request checks.

### Testing

- Added source replacement regression tests.
- Added cross-process operation lock tests.
- Added eight frontend regression tests.
- Integrated frontend validation into the unified checker.

### Known limitations

- Real Windows GUI validation remains pending.
- Recycle Bin integration remains disabled.
- External filesystem changes are not fully prevented.
- Windows executables remain unsigned.

This is a development prerelease.

## 0.4.0

### Added

- Tauri 2 desktop application.
- Unified Fluent, Professional and Minimalist design.
- Single and dual-pane file explorer.
- File operations with conflict management.
- Operation queue, progress and cancellation.
- Hash tools, file comparison and duplicate detection.
- Operation history, undo and recovery interface.
- Persistent appearance and operation preferences.
- Windows Explorer integration scripts.
- Application icons and Windows NSIS installer.
- Windows and Linux desktop CI.
- Unified code validation and test reporting.

### Testing

- Expected Linux test suite: 297 tests.
- 248 core tests and 49 desktop tests.
- 49 additional tests since v0.3.0.

### Known limitations

- Recycle Bin integration remains disabled.
- Real Windows GUI validation is pending.
- Cross-volume directory moves are unsupported.
- Full batch and directory undo are unsupported.
- Concurrent operations across application instances are unsupported.
- Windows executables are unsigned.

This is a development prerelease.

## 0.3.0

### Added

- Safe file operation planning and dry-run support.
- BLAKE3-verified file copying.
- Native no-replacement file and directory moves.
- Recursive directory copying and batch operations.
- File conflict policies with backup-based overwrite.
- Copy progress and cancellation APIs.
- Persistent operation journal and recovery inspection.
- File identity and fingerprint verification.
- Undo for supported copy, move and overwrite operations.
- Recoverable cross-volume file move finalization.
- Operations CLI.

### Fixed

- Unnecessary allocations detected by Clippy.
- Tracked directory creation validation failure.
- Undo validation for replaced files with identical content.
- Journal placement inside directories being moved.

### Testing

- Expected Linux test suite: 248 tests.
- 170 additional tests since v0.2.0.

### Known limitations

- No Windows Recycle Bin integration.
- No cross-volume directory moves.
- No complete batch or directory undo.
- Cross-volume file moves require separate finalization.
- Full atomicity and crash durability are not guaranteed.

## 0.2.0

### Added

- SHA-256 and BLAKE3 hashing.
- Buffered file reading.
- File metadata checks before and after reading.
- Byte-level file comparison.
- Duplicate detection using file size, hashes and content.
- Redundant logical size reporting.
- Hash, compare and duplicates CLI commands.
- Additional integration and regression tests.

### Changed

- Shared file opening and verification logic.
- Dynamic CLI version test.


## 0.1.0

### Added

- Initial Rust project structure.
- Recursive file and directory scanner.
- File metadata and attribute reporting.
- Extension, size, depth and hidden file filters.
- Command-line interface.
- Scan error reporting.
- Automated unit and integration tests.
- Linux and Windows CI.
- Test result summaries.
- Initial project documentation.
