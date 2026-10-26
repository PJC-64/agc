# AGC (Antigravity Conversations Manager)

A high-performance, single-binary Terminal User Interface (TUI) and CLI application built in **Rust** with [`ratatui`](https://github.com/ratatui-org/ratatui) and `crossterm` to manage, browse, resume, inspect, and delete Google Antigravity (`agy`) conversations.

---

## Features

- **Split View Layout**:
  - **Section 1 (Main Scrollable Table)**: Displays conversation short ID (`8-char`), last updated date & time (in local timezone), total step counts, selection checkboxes (`[✓]`), and a concise 1-line summary.
  - **Section 2 (Extended Summary Pane)**: Live, synchronized inspection panel for the highlighted conversation showing full UUID, workspace directory path, step count, run status, creation/last update timestamps, generated artifacts, initial user request / task prompt, and latest response activity snippets.
- **Resume / Execute (`Enter` or `e`)**: Seamlessly suspends the TUI and launches `agy --conversation <id>`, handing complete terminal control to the interactive session. On exit, AGC automatically resumes and reloads the conversation state.
- **Scrollable Transcript Viewer (`v`)**: Full-height interactive viewer displaying parsed conversational turns with role-colored formatting (User in bold cyan, Assistant in green, Tool calls in yellow), auto-scrolling to the most recent messages, with keyboard navigation (`j`/`k`, `PgUp`/`PgDn`, `g`/`G`).
- **Multi-Selection Deletion (`Space`, `a`, `d`)**:
  - Select individual conversations with `Space`.
  - Toggle select all with `a`.
  - Delete single or multiple selected conversations with `d`, featuring an interactive confirmation dialog with safety checks.
  - Atomically cleans SQLite records (`conversation_summaries.db`), storage files (`conversations/<id>.*`), artifacts (`brain/<id>`), presence locks, and history logs.
- **Instant Search / Filter (`/`)**: Real-time filtering across conversation IDs, titles, previews, workspace directories, and summary text.
- **Subagent Toggle (`s`)**: Quickly filter out subagent sessions to focus exclusively on top-level user conversations.

---

## Keyboard Shortcuts

| Key | Action |
| :--- | :--- |
| `↑` / `k`, `↓` / `j` | Navigate conversations list |
| `PgUp` / `PgDn` | Scroll main list by half-page |
| `g` / `Home`, `G` / `End` | Jump to top / bottom of list |
| `Space` | Toggle selection on highlighted conversation |
| `a` | Select all / Deselect all conversations |
| `c` | Clear all selections |
| `Enter` / `e` | Execute / resume Antigravity session with highlighted conversation |
| `v` | Open full scrollable transcript viewer |
| `d` / `Delete` | Delete highlighted conversation (or all selected conversations) |
| `s` | Toggle subagents visibility (show/hide) |
| `/` | Interactive search / filter by keyword |
| `r` | Refresh conversation list from disk & database |
| `J` / `K` (or `Ctrl-D` / `Ctrl-U`) | Scroll extended summary details pane |
| `q` / `Esc` | Quit AGC / Exit viewer |

---

## CLI Usage

The compiled standalone binary is installed at `/Users/pjc/bin/agc`.

```bash
# Launch interactive TUI
agc

# List conversations in terminal table format
agc --list

# View details and recent transcript turns for a conversation
agc --view <id>

# Resume a conversation directly
agc --exec <id>

# Delete one or more conversations via CLI
agc --delete <id1> <id2>... [-y]
```

---

## Python Version Fallback

The original Python version has been preserved in multiple safe locations:

1. **Standalone tarball archive**: `/Users/pjc/Development/agc-python-backup.tar.gz`
2. **Git tag & branch**: `git checkout python-v1` or `git checkout python-version`
3. **Subfolder**: Located under [`python/`](file:///Users/pjc/Development/agc/python) within this repository. To run the Python version directly:
   ```bash
   python3 /Users/pjc/Development/agc/python/bin/agc
   ```
