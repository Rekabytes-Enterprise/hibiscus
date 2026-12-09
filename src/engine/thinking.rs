//! Model-specific choices. Session-v1 stores omission as "off"; Rooxcode presents
//! that as Default, distinct from the explicit advertised effort "none".
use super::config::{self, Api, Authentication, Model, Provider};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl ReasoningEffort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }
}

pub(super) enum Policy<'a> {
    Rooxcode(&'a [ReasoningEffort]),
    /// Efforts the plan catalog lists for the model; empty means low, medium and high.
    Responses(&'a [ReasoningEffort]),
    /// Chat Completions catalogs (OpenCode Go, OpenRouter) that advertise efforts.
    ChatCompletions(&'a [ReasoningEffort]),
    /// Qwen hybrid thinking: an on/off switch plus per-model effort levels.
    Qwen(&'a [ReasoningEffort]),
    /// Anthropic extended thinking, requested as a token budget.
    Anthropic,
    Ornith,
    Disabled,
}

/// Whether a provider is Alibaba's Qwen cloud (Model Studio / Token Plan).
pub(super) fn is_qwen(provider: &Provider) -> bool {
    let id = provider.id.to_ascii_lowercase();
    id.contains("qwen")
        || id.contains("dashscope")
        || id.contains("token-plan")
        || reqwest::Url::parse(&provider.base_url).is_ok_and(|url| {
            url.host_str().is_some_and(|host| {
                host.ends_with("maas.aliyuncs.com") || host.contains("dashscope")
            })
        })
}

impl<'a> Policy<'a> {
    pub fn for_model(provider: &Provider, model: &'a Model) -> Self {
        if provider.authentication == Authentication::Rooxcode {
            Self::Rooxcode(if model.reasoning {
                &model.reasoning_efforts
            } else {
                &[]
            })
        } else if model.reasoning && provider.api == Api::Responses {
            // Only ChatGPT plan discovery lists efforts; configured models keep low/medium/high.
            Self::Responses(if provider.authentication == Authentication::ChatGptPlan {
                &model.reasoning_efforts
            } else {
                &[]
            })
        } else if model.reasoning
            && provider.api == Api::ChatCompletions
            && matches!(
                provider.authentication,
                Authentication::ApiKey | Authentication::Local
            )
            && provider.id.eq_ignore_ascii_case("ornith")
            && reqwest::Url::parse(&provider.base_url).is_ok_and(|url| config::private(&url))
        {
            Self::Ornith
        } else if model.reasoning && provider.api == Api::ChatCompletions && is_qwen(provider) {
            Self::Qwen(&model.reasoning_efforts)
        } else if model.reasoning
            && provider.api == Api::ChatCompletions
            && matches!(
                provider.authentication,
                Authentication::ApiKey | Authentication::Local
            )
        {
            Self::ChatCompletions(&model.reasoning_efforts)
        } else if model.reasoning && provider.api == Api::Anthropic {
            Self::Anthropic
        } else {
            Self::Disabled
        }
    }

    pub fn levels(&self) -> Vec<&'static str> {
        match self {
            Self::Rooxcode(efforts) => std::iter::once("default")
                .chain(efforts.iter().map(|effort| effort.as_str()))
                .collect(),
            Self::Responses([]) => vec!["off", "low", "medium", "high"],
            Self::Responses(efforts) => std::iter::once("off")
                .chain(efforts.iter().map(|effort| effort.as_str()))
                .collect(),
            Self::ChatCompletions([]) | Self::Qwen([]) => vec!["off", "low", "medium", "high"],
            Self::ChatCompletions(efforts) | Self::Qwen(efforts) => std::iter::once("off")
                .chain(efforts.iter().map(|effort| effort.as_str()))
                .collect(),
            Self::Anthropic => vec!["off", "low", "medium", "high"],
            Self::Ornith => vec!["off", "on"],
            Self::Disabled => vec!["off"],
        }
    }

    pub fn supports_stored(&self, level: &str) -> bool {
        level == "off"
            || match self {
                Self::Rooxcode(efforts) => efforts.iter().any(|effort| effort.as_str() == level),
                Self::Responses(_) | Self::ChatCompletions(_) | Self::Qwen(_) | Self::Anthropic => {
                    self.levels().contains(&level)
                }
                Self::Ornith => level == "on",
                Self::Disabled => false,
            }
    }

    pub fn requested(&self, level: &str) -> Option<String> {
        self.levels()
            .contains(&level)
            .then(|| if level == "default" { "off" } else { level }.to_owned())
    }

    pub fn rooxcode_effort(&self, stored: &str) -> Option<ReasoningEffort> {
        match self {
            Self::Rooxcode(efforts) => efforts.iter().copied().find(|e| e.as_str() == stored),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ornith_thinking_requires_local_chat_completions_and_model_opt_in() {
        let mut provider: Provider = serde_json::from_value(serde_json::json!({
            "id":"Ornith", "baseUrl":"http://localhost:8080/v1", "api":"chat_completions"
        }))
        .unwrap();
        let mut model: Model =
            serde_json::from_value(serde_json::json!({"id":"model","reasoning":true})).unwrap();
        let policy = Policy::for_model(&provider, &model);
        assert_eq!(policy.levels(), ["off", "on"]);
        assert!(policy.supports_stored("on"));
        assert!(!policy.supports_stored("low"));
        model.reasoning = false;
        assert_eq!(Policy::for_model(&provider, &model).levels(), ["off"]);
        model.reasoning = true;
        // Ornith's on/off policy is local-only; elsewhere a reasoning model on
        // Chat Completions gets the ordinary effort list instead of nothing.
        provider.id = "another-local-provider".into();
        assert_eq!(
            Policy::for_model(&provider, &model).levels(),
            ["off", "low", "medium", "high"]
        );
        provider.id = "ornith".into();
        provider.base_url = "https://example.org/v1".into();
        assert_eq!(
            Policy::for_model(&provider, &model).levels(),
            ["off", "low", "medium", "high"]
        );
    }

    #[test]
    fn catalog_efforts_and_qwen_and_anthropic_get_real_selections() {
        let mut provider: Provider = serde_json::from_value(serde_json::json!({
            "id":"opencode-go", "baseUrl":"https://opencode.ai/inference/go/openai/v1", "api":"chat_completions"
        }))
        .unwrap();
        let mut model: Model = serde_json::from_value(serde_json::json!({
            "id":"model","reasoning":true,"reasoningEfforts":["low","high"]
        }))
        .unwrap();
        assert_eq!(
            Policy::for_model(&provider, &model).levels(),
            ["off", "low", "high"]
        );
        provider.id = "qwen-cloud".into();
        provider.base_url =
            "https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1".into();
        assert!(matches!(
            Policy::for_model(&provider, &model),
            Policy::Qwen(_)
        ));
        assert_eq!(
            Policy::for_model(&provider, &model).levels(),
            ["off", "low", "high"]
        );
        provider.api = Api::Anthropic;
        provider.base_url = "https://api.anthropic.com/v1".into();
        assert_eq!(
            Policy::for_model(&provider, &model).levels(),
            ["off", "low", "medium", "high"]
        );
        model.reasoning = false;
        assert_eq!(Policy::for_model(&provider, &model).levels(), ["off"]);
    }

    #[test]
    fn default_and_none_remain_distinct_and_existing_providers_keep_their_levels() {
        let policy = Policy::Rooxcode(&[ReasoningEffort::None, ReasoningEffort::Max]);
        assert_eq!(policy.levels(), ["default", "none", "max"]);
        assert_eq!(policy.requested("default").as_deref(), Some("off"));
        assert_eq!(policy.requested("none").as_deref(), Some("none"));
        assert_eq!(policy.rooxcode_effort("off"), None);
        assert_eq!(policy.rooxcode_effort("none"), Some(ReasoningEffort::None));
        assert!(!policy.supports_stored("high"));
        assert_eq!(Policy::Rooxcode(&[]).levels(), ["default"]);
        assert_eq!(
            Policy::Responses(&[]).levels(),
            ["off", "low", "medium", "high"]
        );
        assert!(Policy::Responses(&[]).supports_stored("high"));
        assert!(!Policy::Responses(&[]).supports_stored("none"));
        let listed = Policy::Responses(&[ReasoningEffort::Low, ReasoningEffort::Max]);
        assert_eq!(listed.levels(), ["off", "low", "max"]);
        assert!(listed.supports_stored("max") && !listed.supports_stored("high"));
        assert_eq!(Policy::Disabled.levels(), ["off"]);
        assert!(!Policy::Disabled.supports_stored("high"));
        for (wire, effort) in [
            ("none", ReasoningEffort::None),
            ("minimal", ReasoningEffort::Minimal),
            ("low", ReasoningEffort::Low),
            ("medium", ReasoningEffort::Medium),
            ("high", ReasoningEffort::High),
            ("xhigh", ReasoningEffort::Xhigh),
            ("max", ReasoningEffort::Max),
        ] {
            assert_eq!(serde_json::to_value(effort).unwrap(), wire);
            assert_eq!(effort.as_str(), wire);
        }
    }
}
