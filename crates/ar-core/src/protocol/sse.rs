//! Server-Sent Events 的解析与写出。
//!
//! 解析按 WHATWG 规范处理：行以 `\n`、`\r\n` 或 `\r` 结尾；空行分发事件；
//! `:` 开头是注释；`data:` 多行用 `\n` 拼接；只有带数据的行才会产生事件。

use std::fmt::Write as _;

/// 一个 SSE 事件。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SseEvent {
    /// `event:` 字段；没有则为 `None`（按规范对应 `message`）。
    pub event: Option<String>,
    /// 拼接后的数据。
    pub data: String,
    /// `id:` 字段。
    pub id: Option<String>,
    /// `retry:` 字段。
    pub retry: Option<u64>,
}

impl SseEvent {
    /// 只有数据的事件。
    pub fn data(data: impl Into<String>) -> Self {
        Self { event: None, data: data.into(), id: None, retry: None }
    }

    /// 带事件名的事件。
    pub fn named(event: impl Into<String>, data: impl Into<String>) -> Self {
        Self { event: Some(event.into()), data: data.into(), id: None, retry: None }
    }

    /// 事件名；没有时为空串。
    pub fn event_name(&self) -> &str {
        self.event.as_deref().unwrap_or("")
    }

    /// 把数据解析成 JSON。
    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_str(&self.data).ok()
    }

    /// 渲染成线路格式（以空行结尾）。
    pub fn render(&self) -> String {
        let mut out = String::new();
        if let Some(event) = &self.event {
            let _ = writeln!(out, "event: {event}");
        }
        for line in self.data.split('\n') {
            let _ = writeln!(out, "data: {line}");
        }
        if self.data.is_empty() {
            out.push_str("data: \n");
        }
        out.push('\n');
        out
    }
}

/// 增量解析器：喂入任意切分的字节块，吐出完整的事件。
#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    event: Option<String>,
    data: Vec<u8>,
    id: Option<String>,
    retry: Option<u64>,
    /// 上一个字节是 `\r`，接下来若是 `\n` 要跳过。
    skip_lf: bool,
}

impl SseParser {
    /// 新建解析器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂入一块字节，返回其中已经完整的事件。
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut out = Vec::new();
        for &byte in chunk {
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' {
                    continue;
                }
            }
            match byte {
                b'\r' | b'\n' => {
                    self.skip_lf = byte == b'\r';
                    out.extend(self.end_line());
                }
                _ => self.line.push(byte),
            }
        }
        out
    }

    /// 输入结束：把没有换行结尾的最后一行也算上。
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut out = Vec::new();
        if !self.line.is_empty() {
            out.extend(self.end_line());
        }
        out.extend(self.dispatch());
        out
    }

    fn end_line(&mut self) -> Option<SseEvent> {
        let raw = std::mem::take(&mut self.line);
        if raw.is_empty() {
            return self.dispatch();
        }
        let line = String::from_utf8_lossy(&raw);
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line.as_ref(), ""),
        };
        match field {
            "event" => self.event = Some(value.to_owned()),
            "data" => {
                self.data.extend_from_slice(value.as_bytes());
                self.data.push(b'\n');
            }
            "id" if !value.contains('\0') => self.id = Some(value.to_owned()),
            "retry" => self.retry = value.parse().ok(),
            _ => {}
        }
        None
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        if self.data.is_empty() {
            self.event = None;
            return None;
        }
        // 去掉拼接时追加的最后一个换行。
        let mut data = std::mem::take(&mut self.data);
        data.pop();
        Some(SseEvent {
            event: std::mem::take(&mut self.event),
            data: String::from_utf8_lossy(&data).into_owned(),
            id: std::mem::take(&mut self.id),
            retry: self.retry,
        })
    }
}

/// 渲染一个 SSE 事件帧。
pub fn frame(event: Option<&str>, data: &str) -> String {
    SseEvent { event: event.map(str::to_owned), data: data.to_owned(), id: None, retry: None }
        .render()
}

/// 渲染一个注释帧（心跳）。
pub fn comment(text: &str) -> String {
    let mut out = String::new();
    for line in text.split('\n') {
        let _ = writeln!(out, ": {line}");
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Vec<SseEvent> {
        let mut parser = SseParser::new();
        let mut events = parser.push(text.as_bytes());
        events.extend(parser.finish());
        events
    }

    #[test]
    fn parses_named_events_and_data() {
        let events = parse("event: a\ndata: {\"x\":1}\n\ndata: hello\n\n");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].event_name(), "a");
        assert_eq!(events[0].json().unwrap()["x"], 1);
        assert_eq!(events[1], SseEvent::data("hello"));
    }

    #[test]
    fn joins_multiline_data_and_ignores_comments() {
        let events = parse(": keep-alive\ndata: line1\ndata: line2\nid: 7\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "line1\nline2");
        assert_eq!(events[0].id.as_deref(), Some("7"));
    }

    #[test]
    fn handles_all_line_endings_and_arbitrary_chunks() {
        let text = "event: x\r\ndata: one\r\rdata: two\r\n\rdata: [DONE]\n\n";
        let expected = parse(text);
        assert_eq!(
            expected.iter().map(|event| event.data.as_str()).collect::<Vec<_>>(),
            vec!["one", "two", "[DONE]"]
        );
        // 逐字节喂入应得到相同结果。
        let mut parser = SseParser::new();
        let mut events = Vec::new();
        for byte in text.bytes() {
            events.extend(parser.push(&[byte]));
        }
        events.extend(parser.finish());
        assert_eq!(events, expected);
    }

    #[test]
    fn field_without_colon_and_missing_space() {
        let events = parse("data\n\ndata:no-space\n\n");
        assert_eq!(events[0].data, "");
        assert_eq!(events[1].data, "no-space");
    }

    #[test]
    fn renders_roundtrip() {
        let event = SseEvent::named("response.completed", "{\"a\":1}");
        assert_eq!(event.render(), "event: response.completed\ndata: {\"a\":1}\n\n");
        assert_eq!(parse(&event.render()), vec![event]);
        assert_eq!(comment("ping"), ": ping\n\n");
        assert_eq!(parse(&comment("ping")), vec![], "注释不产生事件");
    }
}
