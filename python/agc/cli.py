"""Command-line interface argument parser and entry points."""

import argparse
import sys
from typing import List

from agc.model import Conversation
from agc.storage import AntigravityStorage, find_antigravity_executable
from agc.ui import AGCApp


def format_table(convs: List[Conversation]) -> str:
    """Format conversations into a clean text table for stdout."""
    lines = []
    lines.append(f"{'ID':10} {'LAST UPDATED':17} {'STEPS':8} {'SUMMARY'}")
    lines.append("-" * 78)
    for c in convs:
        short_id = c.short_id
        date_str = c.formatted_date
        steps = f"{c.step_count:,}" if c.step_count else "-"
        summary = c.one_line_summary[:45]
        lines.append(f"{short_id:10} {date_str:17} {steps:8} {summary}")
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(
        prog="agc",
        description="Antigravity Conversations (AGC) - TUI and CLI manager for Antigravity conversations",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="""
Interactive TUI Keybindings:
  ↑ / k, ↓ / j      Navigate conversations
  PgUp, PgDn        Page up / down
  g, G / Home, End  Jump to top / bottom
  Space             Toggle selection on highlighted conversation
  a                 Select all / Deselect all
  c                 Clear all selections
  Enter, e          Execute / resume Antigravity with highlighted conversation
  v                 Open scrollable conversation transcript viewer
  d, Delete         Delete conversation(s) (supports multi-selection deletion)
  /                 Interactive search / filter
  r                 Refresh conversation list
  q, Esc            Quit

Examples:
  agc                    # Launch interactive TUI
  agc --list             # List all conversations
  agc --view <id>        # View summary and recent transcript for conversation
  agc --delete <id>...   # Delete one or more conversations
  agc --exec <id>        # Resume antigravity session directly
""",
    )
    parser.add_argument(
        "-l", "--list",
        action="store_true",
        help="List all conversations in table format and exit",
    )
    parser.add_argument(
        "--include-subagents",
        action="store_true",
        help="Include subagent conversations in listing",
    )
    parser.add_argument(
        "-v", "--view",
        metavar="ID",
        help="View extended summary and transcript snippet for conversation ID",
    )
    parser.add_argument(
        "-e", "--exec",
        metavar="ID",
        help="Execute antigravity with the specified conversation ID",
    )
    parser.add_argument(
        "-d", "--delete",
        nargs="+",
        metavar="ID",
        help="Delete one or more conversations by ID",
    )
    parser.add_argument(
        "-y", "--yes",
        action="store_true",
        help="Confirm deletion without prompting",
    )
    parser.add_argument(
        "--data-dir",
        metavar="DIR",
        help="Override Antigravity data directory (defaults to ~/.gemini/antigravity-cli)",
    )

    args = parser.parse_args()
    storage = AntigravityStorage(data_dir=args.data_dir)

    # 1. Non-interactive List
    if args.list:
        convs = storage.list_conversations()
        if not args.include_subagents:
            convs = [c for c in convs if not c.is_subagent]
        if not convs:
            print("No conversations found.")
            return
        print(f"Total: {len(convs)} conversation(s)\n")
        print(format_table(convs))
        return

    # 2. View specific conversation
    if args.view:
        cid = args.view.strip()
        convs = storage.list_conversations()
        target = None
        for c in convs:
            if c.id == cid or c.short_id == cid:
                target = c
                break
        if not target:
            print(f"Conversation '{cid}' not found.", file=sys.stderr)
            sys.exit(1)

        storage.load_extended_summary(target)
        print("=" * 70)
        print(f"Conversation ID: {target.id}")
        print(f"Last Updated:    {target.formatted_date}")
        print(f"Step Count:      {target.step_count:,}")
        print(f"Status:          {target.status or 'IDLE'}")
        if target.workspace_uris:
            print(f"Workspace:       {target.clean_workspace}")
        if target.artifacts:
            print(f"Artifacts:       {', '.join(target.artifacts)}")
        print(f"Summary:         {target.one_line_summary}")
        if target.first_prompt:
            print("\nInitial Request:")
            print(f"  {target.first_prompt[:500]}")
        print("=" * 70)

        turns = storage.get_transcript_turns(target.id)
        if turns:
            print(f"\nRecent Transcript ({len(turns)} turns):")
            for t in turns[-10:]:
                print(f"\n[{t.role} - {t.timestamp[:19]}]")
                lines = t.content.splitlines()[:6]
                for l in lines:
                    print(f"  {l}")
                if len(t.content.splitlines()) > 6:
                    print(f"  [... {len(t.content.splitlines()) - 6} more lines]")
        return

    # 3. Direct Execution
    if args.exec:
        cid = args.exec.strip()
        convs = storage.list_conversations()
        full_id = None
        for c in convs:
            if c.id == cid or c.short_id == cid:
                full_id = c.id
                break
        if not full_id:
            full_id = cid

        exe = find_antigravity_executable()
        if not exe:
            print("Error: Could not locate 'agy' or 'antigravity' binary.", file=sys.stderr)
            sys.exit(1)

        import subprocess
        cmd = [exe, "--conversation", full_id]
        print(f"Running: {' '.join(cmd)}")
        sys.exit(subprocess.call(cmd))

    # 4. Deletion
    if args.delete:
        convs = storage.list_conversations()
        matched_ids = []
        for target in args.delete:
            tid = target.strip()
            found = False
            for c in convs:
                if c.id == tid or c.short_id == tid:
                    matched_ids.append(c.id)
                    found = True
                    break
            if not found:
                matched_ids.append(tid)

        if not args.yes:
            print(f"Are you sure you want to delete {len(matched_ids)} conversation(s)?")
            for mid in matched_ids:
                print(f"  - {mid}")
            resp = input("Type 'yes' to confirm: ")
            if resp.lower() != "yes":
                print("Aborted.")
                sys.exit(0)

        count, errors = storage.delete_conversations(matched_ids)
        print(f"Successfully deleted {count} conversation(s).")
        if errors:
            for e in errors:
                print(f"Warning: {e}", file=sys.stderr)
        return

    # 5. Interactive TUI (default)
    app = AGCApp(storage)
    app.show_subagents = args.include_subagents
    app.run()


if __name__ == "__main__":
    main()
