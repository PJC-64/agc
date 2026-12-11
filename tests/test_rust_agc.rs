use agc::model::{
    clean_xml_tags, format_bytes, prefix_chars, truncate_chars, Conversation, SortOrder,
};
use agc::storage::AntigravityStorage;
use agc::ui::AGCApp;
use chrono::DateTime;
use rusqlite::Connection;
use std::fs::{self, File};
use std::io::Write;

#[test]
fn test_clean_xml_tags() {
    let raw = "<USER_REQUEST>Fix the login issue</USER_REQUEST><ADDITIONAL_METADATA>meta</ADDITIONAL_METADATA>";
    assert_eq!(clean_xml_tags(raw), "Fix the login issue");

    let sub = "<SYSTEM_MESSAGE>[Message] sender=123 content=Review the codebase</SYSTEM_MESSAGE>";
    assert_eq!(clean_xml_tags(sub), "Review the codebase");
}

#[test]
fn test_conversation_model() {
    let conv = Conversation {
        id: "bff8864c-4688-44af-a4e6-cf4f18da48e1".to_string(),
        title: "Rust Porting Strategy".to_string(),
        preview: String::new(),
        step_count: 100,
        last_modified: Some(DateTime::from_timestamp(1729440000, 0).unwrap()),
        workspace_uris: vec!["file:///Users/pjc/Development".to_string()],
        status: "IDLE".to_string(),
        source: String::new(),
        project_id: String::new(),
        agent_name: String::new(),
        parent_id: String::new(),
        nesting_depth: 0,
        first_prompt: None,
        last_prompt: None,
        last_response: None,
        artifacts: vec!["plan.md".to_string()],
        extended_loaded: false,
        is_active: false,
        disk_bytes: 0,
    };

    assert_eq!(conv.short_id(), "bff8864c");
    assert_eq!(conv.one_line_summary(), "Rust Porting Strategy");
    assert_eq!(conv.clean_workspace(), "/Users/pjc/Development");
    assert!(!conv.is_subagent());
}

#[test]
fn test_storage_crud() {
    let temp_dir = std::env::temp_dir().join(format!("agc_test_{}", std::process::id()));
    let _ = fs::create_dir_all(&temp_dir);

    let brain_dir = temp_dir.join("brain");
    let convs_dir = temp_dir.join("conversations");
    let db_path = temp_dir.join("conversation_summaries.db");
    fs::create_dir_all(&brain_dir).unwrap();
    fs::create_dir_all(&convs_dir).unwrap();

    // Create mock sqlite db
    let conn = Connection::open(&db_path).unwrap();
    conn.execute(
        "CREATE TABLE conversation_summaries (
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
        );",
        [],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO conversation_summaries VALUES (
            'test-1111-2222', 'Test Task 1', 'Preview 1', 50, '2026-10-24 10:00:00+00:00',
            '[\"file:///Users/test/dev\"]', 'IDLE', '', '', '', '', 0
        );",
        [],
    )
    .unwrap();
    drop(conn);

    // Create mock brain transcript
    let c1_logs = brain_dir
        .join("test-1111-2222")
        .join(".system_generated")
        .join("logs");
    fs::create_dir_all(&c1_logs).unwrap();
    let mut f = File::create(c1_logs.join("transcript.jsonl")).unwrap();
    writeln!(f, "{{\"type\":\"USER_INPUT\",\"source\":\"USER_EXPLICIT\",\"content\":\"<USER_REQUEST>Implement feature X</USER_REQUEST>\",\"created_at\":\"2026-10-24T10:00:00Z\"}}").unwrap();
    writeln!(f, "{{\"type\":\"PLANNER_RESPONSE\",\"source\":\"MODEL\",\"content\":\"Feature X implemented successfully.\",\"created_at\":\"2026-10-24T10:01:00Z\"}}").unwrap();
    drop(f);

    // Create mock file in conversations/
    File::create(convs_dir.join("test-1111-2222.db")).unwrap();

    let storage = AntigravityStorage::new(Some(temp_dir.clone()));

    // 1. List
    let mut list = storage.list_conversations().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "test-1111-2222");

    // 2. Extended summary
    storage.load_extended_summary(&mut list[0]);
    assert_eq!(list[0].first_prompt.as_deref(), Some("Implement feature X"));
    assert_eq!(
        list[0].last_response.as_deref(),
        Some("Feature X implemented successfully.")
    );

    // 3. Transcript turns
    let turns = storage.get_transcript_turns("test-1111-2222", 10);
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].role, "USER");
    assert_eq!(turns[0].content, "Implement feature X");
    assert_eq!(turns[1].role, "ASSISTANT");

    // 4. Delete
    let (deleted, errors) = storage
        .delete_conversations(&["test-1111-2222".to_string()])
        .unwrap();
    assert_eq!(deleted, 1);
    assert!(errors.is_empty());

    let list_after = storage.list_conversations().unwrap();
    assert_eq!(list_after.len(), 0);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_subagent_detection_and_filtering() {
    let top_level = Conversation {
        id: "top-1111".to_string(),
        title: "Main Task".to_string(),
        preview: String::new(),
        step_count: 10,
        last_modified: None,
        workspace_uris: Vec::new(),
        status: "IDLE".to_string(),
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
    };

    let subagent1 = Conversation {
        id: "sub-2222".to_string(),
        title: "Subagent Task".to_string(),
        preview: String::new(),
        step_count: 5,
        last_modified: None,
        workspace_uris: Vec::new(),
        status: "IDLE".to_string(),
        source: String::new(),
        project_id: String::new(),
        agent_name: String::new(),
        parent_id: "top-1111".to_string(),
        nesting_depth: 1,
        first_prompt: None,
        last_prompt: None,
        last_response: None,
        artifacts: Vec::new(),
        extended_loaded: false,
        is_active: false,
        disk_bytes: 0,
    };

    assert!(!top_level.is_subagent());
    assert!(subagent1.is_subagent());

    let mut convs = vec![top_level, subagent1];
    // Filter when not showing subagents
    convs.retain(|c| !c.is_subagent());
    assert_eq!(convs.len(), 1);
    assert_eq!(convs[0].id, "top-1111");
}

