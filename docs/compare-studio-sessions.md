# Compare Studio sessions

All merge operations share the comparison job admission gate and cancellation command. Use strictly increasing job IDs (see `compare_studio_last_id`). Only one merge session and one in-memory baseline are retained.

1. `compare_studio_capture_baseline` optionally captures a verified common sync baseline.
2. `compare_studio_merge_preview`: request JSON kind `text` (inputs [base, local, incoming], destination), `multi` (sources, destination, optional prefer_first and choices), or `sync` (left, right, optional bidirectional and use_baseline). Returns session_id and preview.
3. `compare_studio_merge_prepare`: session_id and resolutions_json (array; text decisions use conflict_id and choice: Base, Local, Incoming or {"Custom":"..."}). Returns plan_id, executable and operations. Close and preview again for new source choices.
4. `compare_studio_merge_execute`: exact session_id and plan_id, confirmed=true. Create-only. The plan is consumed before checkpoint/execution. Never retry an uncertain execution automatically.
5. `compare_studio_merge_rollback`: session_id and confirmed=true. Uses only the retained receipt.
6. `compare_studio_merge_close`: session_id and discard_receipt (must be true to discard pending or incomplete recovery receipt). Journal remains on disk.

All commands take a new job_id. Rust owns all plans and receipts; no client-supplied operations, baseline contents or checkpoint location. No automatic crash recovery, deletion propagation or replacement. The private app data directory stores checkpoint journals. External concurrent filesystem changes remain a limitation.
