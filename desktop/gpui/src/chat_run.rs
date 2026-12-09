use super::attachments::{self, Attachment};
use hibiscus::desktop::{
    self, ChatPreview, ChatPreviewTool, Engine, SavedSession, Start, ToolActivity,
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;

#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
pub(super) struct Model {
    pub provider: String,
    pub id: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CatalogModel {
    #[serde(flatten)]
    pub model: Model,
    #[serde(default)]
    pub thinking_levels: Vec<String>,
    pub context_window: Option<u64>,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default)]
    pub images: bool,
}

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ContextUsage {
    pub tokens: Option<u64>,
    pub context_window: Option<u64>,
    pub estimated: bool,
    #[serde(skip)]
    pub totals: TokenUsage,
}

#[derive(Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TokenUsage {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
}

#[derive(Clone, serde::Deserialize)]
pub(super) struct ExtensionCommand {
    pub name: String,
    pub description: String,
}

pub(super) struct ModelCatalog {
    pub models: Vec<CatalogModel>,
    pub thinking: Option<String>,
    pub context: Option<ContextUsage>,
    pub current: Option<Model>,
    pub notice: Option<String>,
    pub extensions: Vec<ExtensionCommand>,
}

pub(super) fn model_catalog(
    folder: &Path,
    selected: Option<PathBuf>,
    refresh: bool,
) -> Result<ModelCatalog, String> {
    let new_chat = selected.is_none();
    let start = selected.map_or(Start::New, Start::Selected);
    let mut engine = Engine::start(start, folder).map_err(|error| error.to_string())?;
    let mut catalog = read_catalog(&mut engine, !refresh)?;
    if new_chat {
        select_preferred(&mut catalog);
        if !refresh && catalog.current.is_none() && desktop::reka_account().is_some() {
            catalog = read_catalog(&mut engine, false)?;
            select_preferred(&mut catalog);
        }
    }
    Ok(catalog)
}

fn read_catalog(engine: &mut Engine, cached: bool) -> Result<ModelCatalog, String> {
    let catalog = request(
        engine,
        json!({"type":"get_available_models","cached":cached}),
        if cached {
            Duration::from_secs(30)
        } else {
            Duration::from_secs(45)
        },
    )?;
    let mut state = request(engine, json!({"type":"get_state"}), Duration::from_secs(5))?;
    let mut models: Vec<CatalogModel> =
        serde_json::from_value(catalog["models"].clone()).map_err(|error| error.to_string())?;
    if desktop::reka_account().is_none() {
        models.retain(|entry| entry.model.provider != "rooxcode");
    }
    Ok(ModelCatalog {
        models,
        thinking: state["thinkingLevel"].as_str().map(str::to_owned),
        context: read_context(engine),
        current: serde_json::from_value(state["model"].clone())
            .map_err(|error| error.to_string())?,
        notice: catalog["catalogError"].as_str().map(str::to_owned),
        extensions: serde_json::from_value(state["extensionCommands"].take()).unwrap_or_default(),
    })
}

fn read_context(engine: &mut Engine) -> Option<ContextUsage> {
    let mut data = request(
        engine,
        json!({"type":"get_session_stats"}),
        Duration::from_secs(5),
    )
    .ok()?;
    let mut usage: ContextUsage = serde_json::from_value(data["contextUsage"].take()).ok()?;
    usage.totals = serde_json::from_value(data["tokens"].take()).unwrap_or_default();
    Some(usage)
}

fn select_preferred(catalog: &mut ModelCatalog) {
    let preferred = preferred_model(catalog);
    if preferred != catalog.current {
        catalog.thinking = None;
        catalog.context = None;
    }
    catalog.current = preferred;
}

fn preferred_model(catalog: &ModelCatalog) -> Option<Model> {
    catalog
        .models
        .iter()
        .map(|entry| &entry.model)
        .min_by_key(|model| {
            let provider = model.provider.to_ascii_lowercase();
            let priority = match provider.as_str() {
                "anthropic" | "claude" => 0,
                "openai-chatgpt" => 1,
                id if id.contains("qwen") || id.contains("dashscope") => 2,
                _ => 3,
            };
            (priority, catalog.current.as_ref() != Some(*model))
        })
        .cloned()
}

