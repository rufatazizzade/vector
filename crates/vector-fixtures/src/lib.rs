//! Local HTTP torture-test fixture server for Vector browser integration tests.
//!
//! Each [`FixtureServer`] binds to `127.0.0.1:0` so parallel tests never collide,
//! and shuts down gracefully on [`FixtureServer::shutdown`] or when dropped.

pub mod pages;

use std::net::SocketAddr;

use axum::extract::Form;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const SESSION_COOKIE_NAME: &str = "vector_session";
const SESSION_COOKIE_VALUE: &str = "demo-authenticated";
const SET_SESSION_COOKIE: &str =
    "vector_session=demo-authenticated; Path=/; HttpOnly; SameSite=Lax";
const CLEAR_SESSION_COOKIE: &str = "vector_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0";

/// Errors returned by [`FixtureServer`] lifecycle operations.
#[derive(Debug, thiserror::Error)]
pub enum FixtureError {
    /// Failed to bind the local TCP listener.
    #[error("failed to bind fixture server listener: {0}")]
    Bind(#[source] std::io::Error),

    /// Failed to read the bound local socket address.
    #[error("failed to determine fixture server local address: {0}")]
    LocalAddr(#[source] std::io::Error),

    /// The HTTP server returned an I/O error while serving requests.
    #[error("fixture server error: {0}")]
    Serve(#[source] std::io::Error),

    /// The background server task panicked or was cancelled.
    #[error("fixture server task failed: {0}")]
    Join(#[source] tokio::task::JoinError),
}

/// JSON payload returned by `/api/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    /// Service status string (always `"ok"` when healthy).
    pub status: String,
    /// Service identifier.
    pub service: String,
}

/// Running local HTTP fixture server bound to an ephemeral loopback port.
#[derive(Debug)]
pub struct FixtureServer {
    base_url: String,
    local_addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<Result<(), std::io::Error>>>,
}

impl FixtureServer {
    /// Start a new fixture server bound to `127.0.0.1:0`.
    pub async fn start() -> Result<Self, FixtureError> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(FixtureError::Bind)?;
        let local_addr = listener.local_addr().map_err(FixtureError::LocalAddr)?;
        let base_url = format!("http://{local_addr}");
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        let app = router();
        let task = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                })
                .await
        });

        tracing::debug!(%base_url, "started vector fixture server");

        Ok(Self {
            base_url,
            local_addr,
            shutdown_tx: Some(shutdown_tx),
            task: Some(task),
        })
    }

    /// Base URL of the running server (for example, `http://127.0.0.1:54321`).
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Bound socket address of the running server.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Build a full URL for the given path relative to [`Self::base_url`].
    pub fn url(&self, path: &str) -> String {
        if path.starts_with('/') {
            format!("{}{path}", self.base_url)
        } else {
            format!("{}/{path}", self.base_url)
        }
    }

    /// Gracefully shut down the fixture server and wait for its background task to exit.
    pub async fn shutdown(mut self) -> Result<(), FixtureError> {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            let result = task.await.map_err(FixtureError::Join)?;
            result.map_err(FixtureError::Serve)?;
        }
        tracing::debug!(base_url = %self.base_url, "stopped vector fixture server");
        Ok(())
    }
}

impl Drop for FixtureServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Build the Axum [`Router`] containing all fixture routes.
pub fn router() -> Router {
    Router::new()
        .route("/", get(index))
        .route("/checkout", get(checkout))
        .route("/delayed", get(delayed))
        .route("/overlay", get(overlay))
        .route("/shadow", get(shadow))
        .route("/iframe", get(iframe_parent))
        .route("/iframe-child", get(iframe_child))
        .route("/spa", get(spa))
        .route("/auth/login", get(login_get).post(login_post))
        .route("/auth/dashboard", get(dashboard))
        .route("/auth/logout", get(logout))
        .route("/api/health", get(health))
}

async fn index() -> Html<&'static str> {
    Html(pages::INDEX_HTML)
}

async fn checkout() -> Html<&'static str> {
    Html(pages::CHECKOUT_HTML)
}

async fn delayed() -> Html<&'static str> {
    Html(pages::DELAYED_HTML)
}

async fn overlay() -> Html<&'static str> {
    Html(pages::OVERLAY_HTML)
}

async fn shadow() -> Html<&'static str> {
    Html(pages::SHADOW_HTML)
}

async fn iframe_parent() -> Html<&'static str> {
    Html(pages::IFRAME_PARENT_HTML)
}

