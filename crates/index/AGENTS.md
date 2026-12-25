# crates/index

- **FTS5 `ё -> е`:** `schema.sql` sets `unicode61 remove_diacritics 0` (so `й` and `и` stay different) and indexes `*_norm` columns filled by `normalize_yo()`. Keep triggers, `*_norm` columns and query normalization in sync.
- **Undirected edges:** `graph_edges` enforces `CHECK (edge_type NOT IN ('semantic', 'tag') OR source_chat_id < target_chat_id)`. Order the pair before insert.
- **Contour sync:** `sync_from_archive` gives `is_manual=1` priority for projects and chat-project links on conflicts.
- **Deletions travel as markers:** `deleted_at` in `projects/<id>.json`, `removed_links` in `passports/<chat_id>.json`. Remove contours with `remove_project_from_archive` / `export_contours_after_removals`; if you delete the file, other devices export it back.
