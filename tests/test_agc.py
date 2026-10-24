"""Unit tests for AGC storage, models, and operations."""

from datetime import datetime, timezone
import json
import os
import shutil
import sqlite3
import tempfile
import unittest

from agc.model import Conversation, TranscriptTurn
from agc.storage import AntigravityStorage, clean_xml_tags


class TestModel(unittest.TestCase):
    def test_conversation_short_id(self):
        c = Conversation(id="b0f8c92c-82d3-4ce4-90c3-f42061596910")
        self.assertEqual(c.short_id, "b0f8c92c")

    def test_conversation_date_formatting(self):
        dt = datetime(2026, 10, 24, 12, 30, tzinfo=timezone.utc)
        c = Conversation(id="12345678", last_modified=dt)
        self.assertTrue(len(c.formatted_date) >= 10)

    def test_one_line_summary_fallback(self):
        c1 = Conversation(id="1", title="My Great Title")
        self.assertEqual(c1.one_line_summary, "My Great Title")

        c2 = Conversation(id="2", preview="A brief preview text")
        self.assertEqual(c2.one_line_summary, "A brief preview text")

        c3 = Conversation(id="3", first_prompt="<USER_REQUEST>Fix the login bug</USER_REQUEST>")
        self.assertEqual(c3.one_line_summary, "Fix the login bug")

        c4 = Conversation(id="4", parent_id="parent12345")
        self.assertTrue(c4.is_subagent)
        self.assertIn("Subagent", c4.one_line_summary)


class TestStorage(unittest.TestCase):
    def setUp(self):
        self.test_dir = tempfile.mkdtemp(prefix="agc_test_")
        self.db_path = os.path.join(self.test_dir, "conversation_summaries.db")
        self.brain_dir = os.path.join(self.test_dir, "brain")
        self.conversations_dir = os.path.join(self.test_dir, "conversations")
        self.history_path = os.path.join(self.test_dir, "history.jsonl")
        os.makedirs(self.brain_dir)
        os.makedirs(self.conversations_dir)

        # Setup mock SQLite DB
        conn = sqlite3.connect(self.db_path)
        cur = conn.cursor()
        cur.execute("""
            CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY,
                title TEXT,
                preview TEXT,
                step_count INTEGER,
                last_modified_time datetime,
                workspace_uris TEXT,
                status TEXT,
                source TEXT,
                project_id TEXT,
                agent_name TEXT,
                parent_conversation_id TEXT,
                nesting_depth INTEGER
            );
        """)
        cur.execute("""
            INSERT INTO conversation_summaries VALUES
            ('conv-1111-2222', 'Test Task 1', 'Preview 1', 42, '2026-10-24 10:00:00+00:00', '["file:///Users/test/dev"]', 'IDLE', '', '', '', '', 0),
            ('conv-3333-4444', '', '', 15, '2026-10-23 09:00:00+00:00', '["file:///Users/test/dev"]', 'IDLE', '', '', '', 'conv-1111-2222', 1);
        """)
        conn.commit()
        conn.close()

        # Create mock brain folder for conv-1111-2222
        c1_logs = os.path.join(self.brain_dir, "conv-1111-2222", ".system_generated", "logs")
        os.makedirs(c1_logs)
        with open(os.path.join(c1_logs, "transcript.jsonl"), "w") as f:
            f.write(json.dumps({"type": "USER_INPUT", "source": "USER_EXPLICIT", "content": "<USER_REQUEST>Implement feature X</USER_REQUEST>", "created_at": "2026-10-24T10:00:00Z"}) + "\n")
            f.write(json.dumps({"type": "PLANNER_RESPONSE", "source": "MODEL", "content": "I will implement feature X now.", "created_at": "2026-10-24T10:01:00Z"}) + "\n")

        # Mock conversation storage file
        with open(os.path.join(self.conversations_dir, "conv-1111-2222.db"), "w") as f:
            f.write("mock db data")

        # Mock history.jsonl
        with open(self.history_path, "w") as f:
            f.write(json.dumps({"conversationId": "conv-1111-2222", "display": "Implement feature X"}) + "\n")

        self.storage = AntigravityStorage(data_dir=self.test_dir)

    def tearDown(self):
        shutil.rmtree(self.test_dir, ignore_errors=True)

    def test_list_conversations(self):
        convs = self.storage.list_conversations()
        self.assertEqual(len(convs), 2)
        c1 = [c for c in convs if c.id == "conv-1111-2222"][0]
        self.assertEqual(c1.title, "Test Task 1")
        self.assertEqual(c1.step_count, 42)

    def test_load_extended_summary(self):
        convs = self.storage.list_conversations()
        c1 = [c for c in convs if c.id == "conv-1111-2222"][0]
        self.storage.load_extended_summary(c1)
        self.assertEqual(c1.first_prompt, "Implement feature X")
        self.assertEqual(c1.last_response, "I will implement feature X now.")

    def test_get_transcript_turns(self):
        turns = self.storage.get_transcript_turns("conv-1111-2222")
        self.assertEqual(len(turns), 2)
        self.assertEqual(turns[0].role, "USER")
        self.assertEqual(turns[0].content, "Implement feature X")
        self.assertEqual(turns[1].role, "ASSISTANT")
        self.assertEqual(turns[1].content, "I will implement feature X now.")

    def test_delete_single_conversation(self):
        count, errors = self.storage.delete_conversations(["conv-1111-2222"])
        self.assertEqual(count, 1)
        self.assertEqual(len(errors), 0)

        # Check DB
        convs = self.storage.list_conversations()
        self.assertEqual(len(convs), 1)
        self.assertEqual(convs[0].id, "conv-3333-4444")

        # Check files removed
        self.assertFalse(os.path.exists(os.path.join(self.brain_dir, "conv-1111-2222")))
        self.assertFalse(os.path.exists(os.path.join(self.conversations_dir, "conv-1111-2222.db")))

        # Check history.jsonl
        with open(self.history_path) as f:
            content = f.read()
            self.assertNotIn("conv-1111-2222", content)

    def test_delete_multiple_conversations(self):
        count, errors = self.storage.delete_conversations(["conv-1111-2222", "conv-3333-4444"])
        self.assertEqual(count, 2)
        convs = self.storage.list_conversations()
        self.assertEqual(len(convs), 0)


if __name__ == "__main__":
    unittest.main()
