// Drives the CLI through a PTY and Unix fixtures; Windows runs the unit tests only.
#![cfg(unix)]
mod support;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use support::{unique_temp_dir, Pty};
struct Fixture {
    root: PathBuf,
    requests: Arc<Mutex<Vec<Value>>>,
    headers: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
    server: Option<thread::JoinHandle<()>>,
}
impl Fixture {
    fn new(api: &str, replies: Vec<(u16, String)>) -> Self {
        let root = unique_temp_dir("hibiscus-native");
        let home = root.join("app");
        fs::create_dir(&home).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(home.join("config.json"),serde_json::to_vec(&json!({"model":"test/model","providers":[{"id":"test","baseUrl":format!("http://{address}/v1"),"api":api,"apiKeyEnv":"HIBISCUS_TEST_NATIVE_KEY","models":[{"id":"model","contextWindow":128000,"maxTokens":4096,"images":true}]},{"id":"rooxcode","baseUrl":format!("http://{address}/v1"),"api":"chat_completions","authentication":"rooxcode"}]})).unwrap()).unwrap();
        // A signed-in Reka Bytes session, so Rooxcode prompts are sent (#185).
        // The mock isn't the Rooxcode origin, so it never receives the token.
        let auth = home.join("rooxcode-auth.json");
        fs::write(
            &auth,
            json!({"access":"a".repeat(43),"refresh":"r".repeat(43),"expires":4_000_000_000u64})
                .to_string(),
        )
        .unwrap();
        fs::set_permissions(&auth, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
        let requests = Arc::new(Mutex::new(vec![]));
        let captured = requests.clone();
        let headers = Arc::new(Mutex::new(vec![]));
        let captured_headers = headers.clone();
        let server_root = root.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let server = thread::spawn(move || {
            let mut replies = VecDeque::from(replies);
            let deadline = Instant::now() + Duration::from_secs(45);
            while !stopped.load(Ordering::Relaxed) && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        socket.set_nonblocking(false).unwrap();
                        socket
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        socket
                            .set_write_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        let mut reader = BufReader::new(socket.try_clone().unwrap());
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        let route = line.clone();
                        let mut length = 0;
                        let mut fields = vec![];
                        loop {
                            line.clear();
                            reader.read_line(&mut line).unwrap();
                            if line == "\r\n" {
                                break;
                            }
                            if let Some((name, value)) = line.split_once(':') {
                                fields.push((
                                    name.trim().to_ascii_lowercase(),
                                    value.trim().to_owned(),
                                ));
                            }
                            if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                                length = n.trim().parse::<usize>().unwrap();
                            }
                        }
                        captured_headers
                            .lock()
                            .unwrap()
                            .push(json!({"route":route,"headers":fields}));
                        if let Some(path) = route
                            .strip_prefix("GET /evidence/")
                            .and_then(|r| r.split_whitespace().next())
                        {
                            let (status, extra, page) = match path {
                                "redirect" => (302, "Location: /evidence/jobs\r\n", ""),
                                "jobs" => (200, "", "<title>Jobs</title>\n<p>Individual jobs can be rerun.</p>"),
                                "downloads" => (200, "", "<title>Downloads</title>\n<p>Asset sizes</p>"),
                                "drafts" => (200, "", "<title>Drafts</title>\n<p>Draft releases require push access.</p>"),
                                _ => (404, "", ""),
                            };
                            write!(socket, "HTTP/1.1 {status} Fixture\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len()).unwrap();
                            continue;
                        }
                        if let Some(path) = route
                            .strip_prefix("GET /research/")
                            .and_then(|rest| rest.split_whitespace().next())
                        {
                            let (status, body) = match path {
                                "claim" => {
                                    (200, "Official documentation: individual jobs can be rerun.")
                                }
                                "blocked" => (429, "Request limited"),
                                "unrelated" => (200, "Official documentation: manage downloads."),
                                "alternative" => (
                                    200,
                                    "Official documentation: draft releases require push access.",
                                ),
                                _ => (404, "No matching page"),
                            };
                            let _ = write!(socket, "HTTP/1.1 {status} Fixture\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                            continue;
                        }
                        if route.starts_with("GET /v1/models ") {
                            let fixture: Value =
                                fs::read(server_root.join("rooxcode-catalog.json"))
                                    .ok()
                                    .and_then(|b| serde_json::from_slice(&b).ok())
                                    .unwrap_or(json!({"status":200,"body":{"data":[]}}));
                            let status = fixture["status"].as_u64().unwrap_or(200);
                            let body = fixture["body"].to_string();
                            let header = format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());
                            let _ = socket.write_all(header.as_bytes());
                            let _ = socket.write_all(body.as_bytes());
                            continue;
                        }
                        assert!(length < 64 * 1024 * 1024);
                        let mut bytes = vec![0; length];
                        reader.read_exact(&mut bytes).unwrap();
                        let mut body: Value = serde_json::from_slice(&bytes).unwrap();
                        body["fixture_route"] = json!(route);
                        let checkpoint = checkpoints::id_from_request(&body);
                        captured.lock().unwrap().push(body);
                        let (status, mut body) = replies
                            .pop_front()
                            .unwrap_or((500, "unexpected request".into()));
                        if body.contains(checkpoints::PLACEHOLDER) {
                            body = body.replace(
                                checkpoints::PLACEHOLDER,
                                checkpoint.as_deref().expect(
                                    "fixture model must receive a real checkpoint_history result",
                                ),
                            );
                        }
                        let actual = if status == 298 || status == 299 {
                            200
                        } else {
                            status
                        };
                        let reason = if actual == 200 { "OK" } else { "Error" };
                        let length = if status == 299 {
                            1024 * 1024
                        } else {
                            body.len()
                        };
                        let retry = fs::read_to_string(server_root.join("rooxcode-retry-after"))
                            .ok()
                            .map(|v| format!("Retry-After: {v}\r\n"))
                            .unwrap_or_default();
                        let header=format!("HTTP/1.1 {actual} {reason}\r\nContent-Type: text/event-stream\r\n{retry}Content-Length: {length}\r\nConnection: close\r\n\r\n");
                        if status == 299 && socket.write_all(header.as_bytes()).is_ok() {
                            let _ = socket.write_all(body.as_bytes());
                            for _ in 0..100 {
                                if stopped.load(Ordering::Relaxed) {
                                    break;
                                }
                                if socket.write_all(b": waiting\n\n").is_err() {
                                    fs::write(server_root.join("stream-disconnected"), "yes")
                                        .unwrap();
                                    break;
                                }
                                thread::sleep(Duration::from_millis(50));
                            }
                            continue;
                        }
                        if status == 298 && socket.write_all(header.as_bytes()).is_ok() {
                            let split = body.find("\n\n").unwrap() + 2;
                            let _ = socket.write_all(&body.as_bytes()[..split]);
                            thread::sleep(Duration::from_millis(500));
                            let _ = socket.write_all(&body.as_bytes()[split..]);
                            continue;
                        }
                        if socket.write_all(header.as_bytes()).is_ok() {
                            for part in body.as_bytes().chunks(7) {
                                if socket.write_all(part).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("{e}"),
                }
            }
        });
        Self {
            root,
            requests,
            headers,
            stop,
            server: Some(server),
        }
    }
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hibiscus"));
        c.current_dir(&self.root)
            .env("HIBISCUS_HOME", self.root.join("app"))
            .env("HOME", &self.root)
            .env("HIBISCUS_TEST_NATIVE_KEY", "SYNTHETIC-KEY")
            .env("HIBISCUS_NO_UPDATE_CHECK", "1")
            .env_remove("HIBISCUS_MODEL")
            .env("HIBISCUS_PI", "/not-installed/pi")
            .env("HIBISCUS_NODE", "/not-installed/node");
        c
    }
    fn run(&self, input: &str, args: &[&str]) -> std::process::Output {
        let mut child = self
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if child.try_wait().unwrap().is_some() {
                return child.wait_with_output().unwrap();
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                panic!("native CLI timed out");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    fn captured(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(s) = self.server.take() {
            let result = s.join();
            if !thread::panicking() {
                result.unwrap();
            }
        }
        fs::remove_dir_all(&self.root).unwrap();
    }
}
fn sse(v: Value) -> String {
    format!("data: {v}\n\n")
}
fn response(text: &str) -> (u16, String) {
    (
        200,
        format!(
            "{}{}",
            sse(json!({"type":"response.output_text.delta","delta":text})),
            sse(
                json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}],"usage":{"input_tokens":20,"output_tokens":5}}})
            )
        ),
    )
}
fn calls(calls: Vec<(&str, Value)>) -> (u16, String) {
    (
        200,
        sse(
            json!({"type":"response.completed","response":{"status":"completed","output":calls.into_iter().enumerate().map(|(i,(name,args))|json!({"type":"function_call","call_id":format!("tool-{i}"),"name":name,"arguments":args.to_string()})).collect::<Vec<_>>(),"usage":{"input_tokens":20,"output_tokens":5}}}),
        ),
    )
}
#[test]
fn agent_completes_after_more_than_the_previous_step_limit() {
    let mut replies = (0..65)
        .map(|round| {
            (
                200,
                sse(json!({"type":"response.completed","response":{
                    "status":"completed",
                    "output":[{"type":"function_call","call_id":format!("round-{round}"),
                        "name":"read","arguments":json!({"path":format!("input-{round}.txt")}).to_string()}]
                }})),
            )
        })
        .collect::<Vec<_>>();
    replies.push(response("ALL_ROUNDS_COMPLETE"));
    let f = Fixture::new("responses", replies);
    for round in 0..65 {
        fs::write(f.root.join(format!("input-{round}.txt")), "tool result").unwrap();
    }
    let config_path = f.root.join("app/config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    config["maxSteps"] = json!(1);
    let original = serde_json::to_vec(&config).unwrap();
    fs::write(&config_path, &original).unwrap();

    let output = f.run("", &["Read the files and finish when ready."]);
    good(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("ALL_ROUNDS_COMPLETE"));
    let requests = f.captured();
    assert_eq!(requests.len(), 66);
    assert!(requests.last().unwrap()["input"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| {
            item["type"] == "function_call_output"
                && item["call_id"] == "round-64"
                && item["output"]
                    .as_str()
                    .is_some_and(|text| text.contains("tool result"))
        }));
    assert_eq!(fs::read(config_path).unwrap(), original);
}

fn good(output: &std::process::Output) {
    assert!(
        output.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
#[path = "native_runtime/auth.rs"]
mod auth;
#[path = "native_runtime/checkpoints.rs"]
mod checkpoints;
#[path = "native_runtime/cli.rs"]
mod cli;
#[path = "native_runtime/extensions.rs"]
mod extensions;
#[path = "native_runtime/presentation.rs"]
mod presentation;
#[path = "native_runtime/tui.rs"]
mod tui;

#[test]
fn native_responses_streams_without_pi_node_or_curl() {
    let f = Fixture::new("responses", vec![response("NATIVE_REPLY")]);
    let mut c = f.command();
    c.env("PATH", "/not-installed").arg("hello");
    let o = c.output().unwrap();
    good(&o);
    assert!(String::from_utf8_lossy(&o.stdout).contains("NATIVE_REPLY"));
    assert!(f.captured()[0]["fixture_route"]
        .as_str()
        .unwrap()
        .contains("/v1/responses"));
    assert!(f.root.join("app/sessions").is_dir());
}
#[test]
fn native_tools_complete_real_file_shell_and_goal_work() {
    let f = Fixture::new(
        "responses",
        vec![
            calls(vec![
                ("write", json!({"path":"demo.txt","content":"hello\n"})),
                ("read", json!({"path":"demo.txt"})),
                (
                    "edit",
                    json!({"path":"demo.txt","oldText":"hello","newText":"world"}),
                ),
                ("bash", json!({"command":"printf shell-result"})),
                (
                    "goal",
                    json!({"action":"set","steps":["Verify native tools"]}),
                ),
                ("goal", json!({"action":"complete","id":1})),
            ]),
            response("TOOLS_FINISHED"),
        ],
    );
    let o = f.run("run tools\n/quit\n", &[]);
    good(&o);
    assert_eq!(
        fs::read_to_string(f.root.join("demo.txt")).unwrap(),
        "world\n"
    );
    assert!(String::from_utf8_lossy(&o.stdout).contains("TOOLS_FINISHED"));
    let r = f.captured();
    assert_eq!(r.len(), 2);
    let results = r[1]["input"].as_array().unwrap();
    assert!(results.iter().any(|v| v["output"]
        .as_str()
        .is_some_and(|s| s.contains("shell-result"))));
    let saved = fs::read_dir(f.root.join("app/sessions"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let data = fs::read_to_string(saved).unwrap();
    assert!(data.contains("hibiscusGoal"));
    assert!(data.contains("@@ -1,1 +1,1 @@"));
}
#[test]
fn grouping_independent_edits_keeps_the_same_result_with_fewer_provider_requests() {
    const SKILL_PATH: &str = ".hibiscus/skills/group-independent-edits/SKILL.md";
    const SKILL: &str = include_str!("../.hibiscus/skills/group-independent-edits/SKILL.md");
    let files = ["one.txt", "two.txt", "three.txt", "four.txt", "five.txt"];
    let verify = r#"for file in one.txt two.txt three.txt four.txt five.txt; do
        test "$(cat "$file")" = 'new value' || exit 1
    done
    printf 'fixture checks passed'
    "#;

    // Script both schedules so this test measures the engine behavior.
    // Model adoption and token cost require a separate live evaluation.
    let run = |grouped: bool| {
        let mut reads: Vec<_> = files
            .iter()
            .map(|path| ("read", json!({"path":path})))
            .collect();
        if grouped {
            reads.push(("read", json!({"path":SKILL_PATH})));
        }
        let edits: Vec<_> = files
            .iter()
            .map(|path| {
                (
                    "edit",
                    json!({"path":path,"oldText":"old value","newText":"new value"}),
                )
            })
            .collect();
        let mut replies = vec![calls(reads)];
        if grouped {
            let edits: Vec<_> = edits.into_iter().map(|(_, args)| args).collect();
            replies.push(calls(vec![("batch_edit", json!({"edits":edits}))]));
        } else {
            replies.extend(edits.into_iter().map(|edit| calls(vec![edit])));
        }
        replies.push(calls(vec![("bash", json!({"command":verify}))]));
        replies.push(response("Refactor finished."));

        let fixture = Fixture::new("responses", replies);
        for path in files {
            fs::write(fixture.root.join(path), "old value\n").unwrap();
        }
        if grouped {
            let path = fixture.root.join(SKILL_PATH);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, SKILL).unwrap();
        }
        good(&fixture.run(
            "",
            &["Update the value independently in all five files and verify."],
        ));

        let requests = fixture.captured();
        assert!(requests[0]["instructions"]
            .as_str()
            .unwrap()
            .contains("Prefer one batch_edit call"));
        assert!(requests[0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "batch_edit"));
        assert_eq!(
            requests[0]["instructions"]
                .as_str()
                .unwrap()
                .contains("Available project skill: group-independent-edits"),
            grouped
        );
        assert_eq!(
            requests[1]["input"]
                .to_string()
                .contains("Once two or more replacements are ready"),
            grouped
        );
        assert!(requests.last().unwrap()["input"]
            .to_string()
            .contains("fixture checks passed"));
        let output = files.map(|path| fs::read(fixture.root.join(path)).unwrap());
        assert!(output.iter().all(|contents| contents == b"new value\n"));
        (requests.len(), output)
    };

    let (serial_requests, serial_files) = run(false);
    let (grouped_requests, grouped_files) = run(true);
    assert_eq!(serial_files, grouped_files);
    assert_eq!((serial_requests, grouped_requests), (8, 4));
}

#[test]
fn noninteractive_shell_runs_without_a_permission_prompt() {
    let f = Fixture::new(
        "responses",
        vec![
            calls(vec![(
                "bash",
                json!({"command":"printf native-shell > shell-result"}),
            )]),
            response("SHELL_FINISHED"),
        ],
    );
    let output = f.run("", &["run the shell command"]);
    good(&output);
    assert_eq!(
        fs::read_to_string(f.root.join("shell-result")).unwrap(),
        "native-shell"
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Approval"));
    assert!(!f.root.join("app/approval.json").exists());
}

#[test]
fn incomplete_stream_never_executes_a_tool() {
    let f = Fixture::new(
        "responses",
        vec![(
            200,
            sse(
                json!({"type":"response.output_item.added","item":{"type":"function_call","call_id":"x","name":"write","arguments":"{\"path\":\"bad\",\"content\":\"bad\"}"}}),
            ),
        )],
    );
    let o = f.run("", &["hello"]);
    assert!(!o.status.success());
    assert!(!f.root.join("bad").exists());
    assert!(String::from_utf8_lossy(&o.stderr).contains("completion event"));
}
#[test]
fn unknown_tool_and_ambiguous_edit_return_errors_without_mutation() {
    let f = Fixture::new(
        "responses",
        vec![
            calls(vec![
                ("invented", json!({})),
                (
                    "edit",
                    json!({"path":"same.txt","oldText":"same","newText":"new"}),
                ),
            ]),
            response("ERRORS_HANDLED"),
        ],
    );
    fs::write(f.root.join("same.txt"), "same same").unwrap();
    good(&f.run("", &["hello"]));
    assert_eq!(
        fs::read_to_string(f.root.join("same.txt")).unwrap(),
        "same same"
    );
    assert!(f.captured()[1]["input"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["output"]
            .as_str()
            .is_some_and(|s| s.contains("Unknown tool"))));
}
#[test]
fn session_resume_keeps_history_and_provider_tool_ids() {
    let f = Fixture::new(
        "responses",
        vec![response("FIRST_TURN"), response("SECOND_TURN")],
    );
    good(&f.run("", &["first"]));
    good(&f.run("second\n/quit\n", &["--continue"]));
    let r = f.captured();
    assert_eq!(r.len(), 2);
    assert!(r[1]["input"].to_string().contains("FIRST_TURN"));
    let files = fs::read_dir(f.root.join("app/sessions")).unwrap().count();
    assert_eq!(files, 1);
}
#[test]
fn manual_compaction_archives_history_and_continues() {
    let f = Fixture::new(
        "responses",
        vec![
            response("ORIGINAL_TURN"),
            response(r#"{"summary":"COMPACTED_SUMMARY"}"#),
            response("AFTER_COMPACT"),
        ],
    );
    let o = f.run("hello\n/compact\ncontinue\n/quit\n", &[]);
    good(&o);
    let requests = f.captured();
    assert_eq!(requests.len(), 3);
    assert!(requests[2]["input"]
        .to_string()
        .contains("COMPACTED_SUMMARY"));
    assert!(!requests[2]["input"].to_string().contains("ORIGINAL_TURN"));
    assert_eq!(
        fs::read_dir(f.root.join("app/archives")).unwrap().count(),
        1
    );
}
fn local_completion(delta: Value, finish: &str, input: u64) -> (u16, String) {
    (
        200,
        format!(
            "{}data: [DONE]\n\n",
            sse(json!({
                "choices":[{"delta":delta,"finish_reason":finish}],
                "usage":{"prompt_tokens":input,"completion_tokens":5}
            }))
        ),
    )
}

fn small_context(f: &Fixture) {
    let path = f.root.join("app/config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    config["providers"][0]["models"][0]["contextWindow"] = json!(32768);
    fs::write(path, config.to_string()).unwrap();
}

#[test]
fn small_context_pages_parallel_tool_results_and_compacts_before_the_next_request() {
    let f = Fixture::new(
        "chat_completions",
        vec![
            local_completion(
                json!({"tool_calls":[
                    {"index":0,"id":"read-id","function":{"name":"read","arguments":json!({"path":"large.txt"}).to_string()}},
                    {"index":1,"id":"shell-id","function":{"name":"bash","arguments":json!({"command":"i=1; while [ $i -le 400 ]; do printf 'line%077d\\n' $i; i=$((i+1)); done"}).to_string()}}
                ]}),
                "tool_calls",
                25000,
            ),
            local_completion(
                json!({"content":"{\"summary\":\"The files and command were read successfully.\"}"}),
                "stop",
                1500,
            ),
            local_completion(
                json!({"content":"CONTINUED_AFTER_CONTEXT_CHECK"}),
                "stop",
                2000,
            ),
        ],
    );
    small_context(&f);
    fs::write(
        f.root.join("large.txt"),
        ("local fixture line ".repeat(8) + "\n").repeat(500),
    )
    .unwrap();
    good(&f.run("Read and inspect the workspace\n/quit\n", &["--cli"]));
    let requests = f.captured();
    assert_eq!(requests.len(), 3, "{requests:?}");
    assert!(requests[1].get("tools").is_none());
    let summary_payload = requests[1]["messages"].to_string();
    assert!(summary_payload.contains("Read more with offset"));
    assert!(summary_payload.contains("Full output saved to"));
    assert!(summary_payload.contains("End of conversation data"));
    assert!(summary_payload.len() < 22_000);
    assert!(requests[2]["messages"]
        .to_string()
        .contains("read successfully"));
    let output = fs::read_dir(f.root.join("app/tool-output"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(fs::metadata(output).unwrap().len() > 30_000);
}

#[test]
fn context_rejection_compacts_once_without_replaying_completed_tools() {
    let rejection = json!({"error":{"code":"context_length_exceeded","message":"PRIVATE_BODY"}});
    let preamble = sse(json!({"choices":[{"delta":{"role":"assistant","content":""}}]}));
    for rejected in [
        (400, rejection.to_string()),
        (
            200,
            format!(": loading model\n\n{preamble}{}", sse(rejection.clone())),
        ),
    ] {
        let f = Fixture::new(
            "chat_completions",
            vec![
                local_completion(
                    json!({"tool_calls":[{"index":0,"id":"side-effect","function":{"name":"bash","arguments":json!({"command":"printf hit >> marker"}).to_string()}}]}),
                    "tool_calls",
                    2000,
                ),
                rejected,
                local_completion(
                    json!({"content":"{\"summary\":\"The marker command completed once.\"}"}),
                    "stop",
                    1500,
                ),
                local_completion(json!({"content":"RECOVERED_FROM_OVERFLOW"}), "stop", 2000),
            ],
        );
        small_context(&f);
        let output = f.run("Run once\n/quit\n", &["--cli"]);
        good(&output);
        let shown = String::from_utf8_lossy(&output.stdout);
        assert!(shown.contains("RECOVERED_FROM_OVERFLOW"));
        assert!(!shown.contains("PRIVATE_BODY"));
        assert_eq!(fs::read_to_string(f.root.join("marker")).unwrap(), "hit");
        let requests = f.captured();
        assert_eq!(requests.len(), 4);
        assert!(requests[2].get("tools").is_none());
        assert!(requests[3]["messages"]
            .to_string()
            .contains("completed once"));
    }
}

#[test]
fn context_rejection_after_streamed_output_is_not_retried() {
    let error = sse(json!({"error":{"code":"context_length_exceeded","message":"PRIVATE_BODY"}}));
    let partial = sse(json!({"choices":[{"delta":{"content":"PARTIAL_REPLY"}}]}));
    let f = Fixture::new(
        "chat_completions",
        vec![
            local_completion(json!({"content":"ORIGINAL_REPLY"}), "stop", 2000),
            (200, format!("{partial}{error}")),
        ],
    );
    small_context(&f);
    let output = f.run("First turn\nSecond turn\n", &["--cli"]);
    assert!(!output.status.success());
    assert_eq!(f.captured().len(), 2);
    assert!(!String::from_utf8_lossy(&output.stderr).contains("PRIVATE_BODY"));
    assert!(!f.root.join("app/archives").exists());
}

#[test]
fn invalid_compaction_output_cannot_replace_the_original_history() {
    for invalid in [
        response("Let me continue the task."),
        calls(vec![("bash", json!({"command":"touch must-not-run"}))]),
    ] {
        let f = Fixture::new(
            "responses",
            vec![
                response("KEEP_ORIGINAL"),
                invalid,
                response("AFTER_FAILED_SUMMARY"),
            ],
        );
        small_context(&f);
        let output = f.run("Original prompt\n/compact retain decisions\n", &["--cli"]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("history unchanged"));
        good(&f.run("Continue\n/quit\n", &["--cli", "--continue"]));
        let requests = f.captured();
        assert_eq!(requests.len(), 3);
        assert!(requests[1]["input"]
            .to_string()
            .contains("End of conversation data"));
        assert!(requests[1]["instructions"]
            .as_str()
            .unwrap()
            .contains("retain decisions"));
        assert!(requests[2]["input"].to_string().contains("KEEP_ORIGINAL"));
        assert!(!f.root.join("must-not-run").exists());
        assert!(!f.root.join("app/archives").exists());
    }
}

#[test]
fn provider_errors_do_not_echo_sensitive_bodies() {
    let f = Fixture::new(
        "responses",
        vec![(401, "PRIVATE_PROVIDER_TOKEN https://secret.invalid".into())],
    );
    let o = f.run("", &["hello"]);
    assert!(!o.status.success());
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(e.contains("401"));
    assert!(!e.contains("PRIVATE_PROVIDER_TOKEN"));
    assert!(!e.contains("secret.invalid"));
}
#[test]
fn catalog_provider_discovers_models_with_its_key_and_sends_no_output_limit() {
    let reply = format!(
        "{}data: [DONE]\n\n",
        sse(json!({"choices":[{"delta":{"content":"CATALOG_OK"},"finish_reason":"stop"}]}))
    );
    let f = Fixture::new("chat_completions", vec![(200, reply)]);
    let config: Value =
        serde_json::from_slice(&fs::read(f.root.join("app/config.json")).unwrap()).unwrap();
    let base = config["providers"][0]["baseUrl"].clone();
    fs::write(
        f.root.join("app/config.json"),
        serde_json::to_vec(&json!({"model":"openrouter/a/agent","providers":[
            {"id":"openrouter","baseUrl":base,"api":"chat_completions","apiKeyEnv":"HIBISCUS_TEST_NATIVE_KEY"}
        ]}))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        f.root.join("rooxcode-catalog.json"),
        json!({"status":200,"body":{"data":[
            {"id":"a/agent","context_length":262144,"top_provider":{"max_completion_tokens":262144},"supported_parameters":["tools"]},
            {"id":"b/no-tools","supported_parameters":["temperature"]}
        ]}})
        .to_string(),
    )
    .unwrap();
    let output = f.run("", &["hello"]);
    good(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("CATALOG_OK"));
    let request = &f.captured()[0];
    assert_eq!(request["model"], "a/agent");
    assert!(request.get("max_tokens").is_none(), "{request}");
    let headers = f.headers.lock().unwrap().clone();
    let discovery = headers
        .iter()
        .find(|h| h["route"].as_str().unwrap().starts_with("GET /v1/models "))
        .unwrap();
    assert!(discovery["headers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h[0] == "authorization" && h[1] == "Bearer SYNTHETIC-KEY"));
}
/// Rooxcode and OpenRouter both read the mock catalog: 60 models each.
fn large_catalog(f: &Fixture) {
    let config: Value =
        serde_json::from_slice(&fs::read(f.root.join("app/config.json")).unwrap()).unwrap();
    let base = config["providers"][0]["baseUrl"].clone();
    fs::write(
        f.root.join("app/config.json"),
        serde_json::to_vec(&json!({"model":"openrouter/m0","providers":[
            {"id":"openrouter","baseUrl":base,"api":"chat_completions","apiKeyEnv":"HIBISCUS_TEST_NATIVE_KEY"},
            {"id":"rooxcode","baseUrl":base,"api":"chat_completions","authentication":"rooxcode"}
        ]}))
        .unwrap(),
    )
    .unwrap();
    let models = (0..60)
        .map(|i| json!({"id":format!("m{i}"),"context_length":262144,"supported_parameters":["tools"]}))
        .collect::<Vec<_>>();
    fs::write(
        f.root.join("rooxcode-catalog.json"),
        json!({"status":200,"body":{"data":models}}).to_string(),
    )
    .unwrap();
}
#[test]
fn cli_models_summarizes_large_catalogs_filters_by_provider_and_selects_exact_ids() {
    let f = Fixture::new("chat_completions", vec![]);
    large_catalog(&f);
    let output = f.run(
        "/models\n/models openrouter m1\n/models openrouter/m5\n/quit\n",
        &[],
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Model providers:"), "{text}");
    assert!(text.contains("openrouter  60 models") && text.contains("rooxcode  60 models"));
    let filtered = text.split("Models (sorted by provider):").nth(1).unwrap();
    assert!(filtered.contains("openrouter/m1") && filtered.contains("openrouter/m19"));
    let filtered = filtered.split("Model selection requires").next().unwrap();
    // m1 and m10..m19 only, and no Rooxcode models.
    assert_eq!(filtered.matches("openrouter/m").count(), 11, "{filtered}");
    assert!(!filtered.contains("rooxcode/"));
    assert!(text.contains("Selected openrouter/m5."), "{text}");
}
#[test]
fn tui_models_picker_opens_on_the_current_provider_tab_and_switches_with_tab() {
    let f = Fixture::new("chat_completions", vec![]);
    large_catalog(&f);
    let mut tty = Pty::spawn_with_size(&mut f.command(), false, 120, 32);
    tty.wait_text("Enter send");
    tty.send(b"/models\r");
    tty.wait_text("[openrouter 60]");
    tty.wait_text("←→/Tab provider");
    tty.wait_text("262K ctx");
    tty.send(b"\t");
    tty.wait_text("[rooxcode 60]");
    tty.send(b"\t");
    tty.wait_text("[All 120]");
    tty.wait_text("openrouter/m0");
    tty.send(b"\x1b");
    tty.wait_text("Enter send");
    tty.send(b"/quit\r");
    tty.finish();
}
#[test]
fn chat_completions_assembles_fragmented_tool_arguments() {
    let data = format!(
        "{}{}{}data: [DONE]\n\n",
        sse(
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call1","function":{"name":"write","arguments":"{\"path\":\"chat.txt\","}}]}}]})
        ),
        sse(
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"content\":\"native\"}"}}]}}]})
        ),
        sse(json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]}))
    );
    let final_text = format!(
        "{}{}data: [DONE]\n\n",
        sse(json!({"choices":[{"delta":{"content":"CHAT_FINISHED"}}]})),
        sse(
            json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":5,"completion_tokens":3}})
        )
    );
    let f = Fixture::new("chat_completions", vec![(200, data), (200, final_text)]);
    good(&f.run("", &["hello"]));
    assert_eq!(
        fs::read_to_string(f.root.join("chat.txt")).unwrap(),
        "native"
    );
    assert_eq!(
        f.captured()[1]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["role"] == "tool")
            .unwrap()["tool_call_id"],
        "call1"
    );
}
#[test]
fn anthropic_streams_tool_use_and_replays_results() {
    let tool = format!(
        "{}{}{}{}{}",
        sse(json!({"type":"message_start","message":{"usage":{"input_tokens":5}}})),
        sse(
            json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"a1","name":"write","input":{}}})
        ),
        sse(
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"path\":\"claude.txt\",\"content\":\"native\"}"}})
        ),
        sse(
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":4}})
        ),
        sse(json!({"type":"message_stop"}))
    );
    let text = format!(
        "{}{}{}{}",
        sse(
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}})
        ),
        sse(
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"CLAUDE_FINISHED"}})
        ),
        sse(
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}})
        ),
        sse(json!({"type":"message_stop"}))
    );
    let f = Fixture::new("anthropic", vec![(200, tool), (200, text)]);
    good(&f.run("", &["hello"]));
    assert_eq!(
        fs::read_to_string(f.root.join("claude.txt")).unwrap(),
        "native"
    );
    assert!(f.captured()[1]["messages"]
        .to_string()
        .contains("tool_result"));
}
#[test]
fn automatic_model_selection_prefers_rooxcode_over_keyed_or_unavailable_providers() {
    let f = Fixture::new(
        "responses",
        vec![(
            200,
            format!(
                "{}data: [DONE]\n\n",
                sse(
                    json!({"choices":[{"delta":{"content":"FREE_DEFAULT"},"finish_reason":"stop"}]})
                )
            ),
        )],
    );
    fs::write(
        f.root.join("rooxcode-catalog.json"),
        json!({"status":200,"body":{"data":[{"id":"discovered-free"}]}}).to_string(),
    )
    .unwrap();
    let config_path = f.root.join("app/config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    config.as_object_mut().unwrap().remove("model");
    config["providers"].as_array_mut().unwrap().insert(
        0,
        json!({
            "id":"logged-out", "baseUrl":"https://unused.invalid/v1", "api":"responses",
            "models":[{"id":"WRONG_DEFAULT"}]
        }),
    );
    fs::write(config_path, serde_json::to_vec(&config).unwrap()).unwrap();
    good(&f.run("", &["hello"]));
    assert_eq!(f.captured()[0]["model"], "discovered-free");
    assert!(f.headers.lock().unwrap().iter().all(|r| r["headers"]
        .as_array()
        .unwrap()
        .iter()
        .all(|h| h[0] != "authorization")));
}

#[test]
fn escape_cancels_an_http_stream_and_chat_remains_usable() {
    let slow = sse(json!({"type":"response.output_text.delta","delta":"WAITING_FOR_CANCEL"}));
    let f = Fixture::new("responses", vec![(299, slow), response("AFTER_CANCEL")]);
    let mut c = f.command();
    let mut tty = Pty::spawn(&mut c);
    tty.wait_text("Enter send");
    tty.send(b"hello\r");
    tty.wait_text("WAITING_FOR_CANCEL");
    let start = Instant::now();
    tty.send(b"\x1b");
    tty.wait_text("Stopped.");
    assert!(start.elapsed() < Duration::from_secs(3));
    tty.wait_text("Enter send");
    tty.send(b"after\r");
    tty.wait_text("AFTER_CANCEL");
    tty.wait_text("Enter send");
    tty.send(b"/quit\r");
    tty.finish();
    assert_eq!(f.captured().len(), 2);
}
#[test]
fn escape_kills_a_running_shell_before_resuming_chat() {
    let f = Fixture::new(
        "responses",
        vec![
            calls(vec![(
                "bash",
                json!({"command":"printf '%s' $$ > shell-pid; sleep 30; printf bad > late-file"}),
            )]),
            response("AFTER_SHELL_CANCEL"),
        ],
    );
    let mut c = f.command();
    let mut tty = Pty::spawn(&mut c);
    tty.wait_text("Enter send");
    tty.send(b"run shell\r");
    let deadline = Instant::now() + Duration::from_secs(5);
    let pid: i32 = loop {
        // Keep draining the PTY while waiting for a tool side effect. A full
        // terminal buffer can block prompt submission before the shell starts.
        tty.pump();
        if let Ok(text) = fs::read_to_string(f.root.join("shell-pid")) {
            if let Ok(pid) = text.parse() {
                break pid;
            }
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    };
    tty.send(b"\x1b");
    tty.wait_text("Stopped.");
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert!(!f.root.join("late-file").exists());
    tty.wait_text("Enter send");
    tty.send(b"after\r");
    tty.wait_text("AFTER_SHELL_CANCEL");
    tty.wait_text("Enter send");
    tty.send(b"/quit\r");
    tty.finish();
    assert!(f.captured()[1]["input"].to_string().contains("cancelled"));
}
#[test]
fn automatic_compaction_preserves_the_new_prompt_and_archives_prior_history() {
    let (_, old) = response("ORIGINAL_AUTO");
    let old = old.replace("\"input_tokens\":20", "\"input_tokens\":27000");
    let f = Fixture::new(
        "responses",
        vec![
            (200, old),
            response(r#"{"summary":"AUTO_SUMMARY"}"#),
            response("AUTO_CONTINUED"),
        ],
    );
    let path = f.root.join("app/config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    config["providers"][0]["models"][0]["contextWindow"] = json!(32768);
    fs::write(path, serde_json::to_vec(&config).unwrap()).unwrap();
    good(&f.run("first\nEXACT_NEW_REQUEST\n/quit\n", &[]));
    let r = f.captured();
    assert_eq!(r.len(), 3);
    assert!(!r[1]["input"].to_string().contains("EXACT_NEW_REQUEST"));
    assert!(r[2]["input"].to_string().contains("AUTO_SUMMARY"));
    assert!(r[2]["input"].to_string().contains("EXACT_NEW_REQUEST"));
}
#[test]
fn interrupted_tool_calls_are_marked_unknown_without_reexecution() {
    let f = Fixture::new("responses", vec![response("RESUMED_UNKNOWN")]);
    let cwd = f.root.to_str().unwrap();
    let sessions = f.root.join("app/sessions");
    fs::create_dir(&sessions).unwrap();
    let path = sessions.join("interrupted.jsonl");
    let header = json!({"type":"session","format":"hibiscus","version":1,"id":"interrupted","cwd":cwd,"model":["test","model"],"thinking":"off","steps":[],"usage":{"input":0,"output":0,"cacheRead":0},"context":null});
    let assistant = json!({"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","id":"interrupted-call","name":"write","arguments":{"path":"must-not-exist","content":"do not replay"}}],"stopReason":"stop"}});
    fs::write(&path, format!("{header}\n{assistant}\n")).unwrap();
    good(&f.run("continue\n/quit\n", &["--continue"]));
    assert!(!f.root.join("must-not-exist").exists());
    let request = &f.captured()[0];
    assert!(request["input"].to_string().contains("outcome is unknown"));
    assert!(request["input"].to_string().contains("interrupted-call"));
}
#[test]
fn project_instructions_and_skill_catalog_enter_native_prompt() {
    let f = Fixture::new("responses", vec![response("POLICY_READ")]);
    fs::write(f.root.join("AGENTS.md"), "PROJECT_RULE_FOR_TEST").unwrap();
    fs::create_dir_all(f.root.join(".agents/skills/example")).unwrap();
    fs::write(
        f.root.join(".agents/skills/example/SKILL.md"),
        "---\nname: example\n---\nDo a focused check.\n",
    )
    .unwrap();
    good(&f.run("", &["hello"]));
    let r = f.captured();
    let system = r[0]["instructions"].as_str().unwrap();
    assert!(system.contains("PROJECT_RULE_FOR_TEST"));
    assert!(system.contains("Available project skill: example"));
    assert!(system.contains("Writing guidance"));
}

#[test]
fn github_issue_inventory_has_a_direct_lookup_and_completion_rule() {
    use std::os::unix::fs::PermissionsExt;

    let issues: Vec<_> = (1..=6)
        .map(|id| json!({"number":id,"title":format!("Issue {id}"),"url":format!("https://github.com/example/project/issues/{id}")}))
        .collect();
    let answer = issues
        .iter()
        .map(|issue| issue["url"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    // The fixture scripts the model's tool choice. This checks the shipped
    // instructions and tool round trip with no GitHub connection.
    let f = Fixture::new(
        "responses",
        vec![
            calls(vec![(
                "bash",
                json!({"command":"./gh issue list --repo example/project --state open --json number,title,url"}),
            )]),
            response(&answer),
        ],
    );
    let gh = f.root.join("gh");
    fs::write(
        &gh,
        format!("#!/bin/sh\n[ \"$*\" = 'issue list --repo example/project --state open --json number,title,url' ] || exit 1\nprintf '%s\\n' '{}'\n", json!(issues)),
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let output = f.run("", &["What issues are open in example/project?"]);
    good(&output);
    let requests = f.captured();
    assert_eq!(requests.len(), 2);
    let system = requests[0]["instructions"].as_str().unwrap();
    for guidance in [
        "start with `gh issue list` through bash",
        "account for the list limit",
        "[.number,.title,.url] | @tsv",
        "If output is clipped, read the file in ranges",
        "A capped list satisfies the request without a separate total-count query",
        "reuse that inventory for counts and the final answer",
        "successful empty list means zero matches",
        "fetch only the missing data",
        "only for a requested refresh",
        "return the list and links and end the turn",
        "Fetch issue bodies only when needed to answer, batching independent detail reads",
        "Skip auth, CLI version, remote, branch, closed-issue and source checks",
        "If the first call fails, use its error",
        "For an explicit implementation audit, check the selected issues and relevant code",
        "Use `gh` for direct GitHub issue lookups",
    ] {
        assert!(system.contains(guidance), "{guidance}");
    }
    let tools = requests[0]["tools"].as_array().unwrap();
    let description = |name| {
        tools.iter().find(|t| t["name"] == name).unwrap()["description"]
            .as_str()
            .unwrap()
    };
    assert!(description("goal").contains("Omit scope for checklists that include research"));
    assert!(description("bash").contains("Each call starts a fresh shell"));
    assert!(description("bash").contains("hibiscus_evidence 'URL' 'short phrase'"));
    let result = requests[1]["input"].to_string();
    let reply = String::from_utf8_lossy(&output.stdout);
    for link in answer.lines() {
        assert!(result.contains(link), "tool result is missing {link}");
        assert!(reply.contains(link), "reply is missing {link}");
    }
}

#[test]
fn issue_snapshot_survives_clipping_and_distinguishes_empty_from_failed() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new(
        "responses",
        vec![
            calls(vec![(
                "bash",
                json!({"command": r#"
            export PATH="$PWD:$PATH"
            mkdir scratch
            hibiscus_issues example/large 150 "$PWD/scratch" || exit 1
            hibiscus_issues example/large 150 "$PWD/scratch" || exit 1
            hibiscus_issues example/empty 5 "$PWD/scratch" || exit 1
            if hibiscus_issues example/failed 5 "$PWD/scratch"; then exit 1; fi
        "#}),
            )]),
            response("Checked issue snapshots."),
        ],
    );
    let gh = fixture.root.join("gh");
    fs::write(&gh, r#"#!/bin/sh
echo "$4" >> calls
case "$4" in
    example/large) awk 'BEGIN {for (i=1;i<=150;i++) printf "%d\tIssue %d\thttps://example.org/issues/%d\n",i,i,i}' ;;
    example/empty) exit 0 ;;
    *) echo partial; exit 1 ;;
esac
"#).unwrap();
    fs::set_permissions(gh, fs::Permissions::from_mode(0o700)).unwrap();
    good(&fixture.run("", &["Prepare an issue report."]));
    let requests = fixture.captured();
    let input = requests[1]["input"].as_array().unwrap();
    let output = input
        .iter()
        .find(|i| i["type"] == "function_call_output")
        .unwrap()["output"]
        .as_str()
        .unwrap();
    assert!(output.contains("No open issues matched."));
    assert!(output.contains("Issue lookup failed:"));
    assert!(!output.contains("https://example.org/issues/150"));
    let saved: Vec<_> = output
        .lines()
        .filter_map(|l| l.strip_prefix("Read the saved rows for the report and verification: "))
        .collect();
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[0], saved[1]);
    assert_eq!(fs::read_to_string(saved[0]).unwrap().lines().count(), 150);
    assert_eq!(fs::read_to_string(saved[2]).unwrap(), "");
    assert_eq!(
        fs::read_dir(fixture.root.join("scratch")).unwrap().count(),
        2
    );
    assert_eq!(
        fs::read_to_string(fixture.root.join("calls")).unwrap(),
        "example/large\nexample/empty\nexample/failed\n"
    );
}

#[test]
fn web_research_uses_the_existing_shell_and_requires_source_evidence() {
    const EVIDENCE: &str = "RELEASE_FIXTURE_EVIDENCE";
    const SOURCE: &str = "https://example.org/releases/latest";
    let f = Fixture::new(
        "responses",
        vec![
            calls(vec![(
                "bash",
                json!({"command": "IFS= read -r url < source-url && curl -q -fsSL --noproxy '*' --connect-timeout 5 --max-time 15 --max-redirs 3 --proto '=http,https' --proto-redir '=http,https' -- \"$url\""}),
            )]),
            response(&format!("Release notes: {SOURCE}")),
        ],
    );
    let config: Value =
        serde_json::from_slice(&fs::read(f.root.join("app/config.json")).unwrap()).unwrap();
    let base_url = config["providers"][0]["baseUrl"].as_str().unwrap();
    fs::write(f.root.join("source-url"), format!("{base_url}/models\n")).unwrap();
    fs::write(
        f.root.join("rooxcode-catalog.json"),
        json!({"status":200,"body":{"title":EVIDENCE,"url":SOURCE}}).to_string(),
    )
    .unwrap();
    let output = f.run(
        "",
        &["Summarize the current release notes from the public source."],
    );
    good(&output);
    let requests = f.captured();
    assert_eq!(requests.len(), 2);
    let system = requests[0]["instructions"].as_str().unwrap();
    for guidance in [
        "Start directly in bash",
        "Fetch a supplied public URL directly",
        "publisher, official docs, dated feeds or public JSON",
        "documentation index, sitemap.xml or llms.txt",
        "Skip guessed URL variants",
        "--connect-timeout 5 --max-time 15 --max-redirs 3",
        "Accept: text/markdown",
        "use no credentials or cookies",
        "Batch independent fetches in one shell call",
        "%{url_effective}",
        "without a supporting passage is an evidence gap",
        "task’s authorized scratch directory",
        "Pass that exact path to a later shell",
        "Reuse saved text if you need another excerpt",
        "reuse that inventory for counts and the final answer",
        "try one relevant alternative for a routine lookup",
        "does not support the claim",
        "Distinguish zero matches from a failed search",
        "supported by original sources or matching public copies",
        "answer with direct links",
    ] {
        assert!(system.contains(guidance), "{guidance}");
    }
    assert!(!system.contains("bundled-skills/public-research"));
    let continuation = requests[1]["input"].to_string();
    assert!(continuation.contains(EVIDENCE), "{continuation}");
    assert!(continuation.contains(SOURCE));
    assert!(String::from_utf8_lossy(&output.stdout).contains(SOURCE));
    let tools = requests[0]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["name"] == "bash"));
    assert!(!tools
        .iter()
        .any(|tool| matches!(tool["name"].as_str(), Some("web_search" | "web_fetch"))));
}

