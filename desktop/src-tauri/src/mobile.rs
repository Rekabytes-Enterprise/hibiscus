//! Opt-in, loopback-only companion transport. Android reaches it through adb reverse.
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HOST, ORIGIN};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use tokio::sync::oneshot;
use tokio::task::JoinSet;

const PORT: u16 = 18473;
const HOST_ADDRESS: &str = "127.0.0.1:18473";
const MAX_BODY: usize = 24 * 1024;
const MAX_PROMPT: usize = 4000;
const STALE: Duration = Duration::from_secs(6);

#[derive(Default)]
pub struct Companion(Mutex<Option<Share>>);

struct Share {
    id: String,
    state: Arc<Mutex<Mailbox>>,
    stop: oneshot::Sender<()>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    workspace: String,
    title: String,
    model: Option<Model>,
    codex: Option<bool>,
    running: bool,
    queued: usize,
    items: Vec<Item>,
    diff: Option<Diff>,
}

#[derive(Serialize, Deserialize)]
struct Model {
    provider: String,
    id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Item {
    User {
        text: String,
    },
    Assistant {
        text: String,
    },
    Tool {
        name: String,
        running: bool,
        error: bool,
    },
    Notice {
        text: String,
        error: bool,
    },
}

#[derive(Serialize, Deserialize)]
struct Diff {
    text: String,
    truncated: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Queue,
    Steer,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Prompt { text: String, mode: Mode },
    Stop,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    id: String,
    action: Action,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Receipt {
    Pending,
    Accepted,
    Rejected { message: &'static str },
}

struct Mailbox {
    code: Option<String>,
    expires: Instant,
    token: Option<String>,
    snapshot: Snapshot,
    commands: VecDeque<Command>,
    in_flight: Option<String>,
    receipts: HashMap<String, Receipt>,
    updated: Instant,
    revoked: bool,
}

#[derive(Serialize)]
pub struct Pairing {
    id: String,
    code: String,
}

fn random_hex<const N: usize>() -> String {
    let bytes: [u8; N] = rand::random();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[tauri::command]
pub fn mobile_start(
    state: tauri::State<'_, Companion>,
    snapshot: Snapshot,
) -> Result<Pairing, String> {
    let mut shared = state.0.lock().unwrap();
    if shared.is_some() {
        return Err("Stop the current mobile share first.".into());
    }
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT))
        .map_err(|e| format!("Could not open the mobile connection: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let id = random_hex::<16>();
    let code = random_hex::<8>();
    let now = Instant::now();
    let mailbox = Arc::new(Mutex::new(Mailbox {
        code: Some(code.clone()),
        expires: now + Duration::from_secs(600),
        token: None,
        snapshot,
        commands: VecDeque::new(),
        in_flight: None,
        receipts: HashMap::new(),
        updated: now,
        revoked: false,
    }));
    let (stop, stopped) = oneshot::channel();
    tauri::async_runtime::spawn(serve(listener, mailbox.clone(), stopped));
    *shared = Some(Share {
        id: id.clone(),
        state: mailbox,
        stop,
    });
    Ok(Pairing { id, code })
}

#[tauri::command]
pub fn mobile_tick(
    state: tauri::State<'_, Companion>,
    id: String,
    snapshot: Snapshot,
) -> Result<Option<Command>, String> {
    let shared = state.0.lock().unwrap();
    let share = shared
        .as_ref()
        .filter(|share| share.id == id)
        .ok_or("Mobile sharing ended.")?;
    let mut mailbox = share.state.lock().unwrap();
    mailbox.snapshot = snapshot;
    mailbox.updated = Instant::now();
    if mailbox.in_flight.is_some() {
        return Ok(None);
    }
    let command = mailbox.commands.pop_front();
    mailbox.in_flight = command.as_ref().map(|command| command.id.clone());
    Ok(command)
}

#[tauri::command]
pub fn mobile_resolve(
    state: tauri::State<'_, Companion>,
    id: String,
    command: String,
    accepted: bool,
) {
    let shared = state.0.lock().unwrap();
    if let Some(share) = shared.as_ref().filter(|share| share.id == id) {
        let mut mailbox = share.state.lock().unwrap();
        if mailbox.in_flight.as_deref() == Some(command.as_str()) {
            mailbox.in_flight = None;
            mailbox.receipts.insert(
                command,
                if accepted {
                    Receipt::Accepted
                } else {
                    Receipt::Rejected {
                        message: "The desktop could not accept this action. Check the shared chat.",
                    }
                },
            );
        }
    }
}

#[tauri::command]
pub fn mobile_stop(state: tauri::State<'_, Companion>, id: String) {
    state.revoke(Some(&id));
}

impl Companion {
    pub fn revoke(&self, id: Option<&str>) {
        let mut shared = self.0.lock().unwrap();
        if shared
            .as_ref()
            .is_some_and(|share| id.is_none_or(|id| share.id == id))
        {
            if let Some(share) = shared.take() {
                share.state.lock().unwrap().revoked = true;
                let _ = share.stop.send(());
            }
        }
    }

    pub fn while_shared<T>(
        &self,
        id: &str,
        send: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let shared = self.0.lock().unwrap();
        if !shared.as_ref().is_some_and(|share| share.id == id) {
            return Err("Mobile sharing ended.".into());
        }
        send()
    }
}

async fn serve(
    listener: TcpListener,
    state: Arc<Mutex<Mailbox>>,
    mut stopped: oneshot::Receiver<()>,
) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    let mut peers = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut stopped => return,
            _ = peers.join_next(), if !peers.is_empty() => {}
            connection = listener.accept(), if peers.len() < 16 => {
                let Ok((socket, _)) = connection else { return };
                let state = state.clone();
                peers.spawn(async move {
                    let connection = hyper::server::conn::http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(3))
                        .max_buf_size(16 * 1024)
                        .keep_alive(false)
                        .serve_connection(TokioIo::new(socket), service_fn(move |r| handle(r, state.clone())));
                    let _ = tokio::time::timeout(Duration::from_secs(5), connection).await;
                });
            }
        }
    }
}

