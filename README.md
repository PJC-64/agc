# AGC (Antigravity Conversations Manager)

A high-performance Terminal User Interface (TUI) and CLI application to manage, browse, resume, inspect, and delete Google Antigravity (`agy`) conversations.

---

## Features

- **Split View Layout**:
  - **Section 1 (Main Scrollable List)**: Shows conversation UUID (short prefix), last updated date & time (in local timezone), step counts, and a concise 1-line summary.
  - **Section 2 (Extended Summary Pane)**: Live, synchronized inspection panel for the highlighted conversation showing full UUID, workspace paths, creation/update timestamps, total steps, status, initial user request / task prompt, latest response snippet, and created artifacts.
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

## Installation & CLI Usage

The executable is installed at `/Users/pjc/bin/agc` (available globally on `$PATH`).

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

## Architecture

- **`agc/model.py`**: Clean dataclasses for `Conversation` and `TranscriptTurn` with datetime formatting and heuristic summary extraction.
- **`agc/storage.py`**: Interacts with `conversation_summaries.db`, `conversations/`, and `brain/<id>`, featuring fast tail-reading for large transcript files and atomic deletion across SQLite and the filesystem.
- **`agc/ui.py`**: Curses-based terminal interface with color styling, resize handling, modal dialogs, and subprocess handoff.
- **`agc/cli.py`**: CLI flag parsing and dispatching.
