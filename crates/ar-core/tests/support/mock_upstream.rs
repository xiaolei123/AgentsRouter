//! 可编排的模拟上游。
//!
//! 一个绑定在随机端口上的本地 HTTP 服务，按剧本（[`Step`]）依次回应：
//!
//! - 剧本按路径排队；某个路径的剧本用完后用该路径的固定剧本（[`MockUpstream::always`]），
//!   再退回默认队列，最后退回 `200 {}`。
//! - 每个收到的请求都会被记录，供测试断言"上游到底收到了什么"。
//! - "2xx 包错误体"只是 [`Step::json`] 的一种用法：状态码 200 加错误 JSON。
//!
//! 服务运行在调用 [`MockUpstream::start`] 的 tokio 运行时上，测试结束时随运行时结束。

use std::{
    collections::HashMap,
    io,
    net::SocketAddr,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use axum::{
    body::{to_bytes, Body},
    extract::{Request, State},
    response::Response,
    routing::any,
    Router,
};
use bytes::Bytes;
use futures::{stream, StreamExt};
use serde_json::{json, Value};

/// 请求体的读取上限。
const MAX_BODY: usize = 64 << 20;

/// 一帧 SSE 输出。
#[derive(Clone, Debug)]
pub struct SseFrame {
    /// 帧的内容。
    pub kind: SseKind,
    /// 发送这一帧之前的等待。
    pub delay: Duration,
}

/// SSE 帧的种类。
#[derive(Clone, Debug)]
pub enum SseKind {
    /// 带事件名的数据帧。
    Event {
        /// 事件名。
        event: &'static str,
        /// 数据。
        data: String,
    },
    /// 只有数据行的帧。
    Data {
        /// 数据。
        data: String,
    },
    /// 注释帧（心跳）。
    Comment {
        /// 注释文字。
        text: String,
    },
}

impl SseFrame {
    /// 带事件名的帧。
    pub fn event(event: &'static str, data: impl Into<String>) -> Self {
        Self { kind: SseKind::Event { event, data: data.into() }, delay: Duration::ZERO }
    }

    /// 只有数据行的帧。
    pub fn data(data: impl Into<String>) -> Self {
        Self { kind: SseKind::Data { data: data.into() }, delay: Duration::ZERO }
    }

    /// 注释帧。
    pub fn comment(text: impl Into<String>) -> Self {
        Self { kind: SseKind::Comment { text: text.into() }, delay: Duration::ZERO }
    }

    /// 设置发送前的等待。
    pub fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// 渲染成线路格式。
    pub fn render(&self) -> String {
        let mut out = String::new();
        match &self.kind {
            SseKind::Event { event, data } => {
                out.push_str("event: ");
                out.push_str(event);
                out.push('\n');
                for line in data.split('\n') {
                    out.push_str("data: ");
                    out.push_str(line);
                    out.push('\n');
                }
            }
            SseKind::Data { data } => {
                for line in data.split('\n') {
                    out.push_str("data: ");
                    out.push_str(line);
                    out.push('\n');
                }
            }
            SseKind::Comment { text } => {
                out.push_str(": ");
                out.push_str(text);
                out.push('\n');
            }
        }
        out.push('\n');
        out
    }
}

/// 一步剧本。
#[derive(Clone, Debug)]
pub enum Step {
    /// JSON 响应。
    Json {
        /// 状态码。
        status: u16,
        /// 响应体。
        body: Value,
        /// 收到请求后先等多久。
        delay: Duration,
    },
    /// 文本响应（HTML 错误页、纯文本等）。
    Text {
        /// 状态码。
        status: u16,
        /// `content-type`。
        content_type: &'static str,
        /// 响应体。
        body: String,
        /// 收到请求后先等多久。
        delay: Duration,
    },
    /// SSE 响应，按顺序发送各帧。
    Sse {
        /// 帧。
        frames: Vec<SseFrame>,
        /// 发出响应头之前的等待。
        delay: Duration,
    },
    /// 先挂起（不返回响应头），然后执行下一步。
    Delay {
        /// 挂起时长。
        duration: Duration,
        /// 之后执行的一步。
        then: Box<Step>,
    },
    /// 返回 200 响应头后挂起，超时后断开连接。
    Hang {
        /// 挂起时长。
        duration: Duration,
    },
    /// 先发送若干 SSE 帧，再挂起一会儿后断开连接。
    SseBreak {
        /// 先发送的帧。
        frames: Vec<SseFrame>,
        /// 发完帧后挂起多久再断开。
        after: Duration,
    },
    /// 返回 200 响应头后立即断开连接。
    Disconnect,
    /// 返回 200 响应头后一直挂着，直到客户端断开。
    Stall,
    /// 给下一步的响应追加响应头。
    WithHeaders {
        /// 追加的响应头。
        headers: Vec<(String, String)>,
        /// 实际响应。
        then: Box<Step>,
    },
}

impl Step {
    /// JSON 响应，不延迟。
    pub fn json(status: u16, body: Value) -> Self {
        Self::Json { status, body, delay: Duration::ZERO }
    }

    /// `200` JSON。
    pub fn ok(body: Value) -> Self {
        Self::json(200, body)
    }

    /// OpenAI 形状的错误体。
    pub fn error(status: u16, message: &str, code: &str) -> Self {
        Self::json(status, json!({ "error": { "message": message, "type": code, "code": code } }))
    }

    /// SSE 响应。
    pub fn sse(frames: Vec<SseFrame>) -> Self {
        Self::Sse { frames, delay: Duration::ZERO }
    }

    /// 给响应追加自定义响应头。
    pub fn with_headers(
        self,
        headers: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        Self::WithHeaders {
            headers: headers.into_iter().map(|(k, v)| (k.into(), v.into())).collect(),
            then: Box::new(self),
        }
    }

    /// 收到请求后先等待。
    pub fn after(self, delay: Duration) -> Self {
        match self {
            Self::Json { status, body, .. } => Self::Json { status, body, delay },
            Self::Text { status, content_type, body, .. } => {
                Self::Text { status, content_type, body, delay }
            }
            Self::Sse { frames, .. } => Self::Sse { frames, delay },
            other => Self::Delay { duration: delay, then: Box::new(other) },
        }
    }
}

/// 收到的一个请求。
#[derive(Clone, Debug)]
pub struct RecordedRequest {
    /// 方法。
    pub method: String,
    /// 路径。
    pub path: String,
    /// 查询串（不含问号）。
    pub query: Option<String>,
    /// 请求头（值按文本解码，解码失败则为空）。
    pub headers: Vec<(String, String)>,
    /// 原始请求体。
    pub body: Vec<u8>,
}

impl RecordedRequest {
    /// 请求体解析成 JSON；不是 JSON 时为 `None`。
    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }

    /// 第一个同名请求头的值（不区分大小写）。
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// 请求体里是否出现某段文本。
    pub fn body_contains(&self, needle: &str) -> bool {
        std::str::from_utf8(&self.body).map(|text| text.contains(needle)).unwrap_or(false)
    }
}

