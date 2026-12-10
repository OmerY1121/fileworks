# Compare Studio adapter (development)

Read-only CLI: `fileworks compare-studio <file|binary|folder|rename|text|json|csv|image> <LEFT> <RIGHT>`.
Exit 0 means successful comparison, even with differences; 1 means processing error; 2 means invalid usage. Existing `fileworks compare` is unchanged.

Desktop commands (Tauri):

- `compare_studio_last_id`: returns last admitted numeric job ID. Choose a strictly greater safe integer for a new job.
- `compare_studio_run`: arguments `jobId` and `requestJson` (a JSON string). Resolves to a JSON string containing `kind`, `result`, and `progress`. Parse once in the GUI. The result is an observation, not a write authorization.
- `compare_studio_cancel`: argument `jobId`; cooperative cancellation of the matching active job only.

Request kinds: `file`, `binary`, `folder`, `rename`, `text`, `json`, `csv`, `image`. Every request uses absolute `left` and `right` paths. Optional fields: `metadata` (file/folder), `whitespace` (`Exact`, `IgnoreTrailing`, `IgnoreAll`), `ignore_line_endings`, `detail` (`None`, `Word`, `Character`) for text; `key_columns` for CSV; `difference_map` for image. Defaults are content mode, exact text, positional CSV, no image map. Unknown fields and kinds are rejected.

One active job, 256 KiB request limit, 32 MiB serialized result limit; core limits still apply. Desktop protected data paths are rejected. Large folder reports are not paginated at the IPC boundary yet. File identity numbers are observational and must not be round-tripped through JavaScript as authority. No write, merge-session, or sync-session commands in this package. The GUI must render input text as text, not HTML.
