//! Local listener the browser extension talks to. Loopback only, token required.
use crate::model::{Link, NewJob};
use crate::Manager;
use axum::extract::{Path, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use std::sync::Arc;

async fn guard(State(m): State<Arc<Manager>>, request: Request, next: Next) -> Response {
    let s = m.settings();
    let h = request.headers();
    let text = |n: header::HeaderName| h.get(n).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    // Host check defeats DNS rebinding; Origin check keeps web pages out.
    let host = text(header::HOST);
    let port = s.bridge_port;
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let origin = text(header::ORIGIN);
    if !(origin.is_empty() || origin.starts_with("chrome-extension://") || origin.starts_with("moz-extension://")) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let token = h.get("x-tributary-token").and_then(|v| v.to_str().ok()).unwrap_or("");
    if token != s.token {
        return (StatusCode::UNAUTHORIZED, "Wrong pairing code.").into_response();
    }
    m.saw_extension();
    next.run(request).await
}

async fn ping() -> impl IntoResponse {
    Json(json!({ "app": "tributary" }))
}

async fn add(State(m): State<Arc<Manager>>, Json(job): Json<NewJob>) -> Response {
    // The extension may not choose where files are written.
    match m.add_from_browser(NewJob { dir: None, ..job }) {
        Ok(id) => Json(json!({ "id": id })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

async fn wanted(State(m): State<Arc<Manager>>) -> impl IntoResponse {
    let list: Vec<_> = m
        .needs_link()
        .into_iter()
        .map(|j| json!({ "id": j.id, "url": j.link.url, "referer": j.link.referer, "filename": j.filename, "total": j.total, "media": j.media }))
        .collect();
    Json(list)
}

async fn refresh(State(m): State<Arc<Manager>>, Path(id): Path<u64>, Json(link): Json<Link>) -> Response {
    match m.replace_link(id, link).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (StatusCode::CONFLICT, e.to_string()).into_response(),
    }
}

pub async fn serve(manager: Arc<Manager>) {
    let port = manager.settings().bridge_port;
    let app = Router::new()
        .route("/ping", get(ping))
        .route("/add", post(add))
        .route("/wanted", get(wanted))
        .route("/refresh/{id}", post(refresh))
        .layer(middleware::from_fn_with_state(manager.clone(), guard))
        .with_state(manager.clone());
    let result = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => axum::serve(l, app).await,
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        manager.set_bridge_error(format!("The browser connection could not start on port {port}: {e}"));
    }
}
