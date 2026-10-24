"""Storage and Antigravity data management."""

from datetime import datetime, timezone
import glob
import json
import os
import re
import shutil
import sqlite3
import subprocess
from typing import Dict, List, Optional, Tuple

from agc.model import Conversation, TranscriptTurn


def get_default_data_dir() -> str:
    """Return default antigravity-cli directory."""
    env_dir = os.environ.get("ANTIGRAVITY_DATA_DIR")
    if env_dir and os.path.isdir(env_dir):
        return env_dir
    home = os.path.expanduser("~")
    return os.path.join(home, ".gemini", "antigravity-cli")


def find_antigravity_executable() -> Optional[str]:
    """Find agy or antigravity binary in PATH or known locations."""
    # Check PATH first
    for name in ("agy", "antigravity"):
        path = shutil.which(name)
        if path:
            return path

    # Check common user bin paths
    home = os.path.expanduser("~")
    candidates = [
        os.path.join(home, "bin", "agy"),
        os.path.join(home, ".local", "bin", "agy"),
        os.path.join(home, ".gemini", "antigravity-cli", "bin", "agy"),
        "/usr/local/bin/agy",
        "/opt/homebrew/bin/agy",
    ]
    for c in candidates:
        if os.path.isfile(c) and os.access(c, os.X_OK):
            return c
    return "agy"


def clean_xml_tags(text: str) -> str:
    """Strip XML wrappers like <USER_REQUEST> and <ADDITIONAL_METADATA>."""
    if not text:
        return ""
    s = re.sub(r"<USER_REQUEST>\s*", "", text)
    s = re.sub(r"</USER_REQUEST>", "", s)
    s = re.sub(r"<SYSTEM_MESSAGE>\s*", "", s)
    s = re.sub(r"</SYSTEM_MESSAGE>", "", s)
    s = re.sub(r"<ADDITIONAL_METADATA>.*?</ADDITIONAL_METADATA>", "", s, flags=re.DOTALL)
    s = re.sub(r"<RULE\[.*?\]>.*?</RULE\[.*?\]>", "", s, flags=re.DOTALL)
    return s.strip()


