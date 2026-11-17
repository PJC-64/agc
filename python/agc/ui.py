"""Terminal User Interface (TUI) for AGC."""

import curses
import os
import shutil
import subprocess
import sys
import textwrap
from typing import List, Optional, Set, Tuple

from agc.model import Conversation, TranscriptTurn
from agc.storage import AntigravityStorage, find_antigravity_executable


def safe_addstr(win: curses.window, y: int, x: int, text: str, attr: int = 0) -> None:
    """Safely write text to a curses window without crashing on boundary or corner errors."""
    try:
        max_y, max_x = win.getmaxyx()
        if y < 0 or y >= max_y or x < 0 or x >= max_x:
            return
        max_len = max_x - x
        # Bottom-right corner character in curses triggers a scroll or returns ERR
        if y == max_y - 1:
            max_len = max(0, max_len - 1)
        if max_len <= 0:
            return
        win.addstr(y, x, text[:max_len], attr)
    except (curses.error, Exception):
        pass


class AGCApp:
    def __init__(self, storage: Optional[AntigravityStorage] = None):
        self.storage = storage or AntigravityStorage()
        self.conversations: List[Conversation] = []
        self.filtered_conversations: List[Conversation] = []
        self.selected_ids: Set[str] = set()
        
        self.cursor_idx: int = 0
        self.scroll_offset: int = 0
        self.search_query: str = ""
        self.show_subagents: bool = False
        self.status_message: str = ""
        
        # Details pane scrolling
        self.details_scroll_offset: int = 0

    def load_data(self) -> None:
        """Reload conversation list from storage."""
        self.conversations = self.storage.list_conversations()
        self.apply_filter()
        if self.filtered_conversations:
            self.cursor_idx = min(self.cursor_idx, len(self.filtered_conversations) - 1)
            # Load extended summary for current item
            current = self.filtered_conversations[self.cursor_idx]
            self.storage.load_extended_summary(current)
        else:
            self.cursor_idx = 0
        self.details_scroll_offset = 0

    def apply_filter(self) -> None:
        """Filter conversations based on search query and subagent toggle."""
        base_list = self.conversations
        if not self.show_subagents:
            base_list = [c for c in base_list if not c.is_subagent]

        if not self.search_query.strip():
            self.filtered_conversations = list(base_list)
        else:
            q = self.search_query.strip().lower()
            self.filtered_conversations = [
                c for c in base_list
                if q in c.id.lower()
                or q in c.title.lower()
                or q in c.preview.lower()
                or q in c.clean_workspace.lower()
                or q in c.one_line_summary.lower()
            ]
        if self.cursor_idx >= len(self.filtered_conversations):
            self.cursor_idx = max(0, len(self.filtered_conversations) - 1)

    def run(self) -> None:
        """Run curses application wrapper."""
        curses.wrapper(self._main_loop)

    def _init_colors(self) -> None:
        """Initialize color pairs safely."""
        try:
            curses.curs_set(0)
        except Exception:
            pass

        if not curses.has_colors():
            return

        try:
            curses.start_color()
        except Exception:
            return

        has_default = False
        try:
            curses.use_default_colors()
            has_default = True
        except Exception:
            has_default = False

        bg = -1 if has_default else curses.COLOR_BLACK

        pairs = [
            (1, curses.COLOR_WHITE, curses.COLOR_BLUE),
            (2, curses.COLOR_BLACK, curses.COLOR_CYAN),
            (3, curses.COLOR_YELLOW, bg),
            (4, curses.COLOR_YELLOW, curses.COLOR_CYAN),
            (5, curses.COLOR_CYAN, bg),
            (6, curses.COLOR_GREEN, bg),
            (7, curses.COLOR_RED, bg),
            (8, curses.COLOR_WHITE, bg),
            (9, curses.COLOR_CYAN, bg),
            (10, curses.COLOR_GREEN, bg),
            (11, curses.COLOR_YELLOW, bg),
            (12, curses.COLOR_WHITE, curses.COLOR_MAGENTA),
        ]
        for pair_id, fg, bground in pairs:
            try:
                curses.init_pair(pair_id, fg, bground)
            except Exception:
                pass

    def _main_loop(self, stdscr: curses.window) -> None:
        self._init_colors()
        try:
            stdscr.keypad(True)
            stdscr.timeout(100)  # non-blocking with 100ms refresh
        except Exception:
            pass

        self.load_data()
        self.status_message = f"Ready. {len(self.conversations)} conversation(s) loaded."

        while True:
            try:
                max_y, max_x = stdscr.getmaxyx()
            except Exception:
                break

            if max_y < 10 or max_x < 30:
                try:
                    stdscr.clear()
                    safe_addstr(stdscr, 0, 0, "Window too small.", curses.A_BOLD)
                    stdscr.refresh()
                except Exception:
                    pass
                ch = stdscr.getch()
                if ch in (ord('q'), ord('Q'), 27):
                    break
                continue

            self._draw_main_screen(stdscr, max_y, max_x)
            ch = stdscr.getch()
            if ch == -1:
                continue

            # Key handling
            if ch in (ord('q'), ord('Q')):
                break
            elif ch == curses.KEY_RESIZE:
                try:
                    curses.update_lines_cols()
                    stdscr.clear()
                except Exception:
                    pass
            elif ch in (curses.KEY_UP, ord('k'), ord('K')):
                self._move_cursor(-1, max_y)
            elif ch in (curses.KEY_DOWN, ord('j'), ord('J')):
                self._move_cursor(1, max_y)
            elif ch == curses.KEY_PPAGE:  # Page Up
                page_size = max(1, (max_y - 12) // 2)
                self._move_cursor(-page_size, max_y)
            elif ch == curses.KEY_NPAGE:  # Page Down
                page_size = max(1, (max_y - 12) // 2)
                self._move_cursor(page_size, max_y)
            elif ch in (ord('g'), curses.KEY_HOME):
                self._move_cursor(-999999, max_y)
            elif ch in (ord('G'), curses.KEY_END):
                self._move_cursor(999999, max_y)
            elif ch == ord(' '):  # Toggle selection
                self._toggle_selection()
            elif ch in (ord('a'), ord('A')):  # Select all / Deselect all
                self._toggle_select_all()
            elif ch in (ord('c'), ord('C')):  # Clear selections
                self.selected_ids.clear()
                self.status_message = "Cleared all selections."
            elif ch in (ord('\n'), curses.KEY_ENTER, ord('e'), ord('E')):  # Execute antigravity
                self._execute_conversation(stdscr)
            elif ch in (ord('v'), ord('V')):  # View transcript
                self._view_transcript(stdscr)
            elif ch in (ord('d'), ord('D'), curses.KEY_DC):  # Delete conversation(s)
                self._confirm_and_delete(stdscr)
            elif ch in (ord('s'), ord('S')):  # Toggle subagents visibility
                self.show_subagents = not self.show_subagents
                self.apply_filter()
                state_str = "visible" if self.show_subagents else "hidden"
                self.status_message = f"Subagents {state_str} ({len(self.filtered_conversations)} conversations shown)."
            elif ch == ord('/'):  # Search
                self._prompt_search(stdscr, max_y, max_x)
            elif ch in (ord('r'), ord('R')):  # Reload
                self.load_data()
                self.status_message = f"Refreshed. {len(self.conversations)} conversation(s) found."
            elif ch in (ord('J'), 4):  # Ctrl-D or J: scroll details down
                self.details_scroll_offset += 2
            elif ch in (ord('K'), 21):  # Ctrl-U or K: scroll details up
                self.details_scroll_offset = max(0, self.details_scroll_offset - 2)

    def _move_cursor(self, delta: int, max_y: int) -> None:
        if not self.filtered_conversations:
            return
        total = len(self.filtered_conversations)
        new_idx = max(0, min(total - 1, self.cursor_idx + delta))
        if new_idx != self.cursor_idx:
            self.cursor_idx = new_idx
            self.details_scroll_offset = 0
            # Preload extended summary for highlighted conversation
            conv = self.filtered_conversations[self.cursor_idx]
            self.storage.load_extended_summary(conv)

    def _toggle_selection(self) -> None:
        if not self.filtered_conversations:
            return
        conv = self.filtered_conversations[self.cursor_idx]
        if conv.id in self.selected_ids:
            self.selected_ids.remove(conv.id)
            self.status_message = f"Deselected {conv.short_id}"
        else:
            self.selected_ids.add(conv.id)
            self.status_message = f"Selected {conv.short_id} ({len(self.selected_ids)} selected)"
        # Move down by 1 on selection
        if self.cursor_idx < len(self.filtered_conversations) - 1:
            self.cursor_idx += 1
            conv = self.filtered_conversations[self.cursor_idx]
            self.storage.load_extended_summary(conv)

    def _toggle_select_all(self) -> None:
        if not self.filtered_conversations:
            return
        all_ids = {c.id for c in self.filtered_conversations}
        if self.selected_ids.issuperset(all_ids):
            self.selected_ids.clear()
            self.status_message = "Deselected all conversations."
        else:
            self.selected_ids.update(all_ids)
            self.status_message = f"Selected all {len(self.selected_ids)} conversation(s)."

    def _draw_main_screen(self, stdscr: curses.window, max_y: int, max_x: int) -> None:
        try:
            stdscr.erase()
        except Exception:
            pass

        split_y = max(4, int(max_y * 0.52))
        list_height = split_y - 2
        details_height = (max_y - 2) - (split_y + 1)

        # Ensure scroll_offset keeps cursor visible
        if self.cursor_idx < self.scroll_offset:
            self.scroll_offset = self.cursor_idx
        elif self.cursor_idx >= self.scroll_offset + list_height:
            self.scroll_offset = self.cursor_idx - list_height + 1

        # 1. Header Bar
        header_text = " AGC — Antigravity Conversations Manager "
        sel_text = f"[{len(self.selected_ids)} sel] " if self.selected_ids else ""
        count_text = f"{len(self.filtered_conversations)}/{len(self.conversations)} "
        if self.search_query:
            count_text = f"Filter: '{self.search_query}' ({count_text.strip()}) "
        
        safe_addstr(stdscr, 0, 0, " " * max_x, curses.color_pair(1) | curses.A_BOLD)
        safe_addstr(stdscr, 0, 1, header_text, curses.color_pair(1) | curses.A_BOLD)
        right_info = f"{sel_text}{count_text}"
        if len(right_info) < max_x - len(header_text) - 2:
            safe_addstr(stdscr, 0, max_x - len(right_info) - 1, right_info, curses.color_pair(1) | curses.A_BOLD)

        # 2. Main List Columns (Line 1)
        col_hdr = f" {'SEL':4} {'ID':10} {'LAST UPDATED':17} {'SUMMARY'}"
        safe_addstr(stdscr, 1, 0, (col_hdr + " " * max_x)[:max_x], curses.A_BOLD | curses.A_UNDERLINE)

        # 3. Main List Rows (Section 1)
        for i in range(list_height):
            item_idx = self.scroll_offset + i
            row_y = 2 + i
            if item_idx >= len(self.filtered_conversations):
                safe_addstr(stdscr, row_y, 0, " " * max_x)
                continue

            conv = self.filtered_conversations[item_idx]
            is_cursor = (item_idx == self.cursor_idx)
            is_selected = (conv.id in self.selected_ids)

            cb_str = "[✓]" if is_selected else "[ ]"
            short_id = conv.short_id
            date_str = conv.formatted_date
            summary = conv.one_line_summary

            prefix_len = 1 + 5 + 11 + 18
            avail_summary_len = max(0, max_x - prefix_len - 1)
            summary_disp = summary[:avail_summary_len]

            row_text = f" {cb_str:4} {short_id:10} {date_str:17} {summary_disp}"
            row_text = (row_text + " " * max_x)[:max_x]

            if is_cursor:
                safe_addstr(stdscr, row_y, 0, row_text, curses.color_pair(2) | curses.A_BOLD)
                if is_selected:
                    safe_addstr(stdscr, row_y, 1, cb_str, curses.color_pair(4) | curses.A_BOLD)
            else:
                safe_addstr(stdscr, row_y, 0, row_text, curses.A_NORMAL)
                if is_selected:
                    safe_addstr(stdscr, row_y, 1, cb_str, curses.color_pair(3) | curses.A_BOLD)

        # 4. Section 2 Divider
        highlighted_conv = (
            self.filtered_conversations[self.cursor_idx]
            if self.filtered_conversations else None
        )
        div_title = " Extended Summary "
        if highlighted_conv:
            div_title = f" Extended Summary: {highlighted_conv.short_id} "
            if highlighted_conv.step_count:
                div_title += f"({highlighted_conv.step_count:,} steps) "

        div_bar = f"─" * 4 + f" {div_title} "
        if len(div_bar) < max_x:
            div_bar += "─" * (max_x - len(div_bar))
        else:
            div_bar = div_bar[:max_x]
        safe_addstr(stdscr, split_y, 0, div_bar, curses.color_pair(5) | curses.A_BOLD)

        # 5. Section 2: Extended Summary Content
        self._draw_extended_summary(
            stdscr, highlighted_conv, split_y + 1, details_height, max_x
        )

        # 6. Status Bar (Line max_y - 2)
        stat_attr = curses.color_pair(6) if any(w in self.status_message.lower() for w in ("success", "deleted", "ready")) else curses.A_NORMAL
        stat = f" {self.status_message}"
        safe_addstr(stdscr, max_y - 2, 0, (stat + " " * max_x)[:max_x], stat_attr)

        # 7. Shortcuts Footer (Line max_y - 1)
        sub_status = "s: Hide Sub" if self.show_subagents else "s: Subagents"
        shortcuts = f" [↵/e] Run | [v] View | [Space] Select | [a] All | [d] Delete | [{sub_status}] | [/] Find | [q] Quit "
        safe_addstr(stdscr, max_y - 1, 0, (shortcuts + " " * max_x)[:max_x - 1], curses.color_pair(1) | curses.A_BOLD)

        try:
            stdscr.refresh()
        except Exception:
            pass

    def _draw_extended_summary(
        self,
        stdscr: curses.window,
        conv: Optional[Conversation],
        start_y: int,
        height: int,
        max_x: int,
    ) -> None:
        """Render extended summary details in the lower pane."""
        if height <= 0:
            return

        for i in range(height):
            safe_addstr(stdscr, start_y + i, 0, " " * max_x)

        if not conv:
            safe_addstr(stdscr, start_y, 2, "No conversation selected.", curses.A_DIM)
            return

        lines: List[Tuple[str, int]] = []

        # Metadata
        lines.append((f"UUID:        {conv.id}", curses.A_BOLD))
        lines.append((f"Updated:     {conv.formatted_date}    Steps: {conv.step_count:,}    Status: {conv.status or 'IDLE'}", curses.A_NORMAL))
        
        ws = conv.clean_workspace
        if ws:
            lines.append((f"Workspace:   {ws}", curses.A_NORMAL))

        if conv.parent_id:
            lines.append((f"Parent ID:   {conv.parent_id} (Nesting Depth: {conv.nesting_depth})", curses.color_pair(11)))

        if conv.artifacts:
            art_str = ", ".join(conv.artifacts[:6])
            if len(conv.artifacts) > 6:
                art_str += f" (+{len(conv.artifacts) - 6} more)"
            lines.append((f"Artifacts:   {art_str}", curses.color_pair(9)))

        if conv.title and conv.title != conv.one_line_summary:
            lines.append((f"Title:       {conv.title}", curses.A_BOLD))

        # First prompt (Task / Request)
        prompt = conv.first_prompt or conv.preview
        if prompt:
            lines.append(("", curses.A_NORMAL))
            lines.append(("Initial Request / Task:", curses.color_pair(9) | curses.A_BOLD))
            wrapped = textwrap.wrap(prompt, width=max(20, max_x - 6))
            for w in wrapped[:8]:
                lines.append((f"  {w}", curses.A_NORMAL))
            if len(wrapped) > 8:
                lines.append(("  [...]", curses.A_DIM))

        # Last prompt / Latest response snippet
        if conv.last_response:
            lines.append(("", curses.A_NORMAL))
            lines.append(("Latest Response Activity:", curses.color_pair(10) | curses.A_BOLD))
            resp_lines = conv.last_response.strip().splitlines()
            count = 0
            for r in resp_lines:
                r_clean = r.strip()
                if not r_clean:
                    continue
                wrapped = textwrap.wrap(r_clean, width=max(20, max_x - 6))
                for w in wrapped:
                    lines.append((f"  {w}", curses.A_NORMAL))
                    count += 1
                    if count >= 6:
                        break
                if count >= 6:
                    lines.append(("  [...]", curses.A_DIM))
                    break

        max_scroll = max(0, len(lines) - height)
        self.details_scroll_offset = min(self.details_scroll_offset, max_scroll)

        for i in range(height):
            idx = self.details_scroll_offset + i
            if idx >= len(lines):
                break
            txt, attr = lines[idx]
            disp = (txt + " " * max_x)[:max_x - 1]
            safe_addstr(stdscr, start_y + i, 1, disp, attr)

    def _prompt_search(self, stdscr: curses.window, max_y: int, max_x: int) -> None:
        """Inline interactive search loop with live filtering."""
        buffer = self.search_query
        try:
            curses.curs_set(1)
        except Exception:
            pass

        while True:
            prompt_str = f" Search: {buffer}_"
            safe_addstr(stdscr, max_y - 2, 0, (prompt_str + " " * max_x)[:max_x], curses.color_pair(2) | curses.A_BOLD)
            try:
                stdscr.refresh()
            except Exception:
                pass

            ch = stdscr.getch()
            if ch in (10, 13, curses.KEY_ENTER):  # Enter: confirm
                self.search_query = buffer.strip()
                self.apply_filter()
                self.status_message = f"Filter: '{self.search_query}' ({len(self.filtered_conversations)} matching)" if self.search_query else "Filter cleared."
                break
            elif ch == 27:  # Esc: cancel
                self.search_query = ""
                self.apply_filter()
                self.status_message = "Search cancelled."
                break
            elif ch in (curses.KEY_BACKSPACE, 127, 8):  # Backspace
                buffer = buffer[:-1]
                self.search_query = buffer
                self.apply_filter()
            elif 32 <= ch <= 126:  # Printable character
                buffer += chr(ch)
                self.search_query = buffer
                self.apply_filter()

        try:
            curses.curs_set(0)
        except Exception:
            pass

    def _execute_conversation(self, stdscr: curses.window) -> None:
        """Launch antigravity CLI with selected conversation."""
        if not self.filtered_conversations:
            self.status_message = "No conversation selected to run."
            return

        conv = self.filtered_conversations[self.cursor_idx]
        exe = find_antigravity_executable()
        if not exe:
            self.status_message = "Error: Neither 'agy' nor 'antigravity' executable found."
            return

        try:
            curses.def_prog_mode()
            curses.endwin()
        except Exception:
            pass

        cmd = [exe, "--conversation", conv.id]
        print(f"\n=======================================================")
        print(f" Resuming Antigravity Conversation: {conv.id}")
        print(f" Summary: {conv.one_line_summary}")
        print(f" Running: {' '.join(cmd)}")
        print(f"=======================================================\n")
        sys.stdout.flush()

        try:
            subprocess.run(cmd)
        except Exception as e:
            print(f"\nError running antigravity: {e}")
            input("\nPress Enter to return to agc...")

        try:
            curses.reset_prog_mode()
            curses.curs_set(0)
        except Exception:
            pass

        self.load_data()
        self.status_message = f"Returned from conversation {conv.short_id}."

    def _confirm_and_delete(self, stdscr: curses.window) -> None:
        """Confirm and delete highlighted or multi-selected conversations."""
        if not self.filtered_conversations:
            return

        targets: List[Conversation] = []
        if self.selected_ids:
            targets = [c for c in self.conversations if c.id in self.selected_ids]
        else:
            targets = [self.filtered_conversations[self.cursor_idx]]

        if not targets:
            return

        max_y, max_x = stdscr.getmaxyx()
        count = len(targets)
        
        box_w = min(max_x - 4, 64)
        box_h = min(max_y - 4, 10 + min(count, 5))
        box_y = max(1, (max_y - box_h) // 2)
        box_x = max(1, (max_x - box_w) // 2)

        try:
            dialog = curses.newwin(box_h, box_w, box_y, box_x)
            dialog.keypad(True)
            dialog.box()

            title = " PERMANENT DELETION "
            safe_addstr(dialog, 0, max(2, (box_w - len(title)) // 2), title, curses.color_pair(7) | curses.A_BOLD)

            msg = f"Delete {count} conversation{'s' if count > 1 else ''}?"
            safe_addstr(dialog, 2, 3, msg, curses.A_BOLD)

            for idx, t in enumerate(targets[:4]):
                summary_snip = t.one_line_summary[:box_w - 20]
                safe_addstr(dialog, 4 + idx, 3, f"• {t.short_id}: {summary_snip}")

            if count > 4:
                safe_addstr(dialog, 4 + 4, 3, f"  ... and {count - 4} more")

            prompt = "Are you sure? This cannot be undone! [y/N]: "
            safe_addstr(dialog, box_h - 2, 3, prompt, curses.color_pair(7) | curses.A_BOLD)
            dialog.refresh()

            while True:
                k = dialog.getch()
                if k in (ord('y'), ord('Y')):
                    ids_to_delete = [t.id for t in targets]
                    del_count, errors = self.storage.delete_conversations(ids_to_delete)
                    for cid in ids_to_delete:
                        self.selected_ids.discard(cid)
                    self.load_data()
                    if errors:
                        self.status_message = f"Deleted {del_count} conversation(s) with warnings."
                    else:
                        self.status_message = f"Successfully deleted {del_count} conversation(s)."
                    break
                elif k in (ord('n'), ord('N'), 27, ord('q'), ord('Q')):
                    self.status_message = "Deletion cancelled."
                    break
        except Exception as e:
            self.status_message = f"Dialog error: {e}"

    def _view_transcript(self, stdscr: curses.window) -> None:
        """Scrollable pane displaying full conversation transcript."""
        if not self.filtered_conversations:
            return

        conv = self.filtered_conversations[self.cursor_idx]
        turns = self.storage.get_transcript_turns(conv.id)
        
        view_lines: List[Tuple[str, int]] = []
        if not turns:
            view_lines.append(("No transcript entries found for this conversation.", curses.A_DIM))
            view_lines.append(("(Transcript file may be empty or not yet created)", curses.A_DIM))
        else:
            for turn in turns:
                header = f"─── Turn {turn.index + 1} • {turn.role} • {turn.timestamp[:19]} "
                view_lines.append(("", curses.A_NORMAL))
                view_lines.append((header + "─" * 40, curses.color_pair(5)))

                if turn.role == "USER":
                    view_lines.append(("USER:", curses.color_pair(9) | curses.A_BOLD))
                    for line in turn.content.splitlines():
                        view_lines.append((f"  {line}", curses.color_pair(9)))
                elif turn.role == "ASSISTANT":
                    view_lines.append(("ASSISTANT:", curses.color_pair(10) | curses.A_BOLD))
                    for line in turn.content.splitlines():
                        view_lines.append((f"  {line}", curses.A_NORMAL))
                elif turn.role == "TOOL":
                    view_lines.append((f"TOOL ({turn.raw_type}):", curses.color_pair(11) | curses.A_BOLD))
                    snippet_lines = turn.content.splitlines()[:12]
                    for line in snippet_lines:
                        view_lines.append((f"  {line}", curses.A_DIM))
                    if len(turn.content.splitlines()) > 12:
                        view_lines.append((f"  [... {len(turn.content.splitlines()) - 12} more lines omitted ...]", curses.A_DIM))
                else:
                    view_lines.append((f"{turn.role}:", curses.A_BOLD))
                    for line in turn.content.splitlines():
                        view_lines.append((f"  {line}", curses.A_DIM))

        max_y, max_x = stdscr.getmaxyx()
        viewer_height = max_y - 2
        scroll_pos = max(0, len(view_lines) - viewer_height)

        try:
            stdscr.erase()
            stdscr.keypad(True)
        except Exception:
            pass

        while True:
            try:
                max_y, max_x = stdscr.getmaxyx()
            except Exception:
                break
            viewer_height = max_y - 2
            max_scroll = max(0, len(view_lines) - viewer_height)
            scroll_pos = max(0, min(scroll_pos, max_scroll))

            # Header
            safe_addstr(stdscr, 0, 0, " " * max_x, curses.color_pair(1) | curses.A_BOLD)
            title_str = f" Transcript: {conv.short_id} — {conv.one_line_summary} "
            safe_addstr(stdscr, 0, 1, title_str[:max_x - 30], curses.color_pair(1) | curses.A_BOLD)
            pos_info = f"Lines {scroll_pos + 1}-{min(len(view_lines), scroll_pos + viewer_height)} of {len(view_lines)} "
            safe_addstr(stdscr, 0, max_x - len(pos_info) - 1, pos_info, curses.color_pair(1) | curses.A_BOLD)

            # Content
            for i in range(viewer_height):
                line_idx = scroll_pos + i
                row_y = 1 + i
                if line_idx >= len(view_lines):
                    safe_addstr(stdscr, row_y, 0, " " * max_x)
                else:
                    txt, attr = view_lines[line_idx]
                    safe_addstr(stdscr, row_y, 0, (txt + " " * max_x)[:max_x - 1], attr)

            # Viewer Footer
            footer_str = " [↑/↓/j/k] Scroll | [PgUp/PgDn] Page | [g/G] Top/Bottom | [e] Resume | [q/Esc] Back "
            safe_addstr(stdscr, max_y - 1, 0, (footer_str + " " * max_x)[:max_x - 1], curses.color_pair(1) | curses.A_BOLD)

            try:
                stdscr.refresh()
            except Exception:
                pass

            k = stdscr.getch()
            if k in (ord('q'), ord('Q'), 27):
                break
            elif k in (curses.KEY_UP, ord('k')):
                scroll_pos = max(0, scroll_pos - 1)
            elif k in (curses.KEY_DOWN, ord('j')):
                scroll_pos = min(max_scroll, scroll_pos + 1)
            elif k == curses.KEY_PPAGE:
                scroll_pos = max(0, scroll_pos - (viewer_height - 2))
            elif k == curses.KEY_NPAGE:
                scroll_pos = min(max_scroll, scroll_pos + (viewer_height - 2))
            elif k in (ord('g'), curses.KEY_HOME):
                scroll_pos = 0
            elif k in (ord('G'), curses.KEY_END):
                scroll_pos = max_scroll
            elif k in (ord('e'), ord('E'), ord('\n'), curses.KEY_ENTER):
                self._execute_conversation(stdscr)
                turns = self.storage.get_transcript_turns(conv.id)
                view_lines.clear()
                for turn in turns:
                    header = f"─── Turn {turn.index + 1} • {turn.role} • {turn.timestamp[:19]} "
                    view_lines.append(("", curses.A_NORMAL))
                    view_lines.append((header + "─" * 40, curses.color_pair(5)))
                    if turn.role == "USER":
                        view_lines.append(("USER:", curses.color_pair(9) | curses.A_BOLD))
                        for line in turn.content.splitlines():
                            view_lines.append((f"  {line}", curses.color_pair(9)))
                    elif turn.role == "ASSISTANT":
                        view_lines.append(("ASSISTANT:", curses.color_pair(10) | curses.A_BOLD))
                        for line in turn.content.splitlines():
                            view_lines.append((f"  {line}", curses.A_NORMAL))
                    else:
                        view_lines.append((f"{turn.role}:", curses.A_BOLD))
                        for line in turn.content.splitlines():
                            view_lines.append((f"  {line}", curses.A_DIM))
                max_scroll = max(0, len(view_lines) - viewer_height)
                scroll_pos = max_scroll