#[derive(Default)]
struct Queues {
    by_path: HashMap<String, Vec<Step>>,
    sticky: HashMap<String, Step>,
    default: Vec<Step>,
    requests: Vec<RecordedRequest>,
}

impl Queues {
    fn next(&mut self, path: &str) -> Step {
        let own = self.by_path.get_mut(path).and_then(|queue| {
            if queue.is_empty() {
                None
            } else {
                Some(queue.remove(0))
            }
        });
        own.or_else(|| self.sticky.get(path).cloned())
            .or_else(|| (!self.default.is_empty()).then(|| self.default.remove(0)))
            .unwrap_or_else(|| Step::ok(json!({ "ok": true })))
    }
}

/// 模拟上游的句柄；克隆后共享同一个服务。
#[derive(Clone)]
pub struct MockUpstream {
    addr: SocketAddr,
    queues: Arc<Mutex<Queues>>,
    hits: Arc<AtomicUsize>,
}

impl MockUpstream {
    /// 启动一个模拟上游。
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("绑定随机端口");
        let addr = listener.local_addr().expect("读取监听地址");
        let queues = Arc::new(Mutex::new(Queues::default()));
        let hits = Arc::new(AtomicUsize::new(0));
        let state = Arc::new(Shared { queues: Arc::clone(&queues), hits: Arc::clone(&hits) });
        let app = Router::new().fallback(any(handle)).with_state(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { addr, queues, hits }
    }

    /// 监听地址。
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// 某个路径的完整地址。
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    /// 给某个路径追加剧本。
    pub fn enqueue(&self, path: &str, steps: impl IntoIterator<Item = Step>) -> &Self {
        self.lock().by_path.entry(path.to_owned()).or_default().extend(steps);
        self
    }

    /// 某个路径的剧本用完后，一直返回这一步。
    pub fn always(&self, path: &str, step: Step) -> &Self {
        self.lock().sticky.insert(path.to_owned(), step);
        self
    }

    /// 给默认队列追加剧本（没有专属剧本的路径都会用到）。
    pub fn enqueue_default(&self, steps: impl IntoIterator<Item = Step>) -> &Self {
        self.lock().default.extend(steps);
        self
    }

