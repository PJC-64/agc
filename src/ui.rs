use anyhow::Result;
use crossterm::{
    cursor::{Hide, Show},
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph, Row, Table, Wrap},
    Frame, Terminal,
};
use std::cmp::Reverse;
use std::collections::HashSet;
use std::io::{stdout, Stdout};
use std::process::Command;
use std::time::Duration;

use crate::model::{format_bytes, truncate_chars, Conversation, SortOrder, TranscriptTurn};
use crate::storage::{find_antigravity_executable, AntigravityStorage};

#[derive(Debug, PartialEq, Eq)]
pub enum ViewMode {
    Main,
    Viewer,
    DeleteConfirm,
    OpenConfirm { from_viewer: bool },
    SearchInput,
}

pub struct AGCApp {
    pub storage: AntigravityStorage,
    pub conversations: Vec<Conversation>,
    pub filtered_indices: Vec<usize>,
    pub selected_ids: HashSet<String>,

    pub cursor_idx: usize,
    pub table_scroll: usize,
    pub details_scroll: u16,

    pub search_query: String,
    pub search_buffer: String,
    pub show_subagents: bool,
    pub sort_order: SortOrder,
    pub status_message: String,

    pub view_mode: ViewMode,

    // Viewer state
    pub viewer_turns: Vec<TranscriptTurn>,
    pub viewer_lines: Vec<Line<'static>>,
    pub viewer_scroll: u16,
    pub viewer_max_scroll: u16,
}

impl AGCApp {
    pub fn new(storage: AntigravityStorage) -> Self {
        Self {
            storage,
            conversations: Vec::new(),
            filtered_indices: Vec::new(),
            selected_ids: HashSet::new(),
            cursor_idx: 0,
            table_scroll: 0,
            details_scroll: 0,
            search_query: String::new(),
            search_buffer: String::new(),
            show_subagents: false,
            sort_order: SortOrder::Recent,
            status_message: String::new(),
            view_mode: ViewMode::Main,
            viewer_turns: Vec::new(),
            viewer_lines: Vec::new(),
            viewer_scroll: 0,
            viewer_max_scroll: 0,
        }
    }

    pub fn load_data(&mut self) {
        match self.storage.list_conversations() {
            Ok(convs) => {
                self.conversations = convs;
            }
            Err(e) => {
                self.status_message = format!("DB error: {e}");
            }
        }
        let valid_ids: HashSet<&str> = self.conversations.iter().map(|c| c.id.as_str()).collect();
        self.selected_ids
            .retain(|id| valid_ids.contains(id.as_str()));
        self.apply_filter();
        if self.filtered_indices.is_empty() {
            self.cursor_idx = 0;
        }
    }

    pub fn apply_filter(&mut self) {
        let q = self.search_query.trim().to_lowercase();
        self.filtered_indices = self
            .conversations
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                if !self.show_subagents && c.is_subagent() {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                c.id.to_lowercase().contains(&q)
                    || c.title.to_lowercase().contains(&q)
                    || c.preview.to_lowercase().contains(&q)
                    || c.clean_workspace().to_lowercase().contains(&q)
                    || c.one_line_summary().to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();

        match self.sort_order {
            SortOrder::Recent => self
                .filtered_indices
                .sort_by_key(|&i| Reverse(self.conversations[i].last_modified)),
            SortOrder::Size => self
                .filtered_indices
                .sort_by_key(|&i| Reverse(self.conversations[i].disk_bytes)),
            SortOrder::Steps => self
                .filtered_indices
                .sort_by_key(|&i| Reverse(self.conversations[i].step_count)),
        }

        if self.cursor_idx >= self.filtered_indices.len() {
            self.cursor_idx = if !self.filtered_indices.is_empty() {
                self.filtered_indices.len() - 1
            } else {
                0
            };
        }

        if let Some(&real_idx) = self.filtered_indices.get(self.cursor_idx) {
            self.storage
                .load_extended_summary(&mut self.conversations[real_idx]);
        }
        self.details_scroll = 0;
    }

    pub fn current_conversation(&self) -> Option<&Conversation> {
        if self.filtered_indices.is_empty() || self.cursor_idx >= self.filtered_indices.len() {
            None
        } else {
            let real_idx = self.filtered_indices[self.cursor_idx];
            self.conversations.get(real_idx)
        }
    }

    pub fn run(&mut self) -> Result<()> {
        enable_raw_mode()?;
        let mut stdout = stdout();
        execute!(stdout, EnterAlternateScreen, Hide)?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;

        self.load_data();
        if self.status_message.is_empty() {
            self.status_message = format!(
                "Ready. {} conversation(s) loaded.",
                self.filtered_indices.len()
            );
        }

        let res = self.run_event_loop(&mut terminal);

        // Restore terminal
        disable_raw_mode()?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen, Show)?;
        terminal.show_cursor()?;

        res
    }

