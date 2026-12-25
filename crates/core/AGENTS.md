# crates/core

- **Deterministic `content_hash`:** `ChatDocument.nodes` is a `BTreeMap`, never a `HashMap`. `compute_content_hash()` hashes `CanonicalChatView`, without `content_hash` and `updated_at`. Keep the TypeScript hashing in `extractors/bulk-cdp` identical.
- **Resilient parsing (Gemini, MyActivity):** change positions in `GeminiIndexMap` instead of hardcoding offsets. Never panic or drop data on an unexpected payload: log it and keep the fragment in `ChatDocument.unknown_blocks`.
- **Delta sync early stop:** a lister may stop at unchanged chats only when `is_sync_history_complete` (`sync_history.json` in the cache directory) is true. Every sync clears the marker before writing chats and sets it only after a complete, error-free, uncancelled run.
