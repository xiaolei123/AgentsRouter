//! 测试用的本地 HTTP 代理：接收绝对地址形式（`GET http://host/path`）的请求并转发。
//!
//! 只用于明文 HTTP 目标（测试里的模拟上游都在本机回环上）；请求按普通 HTTP
//! 代理方式走，不处理 CONNECT 隧道。

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use axum::{
    body::{to_bytes, Body},
    extract::{Request, State},
    response::Response,
    routing::any,
    Router,
};
use http::header::{HeaderName, HeaderValue};

/// 模拟代理的句柄。
#[derive(Clone)]
pub struct MockProxy {
    addr: SocketAddr,
    hits: Arc<AtomicUsize>,
}

impl MockProxy {
    /// 在随机端口启动。
    pub async fn start() -> Self {
        let listener =
            tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.expect("绑定随机端口");
        let addr = listener.local_addr().expect("读取监听地址");
        let hits = Arc::new(AtomicUsize::new(0));
        let app = Router::new().fallback(any(handle)).with_state(Arc::clone(&hits));
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { addr, hits }
    }

    /// 代理地址，形如 `http://127.0.0.1:12345`。
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// 经过代理的请求数。
    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

async fn handle(State(hits): State<Arc<AtomicUsize>>, request: Request) -> Response {
    hits.fetch_add(1, Ordering::SeqCst);
    let (parts, body) = request.into_parts();
    let absolute = parts.uri.scheme_str().is_some();
    if !absolute {
        return Response::builder()
            .status(400)
            .body(Body::from("这不是发给代理的绝对地址请求（客户端没有走代理）"))
            .expect("构造响应");
    }
    let target = parts.uri.to_string();
    let bytes = to_bytes(body, 64 << 20).await.unwrap_or_default();
    let client = reqwest::Client::builder().no_proxy().build().expect("构造转发客户端");
    let Ok(method) = reqwest::Method::from_bytes(parts.method.as_str().as_bytes()) else {
        return Response::builder().status(400).body(Body::from("bad method")).expect("构造响应");
    };
    let mut builder = client.request(method, &target).body(bytes.to_vec());
    for (name, value) in parts.headers.iter() {
        let name = name.as_str().to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "host" | "proxy-connection" | "connection" | "content-length" | "accept-encoding"
        ) {
            continue;
        }
        builder = builder.header(&name, value.as_bytes());
    }
    match builder.send().await {
        Ok(response) => {
            let status = response.status();
            let headers = response.headers().clone();
            let body = response.bytes().await.unwrap_or_default();
            let mut out = Response::builder().status(status);
            for (name, value) in headers.iter() {
                if name.as_str().eq_ignore_ascii_case("content-length")
                    || name.as_str().eq_ignore_ascii_case("transfer-encoding")
                {
                    continue;
                }
                if let (Ok(name), Ok(value)) = (
                    HeaderName::from_bytes(name.as_str().as_bytes()),
                    HeaderValue::from_bytes(value.as_bytes()),
                ) {
                    out = out.header(name, value);
                }
            }
            out.body(Body::from(body)).expect("构造响应")
        }
        Err(error) => Response::builder()
            .status(502)
            .body(Body::from(format!("proxy forward error: {error}")))
            .expect("构造响应"),
    }
}