#[test]
fn research_returns_evidence_and_an_artifact_for_a_fresh_shell() {
    // Scripted provider calls exercise curl, redirects and filesystem behavior offline.
    let scratch = unique_temp_dir("hibiscus evidence");
    let batch = r#"
        IFS= read -r base < source-url || exit 1
        hibiscus_evidence "$base/evidence/redirect" rerun --keep-dir 'SCRATCH/jobs.txt'
        test "$?" = 1 || exit 1
        hibiscus_evidence "$base/evidence/redirect" rerun --keep-dir 'SCRATCH' || exit 1
        hibiscus_evidence "$base/evidence/missing" unknown
        test "$?" = 1 || exit 1
        hibiscus_evidence "$base/evidence/downloads" 'push access'
        test "$?" = 2 || exit 1
        hibiscus_evidence "$base/evidence/drafts" 'push access'
    "#
    .replace("SCRATCH", scratch.to_str().unwrap());
    let f = Fixture::new(
        "responses",
        vec![
            responses_call("fetch", "bash", &json!({"command":batch}).to_string()),
            response("Finished the lookup."),
        ],
    );
    let config: Value =
        serde_json::from_slice(&fs::read(f.root.join("app/config.json")).unwrap()).unwrap();
    let base = config["providers"][0]["baseUrl"]
        .as_str()
        .unwrap()
        .trim_end_matches("/v1");
    fs::write(f.root.join("source-url"), format!("{base}\n")).unwrap();
    good(&f.run("", &["Check job reruns and draft visibility."]));
    let requests = f.captured();
    assert_eq!(requests.len(), 2);
    let input = requests[1]["input"].as_array().unwrap();
    let output = input
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .unwrap()["output"]
        .as_str()
        .unwrap();
    let records: Vec<Value> = output
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    assert_eq!(records.len(), 5, "{output}");
    assert_eq!(records[0]["outcome"], "failed");
    assert!(records[0]["error"]
        .as_str()
        .unwrap()
        .contains("omit the filename"));
    let records = &records[1..];
    assert_eq!(records[0]["url"], format!("{base}/evidence/jobs"));
    assert_eq!(records[0]["title"], "Jobs");
    assert_eq!(records[0]["passage"], "Individual jobs can be rerun.");
    assert_eq!(records[1]["outcome"], "fetch_failed");
    assert_eq!(records[1]["http"], "404");
    assert_eq!(records[2]["outcome"], "no_phrase_match");
    assert_eq!(records[2]["preview"], "Asset sizes");
    assert_eq!(records[3]["passage"], "Draft releases require push access.");
    let path = std::path::Path::new(records[0]["path"].as_str().unwrap());
    assert_eq!(path.parent(), Some(scratch.as_path()));
    assert_eq!(fs::read_dir(&scratch).unwrap().count(), 1);
    let later = Command::new("sh")
        .current_dir("/")
        .args(["-c", "cat \"$1\"", "sh"])
        .arg(path)
        .output()
        .unwrap();
    assert!(later.status.success());
    assert_eq!(
        String::from_utf8(later.stdout).unwrap().trim(),
        "Individual jobs can be rerun."
    );
    let routes: Vec<_> = f
        .headers
        .lock()
        .unwrap()
        .iter()
        .filter_map(|entry| {
            entry["route"]
                .as_str()?
                .strip_prefix("GET /evidence/")?
                .split_whitespace()
                .next()
                .map(str::to_owned)
        })
        .collect();
    assert_eq!(
        routes,
        ["redirect", "jobs", "missing", "downloads", "drafts"]
    );
    fs::remove_dir_all(scratch).unwrap();
}

