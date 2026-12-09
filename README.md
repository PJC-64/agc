# AGC (Antigravity Conversations Manager)

A fast, single-binary Terminal User Interface (TUI) and CLI tool written in **Rust** with [`ratatui`](https://github.com/ratatui-org/ratatui) and `crossterm` to browse, inspect, resume, and delete Google Antigravity (`agy`) conversations.

---

## Features

- **Split-View TUI**:
  - **Conversation List**: Scrollable table showing selection checkboxes (`[✓]`), short ID (`8-char`), last updated timestamp (in local time), step count, and a 1-line summary. Sub-agent sessions are hidden by default.
  - **Extended Summary Pane**: Synchronized detail panel for the highlighted conversation showing full UUID, workspace path, step count, status, generated artifacts, initial request/task prompt, and latest response snippet.
- **Resume / Execute (`Enter` or `e`)**: Suspends the TUI and launches `agy --conversation <id>` interactively, then restores the TUI and reloads state when you exit.
- **Scrollable Transcript Viewer (`v`)**: Full-screen viewer displaying parsed conversation turns with role-based highlighting (User, Antigravity, Tool), auto-scrolled to the latest messages.
- **Multi-Selection Deletion (`Space`, `a`, `d`)**: Select one or multiple conversations and delete them after confirmation. Cleans SQLite records (`conversation_summaries.db`), `conversations/<id>*`, `brain/<id>/`, `presence/<id>*`, and `history.jsonl` (preserving file permissions).
- **Live Search / Filter (`/`)**: Instant keyword filtering across conversation IDs, titles, previews, workspace paths, and summaries.
- **Sub-Agent Toggle (`s`)**: Show or hide sub-agent sessions on demand (hidden by default).

---

## Installation

### Requirements

- Rust toolchain (`cargo` / `rustc`, 2021 edition)
- Google Antigravity CLI (`agy` or `antigravity` on `PATH`, or in `~/.local/bin` / `~/bin`)

### Install with Cargo

Install directly from GitHub into `~/.cargo/bin`:

```bash
cargo install --git https://github.com/PJC-64/agc
```

Or from a local clone:

```bash
git clone https://github.com/PJC-64/agc.git
cd agc
cargo install --path .
```

### Build from Source

```bash
git clone https://github.com/PJC-64/agc.git
cd agc
cargo build --release
```

Copy the compiled binary somewhere on your `PATH` (for example `~/.local/bin`):

```bash
cp target/release/agc ~/.local/bin/agc
```

> **macOS note:** If replacing an existing `agc` binary in-place, remove the old file first (`rm -f ~/.local/bin/agc`) and ad-hoc sign if needed (`codesign -f -s - ~/.local/bin/agc`) so macOS does not cache a stale code signature.

---

## Usage

### Interactive TUI

```bash
agc
```

#### Keyboard Shortcuts

| Key | Action |
| :--- | :--- |
| `↑` / `k`, `↓` / `j` | Move cursor up / down |
| `PgUp` / `PgDn` | Jump 10 rows (main list) or 15 lines (transcript viewer) |
| `g` / `Home`, `G` / `End` | Jump to top / bottom |
| `Space` | Toggle selection on highlighted conversation |
| `a` | Select all / Deselect all visible conversations |
| `c` | Clear all selections |
| `Enter` / `e` | Resume Antigravity session (`agy --conversation <id>`) |
| `v` | Open scrollable transcript viewer |
| `d` / `Delete` | Delete highlighted conversation (or all selected conversations) |
| `s` | Toggle sub-agent sessions visibility (hidden by default) |
| `o` | Cycle sort order (`Recent`, `Size`, `Steps`) |
| `/` | Live search / filter (`Enter` to apply, `Esc` to clear) |
| `r` | Refresh conversation list from disk and database |
| `J` / `K` (or `Ctrl-D` / `Ctrl-U`) | Scroll extended summary details pane |
| `q` / `Esc` | Quit / return from transcript viewer or dialog |

### CLI Options

```bash
# List top-level conversations in table format
agc --list

# Sort conversations by disk size or step count
agc --list --sort size
agc --sort steps

# Include sub-agent conversations in TUI or --list
agc --list --include-subagents
agc --include-subagents

# View extended summary and recent transcript turns (accepts full or 8-char ID)
agc --view <id>

# Resume a conversation directly
agc --exec <id>

# Delete one or more conversations (pass -y to skip confirmation)
agc --delete <id1> <id2>... [-y]

# Override the Antigravity data directory (default: ~/.gemini/antigravity-cli)
agc --data-dir /path/to/antigravity-cli
```

You can also set the `ANTIGRAVITY_DATA_DIR` environment variable instead of passing `--data-dir`.

---

## Data Sources

By default, `agc` reads from `~/.gemini/antigravity-cli`:

- `conversation_summaries.db` — SQLite metadata index (opened read-only for listing, read-write with busy timeout for deletion)
- `brain/<id>/` — Artifacts and `.system_generated/logs/transcript.jsonl`
- `conversations/<id>*` — Conversation state databases/protobufs
- `presence/<id>*` — Session lock files
- `history.jsonl` — Prompt history log

---

## Testing

```bash
cargo test
```

---

## Python Fallback

The original Python `curses` implementation is preserved in [`python/`](python/) (and tagged as `python-v1` / branch `python-version`):

```bash
python3 python/bin/agc
```