fn reply(status: StatusCode, data: &Value) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(data.to_string())));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, "application/json".parse().unwrap());
    response
        .headers_mut()
        .insert(CACHE_CONTROL, "no-store".parse().unwrap());
    response
}

fn error(status: StatusCode, message: &str) -> Response<Full<Bytes>> {
    reply(status, &json!({ "error": message }))
}

fn is_secret(value: &str, expected: Option<&str>) -> bool {
    expected.is_some_and(|expected| bool::from(value.as_bytes().ct_eq(expected.as_bytes())))
}

fn authorized(request: &Request<Incoming>, mailbox: &Mailbox) -> bool {
    !mailbox.revoked
        && request
            .headers()
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .is_some_and(|value| is_secret(value, mailbox.token.as_deref()))
}

async fn body<T: serde::de::DeserializeOwned>(request: Request<Incoming>) -> Option<T> {
    let bytes = Limited::new(request.into_body(), MAX_BODY)
        .collect()
        .await
        .ok()?
        .to_bytes();
    serde_json::from_slice(&bytes).ok()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairCode {
    code: String,
}

async fn handle(
    request: Request<Incoming>,
    state: Arc<Mutex<Mailbox>>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    if request
        .headers()
        .get(HOST)
        .and_then(|host| host.to_str().ok())
        != Some(HOST_ADDRESS)
        || request.headers().contains_key(ORIGIN)
    {
        return Ok(error(
            StatusCode::FORBIDDEN,
            "Connect with the Hibiscus Android app.",
        ));
    }
    if request.method() == Method::POST && request.uri().path() == "/v1/pair" {
        let Some(request) = body::<PairCode>(request).await else {
            return Ok(error(StatusCode::BAD_REQUEST, "Invalid pairing request."));
        };
        let mut mailbox = state.lock().unwrap();
        if mailbox.revoked
            || Instant::now() >= mailbox.expires
            || !is_secret(&request.code, mailbox.code.as_deref())
        {
            return Ok(error(
                StatusCode::UNAUTHORIZED,
                "Invalid or expired code. Start a new share on desktop.",
            ));
        }
        if mailbox.updated.elapsed() > STALE {
            return Ok(error(
                StatusCode::SERVICE_UNAVAILABLE,
                "The shared chat is offline.",
            ));
        }
        let token = random_hex::<32>();
        mailbox.code.take();
        mailbox.token = Some(token.clone());
        return Ok(reply(StatusCode::OK, &json!({ "token": token })));
    }
    {
        let mailbox = state.lock().unwrap();
        if !authorized(&request, &mailbox) {
            return Ok(error(StatusCode::UNAUTHORIZED, "Pair again on desktop."));
        }
    }

    let response = match (request.method(), request.uri().path()) {
        (&Method::GET, "/v1/chat") => {
            let mailbox = state.lock().unwrap();
            if mailbox.revoked || mailbox.updated.elapsed() > STALE {
                return Ok(error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "The shared chat is offline.",
                ));
            }
            let receipt = request
                .uri()
                .query()
                .and_then(|query| query.strip_prefix("receipt="))
                .and_then(|id| mailbox.receipts.get(id));
            reply(
                StatusCode::OK,
                &json!({ "chat": mailbox.snapshot, "receipt": receipt }),
            )
        }
        (&Method::POST, "/v1/actions") => {
            let Some(command) = body::<Command>(request).await else {
                return Ok(error(StatusCode::BAD_REQUEST, "Invalid action."));
            };
            submit(&mut state.lock().unwrap(), command)
        }
        _ => error(StatusCode::NOT_FOUND, "Unknown companion endpoint."),
    };
    Ok(response)
}

