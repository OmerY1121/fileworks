# Storage Intelligence

Release: 0.6.0 (development prerelease)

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

The Core default in-memory scan limit is one million visited entries.
Desktop and Storage CLI use a stricter default of 100,000 visited entries.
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

## Directory Intelligence and visualization

Directory analysis aggregates logical file sizes from the
controlled scanner, including nested directory totals.

Treemaps reuse existing directory reports and support
navigation without rescanning the filesystem.

- Normalized rectangle coordinates.
- Area proportional to logical file size.
- Deterministic ordering.
- Maximum of 256 visible tiles per view.
- Small entries grouped without losing size information.
- Zero-byte entries counted separately.
- Incomplete scan status preserved.
- File category totals scoped to the selected directory.
- Read-only visualization.

Treemap sizes do not represent guaranteed reclaimable
disk space. A zero-size directory is not necessarily empty.

## Similar photo comparison

Similar photo matches are candidates, not exact duplicates.

The comparison workspace provides:

- Local image previews bounded to 512 x 512 pixels.
- Aspect-ratio preservation without upscaling.
- Actual image format detection.
- Resolution, logical size and timestamp comparison.
- Resolution-based suggestions with explicit limitations.
- Manual keep selection without automatic removal.
- File identity, metadata and fingerprint revalidation.

Higher resolution does not establish image quality or
originality. Perceptual hashes are not cryptographic
proof of identical contents.

Incomplete analysis status remains visible.

All image processing is local. Preview generation and
selection do not modify user files.

## File Passport

File Passports store local, persistent observations of
tracked files using SQLite.

Each Passport has an independent 128-bit random identifier.

Observations include:

- Native file identity and lossless native path encoding.
- BLAKE3 content hash.
- Logical and reported allocated size.
- File category and available timestamps.
- Observed content, metadata and path changes.

Independent matching files can be associated explicitly.
Matching content does not establish historical ancestry.

History updates are transactional. Failed or cancelled
observations do not replace existing records.

History can be queried with pagination, exported as JSON,
or removed without deleting original files.

The history limit is 10,000 observations per Passport.

Passport records are local observations, not continuous
filesystem monitoring or tamper-proof audit records.

Automatic integration with FileWorks operation history
will be implemented separately.

Deleting records is not a guarantee of forensic erasure.

## Last Copy Guardian

The Guardian evaluates proposed cleanup selections against
known, independently identified copies of expected content.

- BLAKE3 content and logical size verification.
- Native file identity revalidation.
- Integration with File Passport observations.
- Support for BLAKE3 duplicate groups.
- Missing and inaccessible copies are not counted.
- Changed identities and content are rejected.
- Hard-link aliases are not independent backups.
- Selected identities are conservatively excluded.
- Unknown or unverifiable selections are blocked.
- Maximum of 4,096 candidate paths per assessment.
- Cooperative cancellation.
- Read-only assessment.

A verified retained copy is an observation, not a
guarantee of future availability or independent hardware.

Guardian results do not authorize file removal.
Cleanup execution requires fresh validation.

Unknown copies outside the supplied candidate inventory
cannot be discovered or guaranteed by this assessment.

## File Family Tree

File families combine local Passport observations,
explicit copy associations and matching recorded content.

- Explicit source-to-copy relationships.
- BLAKE3 and logical-size content groups.
- Connected family discovery.
- Historical content version sequences.
- Separate metadata and path observations.
- Consistent SQLite read transactions.
- Deterministic output.
- Maximum inventory of 4,096 Passports.
- Linear-sized graph connections within content groups.
- Last Copy Guardian candidate integration.

Families remain available when files or drives
are inaccessible.

Recorded hash matches do not prove current availability,
originality or historical ancestry.

Guardian must independently revalidate every selected
or retained candidate before cleanup assessment.

Passport history does not contain recoverable copies
of previous file contents.

## Cleanup Simulator

The Cleanup Simulator evaluates proposed exact-duplicate
selections without executing filesystem mutations.

- Explicit selection of independent duplicate copies.
- Preservation of at least one independent copy.
- Fresh BLAKE3 and native identity verification.
- Last Copy Guardian integration.
- Logical byte estimates separated from verified selections.
- Hard-link-aware accounting.
- Rejection of invalid and excessive selections.
- Incomplete inventory protection.
- Cooperative cancellation.
- Maximum of 4,096 candidate paths per simulation.

