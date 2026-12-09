//! Built-in providers whose models come from their own /models catalog: the
//! API-key providers below, and ChatGPT, whose list depends on the signed-in plan.
//! Values are copied from the provider; Hibiscus adds no caps or defaults.
use super::config::{Api, Authentication, Config, Model, Provider};
use crate::Result;
use serde::Deserialize;
use std::{collections::HashSet, time::Duration};

struct Builtin {
    id: &'static str,
    base_url: &'static str,
    models_url: &'static str,
    key_env: &'static str,
    key_page: &'static str,
}
const BUILTINS: [Builtin; 3] = [
    Builtin {
        id: "openrouter",
        base_url: "https://openrouter.ai/api/v1",
        models_url: "https://openrouter.ai/api/v1/models",
        key_env: "OPENROUTER_API_KEY",
        key_page: "openrouter.ai/settings/keys",
    },
    Builtin {
        id: "qwen-cloud",
        base_url: "https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1",
        models_url: "https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1/models",
        key_env: "DASHSCOPE_API_KEY",
        key_page: "https://modelstudio.console.alibabacloud.com/",
    },
    Builtin {
        id: "opencode-go",
        base_url: "https://opencode.ai/inference/go/openai/v1",
        models_url: "https://opencode.ai/inference/go/v1/models",
        key_env: "OPENCODE_API_KEY",
        key_page: "opencode.ai/auth",
    },
];
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_MODELS: usize = 5000;

/// Adds missing built-ins. A provider whose config lists no models is discovered.
pub(super) fn install(config: &mut Config) {
    for b in &BUILTINS {
        if !config.providers.iter().any(|p| p.id == b.id) {
            config.providers.push(Provider {
                id: b.id.into(),
                base_url: b.base_url.into(),
                api: Api::ChatCompletions,
                authentication: Authentication::ApiKey,
                discover_models: false,
                api_key_env: Some(b.key_env.into()),
                models: vec![],
            });
        }
        if config
            .providers
            .iter()
            .any(|p| p.id == b.id && p.models.is_empty())
        {
            config.discovered.insert(b.id.into());
        }
    }
}

pub(crate) fn key_page(provider: &str) -> Option<&'static str> {
    BUILTINS
        .iter()
        .find(|b| b.id == provider)
        .map(|b| b.key_page)
}

/// Whether the provider's model list comes from discovery, not config.json.
pub(super) fn discovered(config: &Config, provider: &str) -> bool {
    config.discovered.contains(provider)
}

fn models_url(provider: &Provider) -> String {
    BUILTINS
        .iter()
        .find(|b| b.id == provider.id && b.base_url == provider.base_url)
        .map(|b| b.models_url.to_owned())
        .unwrap_or_else(|| format!("{}/models", provider.base_url.trim_end_matches('/')))
}

/// Refreshes discovered providers that can connect. Returns one message per failure.
pub(super) async fn refresh(config: &mut Config) -> Vec<String> {
    let jobs = config
        .providers
        .iter()
        .filter(|p| config.discovered.contains(&p.id))
        .filter_map(|p| {
            let id = p.id.clone();
            let job = if p.authentication == Authentication::ChatGptPlan {
                super::chatgpt::access().ok()?;
                tokio::spawn(fetch_chatgpt())
            } else if p.discover_models {
                let key = if p.authentication == Authentication::Local {
                    None
                } else {
                    Some(super::config::key(p).ok()?)
                };
                let base_url = p.base_url.clone();
                tokio::spawn(async move { fetch_local(&base_url, key.as_deref()).await })
            } else {
                let key = super::config::key(p).ok()?;
                let fetched = fetch(id.clone(), models_url(p), key);
                tokio::spawn(fetched)
            };
            Some((id, job))
        })
        .collect::<Vec<_>>();
    let mut errors = vec![];
    for (id, job) in jobs {
        let result = job
            .await
            .unwrap_or_else(|_| Err("model discovery stopped.".into()));
        let provider = config.providers.iter_mut().find(|p| p.id == id).unwrap();
        match result {
            Ok(models) => provider.models = models,
            // Keep the last good list so an outage does not drop the selected model.
            Err(error) => errors.push(format!("{id}: {error}")),
        }
    }
    fill_context_windows(&mut config.providers);
    errors
}

