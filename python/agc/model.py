"""Data models for Antigravity Conversations."""

from dataclasses import dataclass, field
from datetime import datetime, timezone
import json
import re
from typing import List, Optional


@dataclass
class Conversation:
    id: str
    title: str = ""
    preview: str = ""
    step_count: int = 0
    last_modified: Optional[datetime] = None
    workspace_uris: List[str] = field(default_factory=list)
    status: str = ""
    source: str = ""
    project_id: str = ""
    agent_name: str = ""
    parent_id: str = ""
    nesting_depth: int = 0
    
    # Extended summary fields (populated lazily or on demand)
    first_prompt: str = ""
    last_prompt: str = ""
    last_response: str = ""
    artifacts: List[str] = field(default_factory=list)
    extended_loaded: bool = False

    @property
    def short_id(self) -> str:
        """Return 8-character prefix of UUID."""
        if len(self.id) >= 8:
            return self.id[:8]
        return self.id

    @property
    def is_subagent(self) -> bool:
        """Check if this conversation is a subagent session."""
        return bool(self.parent_id) or self.nesting_depth > 0

    @property
    def formatted_date(self) -> str:
        """Return human-readable local timestamp."""
        if not self.last_modified:
            return "Unknown"
        try:
            # Convert to local timezone
            local_dt = self.last_modified.astimezone()
            return local_dt.strftime("%Y-%m-%d %H:%M")
        except Exception:
            return str(self.last_modified)[:16]

    @property
    def one_line_summary(self) -> str:
        """Clean 1-line summary for main table listing."""
        text = self.title or self.preview
        if not text and self.first_prompt:
            text = self.first_prompt
        if not text and self.last_prompt:
            text = self.last_prompt

        if not text:
            if self.is_subagent:
                return f"[Subagent of {self.parent_id[:8]}]"
            return "(untitled conversation)"

        # Clean tags and collapse newlines
        clean = re.sub(r"<USER_REQUEST>\s*", "", text)
        clean = re.sub(r"</USER_REQUEST>.*", "", clean, flags=re.DOTALL)
        clean = re.sub(r"<SYSTEM_MESSAGE>\s*", "", clean)
        clean = re.sub(r"</SYSTEM_MESSAGE>.*", "", clean, flags=re.DOTALL)
        clean = re.sub(r"<ADDITIONAL_METADATA>.*", "", clean, flags=re.DOTALL)
        clean = " ".join(clean.split())
        
        if self.is_subagent and not clean.startswith("[Subagent"):
            clean = f"[Subagent] {clean}"
            
        return clean.strip() or "(empty conversation)"

    @property
    def clean_workspace(self) -> str:
        """Return simplified workspace directory path."""
        if not self.workspace_uris:
            return ""
        paths = []
        for uri in self.workspace_uris:
            if uri.startswith("file://"):
                paths.append(uri[7:])
            else:
                paths.append(uri)
        return ", ".join(paths)


@dataclass
class TranscriptTurn:
    index: int
    role: str  # USER, ASSISTANT, TOOL, SYSTEM
    timestamp: str
    content: str
    tool_calls: List[dict] = field(default_factory=list)
    thinking: str = ""
    raw_type: str = ""
