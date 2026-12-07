use super::attachments::{self, Attachment};
use hibiscus::desktop::{self, ChatPreview, Engine, SavedSession, Start};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;

#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
pub(super) struct Model {
    pub provider: String,
    pub id: String,
}

pub(super) struct ModelCatalog {
    pub models: Vec<Model>,
    pub current: Option<Model>,
    pub notice: Option<String>,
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
        catalog.current = preferred_model(&catalog);
        if !refresh && catalog.current.is_none() && desktop::reka_account().is_some() {
            catalog = read_catalog(&mut engine, false)?;
            catalog.current = preferred_model(&catalog);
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
    let state = request(engine, json!({"type":"get_state"}), Duration::from_secs(5))?;
    let mut models: Vec<Model> =
        serde_json::from_value(catalog["models"].clone()).map_err(|error| error.to_string())?;
    if desktop::reka_account().is_none() {
        models.retain(|model| model.provider != "rooxcode");
    }
    Ok(ModelCatalog {
        models,
        current: serde_json::from_value(state["model"].clone())
            .map_err(|error| error.to_string())?,
        notice: catalog["catalogError"].as_str().map(str::to_owned),
    })
}

fn preferred_model(catalog: &ModelCatalog) -> Option<Model> {
    catalog
        .models
        .iter()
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
}

pub(super) enum Update {
    Text(String),
    Finished(Result<(Finished, Result<Vec<SavedSession>, String>), String>),
}

pub(super) fn run(
    folder: &Path,
    selected: Option<PathBuf>,
    prompt: &str,
    attachments: &[Attachment],
    model: Option<&Model>,
    cancelled: &AtomicBool,
    updates: &Sender<Update>,
) -> Result<Finished, String> {
    let command = attachments::prepare(prompt, attachments, cancelled)?;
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
    if cancelled.load(Ordering::Relaxed) {
        return Err("Stopped.".into());
    }
    let prompt_id = engine.send(command).map_err(|error| error.to_string())?;

    let mut aborted = false;
    let mut notice = None;
    let mut pending = String::new();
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
        let event = engine
            .next_event(Duration::from_millis(35))
            .map_err(|error| error.to_string())?;
        if let Some(event) = event {
            match event["type"].as_str() {
                Some("response") if event["id"] == prompt_id && event["success"] == false => {
                    return Err(response_error(&event));
                }
                Some("message_update")
                    if event["assistantMessageEvent"]["type"] == "text_delta" =>
                {
                    if let Some(delta) = event["assistantMessageEvent"]["delta"].as_str() {
                        pending.push_str(delta);
                    }
                }
                Some("message_end") if event["message"]["stopReason"] == "error" => {
                    notice = Some(
                        event["message"]["errorMessage"]
                            .as_str()
                            .unwrap_or("The response ended with an error.")
                            .to_owned(),
                    );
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
            break event["data"]["sessionFile"].as_str().map(PathBuf::from);
        }
    };

    let saved = path
        .map(|path| desktop::chat_preview(folder, &path).map(|preview| (path, preview)))
        .transpose()
        .map_err(|error| error.to_string())?;
    if aborted && notice.is_none() {
        notice = Some("Stopped.".into());
    }
    Ok(Finished { saved, notice })
}

fn publish(updates: &Sender<Update>, pending: &mut String) -> Result<(), String> {
    if !pending.is_empty() {
        updates
            .blocking_send(Update::Text(std::mem::take(pending)))
            .map_err(|_| "Chat window closed.".to_string())?;
    }
    Ok(())
}

fn response_error(event: &Value) -> String {
    event["error"]
        .as_str()
        .unwrap_or("Hibi couldn't complete this request.")
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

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
            models: vec![
                other.clone(),
                qwen.clone(),
                codex.clone(),
                claude.clone(),
                claude_configured.clone(),
            ],
            current: Some(other.clone()),
            notice: None,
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