    fn run_event_loop(&mut self, terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> Result<()> {
        let mut dirty = true;
        loop {
            if dirty {
                terminal.draw(|f| self.draw(f))?;
                dirty = false;
            }

            if event::poll(Duration::from_millis(100))? {
                match event::read()? {
                    Event::Resize(_, _) => {
                        dirty = true;
                    }
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        dirty = true;
                        match self.view_mode {
                            ViewMode::Main => match key.code {
                                KeyCode::Char('q') | KeyCode::Esc => break,
                                KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1),
                                KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1),
                                KeyCode::PageUp => self.move_cursor(-10),
                                KeyCode::PageDown => self.move_cursor(10),
                                KeyCode::Home | KeyCode::Char('g') => self.move_cursor(-999999),
                                KeyCode::End | KeyCode::Char('G') => self.move_cursor(999999),
                                KeyCode::Char(' ') => self.toggle_selection(),
                                KeyCode::Char('a') => self.toggle_select_all(),
                                KeyCode::Char('c') => {
                                    self.selected_ids.clear();
                                    self.status_message = "Cleared all selections.".to_string();
                                }
                                KeyCode::Enter | KeyCode::Char('e') => {
                                    if let Some(c) = self.current_conversation() {
                                        if c.is_active {
                                            self.view_mode =
                                                ViewMode::OpenConfirm { from_viewer: false };
                                        } else {
                                            self.execute_active_conversation(terminal)?;
                                        }
                                    }
                                }
                                KeyCode::Char('v') => self.open_transcript_viewer(),
                                KeyCode::Char('u')
                                    if key.modifiers.contains(KeyModifiers::CONTROL) =>
                                {
                                    self.details_scroll = self.details_scroll.saturating_sub(4);
                                }
                                KeyCode::Char('d')
                                    if key.modifiers.contains(KeyModifiers::CONTROL) =>
                                {
                                    self.details_scroll = self.details_scroll.saturating_add(4);
                                }
                                KeyCode::Char('d') | KeyCode::Delete => {
                                    if !self.filtered_indices.is_empty() {
                                        self.view_mode = ViewMode::DeleteConfirm;
                                    }
                                }
                                KeyCode::Char('s') => {
                                    self.show_subagents = !self.show_subagents;
                                    self.apply_filter();
                                    let state = if self.show_subagents {
                                        "visible"
                                    } else {
                                        "hidden"
                                    };
                                    self.status_message = format!(
                                        "Subagent sessions {state} ({} shown).",
                                        self.filtered_indices.len()
                                    );
                                }
                                KeyCode::Char('/') => {
                                    self.search_buffer = self.search_query.clone();
                                    self.view_mode = ViewMode::SearchInput;
                                }
                                KeyCode::Char('o') => {
                                    self.sort_order = self.sort_order.next();
                                    self.cursor_idx = 0;
                                    self.table_scroll = 0;
                                    self.apply_filter();
                                    self.status_message =
                                        format!("Sorted by {}.", self.sort_order.label());
                                }
                                KeyCode::Char('r') => {
                                    self.load_data();
                                    self.status_message = format!(
                                        "Refreshed. {} conversation(s) found.",
                                        self.filtered_indices.len()
                                    );
                                }
                                KeyCode::Char('J') => {
                                    self.details_scroll = self.details_scroll.saturating_add(2);
                                }
                                KeyCode::Char('K') => {
                                    self.details_scroll = self.details_scroll.saturating_sub(2);
                                }
                                _ => {}
                            },
                            ViewMode::Viewer => match key.code {
                                KeyCode::Char('q') | KeyCode::Esc => {
                                    self.view_mode = ViewMode::Main;
                                }
                                KeyCode::Up | KeyCode::Char('k') => {
                                    self.viewer_scroll = self.viewer_scroll.saturating_sub(1);
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    self.viewer_scroll = self
                                        .viewer_scroll
                                        .saturating_add(1)
                                        .min(self.viewer_max_scroll);
                                }
                                KeyCode::PageUp => {
                                    self.viewer_scroll = self.viewer_scroll.saturating_sub(15);
                                }
                                KeyCode::PageDown => {
                                    self.viewer_scroll = self
                                        .viewer_scroll
                                        .saturating_add(15)
                                        .min(self.viewer_max_scroll);
                                }
                                KeyCode::Home | KeyCode::Char('g') => {
                                    self.viewer_scroll = 0;
                                }
                                KeyCode::End | KeyCode::Char('G') => {
                                    self.viewer_scroll = self.viewer_max_scroll;
                                }
                                KeyCode::Enter | KeyCode::Char('e') => {
                                    if let Some(c) = self.current_conversation() {
                                        if c.is_active {
                                            self.view_mode =
                                                ViewMode::OpenConfirm { from_viewer: true };
                                        } else {
                                            self.execute_active_conversation(terminal)?;
                                            if let Some(c) = self.current_conversation() {
                                                self.viewer_turns =
                                                    self.storage.get_transcript_turns(&c.id, 500);
                                                self.build_viewer_lines();
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            },
                            ViewMode::DeleteConfirm => match key.code {
                                KeyCode::Char('y') | KeyCode::Char('Y') => {
                                    self.perform_deletion();
                                    self.view_mode = ViewMode::Main;
                                }
                                KeyCode::Char('n')
                                | KeyCode::Char('N')
                                | KeyCode::Esc
                                | KeyCode::Char('q') => {
                                    self.status_message = "Deletion cancelled.".to_string();
                                    self.view_mode = ViewMode::Main;
                                }
                                _ => {}
                            },
                            ViewMode::OpenConfirm { from_viewer } => match key.code {
                                KeyCode::Char('y') | KeyCode::Char('Y') => {
                                    self.execute_active_conversation(terminal)?;
                                    if from_viewer {
                                        if let Some(c) = self.current_conversation() {
                                            self.viewer_turns =
                                                self.storage.get_transcript_turns(&c.id, 500);
                                            self.build_viewer_lines();
                                        }
                                        self.view_mode = ViewMode::Viewer;
                                    } else {
                                        self.view_mode = ViewMode::Main;
                                    }
                                }
                                KeyCode::Char('n')
                                | KeyCode::Char('N')
                                | KeyCode::Esc
                                | KeyCode::Char('q') => {
                                    self.status_message =
                                        "Resume cancelled (session already open).".to_string();
                                    self.view_mode = if from_viewer {
                                        ViewMode::Viewer
                                    } else {
                                        ViewMode::Main
                                    };
                                }
                                _ => {}
                            },
                            ViewMode::SearchInput => match key.code {
                                KeyCode::Enter => {
                                    self.search_query = self.search_buffer.clone();
                                    self.apply_filter();
                                    self.status_message = if !self.search_query.is_empty() {
                                        format!(
                                            "Filter: '{}' ({} matching)",
                                            self.search_query,
                                            self.filtered_indices.len()
                                        )
                                    } else {
                                        "Filter cleared.".to_string()
                                    };
                                    self.view_mode = ViewMode::Main;
                                }
                                KeyCode::Esc => {
                                    self.search_buffer.clear();
                                    self.search_query.clear();
                                    self.apply_filter();
                                    self.status_message = "Search cleared.".to_string();
                                    self.view_mode = ViewMode::Main;
                                }
                                KeyCode::Backspace => {
                                    self.search_buffer.pop();
                                    self.search_query = self.search_buffer.clone();
                                    self.apply_filter();
                                }
                                KeyCode::Char(c) => {
                                    self.search_buffer.push(c);
                                    self.search_query = self.search_buffer.clone();
                                    self.apply_filter();
                                }
                                _ => {}
                            },
                        }
                    }
                    _ => {}
                }
            }
        }

        Ok(())
    }

    fn move_cursor(&mut self, delta: isize) {
        if self.filtered_indices.is_empty() {
            return;
        }
        let total = self.filtered_indices.len() as isize;
        let new_idx = (self.cursor_idx as isize + delta).clamp(0, total - 1) as usize;
        if new_idx != self.cursor_idx {
            self.cursor_idx = new_idx;
            self.details_scroll = 0;
            let real_idx = self.filtered_indices[self.cursor_idx];
            self.storage
                .load_extended_summary(&mut self.conversations[real_idx]);
        }
    }

    fn toggle_selection(&mut self) {
        if let Some(c) = self.current_conversation() {
            let id = c.id.clone();
            let short = c.short_id().to_string();
            if self.selected_ids.contains(&id) {
                self.selected_ids.remove(&id);
                self.status_message = format!("Deselected {short}");
            } else {
                self.selected_ids.insert(id);
                self.status_message =
                    format!("Selected {short} ({} selected)", self.selected_ids.len());
            }
            if self.cursor_idx + 1 < self.filtered_indices.len() {
                self.cursor_idx += 1;
                let real_idx = self.filtered_indices[self.cursor_idx];
                self.storage
                    .load_extended_summary(&mut self.conversations[real_idx]);
            }
        }
    }

    fn toggle_select_all(&mut self) {
        if self.filtered_indices.is_empty() {
            return;
        }
        let all_current: HashSet<String> = self
            .filtered_indices
            .iter()
            .map(|&i| self.conversations[i].id.clone())
            .collect();

        if self.selected_ids.is_superset(&all_current) {
            for id in all_current {
                self.selected_ids.remove(&id);
            }
            self.status_message = "Deselected all conversations.".to_string();
        } else {
            self.selected_ids.extend(all_current);
            self.status_message =
                format!("Selected all {} conversation(s).", self.selected_ids.len());
        }
    }

    fn open_transcript_viewer(&mut self) {
        if let Some(c) = self.current_conversation() {
            let turns = self.storage.get_transcript_turns(&c.id, 500);
            self.viewer_turns = turns;
            self.build_viewer_lines();
            self.viewer_scroll = u16::MAX; // Clamped to max_scroll during draw
            self.view_mode = ViewMode::Viewer;
        }
    }

    fn build_viewer_lines(&mut self) {
        let mut lines = Vec::new();
        if self.viewer_turns.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "No transcript entries found for this conversation.",
                Style::default().fg(Color::DarkGray),
            )));
        } else {
            for turn in &self.viewer_turns {
                let ts_short = truncate_chars(&turn.timestamp, 19);
                let header = format!(
                    "─── Turn {} • {} • {} ───────────────────────────────",
                    turn.index + 1,
                    turn.role,
                    ts_short
                );
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    header,
                    Style::default().fg(Color::Rgb(70, 70, 100)),
                )));

                match turn.role.as_str() {
                    "USER" => {
                        lines.push(Line::from(Span::styled(
                            "USER:",
                            Style::default()
                                .fg(Color::Cyan)
                                .add_modifier(Modifier::BOLD),
                        )));
                        for l in turn.content.lines() {
                            lines.push(Line::from(Span::styled(
                                format!("  {l}"),
                                Style::default().fg(Color::Cyan),
                            )));
                        }
                    }
                    "ASSISTANT" => {
                        lines.push(Line::from(Span::styled(
                            "ANTIGRAVITY:",
                            Style::default()
                                .fg(Color::Green)
                                .add_modifier(Modifier::BOLD),
                        )));
                        for l in turn.content.lines() {
                            lines.push(Line::from(Span::styled(
                                format!("  {l}"),
                                Style::default().fg(Color::White),
                            )));
                        }
                    }
                    "TOOL" => {
                        lines.push(Line::from(Span::styled(
                            format!("TOOL ({}):", turn.raw_type),
                            Style::default()
                                .fg(Color::Yellow)
                                .add_modifier(Modifier::BOLD),
                        )));
                        let tool_lines: Vec<&str> = turn.content.lines().collect();
                        for l in tool_lines.iter().take(15) {
                            lines.push(Line::from(Span::styled(
                                format!("  {l}"),
                                Style::default().fg(Color::DarkGray),
                            )));
                        }
                        if tool_lines.len() > 15 {
                            lines.push(Line::from(Span::styled(
                                format!("  [... {} more lines omitted ...]", tool_lines.len() - 15),
                                Style::default().fg(Color::DarkGray),
                            )));
                        }
                    }
                    _ => {
                        lines.push(Line::from(Span::styled(
                            format!("{}:", turn.role),
                            Style::default().fg(Color::Magenta),
                        )));
                        for l in turn.content.lines() {
                            lines.push(Line::from(Span::styled(
                                format!("  {l}"),
                                Style::default().fg(Color::DarkGray),
                            )));
                        }
                    }
                }
            }
        }
        self.viewer_lines = lines;
    }

    fn perform_deletion(&mut self) {
        let targets: Vec<String> = if !self.selected_ids.is_empty() {
            self.selected_ids.iter().cloned().collect()
        } else if let Some(c) = self.current_conversation() {
            vec![c.id.clone()]
        } else {
            return;
        };

        match self.storage.delete_conversations(&targets) {
            Ok((count, errors)) => {
                for id in &targets {
                    self.selected_ids.remove(id);
                }
                self.load_data();
                if errors.is_empty() {
                    self.status_message = format!("Successfully deleted {count} conversation(s).");
                } else {
                    self.status_message =
                        format!("Deleted {count} with warnings: {}", errors.join("; "));
                }
            }
            Err(e) => {
                self.status_message = format!("Delete failed: {e}");
            }
        }
    }

    fn execute_active_conversation(
        &mut self,
        terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    ) -> Result<()> {
        let (cid, summary) = match self.current_conversation() {
            Some(c) => (c.id.clone(), c.one_line_summary()),
            None => return Ok(()),
        };

        let exe = find_antigravity_executable();

        // Suspend terminal
        disable_raw_mode()?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen, Show)?;

        println!("\n=======================================================");
        println!(" Resuming Antigravity Conversation: {cid}");
        println!(" Summary: {summary}");
        println!(" Executable: {}", exe.display());
        println!("=======================================================\n");

        let status = Command::new(&exe).arg("--conversation").arg(&cid).status();

        if let Err(e) = status {
            eprintln!("\nError running antigravity: {e}");
            eprintln!("\nPress Enter to return to agc...");
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
        }

        // Resume terminal
        enable_raw_mode()?;
        execute!(terminal.backend_mut(), EnterAlternateScreen, Hide)?;
        terminal.clear()?;

        self.load_data();
        let short = truncate_chars(&cid, 8);
        self.status_message = format!("Returned from conversation {short}.");

        Ok(())
    }

    fn draw(&mut self, f: &mut Frame) {
        let size = f.area();
        if size.height < 10 || size.width < 40 {
            let msg = Paragraph::new("Terminal window too small (min 40x10).")
                .style(Style::default().fg(Color::Red));
            f.render_widget(msg, size);
            return;
        }

        match self.view_mode {
            ViewMode::Viewer => self.draw_viewer(f, size),
            ViewMode::OpenConfirm { from_viewer: true } => {
                self.draw_viewer(f, size);
                self.draw_open_modal(f, size);
            }
            _ => {
                self.draw_main(f, size);
                if self.view_mode == ViewMode::DeleteConfirm {
                    self.draw_delete_modal(f, size);
                } else if matches!(self.view_mode, ViewMode::OpenConfirm { from_viewer: false }) {
                    self.draw_open_modal(f, size);
                }
            }
        }
    }

    fn draw_main(&mut self, f: &mut Frame, area: Rect) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),      // Header
                Constraint::Percentage(50), // Main table
                Constraint::Length(1),      // Divider
                Constraint::Min(4),         // Extended summary
                Constraint::Length(1),      // Status line
                Constraint::Length(1),      // Footer shortcuts
            ])
            .split(area);

        // 1. Header Bar
        let sel_info = if !self.selected_ids.is_empty() {
            format!("[{} sel] ", self.selected_ids.len())
        } else {
            String::new()
        };
        let total_active = if self.show_subagents {
            self.conversations.len()
        } else {
            self.conversations
                .iter()
                .filter(|c| !c.is_subagent())
                .count()
        };
        let filter_info = if !self.search_query.is_empty() {
            format!(
                "Filter: '{}' ({}/{})",
                self.search_query,
                self.filtered_indices.len(),
                total_active
            )
        } else if self.show_subagents {
            format!(
                "{}/{} [incl. subagents]",
                self.filtered_indices.len(),
                self.conversations.len()
            )
        } else {
            format!("{}", self.filtered_indices.len())
        };

        let total_bytes: u64 = self
            .filtered_indices
            .iter()
            .map(|&i| self.conversations[i].disk_bytes)
            .sum();
        let size_summary = format_bytes(total_bytes);
        let sort_info = format!("Sort: {}", self.sort_order.label());

        let header_line = Line::from(vec![
            Span::styled(
                " AGC ",
                Style::default()
                    .bg(Color::Blue)
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " Antigravity Conversations Manager ",
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
            Span::styled(
                format!(" {sel_info}{filter_info} • {size_summary} • {sort_info} "),
                Style::default()
                    .bg(Color::Blue)
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
        let header = Paragraph::new(header_line).style(Style::default().bg(Color::Blue));
        f.render_widget(header, chunks[0]);

        // 2. Main List Table
        let table_area = chunks[1];
        let visible_rows = table_area.height.saturating_sub(2) as usize; // Sub header & borders if any

        // Scroll adjustment
        if self.cursor_idx < self.table_scroll {
            self.table_scroll = self.cursor_idx;
        } else if self.cursor_idx >= self.table_scroll + visible_rows {
            self.table_scroll = self
                .cursor_idx
                .saturating_sub(visible_rows)
                .saturating_add(1);
        }

        let header_row = Row::new(vec![
            "SEL",
            "ST",
            "ID",
            "LAST UPDATED",
            "STEPS",
            "SIZE",
            "SUMMARY",
        ])
        .style(
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )
        .bottom_margin(0);

        let mut rows = Vec::new();
        for i in 0..visible_rows {
            let item_idx = self.table_scroll + i;
            if item_idx >= self.filtered_indices.len() {
                break;
            }
            let real_idx = self.filtered_indices[item_idx];
            let conv = &self.conversations[real_idx];
            let is_cursor = item_idx == self.cursor_idx;
            let is_sel = self.selected_ids.contains(&conv.id);

            let sel_mark = if is_sel { "[✓]" } else { "[ ]" };
            let state_mark = if conv.is_active { "OPEN" } else { "" };
            let steps_str = if conv.step_count > 0 {
                format!("{}", conv.step_count)
            } else {
                "-".to_string()
            };
            let size_str = format_bytes(conv.disk_bytes);

            let row_style = if is_cursor {
                Style::default()
                    .bg(Color::Rgb(30, 60, 100))
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
            } else if is_sel {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default().fg(Color::Gray)
            };

            let sel_style = if is_sel {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                row_style
            };

            let state_style = if conv.is_active {
                if is_cursor {
                    Style::default()
                        .bg(Color::Rgb(30, 60, 100))
                        .fg(Color::LightGreen)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD)
                }
            } else {
                row_style
            };

            let id_style = if is_cursor {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                row_style
            };

            rows.push(Row::new(vec![
                Span::styled(sel_mark, sel_style),
                Span::styled(state_mark, state_style),
                Span::styled(conv.short_id().to_string(), id_style),
                Span::styled(conv.formatted_date(), row_style),
                Span::styled(steps_str, row_style),
                Span::styled(size_str, row_style),
                Span::styled(conv.one_line_summary(), row_style),
            ]));
        }

        let widths = [
            Constraint::Length(5),
            Constraint::Length(5),
            Constraint::Length(10),
            Constraint::Length(18),
            Constraint::Length(7),
            Constraint::Length(9),
            Constraint::Min(20),
        ];

        let table = Table::new(rows, widths)
            .header(header_row)
            .column_spacing(1);

        f.render_widget(table, table_area);

        // 3. Section Divider
        let div_title = if let Some(c) = self.current_conversation() {
            let steps = if c.step_count > 0 {
                format!(" ({} steps)", c.step_count)
            } else {
                String::new()
            };
            format!("── Details: {}{} ──", c.short_id(), steps)
        } else {
            "── Details ──".to_string()
        };
        let divider = Paragraph::new(div_title).style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
        f.render_widget(divider, chunks[2]);

        // 4. Extended Summary Details Pane
        let details_area = chunks[3];
        self.draw_details(f, details_area);

        // 5. Status Line
        let status_text = if self.view_mode == ViewMode::SearchInput {
            format!(" Search: {}█", self.search_buffer)
        } else {
            format!(" {}", self.status_message)
        };
        let status_style = if self.view_mode == ViewMode::SearchInput {
            Style::default()
                .bg(Color::Rgb(60, 30, 80))
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        } else if self.status_message.contains("Success") || self.status_message.contains("Deleted")
        {
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        let status = Paragraph::new(status_text).style(status_style);
        f.render_widget(status, chunks[4]);

        // 6. Shortcuts Footer (fits within 80 columns)
        let sub_text = if self.show_subagents {
            "s:Hide"
        } else {
            "s:Sub"
        };
        let footer_line = Line::from(vec![
            Span::styled(
                " [↵] Run",
                Style::default()
                    .bg(Color::Blue)
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " [v] View",
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
            Span::styled(
                " [␣] Sel",
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
            Span::styled(
                " [a] All",
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
            Span::styled(
                " [d] Del",
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
            Span::styled(
                format!(" [{sub_text}]"),
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
            Span::styled(
                " [o] Sort",
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
            Span::styled(
                " [/] Find",
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
            Span::styled(
                " [q] Quit ",
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
        ]);
        let footer = Paragraph::new(footer_line).style(Style::default().bg(Color::Blue));
        f.render_widget(footer, chunks[5]);
    }

    fn draw_details(&mut self, f: &mut Frame, area: Rect) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Thick)
            .border_style(Style::default().fg(Color::Cyan));

        let inner_area = block.inner(area);
        f.render_widget(block, area);

        let conv = match self.current_conversation() {
            Some(c) => c,
            None => {
                let empty = Paragraph::new("No conversation selected.")
                    .style(Style::default().fg(Color::DarkGray));
                f.render_widget(empty, inner_area);
                return;
            }
        };

        let mut lines = Vec::new();

        // Line 1: UUID, Steps, Size & Status
        lines.push(Line::from(vec![
            Span::styled("UUID:      ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                conv.id.clone(),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "    Steps: {}    Size: {}    Status: {}",
                    conv.step_count,
                    format_bytes(conv.disk_bytes),
                    if conv.status.is_empty() {
                        "IDLE"
                    } else {
                        &conv.status
                    }
                ),
                Style::default().fg(Color::Gray),
            ),
        ]));

        // Line 2: Timestamps & active session indicator
        let mut updated_spans = vec![
            Span::styled("Updated:   ", Style::default().fg(Color::DarkGray)),
            Span::styled(conv.formatted_date(), Style::default().fg(Color::White)),
        ];
        if conv.is_active {
            updated_spans.push(Span::styled(
                "    Session: ● Active in another shell",
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        lines.push(Line::from(updated_spans));

        // Workspace
        let ws = conv.clean_workspace();
        if !ws.is_empty() {
            lines.push(Line::from(vec![
                Span::styled("Workspace: ", Style::default().fg(Color::DarkGray)),
                Span::styled(ws, Style::default().fg(Color::Rgb(150, 200, 255))),
            ]));
        }

        // Subagent info
        if !conv.parent_id.is_empty() {
            lines.push(Line::from(vec![
                Span::styled("Parent ID: ", Style::default().fg(Color::Yellow)),
                Span::styled(conv.parent_id.clone(), Style::default().fg(Color::Yellow)),
                Span::styled(
                    format!("  (Nesting depth: {})", conv.nesting_depth),
                    Style::default().fg(Color::DarkGray),
                ),
            ]));
        }

        // Artifacts
        if !conv.artifacts.is_empty() {
            lines.push(Line::from(vec![
                Span::styled("Artifacts: ", Style::default().fg(Color::Cyan)),
                Span::styled(conv.artifacts.join(", "), Style::default().fg(Color::Cyan)),
            ]));
        }

        // Title
        if !conv.title.is_empty() {
            lines.push(Line::from(vec![
                Span::styled("Title:     ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    conv.title.clone(),
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        }

        // First prompt
        let prompt = conv
            .first_prompt
            .as_deref()
            .unwrap_or(if !conv.preview.is_empty() {
                &conv.preview
            } else {
                ""
            });
        if !prompt.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Initial Request / Task:",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )));
            for l in prompt.lines().take(8) {
                lines.push(Line::from(Span::styled(
                    format!("  {l}"),
                    Style::default().fg(Color::White),
                )));
            }
        }

        // Latest activity snippet
        if let Some(ref resp) = conv.last_response {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Latest Response Activity:",
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            )));
            for l in resp.lines().take(6) {
                let trim = l.trim();
                if !trim.is_empty() {
                    lines.push(Line::from(Span::styled(
                        format!("  {trim}"),
                        Style::default().fg(Color::Gray),
                    )));
                }
            }
        }

        let p = Paragraph::new(lines).wrap(Wrap { trim: false });
        let total_lines = p.line_count(inner_area.width).min(u16::MAX as usize) as u16;
        let max_scroll = total_lines.saturating_sub(inner_area.height);
        self.details_scroll = self.details_scroll.min(max_scroll);

        f.render_widget(p.scroll((self.details_scroll, 0)), inner_area);
    }

    fn draw_viewer(&mut self, f: &mut Frame, area: Rect) {
        let (short_id, summary) = if let Some(c) = self.current_conversation() {
            (c.short_id().to_string(), c.one_line_summary())
        } else {
            ("Unknown".to_string(), String::new())
        };

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // Title
                Constraint::Min(4),    // Content
                Constraint::Length(1), // Footer
            ])
            .split(area);

        let content = Paragraph::new(self.viewer_lines.clone()).wrap(Wrap { trim: false });
        let total_lines = content.line_count(chunks[1].width).min(u16::MAX as usize) as u16;
        let content_height = chunks[1].height;
        self.viewer_max_scroll = total_lines.saturating_sub(content_height);
        self.viewer_scroll = self.viewer_scroll.min(self.viewer_max_scroll);

        // Header
        let header_str = format!(
            " Transcript: {short_id} — {summary} | Line {}/{} ",
            self.viewer_scroll + 1,
            total_lines
        );
        let header = Paragraph::new(header_str).style(
            Style::default()
                .bg(Color::Blue)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        );
        f.render_widget(header, chunks[0]);

        // Content
        f.render_widget(content.scroll((self.viewer_scroll, 0)), chunks[1]);

        // Footer
        let footer_str =
            " [↑/↓/j/k] Scroll | [PgUp/PgDn] Page | [g/G] Top/Bottom | [e] Resume | [q/Esc] Back ";
        let footer =
            Paragraph::new(footer_str).style(Style::default().bg(Color::Blue).fg(Color::White));
        f.render_widget(footer, chunks[2]);
    }

    fn draw_delete_modal(&self, f: &mut Frame, area: Rect) {
        let targets: Vec<&Conversation> = if !self.selected_ids.is_empty() {
            self.conversations
                .iter()
                .filter(|c| self.selected_ids.contains(&c.id))
                .collect()
        } else if let Some(c) = self.current_conversation() {
            vec![c]
        } else {
            return;
        };

        let count = targets.len();
        let active_count = targets.iter().filter(|c| c.is_active).count();
        let box_w = 68.min(area.width.saturating_sub(4));
        let extra_warn = if active_count > 0 { 2 } else { 0 };
        let box_h = (10 + extra_warn + count.min(5) as u16).min(area.height.saturating_sub(4));

        let box_x = (area.width.saturating_sub(box_w)) / 2;
        let box_y = (area.height.saturating_sub(box_h)) / 2;
        let popup_area = Rect::new(box_x, box_y, box_w, box_h);

        f.render_widget(Clear, popup_area);

        let block = Block::default()
            .title(" ⚠️  PERMANENT DELETION ")
            .title_alignment(Alignment::Center)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Red).add_modifier(Modifier::BOLD))
            .style(Style::default().bg(Color::Rgb(25, 20, 25)));

        let inner = block.inner(popup_area);
        f.render_widget(block, popup_area);

        let mut lines = Vec::new();
        lines.push(Line::from(Span::styled(
            format!(
                "Delete {count} conversation{}?",
                if count > 1 { "s" } else { "" }
            ),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )));
        if active_count > 0 {
            lines.push(Line::from(Span::styled(
                format!("⚠️  {active_count} currently open in another shell!"),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )));
        }
        lines.push(Line::from(""));

        for t in targets.iter().take(4) {
            let snip = t.one_line_summary();
            let snip_trunc = truncate_chars(&snip, 34);
            let mut row_spans = vec![Span::styled(
                format!(" • {}: ", t.short_id()),
                Style::default().fg(Color::Cyan),
            )];
            if t.is_active {
                row_spans.push(Span::styled(
                    "[OPEN] ",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            row_spans.push(Span::styled(snip_trunc, Style::default().fg(Color::Gray)));
            lines.push(Line::from(row_spans));
        }
        if count > 4 {
            lines.push(Line::from(Span::styled(
                format!("   ... and {} more", count - 4),
                Style::default().fg(Color::DarkGray),
            )));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Are you sure? This cannot be undone! [y/N]: ",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));

        let p = Paragraph::new(lines);
        f.render_widget(p, inner);
    }

    fn draw_open_modal(&self, f: &mut Frame, area: Rect) {
        let conv = match self.current_conversation() {
            Some(c) => c,
            None => return,
        };

        let box_w = 64.min(area.width.saturating_sub(4));
        let box_h = 9.min(area.height.saturating_sub(4));
        let box_x = (area.width.saturating_sub(box_w)) / 2;
        let box_y = (area.height.saturating_sub(box_h)) / 2;
        let popup_area = Rect::new(box_x, box_y, box_w, box_h);

        f.render_widget(Clear, popup_area);

        let block = Block::default()
            .title(" ⚠️  SESSION ALREADY OPEN ")
            .title_alignment(Alignment::Center)
            .borders(Borders::ALL)
            .border_style(
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )
            .style(Style::default().bg(Color::Rgb(25, 25, 20)));

        let inner = block.inner(popup_area);
        f.render_widget(block, popup_area);

        let snip = truncate_chars(&conv.one_line_summary(), 46);
        let lines = vec![
            Line::from(Span::styled(
                format!(
                    "Conversation {} is active in another shell.",
                    conv.short_id()
                ),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(snip, Style::default().fg(Color::Gray))),
            Line::from(""),
            Line::from(Span::styled(
                "Resuming it here may cause conflicts. Continue? [y/N]: ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )),
        ];

        f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    }
}