fn request(engine: &mut Engine, command: Value, timeout: Duration) -> Result<Value, String> {
    let id = engine.send(command).map_err(|error| error.to_string())?;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(mut event) = engine
            .next_event(Duration::from_millis(50))
            .map_err(|error| error.to_string())?
        {
            if event["type"] == "response" && event["id"] == id {
                return if event["success"] == true {
                    Ok(event["data"].take())
                } else {
                    Err(response_error(&event))
                };
            }
        }
    }
    Err("Hibi didn't get a response from the engine. Try again.".into())
}

pub(super) struct Finished {
    pub saved: Option<(PathBuf, ChatPreview)>,
    pub notice: Option<String>,
    pub context: Option<ContextUsage>,
}

#[derive(Clone, serde::Deserialize)]
pub(super) struct QueuedPrompt {
    pub id: String,
    pub text: String,
    pub steer: bool,
}

pub(super) enum Control {
    Queue(String),
    SendNow(String),
}

pub(super) enum Update {
    Accepted,
    /// The session file this run writes to, reported once per run.
    Session(PathBuf),
    QueueReply(Result<(), String>),
    Queue(Vec<QueuedPrompt>),
    Notice(String),
    Rejected(String),
    AccountLimit(Option<u64>),
    Text(String),
    User(String),
    AssistantDone(Option<String>),
    ToolStarted {
        name: String,
        activity: ToolActivity,
    },
    ToolDone {
        id: String,
        tool: ChatPreviewTool,
    },
    Waiting(bool),
    Compacting(bool),
    Thinking(String),
    Finished(Result<(Finished, Result<Vec<SavedSession>, String>), String>),
}

pub(super) struct RunPrompt {
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub model: Option<Model>,
    pub thinking: Option<String>,
}

