#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 夹具校验：`tests/fixtures` 下的每个文件都必须是合法的 JSON 或 SSE，
//! 并且 SSE 的每个数据行都是 JSON（`[DONE]` 除外）。适配器的测试依赖这些夹具，
//! 这里先把它们钉死。

use std::{fs, path::Path};

use ar_core::protocol::{Protocol, SseParser};

fn fixtures_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .expect("读取夹具目录")
        .map(|entry| entry.expect("读取目录项").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn json_fixtures_are_valid_json() {
    let mut files = Vec::new();
    walk(&fixtures_dir(), &mut files);
    let json_files: Vec<_> =
        files.iter().filter(|path| path.extension().is_some_and(|ext| ext == "json")).collect();
    assert!(json_files.len() >= 15, "夹具数量异常: {}", json_files.len());
    for path in json_files {
        let text = fs::read_to_string(path).expect("读取夹具");
        let value: serde_json::Value = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("{} 不是合法 JSON: {error}", path.display()));
        assert!(value.is_object(), "{} 顶层应是对象", path.display());
    }
}

#[test]
fn sse_fixtures_are_valid_streams() {
    let mut files = Vec::new();
    walk(&fixtures_dir(), &mut files);
    let mut checked = 0;
    for path in files.iter().filter(|path| path.extension().is_some_and(|ext| ext == "sse")) {
        let text = fs::read_to_string(path).expect("读取夹具");
        let mut parser = SseParser::new();
        let mut events = parser.push(text.as_bytes());
        events.extend(parser.finish());
        assert!(!events.is_empty(), "{} 没有任何事件", path.display());
        for event in &events {
            if event.data == "[DONE]" {
                continue;
            }
            serde_json::from_str::<serde_json::Value>(&event.data).unwrap_or_else(|error| {
                panic!("{} 里有非 JSON 数据行 `{}`: {error}", path.display(), event.data)
            });
        }
        checked += 1;
    }
    assert!(checked >= 7, "SSE 夹具数量异常: {checked}");
}

#[test]
fn request_fixtures_carry_expected_shape() {
    let load = |name: &str| -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(fixtures_dir().join(name)).expect("读取夹具"))
            .expect("解析夹具")
    };

    let chat = load("chat_completions/request_tools.json");
    assert!(chat["messages"].is_array());
    assert!(chat["tools"][0]["type"] == "function");

    let codex = load("responses/request_codex.json");
    assert!(codex["instructions"].is_string());
    assert!(codex["store"] == false);
    assert_eq!(codex["tools"][1]["type"], "custom");
    let kinds: Vec<&str> = codex["input"]
        .as_array()
        .expect("input 是数组")
        .iter()
        .map(|item| item["type"].as_str().expect("每项有 type"))
        .collect();
    assert!(kinds.contains(&"reasoning"));
    assert!(kinds.contains(&"custom_tool_call"));
    assert!(kinds.contains(&"custom_tool_call_output"));

    let claude = load("messages/request_claude_code.json");
    assert!(claude["system"].is_array());
    assert_eq!(claude["thinking"]["type"], "enabled");
    assert!(claude["messages"][1]["content"][0]["signature"].is_string());
    assert!(claude["metadata"]["user_id"].as_str().expect("有 user_id").contains("_session_"));
}

#[test]
fn protocol_names_cover_fixtures_dirs() {
    for protocol in Protocol::ALL {
        let dir = fixtures_dir().join(protocol.as_str());
        assert!(dir.is_dir(), "缺少目录 {}", dir.display());
    }
}
