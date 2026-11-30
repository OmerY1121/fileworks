# Storage Intelligence

Target release: 0.6.0

## Architecture

Storage Intelligence extends the existing FileWorks core.

Existing scanner, metadata, identity, hashing, comparison,
journal and recovery components remain supported.

## Safety

- Scanning is read-only.
- Symbolic links and reparse points are not followed.
- Incomplete scans must not be treated as complete inventories.
- Cancellation preserves available partial results.
- Scan resource limits are configurable.
- File identity and content must be revalidated before cleanup.
- Hard links must not be counted as independent physical copies.
- Unknown allocation sizes must remain unknown.
- No automatic permanent deletion.
- No cloud uploads or mandatory accounts.

A finished scan may still contain skipped entries or errors.
It does not prove that every file was accessible.

## Performance

Large scans should support bounded result storage,
incremental processing and cooperative cancellation.

The initial in-memory scan limit is one million visited entries.
Larger inventories will require indexed or streamed processing.

## CI baseline

FileWorks 0.5.0, successful desktop workflow:

| Job | Duration |
| --- | --- |
| Ubuntu validation | 6m 58s |
| Windows validation | 11m 10s |
| Ubuntu GUI | 47s |
| Windows GUI | 1m 15s |
| Windows installer | 8m 56s |
| Critical path | 20m 06s |

Target critical path: 11-15 minutes with a warm cache.

Existing tests and validation requirements must be preserved.
Performance targets require measurement before release.
