use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::model::{clean_xml_tags, Conversation, TranscriptTurn};

pub struct AntigravityStorage {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub brain_dir: PathBuf,
    pub conversations_dir: PathBuf,
    pub history_path: PathBuf,
    pub presence_dir: PathBuf,
}

impl AntigravityStorage {
    pub fn new(data_dir_override: Option<PathBuf>) -> Self {
        let data_dir = match data_dir_override {
            Some(d) => d,
            None => {
                if let Ok(env_val) = std::env::var("ANTIGRAVITY_DATA_DIR") {
                    let p = PathBuf::from(env_val);
                    if p.is_dir() {
                        p
                    } else {
                        get_default_antigravity_dir()
                    }
                } else {
                    get_default_antigravity_dir()
                }
            }
        };

        Self {
            db_path: data_dir.join("conversation_summaries.db"),
            brain_dir: data_dir.join("brain"),
            conversations_dir: data_dir.join("conversations"),
            history_path: data_dir.join("history.jsonl"),
            presence_dir: data_dir.join("presence"),
            data_dir,
        }
    }

    pub fn list_conversations(&self) -> Result<Vec<Conversation>> {
        let mut conv_map: HashMap<String, Conversation> = HashMap::new();

        // 1. Read from SQLite summaries database
        if self.db_path.is_file() {
            if let Ok(conn) = Connection::open_with_flags(
                &self.db_path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
            ) {
                let _ = conn.busy_timeout(Duration::from_secs(3));
                let query = "
                    SELECT 
                        conversation_id, title, preview, step_count, last_modified_time,
                        workspace_uris, status, source, project_id, agent_name,
                        parent_conversation_id, nesting_depth
                    FROM conversation_summaries
                    ORDER BY last_modified_time DESC;
                ";
                if let Ok(mut stmt) = conn.prepare(query) {
                    let rows = stmt.query_map([], |row| {
                        let cid: String = row.get(0)?;
                        let title: Option<String> = row.get(1)?;
                        let preview: Option<String> = row.get(2)?;
                        let steps: Option<i64> = row.get(3)?;
                        let last_mod_str: Option<String> = row.get(4)?;
                        let ws_json: Option<String> = row.get(5)?;
                        let status: Option<String> = row.get(6)?;
                        let source: Option<String> = row.get(7)?;
                        let proj: Option<String> = row.get(8)?;
                        let agent: Option<String> = row.get(9)?;
                        let parent: Option<String> = row.get(10)?;
                        let depth: Option<i64> = row.get(11)?;

                        let last_mod = last_mod_str.and_then(|s| {
                            DateTime::parse_from_rfc3339(&s)
                                .map(|dt| dt.with_timezone(&Utc))
                                .or_else(|_| {
                                    chrono::NaiveDateTime::parse_from_str(
                                        &s,
                                        "%Y-%m-%d %H:%M:%S%.f%:z",
                                    )
                                    .map(|ndt| ndt.and_utc())
                                })
                                .ok()
                        });

                        let mut ws_list = Vec::new();
                        if let Some(json_str) = ws_json {
                            if let Ok(parsed) = serde_json::from_str::<Vec<String>>(&json_str) {
                                ws_list = parsed;
                            } else if !json_str.is_empty() {
                                ws_list.push(json_str);
                            }
                        }

                        Ok(Conversation {
                            id: cid,
                            title: title.unwrap_or_default(),
                            preview: preview.unwrap_or_default(),
                            step_count: steps.unwrap_or(0),
                            last_modified: last_mod,
                            workspace_uris: ws_list,
                            status: status.unwrap_or_default(),
                            source: source.unwrap_or_default(),
                            project_id: proj.unwrap_or_default(),
                            agent_name: agent.unwrap_or_default(),
                            parent_id: parent.unwrap_or_default(),
                            nesting_depth: depth.unwrap_or(0),
                            first_prompt: None,
                            last_prompt: None,
                            last_response: None,
                            artifacts: Vec::new(),
                            extended_loaded: false,
                            is_active: false,
                            disk_bytes: 0,
                        })
                    });

                    if let Ok(mapped) = rows {
                        for c in mapped.flatten() {
                            conv_map.insert(c.id.clone(), c);
                        }
                    }
                }
            }
        }

        // 2. Discover any folders in brain/ not yet in summaries DB
        if self.brain_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&self.brain_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                            if !name.starts_with('.') && !conv_map.contains_key(name) {
                                let mtime = entry
                                    .metadata()
                                    .and_then(|m| m.modified())
                                    .map(DateTime::<Utc>::from)
                                    .ok();

                                conv_map.insert(
                                    name.to_string(),
                                    Conversation {
                                        id: name.to_string(),
                                        title: String::new(),
                                        preview: String::new(),
                                        step_count: 0,
                                        last_modified: mtime,
                                        workspace_uris: Vec::new(),
                                        status: String::new(),
                                        source: String::new(),
                                        project_id: String::new(),
                                        agent_name: String::new(),
                                        parent_id: String::new(),
                                        nesting_depth: 0,
                                        first_prompt: None,
                                        last_prompt: None,
                                        last_response: None,
                                        artifacts: Vec::new(),
                                        extended_loaded: false,
                                        is_active: false,
                                        disk_bytes: 0,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }

        let conv_file_sizes = self.collect_conversations_dir_sizes();
        let mut conversations: Vec<Conversation> = conv_map.into_values().collect();
        for c in &mut conversations {
            c.is_active = self.is_conversation_active(&c.id);
            let db_bytes = conv_file_sizes.get(&c.id).copied().unwrap_or(0);
            let brain_bytes = dir_size(&self.brain_dir.join(&c.id));
            c.disk_bytes = db_bytes.saturating_add(brain_bytes);
        }
        conversations.sort_by_key(|a| std::cmp::Reverse(a.last_modified));
        Ok(conversations)
    }

    fn collect_conversations_dir_sizes(&self) -> HashMap<String, u64> {
        let mut sizes: HashMap<String, u64> = HashMap::new();
        let Ok(entries) = fs::read_dir(&self.conversations_dir) else {
            return sizes;
        };
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    if let Some(fname) = entry.file_name().to_str() {
                        if let Some(cid) = fname.split('.').next() {
                            if !cid.is_empty() {
                                let total = sizes.entry(cid.to_string()).or_insert(0);
                                *total = total.saturating_add(meta.len());
                            }
                        }
                    }
                }
            }
        }
        sizes
    }

    pub fn is_conversation_active(&self, conv_id: &str) -> bool {
        let lock_path = self.presence_dir.join(format!("{conv_id}.lock"));
        if !lock_path.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            if let Ok(file) = File::open(&lock_path) {
                let fd = file.as_raw_fd();
                let rc = unsafe { libc::flock(fd, libc::LOCK_SH | libc::LOCK_NB) };
                if rc == 0 {
                    unsafe { libc::flock(fd, libc::LOCK_UN) };
                    return false;
                }
                let err = std::io::Error::last_os_error();
                return err.raw_os_error() == Some(libc::EWOULDBLOCK);
            }
        }
        false
    }

    pub fn load_extended_summary(&self, conv: &mut Conversation) {
        if conv.extended_loaded {
            return;
        }

        let c_brain = self.brain_dir.join(&conv.id);

        // Load artifacts
        if c_brain.is_dir() {
            if let Ok(entries) = fs::read_dir(&c_brain) {
                let mut arts = Vec::new();
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() {
                        if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
                            if !fname.starts_with('.') && !fname.ends_with(".metadata.json") {
                                arts.push(fname.to_string());
                            }
                        }
                    }
                }
                arts.sort();
                conv.artifacts = arts;
            }
        }

        // Read transcript
        let transcript_path = c_brain
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");

        if transcript_path.is_file() {
            if let Ok(file) = File::open(&transcript_path) {
                let reader = BufReader::new(file);
                for line in reader.lines().take(40).flatten() {
                    if let Ok(val) = serde_json::from_str::<Value>(&line) {
                        let t = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        let src = val.get("source").and_then(|v| v.as_str()).unwrap_or("");
                        let content = val.get("content").and_then(|v| v.as_str()).unwrap_or("");

                        if (t == "USER_INPUT" || src == "USER_EXPLICIT") && !content.is_empty() {
                            let clean = clean_xml_tags(content);
                            if !clean.is_empty() {
                                conv.first_prompt = Some(clean);
                                break;
                            }
                        } else if t == "SYSTEM_MESSAGE"
                            && !content.is_empty()
                            && conv.first_prompt.is_none()
                        {
                            let clean = clean_xml_tags(content);
                            if !clean.is_empty() {
                                conv.first_prompt = Some(clean);
                            }
                        }
                    }
                }
            }

            // Tail-read for last prompt and last response
            if let Ok(mut file) = File::open(&transcript_path) {
                if let Ok(metadata) = file.metadata() {
                    let len = metadata.len();
                    let seek_pos = len.saturating_sub(131_072);
                    if file.seek(SeekFrom::Start(seek_pos)).is_ok() {
                        let mut buf = Vec::new();
                        if file.read_to_end(&mut buf).is_ok() {
                            let text = String::from_utf8_lossy(&buf);
                            for line in text.lines() {
                                if let Ok(val) = serde_json::from_str::<Value>(line) {
                                    let t = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
                                    let src =
                                        val.get("source").and_then(|v| v.as_str()).unwrap_or("");
                                    let content =
                                        val.get("content").and_then(|v| v.as_str()).unwrap_or("");

                                    if (t == "USER_INPUT" || src == "USER_EXPLICIT")
                                        && !content.is_empty()
                                    {
                                        let clean = clean_xml_tags(content);
                                        if !clean.is_empty() {
                                            conv.last_prompt = Some(clean);
                                        }
                                    } else if t == "PLANNER_RESPONSE" && !content.trim().is_empty()
                                    {
                                        conv.last_response = Some(content.trim().to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        conv.extended_loaded = true;
    }

    pub fn get_transcript_turns(&self, conv_id: &str, max_turns: usize) -> Vec<TranscriptTurn> {
        let mut turns = Vec::new();
        if max_turns == 0 {
            return turns;
        }
        let transcript_path = self
            .brain_dir
            .join(conv_id)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");

        if !transcript_path.is_file() {
            return turns;
        }

        let mut tail_lines: VecDeque<String> = VecDeque::with_capacity(max_turns);
        let mut total_nonempty = 0usize;

        if let Ok(file) = File::open(&transcript_path) {
            let reader = BufReader::new(file);
            for line in reader.lines().map_while(Result::ok) {
                if line.trim().is_empty() {
                    continue;
                }
                total_nonempty += 1;
                if tail_lines.len() == max_turns {
                    tail_lines.pop_front();
                }
                tail_lines.push_back(line);
            }
        }

        let start_idx = total_nonempty.saturating_sub(tail_lines.len());
        for (offset, line) in tail_lines.into_iter().enumerate() {
            if let Ok(val) = serde_json::from_str::<Value>(&line) {
                let raw_type = val
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let src = val.get("source").and_then(|v| v.as_str()).unwrap_or("");
                let ts = val
                    .get("created_at")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let content = val.get("content").and_then(|v| v.as_str()).unwrap_or("");

                let (role, cleaned) = if raw_type == "USER_INPUT" || src == "USER_EXPLICIT" {
                    ("USER".to_string(), clean_xml_tags(content))
                } else if raw_type == "PLANNER_RESPONSE" {
                    ("ASSISTANT".to_string(), content.to_string())
                } else if matches!(
                    raw_type.as_str(),
                    "GENERIC" | "TOOL_RESULT" | "CODE_ACTION" | "VIEW_FILE"
                ) {
                    ("TOOL".to_string(), content.to_string())
                } else if raw_type == "SYSTEM_MESSAGE" {
                    ("SYSTEM".to_string(), clean_xml_tags(content))
                } else {
                    ("INFO".to_string(), content.to_string())
                };

                turns.push(TranscriptTurn {
                    index: start_idx + offset,
                    role,
                    timestamp: ts,
                    content: cleaned,
                    raw_type,
                });
            }
        }

        turns
    }

    pub fn delete_conversations(&self, conv_ids: &[String]) -> Result<(usize, Vec<String>)> {
        if conv_ids.is_empty() {
            return Ok((0, Vec::new()));
        }

        let mut deleted_count = 0;
        let mut errors = Vec::new();
        let mut db_failed: HashSet<&str> = HashSet::new();

        // 1. Delete from SQLite DB
        if self.db_path.is_file() {
            match Connection::open(&self.db_path) {
                Ok(conn) => {
                    let _ = conn.busy_timeout(Duration::from_secs(3));
                    for cid in conv_ids {
                        if let Err(e) = conn.execute(
                            "DELETE FROM conversation_summaries WHERE conversation_id = ?1",
                            [cid],
                        ) {
                            errors.push(format!("DB delete warning for {cid}: {e}"));
                            db_failed.insert(cid.as_str());
                        }
                    }
                }
                Err(e) => {
                    errors.push(format!("Could not open DB for deletion: {e}"));
                    for cid in conv_ids {
                        db_failed.insert(cid.as_str());
                    }
                }
            }
        }

        // 2. Delete conversations files, brain folder, and presence files
        for cid in conv_ids {
            let mut had_error = db_failed.contains(cid.as_str());

            if !remove_prefixed_files(&self.conversations_dir, cid, &mut errors) {
                had_error = true;
            }

            let b_dir = self.brain_dir.join(cid);
            if b_dir.is_dir() {
                if let Err(e) = fs::remove_dir_all(&b_dir) {
                    errors.push(format!("Error removing brain dir for {cid}: {e}"));
                    had_error = true;
                }
            }

            if !remove_prefixed_files(&self.presence_dir, cid, &mut errors) {
                had_error = true;
            }

            if !had_error {
                deleted_count += 1;
            }
        }

        // 3. Clean history.jsonl while preserving file permissions
        if self.history_path.is_file() {
            let id_set: HashSet<&str> = conv_ids.iter().map(|s| s.as_str()).collect();
            let temp_path = self
                .data_dir
                .join(format!("history.jsonl.tmp.{}", std::process::id()));
            let orig_perms = fs::metadata(&self.history_path)
                .ok()
                .map(|m| m.permissions());

            let rewrite_res: Result<()> = (|| {
                let fin = File::open(&self.history_path)?;
                let mut fout = File::create(&temp_path)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let perms = orig_perms
                        .clone()
                        .unwrap_or_else(|| fs::Permissions::from_mode(0o600));
                    fout.set_permissions(perms)?;
                }
                let reader = BufReader::new(fin);
                for line in reader.lines() {
                    let line = line?;
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        if let Some(cid) = v.get("conversationId").and_then(|c| c.as_str()) {
                            if id_set.contains(cid) {
                                continue;
                            }
                        }
                    }
                    writeln!(fout, "{line}")?;
                }
                fout.flush()?;
                fs::rename(&temp_path, &self.history_path)?;
                Ok(())
            })();

            if let Err(e) = rewrite_res {
                let _ = fs::remove_file(&temp_path);
                errors.push(format!("Error updating history.jsonl: {e}"));
            }
        }

        Ok((deleted_count, errors))
    }
}

fn dir_size(root: &Path) -> u64 {
    if !root.is_dir() {
        return 0;
    }
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn remove_prefixed_files(dir: &Path, prefix: &str, errors: &mut Vec<String>) -> bool {
    if !dir.is_dir() {
        return true;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return true;
    };
    let mut ok = true;
    for entry in entries.flatten() {
        let path = entry.path();
        if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
            if fname.starts_with(prefix) {
                if let Err(e) = fs::remove_file(&path) {
                    errors.push(format!("Error removing {}: {e}", path.display()));
                    ok = false;
                }
            }
        }
    }
    ok
}

pub fn find_antigravity_executable() -> PathBuf {
    for name in &["agy", "antigravity"] {
        if let Ok(path) = which::which(name) {
            return path;
        }
    }

    if let Some(home) = dirs_home() {
        let candidates = [
            home.join("bin").join("agy"),
            home.join(".local").join("bin").join("agy"),
            home.join(".gemini")
                .join("antigravity-cli")
                .join("bin")
                .join("agy"),
            PathBuf::from("/usr/local/bin/agy"),
            PathBuf::from("/opt/homebrew/bin/agy"),
        ];
        for c in &candidates {
            if c.is_file() {
                return c.clone();
            }
        }
    }

    PathBuf::from("agy")
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var("HOME").ok().map(PathBuf::from)
}

fn get_default_antigravity_dir() -> PathBuf {
    if let Some(home) = dirs_home() {
        home.join(".gemini").join("antigravity-cli")
    } else {
        PathBuf::from(".gemini/antigravity-cli")
    }
}

// Simple fallback for `which` without adding external crate
mod which {
    use std::path::PathBuf;

    pub fn which(binary_name: &str) -> Result<PathBuf, ()> {
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let full = dir.join(binary_name);
                if full.is_file() {
                    return Ok(full);
                }
            }
        }
        Err(())
    }
}
