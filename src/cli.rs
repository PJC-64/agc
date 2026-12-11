use anyhow::Result;
use clap::Parser;
use std::cmp::Reverse;
use std::path::PathBuf;
use std::process::Command;

use crate::model::{format_bytes, truncate_chars, SortOrder};
use crate::storage::{find_antigravity_executable, AntigravityStorage};
use crate::ui::AGCApp;

#[derive(Parser, Debug)]
#[command(
    name = "agc",
    author = "Antigravity Developer",
    version = env!("CARGO_PKG_VERSION"),
    about = "Antigravity Conversations (AGC) - High performance TUI and CLI manager for Antigravity conversations",
    after_help = "Interactive TUI Keybindings:
  ↑ / k, ↓ / j      Navigate conversations
  PgUp, PgDn        Page up / down
  g, G / Home, End  Jump to top / bottom
  Space             Toggle selection on highlighted conversation
  a                 Select all / Deselect all
  c                 Clear all selections
  Enter, e          Execute / resume Antigravity with highlighted conversation
  v                 Open scrollable conversation transcript viewer
  d, Delete         Delete conversation(s) (supports multi-selection deletion)
  s                 Toggle subagent sessions visibility (show/hide)
  /                 Interactive search / filter
  o                 Cycle sort order (Recent / Size / Steps)
  r                 Refresh conversation list
  J, K              Scroll details pane (or Ctrl-D / Ctrl-U)
  q, Esc            Quit"
)]
pub struct CliArgs {
    /// List all conversations in table format and exit
    #[arg(short = 'l', long = "list")]
    pub list: bool,

    /// Include sub-agent conversations (hidden by default)
    #[arg(long = "include-subagents")]
    pub include_subagents: bool,

    /// View extended summary and transcript snippet for conversation ID
    #[arg(short = 'v', long = "view", value_name = "ID")]
    pub view: Option<String>,

    /// Execute antigravity with the specified conversation ID
    #[arg(short = 'e', long = "exec", value_name = "ID")]
    pub exec: Option<String>,

    /// Delete one or more conversations by ID
    #[arg(short = 'd', long = "delete", num_args = 1.., value_name = "ID")]
    pub delete: Option<Vec<String>>,

    /// Confirm deletion without prompting
    #[arg(short = 'y', long = "yes")]
    pub yes: bool,

    /// Override Antigravity data directory (defaults to ~/.gemini/antigravity-cli)
    #[arg(long = "data-dir", value_name = "DIR")]
    pub data_dir: Option<PathBuf>,

    /// Sort order for conversations (recent, size, steps)
    #[arg(long = "sort", value_enum, default_value_t = SortOrder::Recent)]
    pub sort: SortOrder,
}

