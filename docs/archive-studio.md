# Archives

Fileonaut provides local archive processing through
the Rust core, desktop application and CLI.

## Supported formats

- ZIP
- TAR
- TAR.GZ
- GZIP

## CLI usage

    fileonaut archive help
    fileonaut archive create zip balanced output.zip input.txt
    fileonaut archive extract output.zip extracted
    fileonaut archive inspect output.zip
    fileonaut archive verify output.zip
    fileonaut archive hash output.zip
    fileonaut archive diff first.zip second.zip
    fileonaut archive deep-diff first.zip second.zip
    fileonaut archive manifest-create output.zip
    fileonaut archive manifest-verify output.zip manifest.json
    fileonaut archive xray output.zip --verify
    fileonaut archive simulate output.zip extracted
    fileonaut archive advise compatibility input.txt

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
- No application storage quota for streamed files. Disk space, signed 64-bit offsets, archive formats and explicit caller limits apply.
- Minimum disk-space reserve: 64 MiB

## Limitations

- The formats and limits above describe the original desktop and CLI commands. See below for Explorer's additional commands.
- External filesystem changes cannot be fully prevented.
- Native Windows runtime testing remains necessary.

## Explorer shortcuts in 0.10.1

Select one or more entries with Ctrl, Shift or Ctrl+A, then choose ZIP and review the proposed destination. Extract suggests a new sibling folder. A duplicate name in the current listing receives a numbered suffix. Double-click a supported archive to inspect its listing. Browse folders shows the hierarchy within the returned entries. Dropping paths in Explorer prepares a form. F2 renames, F5 refreshes and Alt+Up opens the parent. Star a folder to store its path locally, or click its star again to remove it.

Windows setup registers single-selection ZIP, extract and inspect verbs separately from delivery package commands. Check Show more options on Windows 11. Verify install and removal on Windows in both languages before distribution.

### Built-in archives in Explorer

Select files or folders, then use File actions → Create ZIP or 7Z. The optional password must be entered twice. Fileonaut uses AES for these protected archives. ZIP names remain visible. Keep passwords separately, as Fileonaut cannot recover them. Select a protected ZIP and use Extract with password. Opening or dropping a RAR or 7Z file prepares a new sibling directory for extraction.

Explorer supports up to 250,000 entries in its native archive tools. Browsing and creation above 100,000 entries allow 16 MiB of combined entry names. Archive Studio and the CLI retain their 100,000-entry default. Disk-space checks still apply. ZIP and 7Z creation streams file contents and reserves ZIP64 headers for large files. RAR input uses a seekable file and streams decoded members to disk. The 128 MiB codec workspace budget for RAR and 7Z decoding can reject unusually large dictionaries. Compressed input size alone no longer triggers the previous 128 MiB rejection. Files are staged beside the destination. Existing targets are rejected. Links, split RAR sets, unsupported compression methods and non-UTF-8 RAR names may require an external tool. Fileonaut does not create RAR files.

Windows can optionally open an existing 7-Zip installation for split volumes and compatibility. A separate dialog requests approval. Fileonaut cannot verify, journal or undo operations performed in that application.

## Explorer 0.10.2

Double-click a ZIP, 7Z or RAR to browse. Single-file extraction preserves the internal relative path in a new directory. Solid archives can require decoding other members. Password-protected headers may require whole-archive extraction instead. For a damaged ZIP with a readable directory, choose individual healthy files. Failed extraction never publishes the staged output. Fileonaut .parts folders support split and join with BLAKE3 verification. They are separate from third-party multipart formats.