class AntigravityStorage:
    def __init__(self, data_dir: Optional[str] = None):
        self.data_dir = os.path.abspath(data_dir or get_default_data_dir())
        self.db_path = os.path.join(self.data_dir, "conversation_summaries.db")
        self.brain_dir = os.path.join(self.data_dir, "brain")
        self.conversations_dir = os.path.join(self.data_dir, "conversations")
        self.history_path = os.path.join(self.data_dir, "history.jsonl")
        self.presence_dir = os.path.join(self.data_dir, "presence")

    def list_conversations(self) -> List[Conversation]:
        """Fetch all conversations, ordered by last modified timestamp descending."""
        conv_map: Dict[str, Conversation] = {}

        # 1. Read from SQLite summaries database if present
        if os.path.isfile(self.db_path):
            try:
                # Open with URI mode & read-only flag to prevent WAL locking conflicts
                uri = f"file:{self.db_path}?mode=ro"
                conn = sqlite3.connect(uri, uri=True, timeout=5.0)
                cursor = conn.cursor()
                query = """
                    SELECT 
                        conversation_id, title, preview, step_count, last_modified_time,
                        workspace_uris, status, source, project_id, agent_name,
                        parent_conversation_id, nesting_depth
                    FROM conversation_summaries
                    ORDER BY last_modified_time DESC;
                """
                for row in cursor.execute(query).fetchall():
                    cid, title, prev, steps, last_mod_str, ws_json, status, src, proj, agent, parent, depth = row
                    
                    last_mod = None
                    if last_mod_str:
                        try:
                            last_mod = datetime.fromisoformat(last_mod_str)
                        except Exception:
                            pass

                    ws_list = []
                    if ws_json:
                        try:
                            ws_list = json.loads(ws_json)
                        except Exception:
                            ws_list = [ws_json]

                    conv = Conversation(
                        id=cid,
                        title=title or "",
                        preview=prev or "",
                        step_count=steps or 0,
                        last_modified=last_mod,
                        workspace_uris=ws_list,
                        status=status or "",
                        source=src or "",
                        project_id=proj or "",
                        agent_name=agent or "",
                        parent_id=parent or "",
                        nesting_depth=depth or 0,
                    )
                    conv_map[cid] = conv
                conn.close()
            except Exception as e:
                # Fallback if DB is busy or inaccessible
                pass

        # 2. Check brain/ directory to discover any unindexed conversations
        if os.path.isdir(self.brain_dir):
            try:
                for entry in os.scandir(self.brain_dir):
                    if entry.is_dir() and not entry.name.startswith("."):
                        cid = entry.name
                        if cid not in conv_map:
                            try:
                                mtime = datetime.fromtimestamp(entry.stat().st_mtime, tz=timezone.utc)
                            except Exception:
                                mtime = None
                            conv_map[cid] = Conversation(
                                id=cid,
                                last_modified=mtime,
                            )
            except Exception:
                pass

        # Sort all conversations by last modified (newest first)
        conversations = list(conv_map.values())
        conversations.sort(
            key=lambda c: c.last_modified or datetime.min.replace(tzinfo=timezone.utc),
            reverse=True
        )
        return conversations

    def load_extended_summary(self, conv: Conversation) -> None:
        """Populate extended fields: first_prompt, last_prompt, last_response, artifacts."""
        if conv.extended_loaded:
            return

        c_brain = os.path.join(self.brain_dir, conv.id)
        
        # Load artifacts
        artifacts = []
        if os.path.isdir(c_brain):
            try:
                for f in os.listdir(c_brain):
                    if (not f.startswith(".") 
                            and not f.endswith(".metadata.json") 
                            and os.path.isfile(os.path.join(c_brain, f))):
                        artifacts.append(f)
            except Exception:
                pass
        conv.artifacts = sorted(artifacts)

        # Read transcript snippet
        transcript_path = os.path.join(c_brain, ".system_generated", "logs", "transcript.jsonl")
        if os.path.isfile(transcript_path):
            try:
                # Fast read head for first prompt
                with open(transcript_path, "r", encoding="utf-8", errors="ignore") as f:
                    for _ in range(30):
                        line = f.readline()
                        if not line:
                            break
                        try:
                            obj = json.loads(line)
                            t = obj.get("type")
                            src = obj.get("source")
                            c = obj.get("content") or ""
                            if (t == "USER_INPUT" or src == "USER_EXPLICIT") and c:
                                clean = clean_xml_tags(c)
                                if clean:
                                    conv.first_prompt = clean
                                    break
                            elif t == "SYSTEM_MESSAGE" and c and not conv.first_prompt:
                                # For subagents, message is delivered via SYSTEM_MESSAGE
                                clean = clean_xml_tags(c)
                                match = re.search(r"content=(.*)", clean, flags=re.DOTALL)
                                if match:
                                    conv.first_prompt = match.group(1).strip()
                                else:
                                    conv.first_prompt = clean
                        except Exception:
                            continue

                # Fast read tail for last prompt and last response
                file_size = os.path.getsize(transcript_path)
                with open(transcript_path, "rb") as f:
                    # Seek to near end (up to 128KB)
                    seek_pos = max(0, file_size - 131072)
                    f.seek(seek_pos)
                    lines = f.read().decode("utf-8", errors="ignore").splitlines()
                    for line in lines:
                        try:
                            obj = json.loads(line)
                            t = obj.get("type")
                            src = obj.get("source")
                            c = obj.get("content") or ""
                            if (t == "USER_INPUT" or src == "USER_EXPLICIT") and c:
                                clean = clean_xml_tags(c)
                                if clean:
                                    conv.last_prompt = clean
                            elif t == "PLANNER_RESPONSE" and c.strip():
                                conv.last_response = c.strip()
                        except Exception:
                            continue
            except Exception:
                pass

        conv.extended_loaded = True

    def get_transcript_turns(self, conv_id: str, max_turns: int = 500) -> List[TranscriptTurn]:
        """Parse transcript into readable conversational turns."""
        turns: List[TranscriptTurn] = []
        transcript_path = os.path.join(
            self.brain_dir, conv_id, ".system_generated", "logs", "transcript.jsonl"
        )
        if not os.path.isfile(transcript_path):
            return turns

        try:
            with open(transcript_path, "r", encoding="utf-8", errors="ignore") as f:
                idx = 0
                for line in f:
                    if not line.strip():
                        continue
                    try:
                        data = json.loads(line)
                    except Exception:
                        continue

                    raw_type = data.get("type", "")
                    source = data.get("source", "")
                    ts = data.get("created_at", "")
                    content = data.get("content") or ""
                    thinking = data.get("thinking") or ""
                    tool_calls = data.get("tool_calls") or []

                    # Determine role
                    if raw_type == "USER_INPUT" or source == "USER_EXPLICIT":
                        role = "USER"
                        cleaned = clean_xml_tags(content)
                    elif raw_type == "PLANNER_RESPONSE":
                        role = "ASSISTANT"
                        cleaned = content
                    elif raw_type in ("GENERIC", "TOOL_RESULT", "CODE_ACTION", "VIEW_FILE"):
                        role = "TOOL"
                        cleaned = content
                    elif raw_type == "SYSTEM_MESSAGE":
                        role = "SYSTEM"
                        cleaned = clean_xml_tags(content)
                    else:
                        role = "INFO"
                        cleaned = content

                    turn = TranscriptTurn(
                        index=idx,
                        role=role,
                        timestamp=ts,
                        content=cleaned,
                        tool_calls=tool_calls,
                        thinking=thinking,
                        raw_type=raw_type,
                    )
                    turns.append(turn)
                    idx += 1
        except Exception:
            pass

        if len(turns) > max_turns:
            turns = turns[-max_turns:]
        return turns

    def delete_conversations(self, conv_ids: List[str]) -> Tuple[int, List[str]]:
        """Safely delete one or more conversations across DB and filesystems."""
        if not conv_ids:
            return 0, []

        deleted_count = 0
        errors: List[str] = []

        # 1. Delete from SQLite database
        if os.path.isfile(self.db_path):
            try:
                conn = sqlite3.connect(self.db_path, timeout=5.0)
                cursor = conn.cursor()
                for cid in conv_ids:
                    cursor.execute("DELETE FROM conversation_summaries WHERE conversation_id = ?", (cid,))
                conn.commit()
                conn.close()
            except Exception as e:
                errors.append(f"DB delete warning: {e}")

        # 2. Delete conversations files (*.db, *.db-wal, *.db-shm, *.pb)
        for cid in conv_ids:
            try:
                # Remove conversation storage files
                pattern = os.path.join(self.conversations_dir, f"{cid}*")
                for fpath in glob.glob(pattern):
                    try:
                        if os.path.isfile(fpath) or os.path.islink(fpath):
                            os.remove(fpath)
                    except Exception as e:
                        errors.append(f"Error removing {fpath}: {e}")

                # Remove brain folder
                b_dir = os.path.join(self.brain_dir, cid)
                if os.path.isdir(b_dir):
                    shutil.rmtree(b_dir, ignore_errors=True)

                # Remove presence locks
                pattern = os.path.join(self.presence_dir, f"{cid}*")
                for fpath in glob.glob(pattern):
                    try:
                        if os.path.isfile(fpath):
                            os.remove(fpath)
                    except Exception:
                        pass

                deleted_count += 1
            except Exception as e:
                errors.append(f"Error deleting conversation {cid}: {e}")

        # 3. Clean up history.jsonl
        if os.path.isfile(self.history_path):
            try:
                temp_history = f"{self.history_path}.tmp.{os.getpid()}"
                id_set = set(conv_ids)
                with open(self.history_path, "r", encoding="utf-8", errors="ignore") as fin, \
                     open(temp_history, "w", encoding="utf-8") as fout:
                    for line in fin:
                        try:
                            rec = json.loads(line)
                            if rec.get("conversationId") in id_set:
                                continue
                        except Exception:
                            pass
                        fout.write(line)
                os.replace(temp_history, self.history_path)
            except Exception as e:
                errors.append(f"History cleanup error: {e}")

        return deleted_count, errors