pub fn run_cli() -> Result<()> {
    let args = CliArgs::parse();
    let storage = AntigravityStorage::new(args.data_dir);

    // 1. Non-interactive List
    if args.list {
        let mut convs = storage.list_conversations()?;
        if !args.include_subagents {
            convs.retain(|c| !c.is_subagent());
        }
        match args.sort {
            SortOrder::Recent => convs.sort_by_key(|c| Reverse(c.last_modified)),
            SortOrder::Size => convs.sort_by_key(|c| Reverse(c.disk_bytes)),
            SortOrder::Steps => convs.sort_by_key(|c| Reverse(c.step_count)),
        }
        if convs.is_empty() {
            println!("No conversations found.");
            return Ok(());
        }
        println!("Total: {} conversation(s)\n", convs.len());
        println!(
            "{:<10} {:<6} {:<17} {:<8} {:<9} SUMMARY",
            "ID", "STATE", "LAST UPDATED", "STEPS", "SIZE"
        );
        println!("{}", "-".repeat(95));
        for c in convs {
            let steps = if c.step_count > 0 {
                format!("{}", c.step_count)
            } else {
                "-".to_string()
            };
            let state = if c.is_active { "OPEN" } else { "-" };
            let size_str = format_bytes(c.disk_bytes);
            let snip = c.one_line_summary();
            let snip_trunc = truncate_chars(&snip, 45);
            println!(
                "{:<10} {:<6} {:<17} {:<8} {:<9} {}",
                c.short_id(),
                state,
                c.formatted_date(),
                steps,
                size_str,
                snip_trunc
            );
        }
        return Ok(());
    }

    // 2. View specific conversation
    if let Some(ref cid) = args.view {
        let mut convs = storage.list_conversations()?;
        let target = convs
            .iter_mut()
            .find(|c| c.id == *cid || c.short_id() == cid);

        match target {
            Some(c) => {
                storage.load_extended_summary(c);
                println!("{}", "=".repeat(70));
                println!("Conversation ID: {}", c.id);
                println!("Last Updated:    {}", c.formatted_date());
                println!("Step Count:      {}", c.step_count);
                println!("Disk Size:       {}", format_bytes(c.disk_bytes));
                println!(
                    "Status:          {}",
                    if c.status.is_empty() {
                        "IDLE"
                    } else {
                        &c.status
                    }
                );
                if c.is_active {
                    println!("Session:         ACTIVE IN ANOTHER SHELL");
                }
                if !c.clean_workspace().is_empty() {
                    println!("Workspace:       {}", c.clean_workspace());
                }
                if !c.artifacts.is_empty() {
                    println!("Artifacts:       {}", c.artifacts.join(", "));
                }
                println!("Summary:         {}", c.one_line_summary());
                if let Some(ref prompt) = c.first_prompt {
                    println!("\nInitial Request:\n  {prompt}");
                }
                println!("{}", "=".repeat(70));

                let turns = storage.get_transcript_turns(&c.id, 500);
                if !turns.is_empty() {
                    println!("\nRecent Transcript ({} turns):", turns.len());
                    let start = turns.len().saturating_sub(10);
                    for t in &turns[start..] {
                        let ts_short = truncate_chars(&t.timestamp, 19);
                        println!("\n[{} - {}]", t.role, ts_short);
                        for l in t.content.lines().take(6) {
                            println!("  {l}");
                        }
                    }
                }
            }
            None => {
                eprintln!("Conversation '{cid}' not found.");
                std::process::exit(1);
            }
        }
        return Ok(());
    }

    // 3. Direct execution
    if let Some(ref cid) = args.exec {
        let convs = storage.list_conversations()?;
        let full_id = convs
            .iter()
            .find(|c| c.id == *cid || c.short_id() == cid)
            .map(|c| c.id.clone())
            .unwrap_or_else(|| cid.clone());

        if !args.yes && storage.is_conversation_active(&full_id) {
            println!("Warning: Conversation {full_id} is currently open in another shell.");
            print!("Resume anyway? [y/N]: ");
            std::io::Write::flush(&mut std::io::stdout())?;
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            let ans = line.trim().to_lowercase();
            if ans != "y" && ans != "yes" {
                println!("Aborted.");
                return Ok(());
            }
        }

        let exe = find_antigravity_executable();
        println!("Running: {} --conversation {}", exe.display(), full_id);
        let status = Command::new(exe)
            .arg("--conversation")
            .arg(&full_id)
            .status()?;
        std::process::exit(status.code().unwrap_or(0));
    }

    // 4. Deletion
    if let Some(ref targets) = args.delete {
        let convs = storage.list_conversations()?;
        let mut matched_ids = Vec::new();
        for t in targets {
            if let Some(c) = convs.iter().find(|c| c.id == *t || c.short_id() == t) {
                matched_ids.push(c.id.clone());
            } else {
                matched_ids.push(t.clone());
            }
        }

        if !args.yes {
            println!(
                "Are you sure you want to delete {} conversation(s)?",
                matched_ids.len()
            );
            for m in &matched_ids {
                let active_note = if storage.is_conversation_active(m) {
                    " [OPEN IN ANOTHER SHELL]"
                } else {
                    ""
                };
                println!("  - {m}{active_note}");
            }
            print!("Type 'yes' to confirm: ");
            std::io::Write::flush(&mut std::io::stdout())?;
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            if line.trim().to_lowercase() != "yes" {
                println!("Aborted.");
                return Ok(());
            }
        }

        let (count, errors) = storage.delete_conversations(&matched_ids)?;
        println!("Successfully deleted {count} conversation(s).");
        for e in errors {
            eprintln!("Warning: {e}");
        }
        return Ok(());
    }

    // 5. Interactive TUI
    let mut app = AGCApp::new(storage);
    app.show_subagents = args.include_subagents;
    app.sort_order = args.sort;
    app.run()?;

    Ok(())
}