pub(super) fn run(
    folder: &Path,
    selected: Option<PathBuf>,
    prompt: RunPrompt,
    cancelled: &AtomicBool,
    controls: Receiver<Control>,
    updates: &Sender<Update>,
) -> Result<Finished, String> {
    let compact =
        prompt.attachments.is_empty() && prompt.text.split_whitespace().next() == Some("/compact");
    let command = if compact {
        if selected.is_none() {
            return Err("Open a saved chat before compacting.".into());
        }
        let instructions = prompt.text.trim_start()["/compact".len()..].trim();
        json!({"type":"compact","customInstructions":(!instructions.is_empty()).then_some(instructions)})
    } else {
        attachments::prepare(&prompt.text, &prompt.attachments, cancelled)?
    };
    let model = prompt.model.as_ref();
    if cancelled.load(Ordering::Relaxed) || updates.is_closed() {
        return Err("Stopped.".into());
    }
    let new_chat = selected.is_none();
    let start = selected.map_or(Start::New, Start::Selected);
    let mut engine = Engine::start(start, folder).map_err(|error| error.to_string())?;
    let preferred = if new_chat && model.is_none() {
        let catalog = read_catalog(&mut engine, true)?;
        match preferred_model(&catalog) {
            None if desktop::reka_account().is_some() => {
                preferred_model(&read_catalog(&mut engine, false)?)
            }
            model => model,
        }
    } else {
        None
    };
    if new_chat && model.is_none() && preferred.is_none() {
        return Err("No connected model is available. Sign in or configure a provider.".into());
    }
    if let Some(model) = model.or(preferred.as_ref()) {
        let state = request(
            &mut engine,
            json!({"type":"get_state"}),
            Duration::from_secs(5),
        )?;
        let current: Option<Model> =
            serde_json::from_value(state["model"].clone()).map_err(|error| error.to_string())?;
        if current.as_ref() != Some(model) {
            if model.provider == "rooxcode" {
                request(
                    &mut engine,
                    json!({"type":"get_available_models"}),
                    Duration::from_secs(45),
                )?;
            }
            request(
                &mut engine,
                json!({"type":"set_model","provider":model.provider,"modelId":model.id}),
                Duration::from_secs(5),
            )?;
        }
    }
    if let Some(level) = prompt.thinking {
        request(
            &mut engine,
            json!({"type":"set_thinking_level","level":level}),
            Duration::from_secs(5),
        )?;
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err("Stopped.".into());
    }
    // Report the session file before the prompt so the workspace knows where
    // the run writes from the start. A new session has no file until the
    // engine saves the first message, so this can still be None here.
    let mut session_sent = false;
    if let Ok(state) = request(
        &mut engine,
        json!({"type":"get_state"}),
        Duration::from_secs(5),
    ) {
        if let Some(path) = session_file(&state) {
            send_update(updates, Update::Session(path))?;
            session_sent = true;
        }
    }
    let mut session_request = None;
    let prompt_id = engine.send(command).map_err(|error| error.to_string())?;

    let mut aborted = false;
    let mut notice = None;
    let mut pending = String::new();
    let mut queue_request = None;
    let mut steer_requests = std::collections::HashSet::new();
    let mut saw_initial_user = false;
    let mut last_paint = Instant::now();
    loop {
        if updates.is_closed() {
            return Err("Chat window closed.".into());
        }
        if !aborted && cancelled.load(Ordering::Relaxed) {
            engine
                .send(json!({"type":"abort"}))
                .map_err(|error| error.to_string())?;
            aborted = true;
        }
        if !aborted {
            if let Ok(control) = controls.try_recv() {
                match control {
                    Control::Queue(text) => {
                        queue_request = Some(
                            engine
                                .send(json!({
                                    "type":"prompt",
                                    "message":text,
                                    "streamingBehavior":"followUp",
                                    "queueOnly":true
                                }))
                                .map_err(|error| error.to_string())?,
                        );
                    }
                    Control::SendNow(id) => {
                        let request = engine
                            .send(json!({
                                "type":"steer_queued_prompt",
                                "queueId":id
                            }))
                            .map_err(|error| error.to_string())?;
                        steer_requests.insert(request);
                    }
                }
            }
        }
        let event = engine
            .next_event(Duration::from_millis(35))
            .map_err(|error| error.to_string())?;
        if let Some(event) = event {
            match event["type"].as_str() {
                Some("response") => {
                    let id = event["id"].as_str().unwrap_or_default();
                    let success = event["success"] == true;
                    if id == prompt_id {
                        if !success {
                            return Err(response_error(&event));
                        }
                        send_update(updates, Update::Accepted)?;
                        if !session_sent {
                            // Ask again without blocking the event loop: the
                            // engine may save the new session just after it
                            // accepts the prompt.
                            session_request = Some(
                                engine
                                    .send(json!({"type":"get_state"}))
                                    .map_err(|error| error.to_string())?,
                            );
                        }
                        if compact {
                            notice = Some("Conversation compacted.".into());
                            break;
                        }
                    } else if queue_request.as_deref() == Some(id) {
                        queue_request = None;
                        send_update(
                            updates,
                            Update::QueueReply(if success {
                                Ok(())
                            } else {
                                Err(response_error(&event))
                            }),
                        )?;
                    } else if steer_requests.remove(id) && !success {
                        send_update(updates, Update::Notice(response_error(&event)))?;
                    } else if session_request.as_deref() == Some(id) {
                        session_request = None;
                        if success {
                            if let Some(path) = session_file(&event["data"]) {
                                send_update(updates, Update::Session(path))?;
                                session_sent = true;
                            }
                        }
                    }
                }
                Some("queue_update") => {
                    if let Ok(prompts) = serde_json::from_value(event["prompts"].clone()) {
                        send_update(updates, Update::Queue(prompts))?;
                    }
                }
                Some("queue_rejected") => {
                    if let Some(text) = event["message"].as_str() {
                        send_update(updates, Update::Rejected(text.into()))?;
                    }
                    if let Some(error) = event["error"].as_str() {
                        send_update(updates, Update::Notice(error.into()))?;
                    }
                }
                Some("message_update")
                    if event["assistantMessageEvent"]["type"] == "text_delta" =>
                {
                    if let Some(delta) = event["assistantMessageEvent"]["delta"].as_str() {
                        pending.push_str(delta);
                    }
                }
                Some("message_start") if event["message"]["role"] == "user" => {
                    if saw_initial_user {
                        send_update(updates, Update::User(message_text(&event["message"])))?;
                    }
                    saw_initial_user = true;
                    if !session_sent && session_request.is_none() {
                        // The engine saves the user message before this event,
                        // so the file exists now even if the post-acceptance
                        // lookup raced the first save.
                        session_request = Some(
                            engine
                                .send(json!({"type":"get_state"}))
                                .map_err(|error| error.to_string())?,
                        );
                    }
                }
                Some("message_end") if event["message"]["role"] == "assistant" => {
                    publish(updates, &mut pending)?;
                    let message = &event["message"];
                    let final_text = if message["stopReason"] == "error" {
                        if let Some(limit) = message["rooxcodeAccountLimit"].as_object() {
                            let retry = limit
                                .get("retryAfter")
                                .and_then(Value::as_u64)
                                .filter(|seconds| *seconds <= 604_800);
                            send_update(updates, Update::AccountLimit(retry))?;
                        }
                        notice = Some(
                            message["errorMessage"]
                                .as_str()
                                .unwrap_or("The response ended with an error.")
                                .to_owned(),
                        );
                        None
                    } else {
                        Some(message_text(message))
                    };
                    send_update(updates, Update::AssistantDone(final_text))?;
                }
                Some("tool_execution_start") => {
                    publish(updates, &mut pending)?;
                    if let (Some(id), Some(name)) =
                        (event["toolCallId"].as_str(), event["toolName"].as_str())
                    {
                        send_update(
                            updates,
                            Update::ToolStarted {
                                name: name.into(),
                                activity: ToolActivity::new(name, id, &event["args"], "", None),
                            },
                        )?;
                    }
                }
                Some("tool_execution_end") => {
                    if let (Some(id), Some(name)) =
                        (event["toolCallId"].as_str(), event["toolName"].as_str())
                    {
                        let mut tool = ChatPreviewTool::from_result(
                            name,
                            event["isError"] == true,
                            &event["result"]["details"],
                        );
                        tool.activity = Some(ToolActivity::new(
                            name,
                            id,
                            &Value::Null,
                            event["result"]["content"][0]["text"]
                                .as_str()
                                .unwrap_or_default(),
                            event["durationMs"].as_u64(),
                        ));
                        send_update(
                            updates,
                            Update::ToolDone {
                                id: id.into(),
                                tool,
                            },
                        )?;
                    }
                }
                Some("thinking_update") => {
                    send_update(
                        updates,
                        Update::Thinking(event["delta"].as_str().unwrap_or_default().to_owned()),
                    )?;
                }
                Some("compaction_start") => {
                    send_update(updates, Update::Compacting(true))?;
                }
                Some("compaction_end") => {
                    send_update(updates, Update::Compacting(false))?;
                }
                Some("provider_status") => {
                    send_update(updates, Update::Waiting(event["waiting"] == true))?;
                }
                Some("agent_settled") => break,
                _ => {}
            }
        }
        if !pending.is_empty() && last_paint.elapsed() >= Duration::from_millis(33) {
            publish(updates, &mut pending)?;
            last_paint = Instant::now();
        }
    }
    publish(updates, &mut pending)?;

    let state_id = engine
        .send(json!({"type":"get_state"}))
        .map_err(|error| error.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let path = loop {
        if updates.is_closed() || Instant::now() >= deadline {
            return Err("Chat finished, but its saved state couldn't be loaded.".into());
        }
        let event = engine
            .next_event(Duration::from_millis(50))
            .map_err(|error| error.to_string())?;
        let Some(event) = event else { continue };
        if event["type"] == "response" && event["id"] == state_id {
            if event["success"] == false {
                return Err(response_error(&event));
            }
            break session_file(&event["data"]);
        }
    };

    let saved = path
        .map(|path| desktop::chat_preview(folder, &path).map(|preview| (path, preview)))
        .transpose()
        .map_err(|error| error.to_string())?;
    if aborted && notice.is_none() {
        notice = Some("Stopped.".into());
    }
    let context = read_context(&mut engine);
    Ok(Finished {
        saved,
        notice,
        context,
    })
}

fn message_text(message: &Value) -> String {
    message["content"]
        .as_array()
        .into_iter()
        .flatten()
        // Only reply text. Thinking blocks also carry a `text` field, and
        // including them here would paste the reasoning into the chat as
        // ordinary reply text when the finished message replaces the stream.
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn send_update(updates: &Sender<Update>, event: Update) -> Result<(), String> {
    updates
        .blocking_send(event)
        .map_err(|_| "Chat window closed.".into())
}

fn publish(updates: &Sender<Update>, pending: &mut String) -> Result<(), String> {
    if !pending.is_empty() {
        send_update(updates, Update::Text(std::mem::take(pending)))?;
    }
    Ok(())
}

fn response_error(event: &Value) -> String {
    event["error"]
        .as_str()
        .unwrap_or("Hibi couldn't complete this request.")
        .into()
}

/// The session file from a `get_state` payload. The engine reports null until
/// the session has been saved once, so a brand-new chat has no path yet.
fn session_file(state: &Value) -> Option<PathBuf> {
    state["sessionFile"].as_str().map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_message_text_never_carries_reasoning_into_the_reply() {
        let message = serde_json::json!({"content":[
            {"type":"thinking","text":"private deliberation"},
            {"type":"text","text":"the reply"},
            {"type":"toolCall","id":"t","name":"bash","arguments":{}},
        ]});
        assert_eq!(message_text(&message), "the reply");
    }

    #[test]
    fn session_file_is_read_from_get_state() {
        assert_eq!(
            session_file(&json!({"sessionFile":"/a/b.jsonl"})),
            Some(PathBuf::from("/a/b.jsonl"))
        );
        assert_eq!(session_file(&json!({"sessionFile":null})), None);
        assert_eq!(session_file(&json!({})), None);
    }

    fn model(provider: &str, id: &str) -> Model {
        Model {
            provider: provider.into(),
            id: id.into(),
        }
    }

    #[test]
    fn orders_connected_providers_and_preserves_the_model_within_a_provider() {
        let claude = model("anthropic", "claude-sonnet");
        let claude_configured = model("anthropic", "claude-opus");
        let codex = model("openai-chatgpt", "codex");
        let qwen = model("Qwen Cloud", "qwen-flash");
        let other = model("openrouter", "other");
        let mut catalog = ModelCatalog {
            models: [
                other.clone(),
                qwen.clone(),
                codex.clone(),
                claude.clone(),
                claude_configured.clone(),
            ]
            .into_iter()
            .map(|model| CatalogModel {
                model,
                thinking_levels: Vec::new(),
                context_window: None,
                reasoning: false,
                images: false,
            })
            .collect(),
            thinking: None,
            context: None,
            current: Some(other.clone()),
            notice: None,
            extensions: Vec::new(),
        };
        assert_eq!(preferred_model(&catalog), Some(claude));
        catalog.current = Some(claude_configured.clone());
        assert_eq!(preferred_model(&catalog), Some(claude_configured));
        catalog.models.truncate(3);
        assert_eq!(preferred_model(&catalog), Some(codex));
        catalog.models.truncate(2);
        assert_eq!(preferred_model(&catalog), Some(qwen));
        catalog.models.truncate(1);
        assert_eq!(preferred_model(&catalog), Some(other));
        catalog.models.clear();
        assert_eq!(preferred_model(&catalog), None);
    }
}