#[test]
fn test_utf8_truncation() {
    let summary = "Fix bug — 🦀 Rust TUI rendering with • bullets and café";
    let t38 = truncate_chars(summary, 38);
    assert_eq!(t38.chars().count(), 38);
    let t10 = truncate_chars("🦀🦀🦀🦀🦀🦀🦀🦀🦀🦀🦀", 5);
    assert_eq!(t10, "🦀🦀🦀🦀🦀");
    assert_eq!(prefix_chars("🦀ab", 2), "🦀a");
}

#[test]
fn test_delete_cleans_history_and_presence_preserving_perms() {
    let temp_dir = std::env::temp_dir().join(format!("agc_test_del_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    let presence_dir = temp_dir.join("presence");
    fs::create_dir_all(&presence_dir).unwrap();

    File::create(presence_dir.join("conv-del.lock")).unwrap();
    File::create(presence_dir.join("conv-keep.lock")).unwrap();

    let history_path = temp_dir.join("history.jsonl");
    {
        let mut f = File::create(&history_path).unwrap();
        writeln!(
            f,
            "{{\"conversationId\":\"conv-del\",\"display\":\"delete me\"}}"
        )
        .unwrap();
        writeln!(
            f,
            "{{\"conversationId\":\"conv-keep\",\"display\":\"keep me\"}}"
        )
        .unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&history_path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    let storage = AntigravityStorage::new(Some(temp_dir.clone()));
    let (deleted, errors) = storage
        .delete_conversations(&["conv-del".to_string()])
        .unwrap();
    assert_eq!(deleted, 1);
    assert!(errors.is_empty());

    assert!(!presence_dir.join("conv-del.lock").exists());
    assert!(presence_dir.join("conv-keep.lock").exists());

    let hist = fs::read_to_string(&history_path).unwrap();
    assert!(!hist.contains("conv-del"));
    assert!(hist.contains("conv-keep"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&history_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_transcript_turns_tail_limit() {
    let temp_dir = std::env::temp_dir().join(format!("agc_test_tail_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    let logs = temp_dir
        .join("brain")
        .join("conv-tail")
        .join(".system_generated")
        .join("logs");
    fs::create_dir_all(&logs).unwrap();

    let mut f = File::create(logs.join("transcript.jsonl")).unwrap();
    for i in 0..5 {
        writeln!(
            f,
            "{{\"type\":\"USER_INPUT\",\"source\":\"USER_EXPLICIT\",\"content\":\"msg {i}\",\"created_at\":\"2026-12-04T08:00:0{i}Z\"}}"
        )
        .unwrap();
    }
    drop(f);

    let storage = AntigravityStorage::new(Some(temp_dir.clone()));
    let turns = storage.get_transcript_turns("conv-tail", 2);
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].index, 3);
    assert_eq!(turns[0].content, "msg 3");
    assert_eq!(turns[1].index, 4);
    assert_eq!(turns[1].content, "msg 4");

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_active_conversation_flock() {
    let temp_dir = std::env::temp_dir().join(format!("agc_test_flock_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    let presence_dir = temp_dir.join("presence");
    fs::create_dir_all(&presence_dir).unwrap();

    let locked_path = presence_dir.join("conv-locked.lock");
    let unlocked_path = presence_dir.join("conv-unlocked.lock");
    File::create(&locked_path).unwrap();
    File::create(&unlocked_path).unwrap();

    let storage = AntigravityStorage::new(Some(temp_dir.clone()));
    assert!(!storage.is_conversation_active("conv-missing"));
    assert!(!storage.is_conversation_active("conv-unlocked"));

    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let lock_file = File::open(&locked_path).unwrap();
        let rc = unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        assert_eq!(rc, 0);

        assert!(storage.is_conversation_active("conv-locked"));
        assert!(!storage.is_conversation_active("conv-unlocked"));

        unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_UN) };
        drop(lock_file);
        assert!(!storage.is_conversation_active("conv-locked"));
    }

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_format_bytes_and_sort_order() {
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(512), "512 B");
    assert_eq!(format_bytes(2048), "2 KB");
    assert_eq!(format_bytes(5 * 1024 * 1024 + 512 * 1024), "5.5 MB");
    assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.0 GB");

    assert_eq!(SortOrder::Recent.next(), SortOrder::Size);
    assert_eq!(SortOrder::Size.next(), SortOrder::Steps);
    assert_eq!(SortOrder::Steps.next(), SortOrder::Recent);
}

#[test]
fn test_disk_bytes_calculation() {
    let temp_dir = std::env::temp_dir().join(format!("agc_test_size_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    let brain_logs = temp_dir
        .join("brain")
        .join("conv-size")
        .join(".system_generated")
        .join("logs");
    let convs_dir = temp_dir.join("conversations");
    fs::create_dir_all(&brain_logs).unwrap();
    fs::create_dir_all(&convs_dir).unwrap();

    fs::write(convs_dir.join("conv-size.db"), vec![b'a'; 1000]).unwrap();
    fs::write(convs_dir.join("conv-size.db-wal"), vec![b'b'; 500]).unwrap();
    fs::write(brain_logs.join("transcript.jsonl"), vec![b'c'; 250]).unwrap();

    let storage = AntigravityStorage::new(Some(temp_dir.clone()));
    let list = storage.list_conversations().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].disk_bytes, 1750);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_corrupt_db_returns_error() {
    let temp_dir = std::env::temp_dir().join(format!("agc_test_corrupt_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();
    fs::write(
        temp_dir.join("conversation_summaries.db"),
        b"not a sqlite file",
    )
    .unwrap();

    let storage = AntigravityStorage::new(Some(temp_dir.clone()));
    assert!(storage.list_conversations().is_err());

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_ui_app_filter_loads_extended_and_prunes_selections() {
    let temp_dir = std::env::temp_dir().join(format!("agc_test_ui_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    let brain_dir = temp_dir.join("brain");
    let convs_dir = temp_dir.join("conversations");
    fs::create_dir_all(&brain_dir).unwrap();
    fs::create_dir_all(&convs_dir).unwrap();

    let db_path = temp_dir.join("conversation_summaries.db");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute(
        "CREATE TABLE conversation_summaries (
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
        );",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO conversation_summaries VALUES
        ('conv-alpha', 'Alpha Task', '', 10, '2026-12-11 08:00:00+00:00', '[]', 'IDLE', '', '', '', '', 0),
        ('conv-beta',  'Beta Task',  '', 50, '2026-12-10 08:00:00+00:00', '[]', 'IDLE', '', '', '', '', 0);",
        [],
    )
    .unwrap();
    drop(conn);

    let beta_logs = brain_dir
        .join("conv-beta")
        .join(".system_generated")
        .join("logs");
    fs::create_dir_all(&beta_logs).unwrap();
    let mut f = File::create(beta_logs.join("transcript.jsonl")).unwrap();
    writeln!(
        f,
        "{{\"type\":\"USER_INPUT\",\"source\":\"USER_EXPLICIT\",\"content\":\"<USER_REQUEST>Beta prompt</USER_REQUEST>\",\"created_at\":\"2026-12-10T08:00:00Z\"}}"
    )
    .unwrap();
    fs::write(convs_dir.join("conv-beta.db"), vec![0u8; 4096]).unwrap();

    let storage = AntigravityStorage::new(Some(temp_dir.clone()));
    let mut app = AGCApp::new(storage);
    app.selected_ids.insert("conv-deleted".to_string());
    app.selected_ids.insert("conv-alpha".to_string());
    app.load_data();

    assert!(!app.selected_ids.contains("conv-deleted"));
    assert!(app.selected_ids.contains("conv-alpha"));
    assert_eq!(app.current_conversation().unwrap().id, "conv-alpha");

    app.search_query = "beta".to_string();
    app.apply_filter();
    let cur = app.current_conversation().unwrap();
    assert_eq!(cur.id, "conv-beta");
    assert!(cur.extended_loaded);
    assert_eq!(cur.first_prompt.as_deref(), Some("Beta prompt"));

    app.search_query.clear();
    app.sort_order = SortOrder::Steps;
    app.apply_filter();
    assert_eq!(app.current_conversation().unwrap().id, "conv-beta");

    let _ = fs::remove_dir_all(&temp_dir);
}
