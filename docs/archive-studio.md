# Archive Studio

Archive Studio provides local archive processing through
the Rust core, desktop application and CLI.

## Supported formats

- ZIP
- TAR
- TAR.GZ
- GZIP

## CLI usage

    fileworks archive help
    fileworks archive create zip balanced output.zip input.txt
    fileworks archive extract output.zip extracted
    fileworks archive inspect output.zip
    fileworks archive verify output.zip
    fileworks archive hash output.zip
    fileworks archive diff first.zip second.zip
    fileworks archive deep-diff first.zip second.zip
    fileworks archive manifest-create output.zip
    fileworks archive manifest-verify output.zip manifest.json
    fileworks archive xray output.zip --verify
    fileworks archive simulate output.zip extracted
    fileworks archive advise compatibility input.txt

## Compression levels

- store
- fast
- balanced
- maximum

Uncompressed TAR requires the store level.
GZIP creation supports a single source file.

## Exit codes

- 0: Successful operation
- 1: Operation failed
- 2: Invalid arguments
- 3: Differences detected

## Safety

- Archive path validation
- Symbolic link restrictions
- Source identity verification
- Archive entry and size limits
- Destination overwrite protection
- Temporary output cleanup
- Disk-space reserve checks
- Operation cancellation

Archive processing is local.

## Default archive limits

- Maximum entries: 100,000
- Maximum individual file size: 64 GiB
- Maximum total size: 256 GiB
- Minimum disk-space reserve: 64 MiB

## Limitations

- Encrypted archives are unsupported.
- Additional archive formats are unsupported.
- External filesystem changes cannot be fully prevented.
- Native Windows runtime testing remains necessary.

## Explorer shortcuts in 0.10.1

Select one or more entries with Ctrl, Shift or Ctrl+A, then choose ZIP and review the proposed destination. Extract suggests a new sibling folder. A duplicate name in the current listing receives a numbered suffix. Double-click a supported archive to inspect its listing. Browse folders shows the hierarchy within the returned entries. Dropping paths in Explorer prepares a form. F2 renames, F5 refreshes and Alt+Up opens the parent. Star a folder to store its path locally, or click its star again to remove it.

Windows setup registers single-selection ZIP, extract and inspect verbs separately from DeliveryGuard. Check Show more options on Windows 11. Verify install and removal on Windows in both languages before distribution.

Optional Windows integration uses an existing 7-Zip installation under C:\Program Files\7-Zip. Open RAR, 7Z or .001 files with 7-Zip File Manager, or choose the external command in Archive actions for individual entries, extraction into an existing directory, passwords and split volumes. A separate dialog requests approval. FileWorks receives no password and cannot verify, journal or undo operations performed in 7-Zip. Native format limits above still apply. No external software is installed by FileWorks.
