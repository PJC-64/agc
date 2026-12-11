use chrono::{DateTime, Utc};
use clap::ValueEnum;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

static XML_REGEXES: OnceLock<(Regex, Regex, Regex, Regex)> = OnceLock::new();

fn get_regexes() -> &'static (Regex, Regex, Regex, Regex) {
    XML_REGEXES.get_or_init(|| {
        (
            Regex::new(r"(?s)<USER_REQUEST>\s*(.*?)\s*</USER_REQUEST>").unwrap(),
            Regex::new(r"(?s)<SYSTEM_MESSAGE>\s*(.*?)\s*</SYSTEM_MESSAGE>").unwrap(),
            Regex::new(r"(?s)<ADDITIONAL_METADATA>.*?</ADDITIONAL_METADATA>").unwrap(),
            Regex::new(r"(?s)<RULE\[.*?\]>.*?</RULE\[.*?\]>").unwrap(),
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SortOrder {
    Recent,
    Size,
    Steps,
}

impl SortOrder {
    pub fn next(self) -> Self {
        match self {
            SortOrder::Recent => SortOrder::Size,
            SortOrder::Size => SortOrder::Steps,
            SortOrder::Steps => SortOrder::Recent,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SortOrder::Recent => "Recent",
            SortOrder::Size => "Size",
            SortOrder::Steps => "Steps",
        }
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;

    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

pub fn prefix_chars(s: &str, max_chars: usize) -> &str {
    let end = s
        .char_indices()
        .nth(max_chars)
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    &s[..end]
}

pub fn clean_xml_tags(text: &str) -> String {
    let (re_req, re_sys, re_meta, re_rule) = get_regexes();

    let mut cleaned = re_meta.replace_all(text, "").to_string();
    cleaned = re_rule.replace_all(&cleaned, "").to_string();

    if let Some(caps) = re_req.captures(&cleaned) {
        if let Some(m) = caps.get(1) {
            return m.as_str().trim().to_string();
        }
    }
    if let Some(caps) = re_sys.captures(&cleaned) {
        if let Some(m) = caps.get(1) {
            let s = m.as_str().trim();
            if let Some(pos) = s.find("content=") {
                return s[pos + 8..].trim().to_string();
            }
            return s.to_string();
        }
    }

    // Fallback: strip remaining raw tags
    cleaned = cleaned
        .replace("<USER_REQUEST>", "")
        .replace("</USER_REQUEST>", "");
    cleaned = cleaned
        .replace("<SYSTEM_MESSAGE>", "")
        .replace("</SYSTEM_MESSAGE>", "");
    cleaned.trim().to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub step_count: i64,
    pub last_modified: Option<DateTime<Utc>>,
    pub workspace_uris: Vec<String>,
    pub status: String,
    pub source: String,
    pub project_id: String,
    pub agent_name: String,
    pub parent_id: String,
    pub nesting_depth: i64,

    // Extended summary details
    pub first_prompt: Option<String>,
    pub last_prompt: Option<String>,
    pub last_response: Option<String>,
    pub artifacts: Vec<String>,
    pub extended_loaded: bool,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub disk_bytes: u64,
}

impl Conversation {
    pub fn short_id(&self) -> &str {
        prefix_chars(&self.id, 8)
    }

    pub fn is_subagent(&self) -> bool {
        !self.parent_id.is_empty() || self.nesting_depth > 0
    }

    pub fn formatted_date(&self) -> String {
        match self.last_modified {
            Some(dt) => {
                let local: chrono::DateTime<chrono::Local> = chrono::DateTime::from(dt);
                local.format("%Y-%m-%d %H:%M").to_string()
            }
            None => "Unknown".to_string(),
        }
    }

    pub fn clean_workspace(&self) -> String {
        let mut paths = Vec::new();
        for uri in &self.workspace_uris {
            if let Some(stripped) = uri.strip_prefix("file://") {
                paths.push(stripped.to_string());
            } else {
                paths.push(uri.clone());
            }
        }
        paths.join(", ")
    }

    pub fn one_line_summary(&self) -> String {
        let raw = if !self.title.is_empty() {
            &self.title
        } else if !self.preview.is_empty() {
            &self.preview
        } else if let Some(ref fp) = self.first_prompt {
            fp
        } else if let Some(ref lp) = self.last_prompt {
            lp
        } else if self.is_subagent() {
            return format!("[Subagent of {}]", prefix_chars(&self.parent_id, 8));
        } else {
            return "(untitled conversation)".to_string();
        };

        let cleaned = clean_xml_tags(raw);
        let collapsed: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            if self.is_subagent() {
                format!("[Subagent of {}]", prefix_chars(&self.parent_id, 8))
            } else {
                "(empty conversation)".to_string()
            }
        } else if self.is_subagent() && !collapsed.starts_with("[Subagent") {
            format!("[Subagent] {}", collapsed)
        } else {
            collapsed
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptTurn {
    pub index: usize,
    pub role: String, // USER, ASSISTANT, TOOL, SYSTEM, INFO
    pub timestamp: String,
    pub content: String,
    pub raw_type: String,
}