    /// 清空剧本与请求记录。
    pub fn reset(&self) {
        *self.lock() = Queues::default();
    }

    /// 收到的全部请求。
    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.lock().requests.clone()
    }

    /// 某个路径收到的请求。
    pub fn requests_for(&self, path: &str) -> Vec<RecordedRequest> {
        self.lock().requests.iter().filter(|request| request.path == path).cloned().collect()
    }

    /// 收到的请求总数。
    pub fn hit_count(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queues> {
        self.queues.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

struct Shared {
    queues: Arc<Mutex<Queues>>,
    hits: Arc<AtomicUsize>,
}

async fn handle(State(state): State<Arc<Shared>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let bytes = to_bytes(body, MAX_BODY).await.map(|bytes| bytes.to_vec()).unwrap_or_default();
    let path = parts.uri.path().to_owned();
    let record = RecordedRequest {
        method: parts.method.to_string(),
        path: path.clone(),
        query: parts.uri.query().map(str::to_owned),
        headers: parts
            .headers
            .iter()
            .map(|(name, value)| {
                (name.as_str().to_owned(), value.to_str().unwrap_or_default().to_owned())
            })
            .collect(),
        body: bytes,
    };
    state.hits.fetch_add(1, Ordering::SeqCst);
    let step = {
        let mut queues = state.queues.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        queues.requests.push(record);
        queues.next(&path)
    };
    respond(step).await
}

type FrameStream = Result<Bytes, io::Error>;

async fn respond(mut step: Step) -> Response {
    // 先把"先等待再执行"的包装层层剥开，避免 async 递归。
    let mut extra_headers: Vec<(String, String)> = Vec::new();
    loop {
        match step {
            Step::Delay { duration, then } => {
                tokio::time::sleep(duration).await;
                step = *then;
            }
            Step::WithHeaders { headers, then } => {
                extra_headers.extend(headers);
                step = *then;
            }
            other => {
                let mut response = respond_inner(other).await;
                for (name, value) in extra_headers {
                    if let (Ok(name), Ok(value)) = (
                        http::HeaderName::from_bytes(name.as_bytes()),
                        http::HeaderValue::from_str(&value),
                    ) {
                        response.headers_mut().insert(name, value);
                    }
                }
                return response;
            }
        }
    }
}

async fn respond_inner(step: Step) -> Response {
    match step {
        Step::Json { status, body, delay } => {
            tokio::time::sleep(delay).await;
            fixed(status, "application/json", body.to_string())
        }
        Step::Text { status, content_type, body, delay } => {
            tokio::time::sleep(delay).await;
            fixed(status, content_type, body)
        }
        Step::Sse { frames, delay } => {
            let first = stream::once(async move {
                tokio::time::sleep(delay).await;
                Ok::<Bytes, io::Error>(Bytes::new())
            });
            let rest = stream::iter(frames).then(|frame| async move {
                tokio::time::sleep(frame.delay).await;
                Ok::<Bytes, io::Error>(Bytes::from(frame.render()))
            });
            streaming(first.chain(rest))
        }
        Step::Hang { duration } => streaming(stream::once(async move {
            tokio::time::sleep(duration).await;
            Err(io::Error::new(io::ErrorKind::ConnectionReset, "模拟上游挂起后断开"))
        })),
        Step::SseBreak { frames, after } => {
            let first = stream::iter(frames).then(|frame| async move {
                tokio::time::sleep(frame.delay).await;
                Ok::<Bytes, io::Error>(Bytes::from(frame.render()))
            });
            let tail = stream::once(async move {
                tokio::time::sleep(after).await;
                Err(io::Error::new(io::ErrorKind::ConnectionReset, "模拟上游在帧后断开"))
            });
            streaming(first.chain(tail))
        }
        Step::Disconnect => streaming(stream::once(async {
            Err(io::Error::new(io::ErrorKind::ConnectionReset, "模拟上游断开"))
        })),
        Step::Stall => streaming(stream::pending::<FrameStream>()),
        Step::Delay { .. } => unreachable!("respond 已经剥开 Delay"),
        Step::WithHeaders { .. } => unreachable!("respond 已经剥开 WithHeaders"),
    }
}

fn streaming(body: impl futures::Stream<Item = FrameStream> + Send + 'static) -> Response {
    Response::builder()
        .status(200)
        .header(http::header::CONTENT_TYPE, "text/event-stream")
        .header(http::header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(body))
        .expect("构造流式响应")
}

fn fixed(status: u16, content_type: &str, body: String) -> Response {
    Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, content_type)
        .body(Body::from(body))
        .expect("构造固定响应")
}