fn submit(mailbox: &mut Mailbox, command: Command) -> Response<Full<Bytes>> {
    let valid_id = command.id.len() == 32 && command.id.bytes().all(|c| c.is_ascii_hexdigit());
    let valid_text = match &command.action {
        Action::Prompt { text, .. } => !text.trim().is_empty() && text.len() <= MAX_PROMPT,
        Action::Stop => true,
    };
    if !valid_id || !valid_text {
        return error(
            StatusCode::BAD_REQUEST,
            "Invalid action or message too long.",
        );
    }
    if mailbox.revoked {
        return error(StatusCode::UNAUTHORIZED, "Pair again on desktop.");
    }
    if let Some(receipt) = mailbox.receipts.get(&command.id) {
        return reply(StatusCode::OK, &json!(receipt));
    }
    if mailbox.updated.elapsed() > STALE {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "The shared chat is offline.",
        );
    }
    if mailbox.receipts.len() >= 1024 {
        return error(StatusCode::CONFLICT, "Start a new share on desktop.");
    }
    if mailbox.commands.len() >= 8 {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Desktop is still accepting actions. Try again shortly.",
        );
    }
    mailbox
        .receipts
        .insert(command.id.clone(), Receipt::Pending);
    mailbox.commands.push_back(command);
    reply(StatusCode::ACCEPTED, &json!(Receipt::Pending))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn exchange(
        port: u16,
        method: &str,
        path: &str,
        token: &str,
        body: &str,
    ) -> (u16, Value) {
        let mut socket = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let authorization = if token.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {token}\r\n")
        };
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {HOST_ADDRESS}\r\n{authorization}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut buffer = Vec::new();
        socket.read_to_end(&mut buffer).await.unwrap();
        let response = String::from_utf8(buffer).unwrap();
        let (header, body) = response.split_once("\r\n\r\n").unwrap();
        (
            header.split_whitespace().nth(1).unwrap().parse().unwrap(),
            serde_json::from_str(body).unwrap(),
        )
    }

    #[test]
    fn shares_only_after_pairing_and_deduplicates_action_delivery() {
        tauri::async_runtime::block_on(async {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let (stop, stopped) = oneshot::channel();
            let (code, now) = ("a55e2ed521db13d9", Instant::now());
            let mailbox = Arc::new(Mutex::new(Mailbox {
                code: Some(code.into()),
                expires: now + Duration::from_secs(60),
                token: None,
                snapshot: Snapshot {
                    workspace: "fixture".into(),
                    title: "Shared chat".into(),
                    model: Some(Model {
                        provider: "openai-codex".into(),
                        id: "fixture-codex".into(),
                    }),
                    codex: Some(true),
                    running: true,
                    queued: 0,
                    items: vec![],
                    diff: None,
                },
                commands: VecDeque::new(),
                in_flight: None,
                receipts: HashMap::new(),
                updated: now,
                revoked: false,
            }));
            let server = tokio::spawn(serve(listener, mailbox.clone(), stopped));
            assert_eq!(exchange(port, "GET", "/v1/chat", "", "").await.0, 401);
            assert_eq!(
                exchange(port, "POST", "/v1/pair", "", r#"{"code":"wrong"}"#)
                    .await
                    .0,
                401
            );
            let pair_body = json!({ "code": code }).to_string();
            let pair = exchange(port, "POST", "/v1/pair", "", &pair_body).await;
            assert_eq!(pair.0, 200);
            let token = pair.1["token"].as_str().unwrap();
            assert_eq!(token.len(), 64);
            assert_eq!(
                exchange(port, "POST", "/v1/pair", "", &pair_body).await.0,
                401
            );

            let state = exchange(port, "GET", "/v1/chat", token, "").await.1;
            assert_eq!(state["chat"]["codex"], true);
            assert_eq!(state["chat"]["model"]["id"], "fixture-codex");
            assert_eq!(state["receipt"], Value::Null);
            assert_eq!(
                exchange(
                    port,
                    "POST",
                    "/v1/actions",
                    token,
                    r#"{"action":{"kind":"shell"}}"#
                )
                .await
                .0,
                400
            );
            let id = "c41467663e8e4ad1a56c804f7cbda7b6";
            let command = json!({ "id": id, "action": { "kind": "prompt", "mode": "steer", "text": "From Android" } }).to_string();
            assert_eq!(
                exchange(port, "POST", "/v1/actions", token, &command)
                    .await
                    .0,
                202
            );
            assert_eq!(
                exchange(port, "POST", "/v1/actions", token, &command)
                    .await
                    .1["status"],
                "pending"
            );
            {
                let mut state = mailbox.lock().unwrap();
                assert_eq!(state.commands.len(), 1);
                assert!(matches!(
                    state.commands.pop_front().unwrap().action,
                    Action::Prompt {
                        mode: Mode::Steer,
                        ..
                    }
                ));
                state.receipts.insert(id.into(), Receipt::Accepted);
            }
            let path = format!("/v1/chat?receipt={id}");
            assert_eq!(
                exchange(port, "GET", &path, token, "").await.1["receipt"]["status"],
                "accepted"
            );
            assert_eq!(
                exchange(port, "POST", "/v1/actions", token, &command)
                    .await
                    .1["status"],
                "accepted"
            );
            assert!(mailbox.lock().unwrap().commands.is_empty());
            mailbox.lock().unwrap().revoked = true;
            assert_eq!(exchange(port, "GET", "/v1/chat", token, "").await.0, 401);
            stop.send(()).unwrap();
            server.await.unwrap();
        });
    }
}