async fn iframe_child() -> Html<&'static str> {
    Html(pages::IFRAME_CHILD_HTML)
}

async fn spa() -> Html<&'static str> {
    Html(pages::SPA_HTML)
}

async fn login_get() -> Html<String> {
    Html(pages::login_html(None))
}

#[derive(Debug, Deserialize)]
struct LoginForm {
    email: String,
    password: String,
}

async fn login_post(Form(form): Form<LoginForm>) -> Response {
    let email = form.email.trim();
    if email.is_empty() || !email.contains('@') || form.password.is_empty() {
        return (
            StatusCode::UNAUTHORIZED,
            Html(pages::login_html(Some(
                "Please enter a valid email address and non-empty password.",
            ))),
        )
            .into_response();
    }

    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        HeaderValue::from_static(SET_SESSION_COOKIE),
    );
    (headers, Redirect::to("/auth/dashboard")).into_response()
}

async fn dashboard(headers: HeaderMap) -> Response {
    if !has_valid_session(&headers) {
        return Redirect::to("/auth/login").into_response();
    }
    Html(pages::DASHBOARD_HTML).into_response()
}

async fn logout() -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        HeaderValue::from_static(CLEAR_SESSION_COOKIE),
    );
    (headers, Redirect::to("/auth/login")).into_response()
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        service: "vector-fixtures".to_string(),
    })
}