/// One place that decides a model's context window when its catalog does not
/// report one. Every provider goes through here, so a new provider or parser
/// cannot silently leave the context panel blank. Values are the vendors'
/// documented hosted limits; an unrecognised family stays unknown rather than
/// invented.
pub(crate) fn fill_context_windows(providers: &mut [Provider]) {
    for provider in providers {
        for model in &mut provider.models {
            if model.context_window.is_none() {
                model.context_window = default_context_window(&model.id);
            }
        }
    }
}

fn default_context_window(id: &str) -> Option<u64> {
    let id = id.to_ascii_lowercase();
    let id = id.rsplit('/').next().unwrap_or(&id);
    if id.starts_with("qwen") {
        if id.contains("long") {
            return Some(10_000_000);
        }
        if id.starts_with("qwen4")
            || id.contains("-flash")
            || id.contains("-plus")
            || id.contains("-turbo")
        {
            return Some(1_000_000);
        }
        return Some(262_144);
    }
    if id.starts_with("deepseek") {
        return Some(1_048_576);
    }
    if id.starts_with("glm") || id.starts_with("claude") {
        return Some(200_000);
    }
    if id.starts_with("gemini") || id.starts_with("gpt-4.1") {
        return Some(1_048_576);
    }
    if id.starts_with("gpt-5") {
        return Some(400_000);
    }
    if id.starts_with("gpt-4o")
        || id.starts_with("o1")
        || id.starts_with("o3")
        || id.starts_with("o4")
    {
        return Some(200_000);
    }
    if id.starts_with("llama") || id.starts_with("mistral") || id.starts_with("mixtral") {
        return Some(128_000);
    }
    if id.starts_with("kimi") || id.starts_with("moonshot") {
        return Some(256_000);
    }
    None
}

pub(crate) async fn fetch_local(base: &str, key: Option<&str>) -> Result<Vec<Model>> {
    let base = super::config::local_catalog_base(base)?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(10))
        .build()?;
    let mut request = client.get(format!("{}/models", base.as_str().trim_end_matches('/')));
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    let failed = || {
        "Could not read the local model catalog. Check the server URL and that the server is running.".to_owned()
    };
    let response = request.send().await.map_err(|_| failed())?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err("The local server rejected model detection. Check its API key.".into());
    }
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("This server did not expose a model catalog. Check the URL or enter model names manually.".into());
    }
    parse(&body(response, failed).await?)
}

async fn fetch(id: String, url: String, key: String) -> Result<Vec<Model>> {
    let failed = || {
        format!("model discovery failed. Check connectivity and your {id} API key, then open /models to retry.")
    };
    let response = client()?
        .get(url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|_| failed())?;
    let bytes = body(response, failed).await?;
    if id == "qwen-cloud" {
        return parse_qwen(&bytes);
    }
    parse(&bytes)
}

/// Qwen's plan catalog is a plain OpenAI-style list with no reasoning metadata,
/// so the thinking families are recognised by name. Efforts stay empty: the
/// Qwen policy then offers off/low/medium/high and sends `enable_thinking`.
fn parse_qwen(bytes: &[u8]) -> Result<Vec<Model>> {
    #[derive(Deserialize)]
    struct Catalog {
        data: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        id: String,
    }
    let catalog: Catalog =
        serde_json::from_slice(bytes).map_err(|_| "returned an invalid model catalog.")?;
    if catalog.data.len() > MAX_MODELS {
        return Err("model catalog exceeds 5000 models.".into());
    }
    let mut seen = HashSet::new();
    let mut models = vec![];
    for e in catalog.data {
        if e.id.trim().is_empty() || e.id.len() > 256 || !seen.insert(e.id.clone()) {
            return Err("returned invalid or duplicate model IDs.".into());
        }
        let id = e.id.to_ascii_lowercase();
        // Only Qwen's own families; the plan also resells other vendors, whose
        // names share suffixes like "-flash" but think differently.
        let reasoning = id.starts_with("qwen")
            && (["qwen3", "qwen4", "qwq", "qvq"]
                .iter()
                .any(|family| id.contains(family))
                || id.contains("-max")
                || id.contains("-plus")
                || id.contains("-flash"));
        models.push(Model {
            id: e.id,
            context_window: None,
            max_request_bytes: None,
            max_messages: None,
            max_tokens: 0,
            reasoning,
            reasoning_efforts: vec![],
            images: id.contains("vl") || id.contains("omni"),
        });
    }
    if models.is_empty() {
        return Err("listed no models for this plan.".into());
    }
    Ok(models)
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(10))
        .build()?)
}