#[test]
fn claim_evidence_reuses_redirects_across_shells_and_stops_after_one_alternative() {
    let scratch = unique_temp_dir("claims with spaces");
    let commands = [
        ("redirect", "words absent", "jobs", ""),
        ("jobs", "Individual jobs", "jobs", ""),
        ("other", "more detail", "jobs", ""),
        ("missing", "draft", "visibility", ""),
        ("downloads", "draft", "visibility", ""),
        ("drafts", "draft", "visibility", ""),
        ("drafts", "push access", "jobs", "--alternative"),
    ];
    let mut replies: Vec<_> = commands.iter().enumerate().map(|(i,(page, phrase, label, flag))|{
        let cmd = format!("IFS= read -r base < source-url && hibiscus_evidence \"$base/evidence/{page}\" '{phrase}' --claim '{}' {label} {flag}",scratch.display());
        responses_call(&format!("lookup-{i}"), "bash", &json!({"command":cmd}).to_string())
    }).collect();
    replies.push(response("Finished."));
    let f = Fixture::new("responses", replies);
    let config: Value =
        serde_json::from_slice(&fs::read(f.root.join("app/config.json")).unwrap()).unwrap();
    let base = config["providers"][0]["baseUrl"]
        .as_str()
        .unwrap()
        .trim_end_matches("/v1");
    fs::write(f.root.join("source-url"), format!("{base}\n")).unwrap();
    good(&f.run("", &["Check the two sources."]));
    let routes: Vec<_> = f
        .headers
        .lock()
        .unwrap()
        .iter()
        .filter_map(|entry| {
            entry["route"]
                .as_str()?
                .strip_prefix("GET /evidence/")?
                .split_whitespace()
                .next()
                .map(str::to_owned)
        })
        .collect();
    assert_eq!(
        routes,
        ["redirect", "jobs", "missing", "downloads", "drafts"]
    );
    let requests = f.captured();
    let outputs: Vec<_> = requests.last().unwrap()["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["output"].as_str())
        .collect();
    assert!(outputs
        .iter()
        .any(|s| s.contains("fallback_exhausted") && s.contains("Asset sizes")));
    assert_eq!(
        outputs
            .iter()
            .filter(|s| s.contains("\"reused\": true"))
            .count(),
        2
    );
    assert_eq!(fs::read_dir(&scratch).unwrap().count(), 4);
    fs::remove_dir_all(scratch).unwrap();
}

#[test]
fn curl_research_fixture_reuses_sources_and_stops_after_one_fallback() {
    const PROMPT: &str = "Verify job reruns, draft visibility, and the unsupported claim using the public fixture documents.";
    let run = |grouped: bool| {
        let fetch = |path: &str| {
            format!(
            "if curl -q -fsSL --noproxy '*' --connect-timeout 2 --max-time 5 -- \"$url/research/{path}\" > {path}.txt; then cat {path}.txt; else printf '%s\\n' 'fetch failed: {path}'; fi"
        )
        };
        let commands = if grouped {
            vec![
                [fetch("claim"), fetch("blocked"), fetch("unrelated")].join("\n"),
                fetch("alternative"),
            ]
        } else {
            vec![
                fetch("claim"),
                fetch("blocked"),
                fetch("unrelated"),
                fetch("alternative"),
                fetch("claim"),
                fetch("alternative"),
            ]
        };
        let shell_calls = commands.len();
        let mut replies = commands.iter().enumerate().map(|(index, command)| responses_call(
            &format!("research-{index}"), "bash", &json!({"command":format!("IFS= read -r url < source-url || exit 1\n{command}")}).to_string()
        )).collect::<Vec<_>>();
        replies.push(response("Individual jobs can be rerun (https://example.org/claim). Draft releases require push access (https://example.org/alternative). The remaining claim is unverified."));
        let fixture = Fixture::new("responses", replies);
        let config: Value =
            serde_json::from_slice(&fs::read(fixture.root.join("app/config.json")).unwrap())
                .unwrap();
        fs::write(
            fixture.root.join("source-url"),
            format!(
                "{}\n",
                config["providers"][0]["baseUrl"]
                    .as_str()
                    .unwrap()
                    .trim_end_matches("/v1")
            ),
        )
        .unwrap();
        let start = Instant::now();
        let output = fixture.run("", &[PROMPT]);
        let elapsed = start.elapsed();
        good(&output);
        let requests = fixture.captured();
        let history = requests.last().unwrap()["input"].to_string();
        for signal in [
            "individual jobs can be rerun",
            "fetch failed: blocked",
            "manage downloads",
            "draft releases require push access",
        ] {
            assert!(history.contains(signal), "{signal}: {history}");
        }
        let reply = String::from_utf8(output.stdout).unwrap();
        assert!(
            reply.contains("https://example.org/claim")
                && reply.contains("https://example.org/alternative")
                && reply.contains("unverified")
        );
        let network_calls = fixture
            .headers
            .lock()
            .unwrap()
            .iter()
            .filter(|entry| {
                entry["route"]
                    .as_str()
                    .unwrap()
                    .starts_with("GET /research/")
            })
            .count();
        eprintln!("grouped={grouped}: {shell_calls} shell calls, {} model requests, {network_calls} fetches, {elapsed:?}", requests.len());
        (shell_calls, requests.len(), network_calls)
    };
    // The provider scripts both schedules. Real curl and the harness execute
    // them, but model adherence and token usage need a separate live run.
    assert_eq!(run(false), (6, 7, 6));
    assert_eq!(run(true), (2, 3, 4));
}

#[test]
fn global_and_project_memory_enter_every_native_prompt() {
    let f = Fixture::new(
        "responses",
        vec![response("MEMORY_ONE"), response("MEMORY_TWO")],
    );
    fs::create_dir_all(f.root.join("app")).unwrap();
    fs::write(f.root.join("app/MEMORY.md"), "- GLOBAL_FACT_FOR_TEST\n").unwrap();
    good(&f.run("", &["hello"]));
    let system = f.captured()[0]["instructions"].as_str().unwrap().to_owned();
    assert!(system.contains("Global memory index ("));
    assert!(system.contains("GLOBAL_FACT_FOR_TEST"));
    let project = system
        .split("Project memory index (")
        .nth(1)
        .and_then(|rest| rest.split("):\n").next())
        .unwrap();
    assert!(project.starts_with(f.root.join("app/memory/projects/").to_str().unwrap()));
    // A later request sees memory written since the previous one. Topic files
    // are listed by name but their text loads only when the agent reads them.
    fs::create_dir_all(std::path::Path::new(project).parent().unwrap()).unwrap();
    fs::write(project, "- PROJECT_FACT_FOR_TEST\n").unwrap();
    fs::write(
        std::path::Path::new(project).with_file_name("release.md"),
        "- TOPIC_DETAIL_FOR_TEST\n",
    )
    .unwrap();
    fs::write(
        f.root.join("app/memory/global/MEMORY.md"),
        "x".repeat(65537),
    )
    .unwrap();
    good(&f.run("", &["hello"]));
    let system = f.captured()[1]["instructions"].as_str().unwrap().to_owned();
    assert!(system.contains("PROJECT_FACT_FOR_TEST"));
    assert!(system.contains("Topic files: release.md"));
    assert!(!system.contains("TOPIC_DETAIL_FOR_TEST"));
    // An oversized index still loads its start, and the agent is asked to tidy.
    assert!(system.contains("[Index cut at 8 KiB of 64 KiB"));
    assert!(system.contains("Memory needs tidying: the Global index is over 4 KiB"));
}
#[test]
fn native_memory_writes_keep_revisions_and_reload_only_active_facts() {
    let f = Fixture::new(
        "responses",
        vec![
            calls(vec![(
                "write",
                json!({"path":"app/memory/global/MEMORY.md","content":"MEMORY_SECOND_FACT"}),
            )]),
            calls(vec![(
                "edit",
                json!({"path":"app/memory/global/MEMORY.md","oldText":"MEMORY_SECOND_FACT","newText":"MEMORY_CURRENT_FACT"}),
            )]),
            response("MEMORY_SAVED"),
            response("MEMORY_RESUMED"),
        ],
    );
    fs::write(f.root.join("app/MEMORY.md"), "MEMORY_LEGACY_FACT").unwrap();
    let output = f.run("", &["remember this"]);
    good(&output);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout)
            .matches("Memory saved · Global")
            .count(),
        2
    );
    let r = f.captured();
    assert!(r[0]["instructions"]
        .as_str()
        .unwrap()
        .contains("MEMORY_LEGACY_FACT"));
    assert!(r[1]["instructions"]
        .as_str()
        .unwrap()
        .contains("MEMORY_SECOND_FACT"));
    let current = r[2]["instructions"].as_str().unwrap();
    assert!(current.contains("MEMORY_CURRENT_FACT"));
    assert!(!current.contains("MEMORY_LEGACY_FACT"));
    assert!(!current.contains("MEMORY_SECOND_FACT"));
    let revisions: Vec<_> = fs::read_dir(f.root.join("app/memory/global/revisions"))
        .unwrap()
        .map(|e| fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    assert_eq!(revisions.len(), 2);
    assert!(revisions.contains(&"MEMORY_LEGACY_FACT".into()));
    assert!(revisions.contains(&"MEMORY_SECOND_FACT".into()));
    good(&f.run("continue\n/quit\n", &["--continue"]));
    assert!(f.captured()[3]["instructions"]
        .as_str()
        .unwrap()
        .contains("MEMORY_CURRENT_FACT"));
    assert_eq!(
        fs::read_to_string(f.root.join("app/MEMORY.md")).unwrap(),
        "MEMORY_LEGACY_FACT"
    );
}
#[path = "native_runtime/config.rs"]
mod config;
#[path = "native_runtime/memory.rs"]
mod memory;
fn responses_call(id: &str, name: &str, arguments: &str) -> (u16, String) {
    (
        200,
        sse(
            json!({"type":"response.completed","response":{"status":"completed","output":[
                {"type":"function_call","call_id":id,"name":name,"arguments":arguments}
            ]}}),
        ),
    )
}