A blocked group prevents the entire plan from becoming
ready for review.

Only BLAKE3 duplicate reports are supported.
Similar photo matches are not eligible for automatic cleanup.

Logical byte estimates do not guarantee physical space
reclamation.

A successful simulation is advisory and must never be
treated as authorization to remove files.

Actual cleanup requires independent execution-time
validation and explicit user confirmation.

## Safe Cleanup Execution

Safe cleanup requires a reviewed duplicate simulation
and explicit user confirmation.

- Fresh simulation before execution.
- Native identity and BLAKE3 revalidation.
- Independent retained-copy verification.
- Same-volume recovery moves only.
- No permanent deletion.
- No destination replacement.
- No cross-volume copy-and-delete fallback.
- Journal start records before filesystem mutation.
- Post-move content verification.
- Operation locking.
- Cooperative cancellation.
- Explicit partial execution results.
- Restoration without overwriting existing files.

If execution stops after a journal start record,
the unresolved record remains available for inspection.

Recovery files must not be treated as ordinary
cleanup candidates.

Moving files to a recovery directory does not reclaim
physical space on the same volume.

Recovery inspection does not automatically resolve
ambiguous or interrupted operations.

Execution and recovery are not atomic transactions
across multiple filesystem paths.

## Storage Health Score

Storage assessment describes storage capacity and
known exact-duplicate pressure, not hardware health.

Two independent scores are provided:

- Capacity score based on available storage.
- Duplicate efficiency based on redundant logical bytes.

Capacity scoring reaches 100 at 20 percent available space.
Duplicate efficiency reaches zero at 30 percent redundancy.

These thresholds are FileWorks policy choices, not
hardware reliability standards.

Assessment requires consistent scan scopes and totals.
Incomplete, empty or inconsistent inventories do not
produce a duplicate efficiency score.

Ambiguous quota information does not produce a capacity
score. Caller-limited capacity scope remains visible.

Duplicate estimates are based on recorded scan results.
They are not fresh content verification or cleanup approval.

Logical estimates do not establish physical disk savings.

No SMART data, hardware diagnostics, file mutations
or automatic cleanup are performed.

## Storage Recommendations and Export

Storage recommendations are deterministic and local.

Capacity and duplicate assessments remain independent.
Unavailable assessments retain explicit reason codes.

Recommendations do not execute cleanup operations.
Exact duplicate recommendations require user review.

JSON reports include:

- Versioned report schema.
- Capacity and duplicate efficiency scores.
- Logical byte estimates.
- Assessment availability and scope.
- Recommendation identifiers.
- Explicit safety limitations.

Byte counts use decimal strings to preserve precision.

File names, native paths and content hashes are excluded.
Capacity statistics remain visible in exported reports.

Export does not upload reports or authorize cleanup.

## Desktop Storage Backend

The Desktop backend provides bounded access to stored
directory scan results.

- Cancellable background scans.
- Paginated directory and file results.
- Directory navigation using scan-local indices.
- Scoped treemap coordinates and category summaries.
- Paginated volume discovery.
- Explicit volume capacity probing.
- Mount identity validation where available.
- Decimal strings for large byte counts.

Network and optical volume probing is disabled.

Treemap results do not authorize filesystem mutations.
Grouped tiles do not reference actionable file indices.

Volume capacity and scan results represent observations
and may become outdated after filesystem changes.

### Duplicate and Photo Workspaces

Duplicate and similar-photo scans run in background jobs.
Results remain bound to their original directory sessions.

Photo comparison provides:

- Revalidated source images.
- Bounded 512-pixel RGBA previews.
- Binary IPC preview responses.
- Resolution-based keep suggestions.
- Explicit, reversible user preferences.
- Backend-generated comparison identifiers.

Only one photo comparison is retained per photo report.
Closing or clearing the comparison releases its stored
preview data.

Perceptual similarity and resolution do not establish
originality, exact content equality or deletion safety.
A keep preference does not authorize file removal.

### Passport and File Protection Backend

Passports are stored in a local application SQLite database.
Database paths are determined by the backend.

The Desktop backend supports tracking, refreshing,
copy association, paginated records and history,
JSON export, and confirmed record removal.

Family reports contain historical observations.
Associations do not guarantee historical ancestry.

Guardian revalidates known independent copies.
Results are advisory and never authorize deletion.

Removing Passport records does not remove source files.