/// A successful response's body, at most 8 MiB.
async fn body(mut response: reqwest::Response, failed: impl Fn() -> String) -> Result<Vec<u8>> {
    if !response.status().is_success() {
        return Err(format!(
            "model discovery returned HTTP {}.",
            response.status().as_u16()
        )
        .into());
    }
    let mut bytes = vec![];
    while let Some(chunk) = response.chunk().await.map_err(|_| failed())? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err("model catalog exceeds 8 MiB.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn fetch_chatgpt() -> Result<Vec<Model>> {
    let token = super::chatgpt::credential().await?;
    let response = client()?
        .get(format!("{}/models", super::chatgpt::RESOURCE))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not reach the ChatGPT plan model catalog.")?;
    if !response.status().is_success() {
        return Err(super::chatgpt::request_error(response.status(), None).into());
    }
    parse_chatgpt(
        &body(response, || {
            "Could not read the ChatGPT plan model catalog.".into()
        })
        .await?,
    )
}

/// Reads the account catalog and keeps models marked for display.
fn parse_chatgpt(bytes: &[u8]) -> Result<Vec<Model>> {
    #[derive(Deserialize)]
    struct Catalog {
        models: Vec<Entry>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Entry {
        slug: String,
        visibility: String,
        context_window: Option<u64>,
        input_modalities: Vec<String>,
        supported_reasoning_levels: Vec<Level>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Level {
        effort: String,
    }
    let catalog: Catalog =
        serde_json::from_slice(bytes).map_err(|_| "returned an invalid model catalog.")?;
    if catalog.models.len() > MAX_MODELS {
        return Err("model catalog exceeds 5000 models.".into());
    }
    let mut seen = HashSet::new();
    let mut models = vec![];
    for e in catalog.models {
        if e.slug.trim().is_empty()
            || e.slug.len() > 256
            || e.slug.chars().any(char::is_control)
            || !seen.insert(e.slug.clone())
        {
            return Err("returned invalid or duplicate model IDs.".into());
        }
        if e.visibility != "list" {
            continue;
        }
        // Efforts Hibiscus does not know are left out rather than sent blindly.
        let efforts = e
            .supported_reasoning_levels
            .into_iter()
            .filter_map(|l| serde_json::from_value(serde_json::Value::String(l.effort)).ok())
            .collect::<Vec<_>>();
        models.push(Model {
            id: e.slug,
            context_window: e.context_window,
            max_request_bytes: None,
            max_messages: None,
            max_tokens: 0,
            reasoning: !efforts.is_empty(),
            reasoning_efforts: efforts,
            images: e.input_modalities.iter().any(|m| m == "image"),
        });
    }
    // An empty list would leave nothing to choose; keep the previous one instead.
    if models.is_empty() {
        return Err("listed no models for this plan.".into());
    }
    Ok(models)
}

/// Reads OpenRouter and OpenCode catalogs, which share `data[].id` but name limits differently.
fn parse(bytes: &[u8]) -> Result<Vec<Model>> {
    #[derive(Deserialize)]
    struct Catalog {
        data: Vec<Entry>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Entry {
        id: String,
        // OpenRouter
        context_length: Option<u64>,
        architecture: Option<Architecture>,
        supported_parameters: Option<Vec<String>>,
        // OpenCode
        limit: Option<Limit>,
        modalities: Option<Architecture>,
        capabilities: Option<Capabilities>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Architecture {
        input_modalities: Vec<String>,
        input: Vec<String>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Limit {
        context: Option<u64>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Capabilities {
        tools: Option<Supported>,
        reasoning: Option<Supported>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Supported {
        supported: bool,
    }
    let catalog: Catalog =
        serde_json::from_slice(bytes).map_err(|_| "returned an invalid model catalog.")?;
    if catalog.data.len() > MAX_MODELS {
        return Err("model catalog exceeds 5000 models.".into());
    }
    let mut seen = HashSet::new();
    let mut models = vec![];
    for e in catalog.data {
        if e.id.trim().is_empty()
            || e.id.len() > 256
            || e.id.chars().any(char::is_control)
            || !seen.insert(e.id.clone())
        {
            return Err("returned invalid or duplicate model IDs.".into());
        }
        let params = e.supported_parameters.as_deref();
        let has = |name: &str| params.is_some_and(|p| p.iter().any(|v| v == name));
        let tools = match (&e.capabilities, params) {
            (Some(c), _) => c.tools.as_ref().is_some_and(|t| t.supported),
            (None, Some(_)) => has("tools"),
            (None, None) => true,
        };
        // Hibiscus is an agent; a model that cannot call tools cannot do the work.
        if !tools {
            continue;
        }
        let inputs = [e.architecture, e.modalities]
            .into_iter()
            .flatten()
            .flat_map(|a| a.input_modalities.into_iter().chain(a.input))
            .collect::<Vec<_>>();
        let limit = e.limit.unwrap_or_default();
        models.push(Model {
            id: e.id,
            context_window: limit.context.or(e.context_length),
            max_request_bytes: None,
            max_messages: None,
            // 0 means the provider's own output limit: the request omits max_tokens.
            // Some report output equal to the whole window, so sending it would overflow.
            max_tokens: 0,
            reasoning: e
                .capabilities
                .and_then(|c| c.reasoning)
                .is_some_and(|r| r.supported)
                || has("reasoning"),
            reasoning_efforts: vec![],
            images: inputs.iter().any(|m| m.starts_with("image")),
        });
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::super::thinking::ReasoningEffort;
    use super::*;
    use serde_json::json;

    #[test]
    fn openrouter_catalog_uses_reported_values_and_skips_models_without_tools() {
        let models = parse(&serde_json::to_vec(&json!({"data":[
            {"id":"a/agent","context_length":262144,"top_provider":{"max_completion_tokens":262144},
             "architecture":{"input_modalities":["text","image"]},"supported_parameters":["tools","reasoning"]},
            {"id":"b/chat","context_length":8192,"supported_parameters":["temperature"]},
            {"id":"c/unknown","supported_parameters":["tools"]}
        ]})).unwrap()).unwrap();
        assert_eq!(models.len(), 2);
        let m = &models[0];
        assert_eq!((m.context_window, m.max_tokens), (Some(262144), 0));
        assert!(m.images && m.reasoning);
        let m = &models[1];
        assert_eq!(
            (m.id.as_str(), m.context_window, m.max_tokens),
            ("c/unknown", None, 0)
        );
        assert!(!m.images && !m.reasoning);
    }

    #[test]
    fn opencode_catalog_uses_reported_values_and_skips_models_without_tools() {
        let models = parse(&serde_json::to_vec(&json!({"object":"list","data":[
            {"id":"kimi","limit":{"context":1048576,"output":131072},
             "modalities":{"input":["text","image/png"]},
             "capabilities":{"tools":{"supported":true},"reasoning":{"supported":true,"effort":["max"]}}},
            {"id":"embed","capabilities":{"tools":{"supported":false}}}
        ]})).unwrap()).unwrap();
        assert_eq!(models.len(), 1);
        let m = &models[0];
        assert_eq!((m.context_window, m.max_tokens), (Some(1048576), 0));
        assert!(m.images && m.reasoning);
    }

    #[test]
    fn chatgpt_catalog_keeps_listed_models_with_their_limits_and_efforts() {
        let models = parse_chatgpt(json!({"models":[
            {"slug":"gpt-a","visibility":"list","context_window":272000,"input_modalities":["text","image"],
             "supported_reasoning_levels":[{"effort":"low"},{"effort":"max"},{"effort":"future"}],"base_instructions":"x"},
            {"slug":"hidden","visibility":"hide"},
            {"slug":"gpt-b","visibility":"list","input_modalities":["text"]}
        ]}).to_string().as_bytes()).unwrap();
        assert_eq!(models.len(), 2);
        let a = &models[0];
        assert_eq!(
            (a.id.as_str(), a.context_window, a.images, a.reasoning),
            ("gpt-a", Some(272000), true, true)
        );
        assert_eq!(
            a.reasoning_efforts,
            [ReasoningEffort::Low, ReasoningEffort::Max]
        );
        assert_eq!(
            (models[1].id.as_str(), models[1].reasoning, models[1].images),
            ("gpt-b", false, false)
        );
        assert!(parse_chatgpt(br#"{"models":[{"slug":"h","visibility":"hide"}]}"#).is_err());
        assert!(parse_chatgpt(
            br#"{"models":[{"slug":"x","visibility":"list"},{"slug":"x","visibility":"list"}]}"#
        )
        .is_err());
        assert!(parse_chatgpt(b"{}").is_err());
    }

    #[test]
    fn invalid_catalogs_are_rejected() {
        assert!(parse(b"{}").is_err());
        assert!(parse(br#"{"data":[{"id":"x"},{"id":"x"}]}"#).is_err());
        assert!(parse(br#"{"data":[{"id":" "}]}"#).is_err());
    }

    #[test]
    fn builtins_are_added_once_and_configured_models_are_not_discovered() {
        let mut config: Config = serde_json::from_value(json!({"providers":[
            {"id":"openrouter","baseUrl":"https://openrouter.ai/api/v1","api":"chat_completions","models":[{"id":"mine"}]}
        ]})).unwrap();
        install(&mut config);
        install(&mut config);
        assert_eq!(
            config
                .providers
                .iter()
                .filter(|p| p.id == "opencode-go")
                .count(),
            1
        );
        assert!(discovered(&config, "opencode-go") && !discovered(&config, "openrouter"));
        let go = config
            .providers
            .iter()
            .find(|p| p.id == "opencode-go")
            .unwrap();
        assert_eq!(models_url(go), "https://opencode.ai/inference/go/v1/models");
        let mut custom = go.clone();
        custom.base_url = "http://127.0.0.1:9/v1/".into();
        assert_eq!(models_url(&custom), "http://127.0.0.1:9/v1/models");
    }
    #[test]
    fn qwen_plan_catalog_lists_every_model_and_marks_thinking_families() {
        let bytes = serde_json::json!({"data":[
            {"id":"qwen4-max"},
            {"id":"qwen3.8-max"},
            {"id":"qwen-flash"},
            {"id":"qwen3-vl-plus"},
            {"id":"qwen-turbo"},
            {"id":"deepseek-v4.1-flash"},
        ]})
        .to_string();
        let models = parse_qwen(bytes.as_bytes()).unwrap();
        assert_eq!(models.len(), 6, "the whole plan list, not a curated few");
        let by_id = |id: &str| models.iter().find(|m| m.id == id).unwrap();
        assert!(by_id("qwen4-max").reasoning);
        assert!(by_id("qwen3.8-max").reasoning);
        assert!(by_id("qwen-flash").reasoning);
        assert!(by_id("qwen3-vl-plus").reasoning);
        assert!(by_id("qwen3-vl-plus").images);
        assert!(!by_id("qwen-turbo").reasoning);
        assert!(!by_id("deepseek-v4.1-flash").reasoning);
        assert!(parse_qwen(br#"{"data":[]}"#).is_err());
    }
    #[test]
    fn one_resolver_fills_windows_for_every_provider_without_overriding_catalogs() {
        let mut providers: Vec<Provider> = serde_json::from_value(serde_json::json!([
            {"id":"qwen-cloud","baseUrl":"https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1","api":"chat_completions",
             "models":[{"id":"qwen3.8-flash"},{"id":"qwen3-max"},{"id":"qwen4-max"},{"id":"someone-unknown"}]},
            {"id":"openrouter","baseUrl":"https://openrouter.ai/api/v1","api":"chat_completions",
             "models":[{"id":"deepseek/deepseek-v4.1-flash"},{"id":"x/y","contextWindow":12345}]}
        ]))
        .unwrap();
        fill_context_windows(&mut providers);
        let win = |p: usize, m: usize| providers[p].models[m].context_window;
        assert_eq!(win(0, 0), Some(1_000_000));
        assert_eq!(win(0, 1), Some(262_144));
        assert_eq!(win(0, 2), Some(1_000_000));
        assert_eq!(win(0, 3), None, "unknown families stay unknown");
        assert_eq!(win(1, 0), Some(1_048_576));
        assert_eq!(win(1, 1), Some(12345), "a reported window wins");
    }
}