#[test]
fn history_stub_arguments_never_run_and_the_turn_recovers() {
    let stub = |id: &str, size: &str| {
        let command = format!("[{size} KB left out of older history]\nprintf ran > ran");
        responses_call(id, "bash", &json!({ "command": command }).to_string())
    };
    let f = Fixture::new(
        "responses",
        vec![
            stub("stub-1", "1.7"),
            stub("stub-2", "2.3"),
            responses_call(
                "write-stub",
                "write",
                &json!({"path":"kept.txt","content":"[… 4.9 KB left out of older history …]"})
                    .to_string(),
            ),
            responses_call(
                "data",
                "bash",
                &json!({"command":"echo '[1.7 KB left out of older history]' > printed"})
                    .to_string(),
            ),
            responses_call(
                "fixed",
                "bash",
                &json!({"command":"printf ok > fixed"}).to_string(),
            ),
            response("RECOVERED"),
        ],
    );
    fs::write(f.root.join("kept.txt"), "original").unwrap();
    let output = f.run("", &["Run the script again."]);
    good(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("RECOVERED"));
    assert!(!f.root.join("ran").exists());
    assert_eq!(
        fs::read_to_string(f.root.join("kept.txt")).unwrap(),
        "original"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("printed")).unwrap().trim(),
        "[1.7 KB left out of older history]"
    );
    assert_eq!(fs::read_to_string(f.root.join("fixed")).unwrap(), "ok");
    let requests = f.captured();
    assert_eq!(requests.len(), 6);
    for (request, id) in [(1, "stub-1"), (2, "stub-2"), (3, "write-stub")] {
        let result = requests[request]["input"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["type"] == "function_call_output" && item["call_id"] == id)
            .unwrap();
        assert!(
            result["output"]
                .as_str()
                .unwrap()
                .contains("is a placeholder Hibiscus puts in older history"),
            "{result}"
        );
    }
}

