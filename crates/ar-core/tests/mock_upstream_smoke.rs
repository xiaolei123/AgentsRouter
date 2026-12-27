#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 模拟上游自身的冒烟测试：确认剧本按设定返回。

mod support;

use std::time::Duration;

use reqwest::StatusCode;
use serde_json::json;
use support::mock_upstream::{MockUpstream, SseFrame, Step};

#[tokio::test]
async fn json_script_sets_status_and_body() {
    let mock = MockUpstream::start().await;
    mock.enqueue(
        "/v1/chat/completions",
        [
            Step::error(429, "rate limited", "rate_limit_exceeded"),
            Step::json(
                200,
                json!({ "error": { "message": "余额不足", "type": "insufficient_quota" } }),
            ),
        ],
    );
    let client = reqwest::Client::new();

    let first = client
        .post(mock.url("/v1/chat/completions"))
        .json(&json!({ "model": "m", "messages": [] }))
        .header("authorization", "Bearer vendor-key")
        .send()
        .await
        .expect("发送请求");
    assert_eq!(first.status(), StatusCode::TOO_MANY_REQUESTS);
    let body: serde_json::Value = first.json().await.expect("解析 JSON");
    assert_eq!(body["error"]["message"], "rate limited");

    let second = client
        .post(mock.url("/v1/chat/completions"))
        .json(&json!({ "model": "m" }))
        .send()
        .await
        .expect("发送请求");
    assert_eq!(second.status(), StatusCode::OK);
    let body: serde_json::Value = second.json().await.expect("解析 JSON");
    assert_eq!(body["error"]["type"], "insufficient_quota");

    let requests = mock.requests_for("/v1/chat/completions");
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].header("authorization"), Some("Bearer vendor-key"));
    assert_eq!(requests[0].json().expect("请求体是 JSON")["model"], "m");
    assert_eq!(mock.hit_count(), 2);
}

#[tokio::test]
async fn sse_script_streams_frames_in_order() {
    let mock = MockUpstream::start().await;
    mock.enqueue(
        "/v1/messages",
        [Step::sse(vec![
            SseFrame::event("message_start", "{\"type\":\"message_start\"}"),
            SseFrame::comment("ping").after(Duration::from_millis(20)),
            SseFrame::event("content_block_delta", "{\"delta\":{\"text\":\"你好\"}}")
                .after(Duration::from_millis(20)),
            SseFrame::event("message_stop", "{\"type\":\"message_stop\"}"),
        ])],
    );
    let client = reqwest::Client::new();

    let response = client
        .post(mock.url("/v1/messages"))
        .json(&json!({ "model": "m", "stream": true }))
        .send()
        .await
        .expect("发送请求");
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .expect("有 content-type")
        .to_str()
        .expect("content-type 可解码");
    assert!(content_type.starts_with("text/event-stream"));
    let text = response.text().await.expect("读取流");
    let expected = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\"}\n",
        "\n",
        ": ping\n",
        "\n",
        "event: content_block_delta\n",
        "data: {\"delta\":{\"text\":\"你好\"}}\n",
        "\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n",
        "\n",
    );
    assert_eq!(text, expected);
}

#[tokio::test]
async fn sticky_then_default_then_fallback() {
    let mock = MockUpstream::start().await;
    mock.enqueue("/a", [Step::json(201, json!({ "n": 1 }))])
        .always("/a", Step::json(202, json!({ "n": 2 })))
        .enqueue_default([Step::json(203, json!({ "n": 3 }))]);
    let client = reqwest::Client::new();

    let status = |path: &str| {
        let client = client.clone();
        let url = mock.url(path);
        async move { client.get(url).send().await.expect("发送请求").status().as_u16() }
    };

    assert_eq!(status("/a").await, 201);
    assert_eq!(status("/a").await, 202, "剧本用完后走固定剧本");
    assert_eq!(status("/b").await, 203, "没有专属剧本的路径走默认队列");
    assert_eq!(status("/b").await, 200, "默认队列也用完后回退 200");
}

#[tokio::test]
async fn hang_disconnect_and_stall() {
    let mock = MockUpstream::start().await;
    mock.enqueue("/hang", [Step::Hang { duration: Duration::from_millis(50) }])
        .enqueue("/drop", [Step::Disconnect])
        .always("/stall", Step::Stall);
    let client =
        reqwest::Client::builder().timeout(Duration::from_secs(3)).build().expect("构造客户端");

    let hung = client.post(mock.url("/hang")).send().await.expect("收到响应头");
    assert_eq!(hung.status(), StatusCode::OK);
    let err = hung.text().await.expect_err("挂起后应断开");
    assert!(err.is_decode() || err.is_request(), "实际错误: {err:?}");

    // 立即断开：hyper 可能在响应头刷出之前就放弃连接，客户端要么收不到响应头，要么读体失败；
    // 也允许把断连读成空体（连接已关闭、没有任何数据）。
    match client.post(mock.url("/drop")).send().await {
        Ok(response) => {
            let closed_cleanly = response.text().await.map(|body| body.is_empty()).unwrap_or(true);
            assert!(closed_cleanly, "应立即断开且不应收到任何内容");
        }
        Err(err) => assert!(err.is_request(), "实际错误: {err:?}"),
    }

    let stalled = client.post(mock.url("/stall")).send().await.expect("收到响应头");
    let err = stalled.text().await.expect_err("停滞应触发客户端超时");
    assert!(err.is_timeout(), "实际错误: {err:?}");
}
