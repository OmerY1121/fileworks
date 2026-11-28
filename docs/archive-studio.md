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