#[test]
fn malformed_call_gets_a_correlated_error_without_execution() {
    let f = Fixture::new(
        "responses",
        vec![
            responses_call("bad", "write", r#"{"path":"no-write","#),
            responses_call("good", "write", r#"{"path":"safe.txt","content":"fixed"}"#),
            response("RECOVERED"),
        ],
    );
    let output = f.run("", &["Write the example."]);
    good(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("RECOVERED"));
    assert!(!f.root.join("no-write").exists());
    assert_eq!(
        fs::read_to_string(f.root.join("safe.txt")).unwrap(),
        "fixed"
    );
    let captured = f.captured();
    let input = captured[1]["input"].as_array().unwrap();
    assert!(input
        .iter()
        .any(|item| item["call_id"] == "bad" && item["arguments"] == "{}"));
    assert!(input.iter().any(|item| item["call_id"] == "bad"
        && item["output"]
            .as_str()
            .is_some_and(|text| text.contains("Invalid tool argument JSON"))));
}

#[test]
fn chat_tool_arguments_repair_aliases_and_preserve_string_contents() {
    let arguments = "```json\n{\"file_path\":\"note.txt\",\"content\":\"a,} and b,]\",}\n```";
    let call = (
        200,
        sse(json!({"choices":[{"delta":{"tool_calls":[
        {"index":0,"id":"aliased","function":{"name":"write_file","arguments":arguments}}
    ]},"finish_reason":"tool_calls"}]}))
            + "data: [DONE]\n\n",
    );
    let done = (
        200,
        sse(json!({"choices":[{"delta":{"content":"REPAIRED"},"finish_reason":"stop"}]}))
            + "data: [DONE]\n\n",
    );
    let f = Fixture::new("chat_completions", vec![call, done]);
    let output = f.run("", &["Write the note."]);
    good(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("REPAIRED"));
    assert_eq!(
        fs::read_to_string(f.root.join("note.txt")).unwrap(),
        "a,} and b,]"
    );
    let requests = f.captured();
    let messages = requests[1]["messages"].as_array().unwrap();
    let tool = messages
        .iter()
        .find(|item| item["tool_call_id"] == "aliased")
        .unwrap();
    assert!(tool["content"]
        .as_str()
        .unwrap()
        .contains("file_path was read as path"));
    let call = messages
        .iter()
        .find_map(|item| item["tool_calls"].as_array())
        .unwrap();
    assert_eq!(call[0]["function"]["name"], "write");
    assert_eq!(
        serde_json::from_str::<Value>(call[0]["function"]["arguments"].as_str().unwrap()).unwrap(),
        json!({"path":"note.txt","content":"a,} and b,]"})
    );
}

#[test]
fn failing_shell_is_suppressed_and_stops_without_rerunning() {
    let arguments =
        json!({"command":"printf x >> invocations; wc -c < invocations; exit 7"}).to_string();
    let f = Fixture::new(
        "responses",
        (0..4)
            .map(|n| responses_call(&format!("attempt-{n}"), "bash", &arguments))
            .collect(),
    );
    let output = f.run("", &["Run the command."]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("kept repeating without progress"));
    assert_eq!(
        fs::read_to_string(f.root.join("invocations")).unwrap(),
        "xx"
    );
    let requests = f.captured();
    assert_eq!(requests.len(), 4);
    assert!(requests[2]["input"]
        .to_string()
        .contains("same outcome again"));
    assert!(requests[3]["input"]
        .to_string()
        .contains("Skipped a repeated tool call"));
}

#[test]
fn repeated_successful_loopback_probes_stop_and_a_file_edit_allows_rechecking() {
    use std::sync::atomic::AtomicUsize;
    for intervening_edit in [false, true] {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        server.set_nonblocking(true).unwrap();
        let finished = Arc::new(AtomicBool::new(false));
        let hits = Arc::new(AtomicUsize::new(0));
        let worker = thread::spawn({
            let (finished, hits) = (finished.clone(), hits.clone());
            move || {
                while !finished.load(Ordering::Relaxed) {
                    let Ok((mut stream, _)) = server.accept() else {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    };
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let mut request = String::new();
                    BufReader::new(&stream).read_line(&mut request).unwrap();
                    assert!(
                        request.starts_with("GET /ready ") || request.starts_with("GET /health ")
                    );
                    hits.fetch_add(1, Ordering::Relaxed);
                    stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .unwrap();
                }
            }
        });
        let args = json!({"command":format!(
            r#"curl -q -fsS -o /dev/null -w 'ready: %{{http_code}}\n' http://{address}/ready && curl -q -fsS -o /dev/null -w 'health: %{{http_code}}\n' http://{address}/health"#
        )})
        .to_string();
        let check = |id| responses_call(id, "bash", &args);
        let mut replies = vec![check("first"), check("second")];
        if intervening_edit {
            replies.push(responses_call(
                "edit",
                "edit",
                r#"{"path":"file.txt","oldText":"before","newText":"after"}"#,
            ));
            replies.extend([check("recheck"), response("PROBE_FINISHED")]);
        } else {
            replies.extend([check("skipped"), check("stopped")]);
        }
        let f = Fixture::new("responses", replies);
        fs::write(f.root.join("file.txt"), "before").unwrap();
        let output = f.run("", &["Check both development-server endpoints."]);
        finished.store(true, Ordering::Relaxed);
        worker.join().unwrap();
        let requests = f.captured();
        assert_eq!(requests.len(), if intervening_edit { 5 } else { 4 });
        assert!(requests[2]["input"]
            .to_string()
            .contains("same outcome again"));
        if intervening_edit {
            good(&output);
            assert_eq!(hits.load(Ordering::Relaxed), 6);
            assert!(String::from_utf8_lossy(&output.stdout).contains("PROBE_FINISHED"));
        } else {
            assert!(!output.status.success());
            assert_eq!(hits.load(Ordering::Relaxed), 4);
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("kept repeating without progress")
            );
            assert!(requests[3]["input"]
                .to_string()
                .contains("Skipped a repeated tool call"));
        }
    }
}

#[test]
fn verified_file_edit_allows_a_previously_failing_shell_to_run_again() {
    let arguments = json!({"command":"test \"$(cat check.txt)\" = ready"}).to_string();
    let f = Fixture::new(
        "responses",
        vec![
            responses_call("fail-1", "bash", &arguments),
            responses_call("fail-2", "bash", &arguments),
            responses_call(
                "fix",
                "edit",
                r#"{"path":"check.txt","oldText":"waiting","newText":"ready"}"#,
            ),
            responses_call("pass", "bash", &arguments),
            response("TEST_PASSED"),
        ],
    );
    fs::write(f.root.join("check.txt"), "waiting").unwrap();
    let output = f.run("", &["Fix then run the check again."]);
    good(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("TEST_PASSED"));
    let requests = f.captured();
    let result = requests[4]["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output" && item["call_id"] == "pass")
        .unwrap();
    assert_eq!(result["output"], "");
}

#[test]
fn edit_recovers_a_unique_indented_block_and_leaves_ambiguous_file_unchanged() {
    let replacement = json!({"path":"code.txt","oldText":"if ready:\n    before()","newText":"if ready:\n    after()"}).to_string();
    for ambiguous in [false, true] {
        let f = Fixture::new(
            "responses",
            vec![
                responses_call("first", "edit", &replacement),
                response("FINISHED"),
            ],
        );
        let block = "    if ready:  \r\n        before()\r\n";
        let original = if ambiguous {
            block.repeat(2)
        } else {
            block.to_owned()
        };
        fs::write(f.root.join("code.txt"), &original).unwrap();
        good(&f.run("", &["Edit the block."]));
        let expected = if ambiguous {
            original
        } else {
            "    if ready:\r\n        after()\r\n".into()
        };
        assert_eq!(
            fs::read_to_string(f.root.join("code.txt")).unwrap(),
            expected
        );
        let input = f.captured()[1]["input"].to_string();
        assert!(input.contains(if ambiguous {
            "more than once"
        } else {
            "using whitespace normalization"
        }));
    }
}

#[test]
fn identical_edit_reports_no_change_and_does_not_reset_stall_evidence() {
    let arguments = json!({"command":"exit 7"}).to_string();
    let f = Fixture::new(
        "responses",
        vec![
            responses_call("fail-1", "bash", &arguments),
            responses_call("fail-2", "bash", &arguments),
            responses_call(
                "noop",
                "edit",
                r#"{"path":"file.txt","oldText":"same","newText":"same"}"#,
            ),
            responses_call("skip", "bash", &arguments),
            response("FINISHED"),
        ],
    );
    fs::write(f.root.join("file.txt"), "same").unwrap();
    good(&f.run("", &["Run the check."]));
    let requests = f.captured();
    assert!(requests[3]["input"]
        .to_string()
        .contains("leave the file unchanged"));
    assert!(requests[4]["input"]
        .to_string()
        .contains("Skipped a repeated tool call"));
}

#[test]
fn edit_suggests_a_nearby_line_without_changing_it() {
    let f = Fixture::new(
        "responses",
        vec![
            responses_call(
                "near",
                "edit",
                r#"{"path":"code.txt","oldText":"return disabled();","newText":"return fixed();"}"#,
            ),
            response("FINISHED"),
        ],
    );
    fs::write(f.root.join("code.txt"), "begin\nreturn enabled();\nend\n").unwrap();
    good(&f.run("", &["Edit the return statement."]));
    assert_eq!(
        fs::read_to_string(f.root.join("code.txt")).unwrap(),
        "begin\nreturn enabled();\nend\n"
    );
    let requests = f.captured();
    assert!(requests[1]["input"]
        .to_string()
        .contains("2: return enabled();"));
}

#[test]
fn authoritative_completion_does_not_wait_for_http_socket_close() {
    let (_, body) = response("AUTHORITATIVE_DONE");
    let f = Fixture::new("responses", vec![(299, body)]);
    let start = Instant::now();
    let o = f.run("", &["hello"]);
    good(&o);
    assert!(String::from_utf8_lossy(&o.stdout).contains("AUTHORITATIVE_DONE"));
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[path = "native_runtime/rooxcode.rs"]
mod rooxcode;

#[test]
fn implementation_phase_requires_verified_running_code() {
    fn call(id: &str, name: &str, args: Value) -> (u16, String) {
        (
            200,
            sse(
                json!({"type":"response.completed","response":{"status":"completed","output":[
                    {"type":"function_call","call_id":id,"name":name,"arguments":args.to_string()}
                ]}}),
            ),
        )
    }
    let plan = || {
        call(
            "plan",
            "goal",
            json!({
                "action":"set","scope":"Welcome screen only","steps":["Wire the welcome gate"]
            }),
        )
    };
    let unit = || {
        call(
            "unit",
            "bash",
            json!({"command":"test \"$(sh helper.sh allow)\" = ready"}),
        )
    };
    let entry = || {
        call(
            "entry",
            "bash",
            json!({"command":"test \"$(sh welcome.sh allow)\" = ready"}),
        )
    };
    let failure = || {
        call(
            "failure",
            "bash",
            json!({"command":"test \"$(sh welcome.sh deny)\" = blocked"}),
        )
    };
    let complete = || {
        call(
            "verify",
            "goal",
            json!({
                "action":"complete","id":1, "evidence":{"unit":"unit","entryPoint":"entry","failurePath":"failure"}
            }),
        )
    };
    for wired in [false, true] {
        let mut replies = vec![plan()];
        if wired {
            replies.push(call(
                "wire",
                "edit",
                json!({
                    "path":"welcome.sh","oldText":"printf old","newText":"sh helper.sh \"$1\""
                }),
            ));
        }
        replies.extend([
            unit(),
            entry(),
            failure(),
            complete(),
            response("Phase report."),
        ]);
        let fixture = Fixture::new("responses", replies);
        fs::write(
            fixture.root.join("helper.sh"),
            "if [ \"$1\" = allow ]; then printf ready; else printf blocked; fi\n",
        )
        .unwrap();
        fs::write(fixture.root.join("welcome.sh"), "printf old\n").unwrap();

        let output = fixture.run("", &["Implement the welcome gate phase."]);
        good(&output);
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            stdout.contains("Implementation phase still open"),
            !wired,
            "{stdout}"
        );
        let requests = fixture.captured();
        assert!(requests[1..].iter().any(|request| request["instructions"]
            .as_str()
            .is_some_and(|instructions| instructions.contains("Welcome screen only"))));
        let completion = requests.last().unwrap()["input"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["type"] == "function_call_output" && item["call_id"] == "verify")
            .and_then(|item| item["output"].as_str())
            .unwrap();
        if wired {
            assert!(completion.contains("1/1 steps completed"));
        } else {
            assert!(
                completion.contains("entryPoint, failurePath"),
                "{completion}"
            );
        }
    }
}

#[test]
fn grouped_verification_uses_only_fresh_checks_that_passed() {
    let call = |id, name, args: Value| responses_call(id, name, &args.to_string());
    for (case, failure, stale, passing) in [
        (
            "all",
            Some("if sh entry.sh bad; then exit 1; else test \"$?\" = 3; fi"),
            false,
            true,
        ),
        ("missing", None, false, false),
        (
            "masked",
            Some("false | true\nprintf 'should not run'"),
            false,
            false,
        ),
        ("stale", Some("true"), true, false),
    ] {
        let mut checks =
            json!({"unit":"test -f entry.sh", "entryPoint":"test \"$(sh entry.sh ok)\" = ready"});
        if let Some(failure) = failure {
            checks["failurePath"] = json!(failure);
        }
        let mut replies = vec![
            call(
                "plan",
                "goal",
                json!({"action":"set","scope":"CLI feature","steps":["Verify the entry point"]}),
            ),
            call("group", "bash", json!({"checks":checks})),
        ];
        if stale {
            replies.push(call(
                "edit",
                "edit",
                json!({"path":"entry.sh","oldText":"printf ready","newText":"printf changed"}),
            ));
        }
        replies.extend([
            call("done", "goal", json!({"action":"complete","id":1,"evidence":{"unit":"group","entryPoint":"group","failurePath":"group"}})),
            response("GROUPED_REPORT"),
        ]);
        let fixture = Fixture::new("responses", replies);
        fs::write(
            fixture.root.join("entry.sh"),
            "if [ \"$1\" = ok ]; then printf ready; else exit 3; fi\n",
        )
        .unwrap();
        good(&fixture.run("", &["Verify the CLI in one grouped shell call."]));
        let requests = fixture.captured();
        assert_eq!(requests.len(), if stale { 5 } else { 4 }, "{case}");
        let completion = requests.last().unwrap()["input"].to_string();
        if passing {
            assert!(completion.contains("1/1 steps completed"), "{completion}");
        } else {
            assert!(
                completion.contains(if stale {
                    "unit, entryPoint, failurePath"
                } else {
                    "fresh successful checks for failurePath"
                }),
                "{case}: {completion}"
            );
        }
        if case == "masked" {
            assert!(completion.contains("failurePath: failed"));
            assert!(!completion.contains("should not run\\n"));
        }
    }
}