fn has_valid_session(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|cookie_header| cookie_header.split(';'))
        .any(|pair| {
            matches!(
                pair.trim().split_once('='),
                Some((SESSION_COOKIE_NAME, SESSION_COOKIE_VALUE))
            )
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    #[derive(Debug)]
    struct RawResponse {
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    }

    impl RawResponse {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        }
    }

    async fn http_request(
        addr: SocketAddr,
        method: &str,
        path: &str,
        extra_headers: &[(&str, &str)],
        body: Option<&str>,
    ) -> RawResponse {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
        for (k, v) in extra_headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        if let Some(payload) = body {
            req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
            req.push_str("\r\n");
            req.push_str(payload);
        } else {
            req.push_str("\r\n");
        }
        stream.write_all(req.as_bytes()).await.unwrap();

        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        let raw = String::from_utf8(buf).unwrap();
        let (head, resp_body) = raw.split_once("\r\n\r\n").unwrap();
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap();
        let status: u16 = status_line
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let headers = lines
            .filter_map(|line| {
                line.split_once(':')
                    .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            })
            .collect();

        RawResponse {
            status,
            headers,
            body: resp_body.to_string(),
        }
    }

    #[tokio::test]
    async fn server_starts_on_ephemeral_port_and_builds_urls() {
        let server_a = FixtureServer::start().await.unwrap();
        let server_b = FixtureServer::start().await.unwrap();

        assert_ne!(server_a.local_addr().port(), server_b.local_addr().port());
        assert!(server_a.base_url().starts_with("http://127.0.0.1:"));
        assert_eq!(
            server_a.url("/checkout"),
            format!("{}/checkout", server_a.base_url())
        );
        assert_eq!(
            server_a.url("checkout"),
            format!("{}/checkout", server_a.base_url())
        );

        server_a.shutdown().await.unwrap();
        server_b.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn index_links_all_fixture_routes() {
        let server = FixtureServer::start().await.unwrap();
        let resp = http_request(server.local_addr(), "GET", "/", &[], None).await;

        assert_eq!(resp.status, 200);
        for route in [
            "/checkout",
            "/delayed",
            "/overlay",
            "/shadow",
            "/iframe",
            "/spa",
            "/auth/login",
            "/api/health",
        ] {
            assert!(resp.body.contains(route), "missing link to {route}");
        }

        server.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn fixture_pages_contain_expected_elements() {
        let server = FixtureServer::start().await.unwrap();
        let addr = server.local_addr();

        let checkout = http_request(addr, "GET", "/checkout", &[], None).await;
        assert_eq!(checkout.status, 200);
        assert!(checkout.body.contains("work-email"));
        assert!(checkout.body.contains("disabled"));
        assert!(checkout.body.contains("Order summary"));
        assert!(checkout.body.contains("Terms of Service"));
        assert!(checkout.body.contains("Privacy Policy"));

        let delayed = http_request(addr, "GET", "/delayed", &[], None).await;
        assert_eq!(delayed.status, 200);
        assert!(delayed.body.contains("300"));
        assert!(delayed.body.contains("slide-in"));
        assert!(delayed.body.contains("delayed-btn"));

        let overlay = http_request(addr, "GET", "/overlay", &[], None).await;
        assert_eq!(overlay.status, 200);
        assert!(overlay.body.contains("overlay-backdrop"));
        assert!(overlay.body.contains("dismiss-overlay"));
        assert!(overlay.body.contains("target-btn"));

        let shadow = http_request(addr, "GET", "/shadow", &[], None).await;
        assert_eq!(shadow.status, 200);
        assert!(shadow.body.contains(r#"attachShadow({ mode: "open" })"#));
        assert!(shadow.body.contains("shadow-name"));
        assert!(shadow.body.contains("shadow-submit"));

        let iframe = http_request(addr, "GET", "/iframe", &[], None).await;
        assert_eq!(iframe.status, 200);
        assert!(iframe.body.contains(r#"src="/iframe-child""#));

        let child = http_request(addr, "GET", "/iframe-child", &[], None).await;
        assert_eq!(child.status, 200);
        assert!(child.body.contains("iframe-form"));
        assert!(child.body.contains("iframe-email"));

        let spa = http_request(addr, "GET", "/spa", &[], None).await;
        assert_eq!(spa.status, 200);
        assert!(spa.body.contains("pushState"));
        assert!(spa.body.contains("overview"));
        assert!(spa.body.contains("settings"));
        assert!(spa.body.contains("activity"));

        server.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn cookie_auth_flow_protects_dashboard() {
        let server = FixtureServer::start().await.unwrap();
        let addr = server.local_addr();

        // Unauthenticated dashboard access redirects to login.
        let unauth = http_request(addr, "GET", "/auth/dashboard", &[], None).await;
        assert_eq!(unauth.status, 303);
        assert_eq!(unauth.header("location"), Some("/auth/login"));

        // Invalid cookie value still redirects.
        let bad_cookie = http_request(
            addr,
            "GET",
            "/auth/dashboard",
            &[("Cookie", "vector_session=wrong-value")],
            None,
        )
        .await;
        assert_eq!(bad_cookie.status, 303);
        assert_eq!(bad_cookie.header("location"), Some("/auth/login"));

        // Invalid login returns 401.
        let bad_login = http_request(
            addr,
            "POST",
            "/auth/login",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            Some("email=invalid&password="),
        )
        .await;
        assert_eq!(bad_login.status, 401);
        assert!(bad_login.body.contains("login-error"));

        // Valid login sets cookie and redirects to dashboard.
        let login = http_request(
            addr,
            "POST",
            "/auth/login",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            Some("email=demo%40vector.local&password=vector-demo"),
        )
        .await;
        assert_eq!(login.status, 303);
        assert_eq!(login.header("location"), Some("/auth/dashboard"));
        let set_cookie = login.header("set-cookie").unwrap();
        assert!(set_cookie.contains("vector_session=demo-authenticated"));

        // Dashboard succeeds with valid session cookie.
        let dashboard = http_request(
            addr,
            "GET",
            "/auth/dashboard",
            &[("Cookie", "other=1; vector_session=demo-authenticated")],
            None,
        )
        .await;
        assert_eq!(dashboard.status, 200);
        assert!(dashboard.body.contains("Authenticated Dashboard"));

        // Logout clears cookie and redirects to login.
        let logout = http_request(addr, "GET", "/auth/logout", &[], None).await;
        assert_eq!(logout.status, 303);
        assert_eq!(logout.header("location"), Some("/auth/login"));
        assert!(logout.header("set-cookie").unwrap().contains("Max-Age=0"));

        server.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn health_endpoint_returns_json() {
        let server = FixtureServer::start().await.unwrap();
        let resp = http_request(server.local_addr(), "GET", "/api/health", &[], None).await;

        assert_eq!(resp.status, 200);
        assert!(resp
            .header("content-type")
            .unwrap()
            .contains("application/json"));
        let payload: HealthResponse = serde_json::from_str(&resp.body).unwrap();
        assert_eq!(
            payload,
            HealthResponse {
                status: "ok".to_string(),
                service: "vector-fixtures".to_string(),
            }
        );

        server.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn drop_stops_server_gracefully() {
        let server = FixtureServer::start().await.unwrap();
        let addr = server.local_addr();
        drop(server);

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(TcpStream::connect(addr).await.is_err());
    }
}
