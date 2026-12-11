# Changelog

## [0.5.1] - 2026-12-11

### Fixed
- Load extended summary details and reset details scroll inside `AGCApp::apply_filter()` so filtering (`/`, `s`) updates the Details pane immediately.
- Added open-session confirmation prompt to `agc --exec <id>` (respecting `-y`/`--yes`), matching TUI `Enter`/`e` behavior.
- Surface SQLite open/query errors in `list_conversations()` and TUI status bar instead of silently ignoring them.
- Shortened TUI footer labels to fit within 80 columns without clipping `[q] Quit` or `[/] Find`.
- Removed duplicate `CliSort` enum by deriving `clap::ValueEnum` directly on `SortOrder`.
- Added `dirty` redraw tracking in `run_event_loop` to avoid redundant redraws and `viewer_lines` clones while idle.
- Added integration tests for corrupt DB error surfacing and `AGCApp` filter/extended-summary/selection-pruning state.

## [0.5.0] - 2026-12-09

### Added
- Per-conversation disk size calculation (`conversations/<id>*` + `brain/<id>/`), shown in the `SIZE` column (`agc` TUI and `agc --list`), TUI header total, Extended Summary pane, and `agc --view`.
- Sort order cycling via `o` in the TUI (`Recent`, `Size`, `Steps`) and `--sort <recent|size|steps>` CLI option.
- Unit tests (`test_format_bytes_and_sort_order`, `test_disk_bytes_calculation`) and updated `README.md` documentation.

### Changed
- Formatted all Rust source and test files with `rustfmt`.

## [0.4.1] - 2026-12-09

### Fixed
- Resolved all `cargo clippy` warnings (`print_literal`, `unnecessary_sort_by`, `implicit_saturating_sub`, `lines_filter_map_ok`).

## [0.4.0] - 2026-12-09

### Added
- Active session detection via non-blocking `flock` on `~/.gemini/antigravity-cli/presence/<id>.lock`.
- `OPEN` status indicator in the TUI table (`ST` column), `agc --list` (`STATE` column), `agc --view`, and the Extended Summary details pane (`Session: ● Active in another shell`).
- Safety warnings before resuming (`SESSION ALREADY OPEN` modal) or deleting (`[OPEN]` warning in TUI and CLI delete prompts) conversations currently open in another shell.
- Unit test (`test_active_conversation_flock`) covering locked vs unlocked presence files.

### Changed
- Thickened (`BorderType::Thick`) and brightened (`Color::Cyan`) the Extended Summary details pane border for clearer visual separation.

## [0.3.0] - 2026-12-08

### Added
- Hide sub-agent conversations by default in both the TUI and `agc --list`, with `--include-subagents` CLI flag and `s` keybind in TUI to toggle visibility.
- `cargo install` instructions, CLI flags, data sources, and testing documentation in `README.md`.
- Integration tests for UTF-8 truncation, `history.jsonl` / `presence/` deletion permissions, and transcript tail limiting.

### Fixed
- Character-safe UTF-8 truncation (`truncate_chars`, `prefix_chars`) in `--list`, `--view`, delete modal summaries, and ID/timestamp formatting to prevent panics on multi-byte characters.
- Accurate wrapped-line scroll bounds in the transcript viewer (`Paragraph::line_count`) so long conversations scroll cleanly to the bottom.
- SQLite `busy_timeout` (3s) on read and delete connections, accurate `deleted_count` tracking on partial failures, and preserved `0o600` permissions when rewriting `history.jsonl`.
- Removed unused `EnableMouseCapture` / `DisableMouseCapture` so terminal text selection works normally.
- Clamped `details_scroll` to the extended summary pane bounds and pruned stale `selected_ids` on refresh.
- Removed unreachable `None` branches for `find_antigravity_executable`.
- Updated `pin-project-lite` in `Cargo.lock` from yanked `0.2.17` to `0.2.19`.

### Performance
- Buffered only the last `max_turns` non-empty lines in `get_transcript_turns` before JSON parsing.
- Cached formatted transcript `viewer_lines` instead of rebuilding them on every render tick.

## [0.2.0] - 2026-10-26

### Added
- Rewrote `agc` as a standalone Rust binary using `ratatui`, `crossterm`, and `rusqlite` (preserving the original Python `curses` implementation in `python/` and tag `python-v1`).
