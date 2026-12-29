use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use jiff::civil::{Date, DateTime};
use jiff::Timestamp;
use reqwest::blocking::{Client, Response};
use reqwest::StatusCode;
use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::dates::{BasicDateParser, DateParseResult};
use crate::error::{AgletError, Result};
use crate::matcher::{Classifier, ImplicitMatchSource, MatchText};
use crate::model::{
    is_reserved_category_name, AssignmentSource, CategoryId, CategoryValueKind, Item, ItemId,
    RecurrenceRule,
};
use crate::store::Store;

pub const CLASSIFICATION_CONFIG_KEY: &str = "classification.config.v1";
/// Where `--debug` classification logging goes. Under the platform temp
/// directory so it also works where `/tmp` does not exist.
pub fn classification_debug_log_path() -> std::path::PathBuf {
    std::env::temp_dir().join("aglet-classification-debug.log")
}

/// Append one timestamped line to the classification debug log. Failures
/// are ignored: debug logging must never break classification.
pub fn append_classification_debug_log(message: &str) {
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(classification_debug_log_path())
    {
        let _ = writeln!(file, "[{}] {message}", jiff::Zoned::now());
    }
}
pub const PROVIDER_ID_IMPLICIT_STRING: &str = "implicit_string";
/// Starts the stored rationale of a match on a category's name; the name and a
/// closing quote follow. `Assignment::matched_category_name` reads it back.
pub(crate) const MATCHED_NAME_PREFIX: &str = "matched category name '";
pub const PROVIDER_ID_WHEN_PARSER: &str = "when_parser";
pub const PROVIDER_ID_OLLAMA_OPENAI_COMPAT: &str = "ollama_openai_compat";
pub const PROVIDER_ID_OPENROUTER: &str = "openrouter";
pub const PROVIDER_ID_OPENAI: &str = "openai";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ClassificationConfig {
    pub enabled: bool,
    pub literal_mode: LiteralClassificationMode,
    pub semantic_mode: SemanticClassificationMode,
    pub semantic_provider: SemanticProviderKind,
    pub run_on_item_save: bool,
    pub run_on_category_change: bool,
    pub enabled_providers: Vec<ProviderConfig>,
    pub ollama: OllamaProviderSettings,
    pub openrouter: HostedProviderSettings,
    pub openai: HostedProviderSettings,
}

impl Default for ClassificationConfig {
    fn default() -> Self {
        let mut config = Self {
            enabled: true,
            literal_mode: LiteralClassificationMode::AutoApply,
            semantic_mode: SemanticClassificationMode::Off,
            semantic_provider: SemanticProviderKind::Ollama,
            run_on_item_save: true,
            run_on_category_change: true,
            enabled_providers: Vec::new(),
            ollama: OllamaProviderSettings::default(),
            openrouter: HostedProviderSettings::new("nvidia/llama-3.3-nemotron-super-49b-v1:free"),
            openai: HostedProviderSettings::new("gpt-5.4-nano"),
        };
        config.ensure_provider_defaults();
        config
    }
}

#[derive(Debug, Deserialize)]
struct ClassificationConfigWire {
    enabled: Option<bool>,
    literal_mode: Option<LiteralClassificationMode>,
    semantic_mode: Option<SemanticClassificationMode>,
    semantic_provider: Option<SemanticProviderKind>,
    continuous_mode: Option<LegacyContinuousMode>,
    run_on_item_save: Option<bool>,
    run_on_category_change: Option<bool>,
    enabled_providers: Option<Vec<ProviderConfig>>,
    ollama: Option<OllamaProviderSettings>,
    openrouter: Option<HostedProviderSettings>,
    openai: Option<HostedProviderSettings>,
}

impl<'de> Deserialize<'de> for ClassificationConfig {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = ClassificationConfigWire::deserialize(deserializer)?;
        let defaults = ClassificationConfig::default();
        let (literal_mode, semantic_mode) = match wire.continuous_mode {
            // The legacy single mode overrides the split modes.
            Some(legacy) => legacy.into_modes(),
            None => (
                wire.literal_mode.unwrap_or(defaults.literal_mode),
                wire.semantic_mode.unwrap_or(defaults.semantic_mode),
            ),
        };
        let mut config = ClassificationConfig {
            enabled: wire.enabled.unwrap_or(defaults.enabled),
            literal_mode,
            semantic_mode,
            semantic_provider: wire.semantic_provider.unwrap_or(defaults.semantic_provider),
            run_on_item_save: wire.run_on_item_save.unwrap_or(defaults.run_on_item_save),
            run_on_category_change: wire
                .run_on_category_change
                .unwrap_or(defaults.run_on_category_change),
            enabled_providers: wire.enabled_providers.unwrap_or(defaults.enabled_providers),
            ollama: wire.ollama.unwrap_or(defaults.ollama),
            openrouter: wire.openrouter.unwrap_or(defaults.openrouter),
            openai: wire.openai.unwrap_or(defaults.openai),
        };

        config.ensure_provider_defaults();
        config.sync_enabled_flag();
        Ok(config)
    }
}

impl ClassificationConfig {
    pub fn should_run_continuously(&self) -> bool {
        self.enabled
            && (self.literal_mode != LiteralClassificationMode::Off
                || self.semantic_mode != SemanticClassificationMode::Off)
    }

    pub fn provider_enabled(&self, provider_id: &str) -> bool {
        self.enabled_providers
            .iter()
            .find(|cfg| cfg.provider_id == provider_id)
            .is_some_and(|cfg| cfg.enabled)
    }

    pub fn set_provider_enabled(&mut self, provider_id: &str, enabled: bool) {
        if let Some(provider) = self
            .enabled_providers
            .iter_mut()
            .find(|cfg| cfg.provider_id == provider_id)
        {
            provider.enabled = enabled;
        } else {
            self.enabled_providers.push(ProviderConfig {
                provider_id: provider_id.to_string(),
                enabled,
                mode: ProviderMode::InlineIfCheap,
            });
        }
    }

    pub fn sync_enabled_flag(&mut self) {
        self.enabled = self.literal_mode != LiteralClassificationMode::Off
            || self.semantic_mode != SemanticClassificationMode::Off;
    }

    /// Add the built-in literal providers, enabled, when the list lacks them.
    fn ensure_provider_defaults(&mut self) {
        for provider_id in [PROVIDER_ID_IMPLICIT_STRING, PROVIDER_ID_WHEN_PARSER] {
            if !self
                .enabled_providers
                .iter()
                .any(|cfg| cfg.provider_id == provider_id)
            {
                self.set_provider_enabled(provider_id, true);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum LiteralClassificationMode {
    Off,
    AutoApply,
    SuggestReview,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SemanticClassificationMode {
    Off,
    SuggestReview,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SemanticProviderKind {
    Ollama,
    OpenRouter,
    OpenAi,
}

#[derive(Debug, Clone, Copy, Deserialize)]
enum LegacyContinuousMode {
    Off,
    AutoApply,
    SuggestReview,
}

impl LegacyContinuousMode {
    fn into_modes(self) -> (LiteralClassificationMode, SemanticClassificationMode) {
        match self {
            Self::Off => (
                LiteralClassificationMode::Off,
                SemanticClassificationMode::Off,
            ),
            Self::AutoApply => (
                LiteralClassificationMode::AutoApply,
                SemanticClassificationMode::Off,
            ),
            Self::SuggestReview => (
                LiteralClassificationMode::SuggestReview,
                SemanticClassificationMode::SuggestReview,
            ),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderConfig {
    pub provider_id: String,
    pub enabled: bool,
    pub mode: ProviderMode,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ProviderMode {
    InlineIfCheap,
    Background,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OllamaProviderSettings {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    pub timeout_secs: u64,
}

impl Default for OllamaProviderSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            model: "mistral".to_string(),
            timeout_secs: 30,
        }
    }
}

/// Model and timeout for a hosted API (OpenRouter, OpenAI).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostedProviderSettings {
    pub model: String,
    pub timeout_secs: u64,
}

impl HostedProviderSettings {
    /// `model` with the default 60 s timeout.
    fn new(model: &str) -> Self {
        Self {
            model: model.to_string(),
            timeout_secs: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryDescriptor {
    pub id: CategoryId,
    pub name: String,
    pub match_category_name: bool,
    pub also_match: Vec<String>,
    pub parent_id: Option<CategoryId>,
    pub value_kind: CategoryValueKind,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassificationRequest {
    pub item_id: ItemId,
    pub text: String,
    pub note: Option<String>,
    pub when_date: Option<DateTime>,
    pub current_category_ids: Vec<CategoryId>,
    pub numeric_values: Vec<(CategoryId, Decimal)>,
    pub literal_candidate_categories: Vec<CategoryDescriptor>,
    pub semantic_candidate_categories: Vec<CategoryDescriptor>,
    /// Name lookup for all categories (including assigned ones excluded from
    /// semantic candidates). Used to resolve UUIDs to human-readable names in
    /// the Ollama prompt.
    pub all_category_names: HashMap<CategoryId, String>,
}

impl ClassificationRequest {
    pub fn match_text(&self) -> String {
        match self.note.as_deref() {
            Some(note) if !note.trim().is_empty() => format!("{} {}", self.text, note),
            _ => self.text.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassificationCandidate {
    pub item_id: ItemId,
    pub assignment: CandidateAssignment,
    pub provider: String,
    pub model: Option<String>,
    pub confidence: Option<f32>,
    pub rationale: Option<String>,
    pub context_hash: String,
    /// The repeat a date phrase asks for ("every monday"), with a `When`.
    pub recurrence: Option<RecurrenceRule>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CandidateAssignment {
    Category(CategoryId),
    When(DateTime),
}

impl CandidateAssignment {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Category(_) => "category",
            Self::When(_) => "when",
        }
    }

    pub fn stable_key(&self) -> String {
        match self {
            Self::Category(category_id) => format!("category:{category_id}"),
            Self::When(value) => format!("when:{value}"),
        }
    }

    pub fn category_id(&self) -> Option<CategoryId> {
        match self {
            Self::Category(category_id) => Some(*category_id),
            Self::When(_) => None,
        }
    }

    pub fn when_value(&self) -> Option<DateTime> {
        match self {
            Self::When(value) => Some(*value),
            Self::Category(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuggestionStatus {
    Pending,
    Accepted,
    Rejected,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassificationSuggestion {
    pub id: Uuid,
    pub item_id: ItemId,
    pub assignment: CandidateAssignment,
    pub provider_id: String,
    pub model: Option<String>,
    pub confidence: Option<f32>,
    pub rationale: Option<String>,
    pub status: SuggestionStatus,
    pub context_hash: String,
    pub item_revision_hash: String,
    pub created_at: Timestamp,
    pub decided_at: Option<Timestamp>,
}

impl ClassificationSuggestion {
    pub fn from_candidate(
        candidate: &ClassificationCandidate,
        item_revision_hash: String,
        status: SuggestionStatus,
    ) -> Self {
        let identity = format!(
            "{}:{}:{}:{}",
            candidate.item_id,
            item_revision_hash,
            candidate.provider,
            candidate.assignment.stable_key()
        );
        let decided_at = (status != SuggestionStatus::Pending).then(Timestamp::now);
        Self {
            id: Uuid::new_v5(&Uuid::NAMESPACE_OID, identity.as_bytes()),
            item_id: candidate.item_id,
            assignment: candidate.assignment.clone(),
            provider_id: candidate.provider.clone(),
            model: candidate.model.clone(),
            confidence: candidate.confidence,
            rationale: candidate.rationale.clone(),
            status,
            context_hash: candidate.context_hash.clone(),
            item_revision_hash,
            created_at: Timestamp::now(),
            decided_at,
        }
    }
}

pub trait ClassificationProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn classify(&self, request: &ClassificationRequest) -> Result<ProviderClassificationResult>;
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ProviderClassificationResult {
    pub candidates: Vec<ClassificationCandidate>,
    pub debug_summary: Option<String>,
}

/// A fully resolved OpenAI-compatible chat-completions endpoint. Ollama,
/// OpenRouter, and OpenAI all speak this protocol and differ only in the
/// values held here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEndpoint {
    /// Recorded on suggestions as their provider id.
    pub provider_id: &'static str,
    /// Name used in user-facing messages.
    pub label: &'static str,
    pub base_url: String,
    /// Environment variable holding the API key; `None` for keyless endpoints.
    pub api_key_env: Option<&'static str>,
    pub model: String,
    pub timeout_secs: u64,
    /// Ask the server to constrain its reply to a JSON object.
    pub json_response_format: bool,
}

impl ChatEndpoint {
    /// The API key from the environment, if this endpoint needs one and it is set.
    pub fn api_key(&self) -> Option<String> {
        std::env::var(self.api_key_env?)
            .ok()
            .filter(|key| !key.trim().is_empty())
    }

    /// Sort a failed request into `LlmUnavailable`, with a reason a user can
    /// act on, or an error about this one request, such as HTTP 500.
    fn request_error(&self, err: reqwest::Error) -> AgletError {
        let Self {
            label,
            base_url,
            timeout_secs,
            ..
        } = self;
        let status = err.status();
        if status.is_some_and(|status| {
            status != StatusCode::UNAUTHORIZED && status != StatusCode::TOO_MANY_REQUESTS
        }) {
            return storage_error(err);
        }
        let reason = match self.api_key_env {
            _ if err.is_timeout() => format!(
                "{label} timed out ({timeout_secs}s) — try a smaller model or increase timeout in Global Settings"
            ),
            Some(env) if status == Some(StatusCode::UNAUTHORIZED) => {
                format!("{label}: invalid API key — check ${env}")
            }
            None if err.is_connect() => {
                format!("{label} not reachable at {base_url} — is it running?")
            }
            _ => {
                // reqwest's own message leaves out the cause.
                let mut cause: &dyn std::error::Error = &err;
                while let Some(source) = cause.source() {
                    cause = source;
                }
                format!("{label} error: {cause}")
            }
        };
        AgletError::LlmUnavailable { reason }
    }
}

impl ClassificationConfig {
    /// The endpoint for the configured semantic provider.
    pub fn semantic_endpoint(&self) -> ChatEndpoint {
        match self.semantic_provider {
            SemanticProviderKind::Ollama => ChatEndpoint {
                provider_id: PROVIDER_ID_OLLAMA_OPENAI_COMPAT,
                label: "Ollama",
                base_url: self.ollama.base_url.clone(),
                api_key_env: None,
                model: self.ollama.model.clone(),
                timeout_secs: self.ollama.timeout_secs,
                json_response_format: true,
            },
            SemanticProviderKind::OpenRouter => ChatEndpoint {
                provider_id: PROVIDER_ID_OPENROUTER,
                label: "OpenRouter",
                base_url: OPENROUTER_BASE_URL.to_string(),
                api_key_env: Some("OPENROUTER_API_KEY"),
                model: self.openrouter.model.clone(),
                timeout_secs: self.openrouter.timeout_secs,
                json_response_format: false,
            },
            SemanticProviderKind::OpenAi => ChatEndpoint {
                provider_id: PROVIDER_ID_OPENAI,
                label: "OpenAI",
                base_url: OPENAI_BASE_URL.to_string(),
                api_key_env: Some("OPENAI_API_KEY"),
                model: self.openai.model.clone(),
                timeout_secs: self.openai.timeout_secs,
                json_response_format: false,
            },
        }
    }
}

const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";
const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatCompletion {
    pub content: String,
    pub usage: Option<OpenAiUsage>,
}

/// Sends one chat-completions request. The seam tests use to fake the LLM.
/// Fails with `AgletError::LlmUnavailable` when the server gave no answer.
pub trait ChatTransport: Send + Sync {
    fn complete(
        &self,
        endpoint: &ChatEndpoint,
        api_key: Option<&str>,
        system_prompt: &str,
        user_prompt: &str,
    ) -> Result<Option<ChatCompletion>>;
}

#[derive(Debug, Deserialize)]
struct OllamaModelEntry {
    id: String,
}

#[derive(Debug, Deserialize)]
struct OllamaModelListResponse {
    data: Vec<OllamaModelEntry>,
}

fn storage_error(err: reqwest::Error) -> AgletError {
    AgletError::StorageError {
        source: Box::new(err),
    }
}

/// Queries the Ollama API for available models.
pub fn list_ollama_models(settings: &OllamaProviderSettings) -> Result<Vec<String>> {
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(storage_error)?;
    let url = format!("{}/models", settings.base_url.trim_end_matches('/'));
    let parsed: OllamaModelListResponse = client
        .get(url)
        .send()
        .map_err(storage_error)?
        .error_for_status()
        .map_err(storage_error)?
        .json()
        .map_err(storage_error)?;
    let mut models: Vec<String> = parsed.data.into_iter().map(|entry| entry.id).collect();
    models.sort();
    Ok(models)
}

#[derive(Debug, Default)]
pub struct ReqwestChatTransport;

impl ChatTransport for ReqwestChatTransport {
    fn complete(
        &self,
        endpoint: &ChatEndpoint,
        api_key: Option<&str>,
        system_prompt: &str,
        user_prompt: &str,
    ) -> Result<Option<ChatCompletion>> {
        let client = Client::builder()
            .timeout(Duration::from_secs(endpoint.timeout_secs))
            .build()
            .map_err(storage_error)?;
        let mut body = json!({
            "model": endpoint.model,
            "messages": [
                {"role": "system", "content": system_prompt},
                {"role": "user", "content": user_prompt}
            ],
            "temperature": 0.2
        });
        if endpoint.json_response_format {
            body["response_format"] = json!({"type": "json_object"});
        }
        let mut request = client
            .post(format!(
                "{}/chat/completions",
                endpoint.base_url.trim_end_matches('/')
            ))
            .json(&body);
        if let Some(api_key) = api_key {
            request = request.header("Authorization", format!("Bearer {api_key}"));
        }
        let body = request
            .send()
            .and_then(Response::error_for_status)
            .and_then(Response::bytes)
            .map_err(|err| endpoint.request_error(err))?;
        let OpenAiChatCompletionResponse { choices, usage } = serde_json::from_slice(&body)?;
        Ok(choices
            .into_iter()
            .next()
            .map(|choice| ChatCompletion {
                content: choice.message.content.trim().to_string(),
                usage,
            })
            .filter(|completion| !completion.content.is_empty()))
    }
}

#[derive(Debug, Deserialize)]
struct OpenAiChatCompletionResponse {
    choices: Vec<OpenAiChatChoice>,
    usage: Option<OpenAiUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChatChoice {
    message: OpenAiChatMessage,
}

#[derive(Debug, Deserialize)]
struct OpenAiChatMessage {
    content: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct OpenAiUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    #[serde(default)]
    pub prompt_tokens_details: Option<OpenAiPromptTokensDetails>,
    #[serde(default)]
    pub completion_tokens_details: Option<OpenAiCompletionTokensDetails>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct OpenAiPromptTokensDetails {
    #[serde(default)]
    pub cached_tokens: Option<u64>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct OpenAiCompletionTokensDetails {
    #[serde(default)]
    pub reasoning_tokens: Option<u64>,
}

pub struct ImplicitStringProvider<'a> {
    pub classifier: &'a dyn Classifier,
}

impl ClassificationProvider for ImplicitStringProvider<'_> {
    fn id(&self) -> &'static str {
        PROVIDER_ID_IMPLICIT_STRING
    }

    fn classify(&self, request: &ClassificationRequest) -> Result<ProviderClassificationResult> {
        let match_text = MatchText::new(&request.match_text());
        let mut out = Vec::new();
        for category in &request.literal_candidate_categories {
            let Some(matched) = self.classifier.classify(
                &match_text,
                &category.name,
                category.match_category_name,
                &category.also_match,
            ) else {
                continue;
            };
            let prefix = match matched.source {
                ImplicitMatchSource::CategoryName => MATCHED_NAME_PREFIX,
                ImplicitMatchSource::AlsoMatch => "matched also-match term '",
            };
            let rationale = format!("{prefix}{}'", matched.matched_term);
            out.push(literal_candidate(
                request,
                self.id(),
                CandidateAssignment::Category(category.id),
                rationale,
            ));
        }
        Ok(ProviderClassificationResult {
            candidates: out,
            debug_summary: None,
        })
    }
}

/// A certain (confidence 1.0) candidate from a non-LLM provider.
fn literal_candidate(
    request: &ClassificationRequest,
    provider: &str,
    assignment: CandidateAssignment,
    rationale: String,
) -> ClassificationCandidate {
    ClassificationCandidate {
        item_id: request.item_id,
        assignment,
        provider: provider.to_string(),
        model: None,
        confidence: Some(1.0),
        rationale: Some(rationale),
        context_hash: "request:v1".to_string(),
        recurrence: None,
    }
}

pub struct WhenParserProvider {
    pub parser: BasicDateParser,
    pub reference_date: Date,
}

impl ClassificationProvider for WhenParserProvider {
    fn id(&self) -> &'static str {
        PROVIDER_ID_WHEN_PARSER
    }

    fn classify(&self, request: &ClassificationRequest) -> Result<ProviderClassificationResult> {
        let (parsed, recurrence) = match self.parser.parse_title(&request.text, self.reference_date)
        {
            Some(DateParseResult::OneTime(parsed)) => (parsed, None),
            Some(DateParseResult::Recurring { first_date, rule }) => (first_date, Some(rule)),
            None => return Ok(ProviderClassificationResult::default()),
        };
        let matched_text = request
            .text
            .get(parsed.span.0..parsed.span.1)
            .unwrap_or("")
            .to_string();

        let candidate = literal_candidate(
            request,
            self.id(),
            CandidateAssignment::When(parsed.datetime),
            format!("parsed date expression '{}'", matched_text),
        );
        Ok(ProviderClassificationResult {
            candidates: vec![ClassificationCandidate {
                recurrence,
                ..candidate
            }],
            debug_summary: None,
        })
    }
}

/// LLM classification over any OpenAI-compatible endpoint.
pub struct SemanticProvider<'a> {
    pub endpoint: ChatEndpoint,
    pub transport: &'a dyn ChatTransport,
    pub debug: bool,
}

impl SemanticProvider<'_> {
    fn skipped(reason: String) -> Result<ProviderClassificationResult> {
        Ok(ProviderClassificationResult {
            candidates: Vec::new(),
            debug_summary: Some(reason),
        })
    }

    /// Ask the LLM about one item. A bad reply is an empty result;
    /// `AgletError::LlmUnavailable` means there was no reply.
    pub fn ask(&self, request: &ClassificationRequest) -> Result<ProviderClassificationResult> {
        let endpoint = &self.endpoint;
        let dbg = |message: &str| {
            if self.debug {
                append_classification_debug_log(&format!("{}: {message}", endpoint.label));
            }
        };

        let api_key = endpoint.api_key();
        if let (Some(env), None) = (endpoint.api_key_env, &api_key) {
            dbg(&format!("no API key: {env} not set"));
            return Self::skipped(format!("{}: {env} not set", endpoint.label));
        }

        dbg(&format!(
            "classify called: model={:?} base_url={:?} semantic_cats={}",
            endpoint.model,
            endpoint.base_url,
            request.semantic_candidate_categories.len()
        ));
        if endpoint.model.trim().is_empty()
            || endpoint.base_url.trim().is_empty()
            || request.semantic_candidate_categories.is_empty()
        {
            dbg("early return: precondition failed");
            return Ok(ProviderClassificationResult::default());
        }

        let user_prompt = build_semantic_user_prompt(request);
        dbg(&format!("user_prompt:\n{user_prompt}"));
        let completion = match self.transport.complete(
            endpoint,
            api_key.as_deref(),
            SEMANTIC_SYSTEM_PROMPT,
            &user_prompt,
        ) {
            Ok(completion) => completion,
            Err(err) => {
                dbg(&format!("transport error: {err}"));
                return match err {
                    AgletError::LlmUnavailable { .. } => Err(err),
                    _ => Self::skipped(format!("{} error: {err}", endpoint.label)),
                };
            }
        };
        let Some(completion) = completion else {
            dbg("empty response from transport");
            return Self::skipped(format!("semantic[{}]: empty response", endpoint.model));
        };

        log_completion_usage_debug(&dbg, &completion);
        dbg(&format!("response: {}", completion.content));

        let result =
            parse_semantic_suggestions(request, &completion.content, &endpoint.model, self.id());
        dbg(&format!(
            "parse result: {} candidates, debug={:?}",
            result.candidates.len(),
            result.debug_summary
        ));
        Ok(result)
    }
}

impl ClassificationProvider for SemanticProvider<'_> {
    fn id(&self) -> &'static str {
        self.endpoint.provider_id
    }

    /// `ask`, with an unavailable LLM reported in the debug summary so the
    /// other providers' candidates still count.
    fn classify(&self, request: &ClassificationRequest) -> Result<ProviderClassificationResult> {
        match self.ask(request) {
            Err(AgletError::LlmUnavailable { reason }) => Self::skipped(reason),
            result => result,
        }
    }
}

const SEMANTIC_SYSTEM_PROMPT: &str = "Classify an item into categories. Return JSON: {\"suggestions\":[{\"category\":\"EXACT NAME\",\"confidence\":0.0-1.0,\"rationale\":\"brief\"}]}\nRules:\n- ONLY use names from the \"Allowed categories\" list. Copy the name exactly.\n- FORBIDDEN names are marked [group]. NEVER return a [group] name. Return one of its children instead.\n  Example: Do NOT return \"Priority\". Return \"High\" or \"Normal\" instead.\n  Example: Do NOT return \"Issue type\". Return \"Bug\" or \"Feature request\" instead.\n- Suggest 1-3 categories. Only include confident matches (>0.7).\n- ALWAYS try to assign a priority level if priority categories are available (e.g. High, Normal, Low). Every item has some priority.\n- If nothing fits, return {\"suggestions\":[]}.\n- Aliases (aka:) hint at scope but always return the exact category name.";

const SEMANTIC_NOTE_CHAR_LIMIT: usize = 500;

fn build_semantic_user_prompt(request: &ClassificationRequest) -> String {
    let name_map = &request.all_category_names;
    let name_of = |id: &CategoryId| name_map.get(id).cloned().unwrap_or_else(|| id.to_string());

    // Identify which categories are parents (have children in the list).
    let parent_ids: HashSet<CategoryId> = request
        .semantic_candidate_categories
        .iter()
        .filter_map(|cat| cat.parent_id)
        .collect();

    let mut lines = Vec::new();
    // Groups shown as context only; leaf categories are the allowed list.
    let mut group_lines = Vec::new();
    let mut leaf_lines = Vec::new();
    for category in &request.semantic_candidate_categories {
        if parent_ids.contains(&category.id) {
            group_lines.push(format!("  {} [group]", category.name));
            continue;
        }
        let parent = match category.parent_id {
            Some(pid) => {
                let pname = name_map.get(&pid).map(|s| s.as_str()).unwrap_or("?");
                format!(" < {pname}")
            }
            None => String::new(),
        };
        let aliases = if category.also_match.is_empty() {
            String::new()
        } else {
            format!(" (aka: {})", category.also_match.join(", "))
        };
        let note_suffix = category
            .note
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(|n| format!(" -- {n}"))
            .unwrap_or_default();
        leaf_lines.push(format!("  {}{parent}{aliases}{note_suffix}", category.name));
    }
    if !group_lines.is_empty() {
        lines.push("FORBIDDEN groups (do NOT return these names):".to_string());
        lines.extend(group_lines);
    }
    lines.push("Allowed categories (ONLY return names from this list):".to_string());
    lines.extend(leaf_lines);

    lines.push(String::new());
    lines.push("Item details:".to_string());
    lines.push(format!("Item: {}", request.text));
    if let Some(note) = request.note.as_deref().and_then(truncate_semantic_note) {
        lines.push(format!("Note: {note}"));
    }
    if let Some(when) = request.when_date {
        lines.push(format!("When: {when}"));
    }

    if !request.current_category_ids.is_empty() {
        let mut current_names: Vec<String> =
            request.current_category_ids.iter().map(name_of).collect();
        current_names.sort();
        lines.push(format!("Already assigned: {}", current_names.join(", ")));
    }
    if !request.numeric_values.is_empty() {
        let mut nv: Vec<String> = request
            .numeric_values
            .iter()
            .map(|(id, value)| format!("{}={value}", name_of(id)))
            .collect();
        nv.sort();
        lines.push(format!("Numeric: {}", nv.join(", ")));
    }
    lines.join("\n")
}

fn truncate_semantic_note(note: &str) -> Option<String> {
    let trimmed = note.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut chars = trimmed.chars();
    let within_limit: String = chars.by_ref().take(SEMANTIC_NOTE_CHAR_LIMIT).collect();
    if chars.next().is_none() {
        return Some(within_limit);
    }

    const TRUNCATED_SUFFIX: &str = " [truncated]";
    let prefix_len = SEMANTIC_NOTE_CHAR_LIMIT.saturating_sub(TRUNCATED_SUFFIX.chars().count());
    let mut prefix = trimmed.chars().take(prefix_len).collect::<String>();
    while prefix.chars().last().is_some_and(char::is_whitespace) {
        prefix.pop();
    }
    Some(format!("{prefix}{TRUNCATED_SUFFIX}"))
}

fn format_openai_usage_summary(usage: &OpenAiUsage) -> String {
    let cached_tokens = usage
        .prompt_tokens_details
        .as_ref()
        .and_then(|details| details.cached_tokens)
        .unwrap_or(0);
    let reasoning_tokens = usage
        .completion_tokens_details
        .as_ref()
        .and_then(|details| details.reasoning_tokens)
        .unwrap_or(0);
    format!(
        "prompt_tokens={} cached_tokens={} completion_tokens={} reasoning_tokens={} total_tokens={}",
        usage.prompt_tokens,
        cached_tokens,
        usage.completion_tokens,
        reasoning_tokens,
        usage.total_tokens
    )
}

fn log_completion_usage_debug(mut dbg: impl FnMut(&str), completion: &ChatCompletion) {
    if let Some(usage) = completion.usage.as_ref() {
        dbg(&format!("usage: {}", format_openai_usage_summary(usage)));
    }
}

#[derive(Debug, Deserialize)]
struct SemanticSuggestionEnvelope {
    suggestions: Vec<SemanticSuggestionRow>,
}

#[derive(Debug, Deserialize)]
struct SemanticSuggestionRow {
    category: String,
    confidence: Option<f32>,
    rationale: Option<String>,
}

fn parse_semantic_suggestions(
    request: &ClassificationRequest,
    content: &str,
    model: &str,
    provider_id: &str,
) -> ProviderClassificationResult {
    let Ok(parsed) = serde_json::from_str::<SemanticSuggestionEnvelope>(content) else {
        return ProviderClassificationResult {
            candidates: Vec::new(),
            debug_summary: Some(format!("semantic[{model}]: malformed JSON response")),
        };
    };
    let category_map: HashMap<String, &CategoryDescriptor> = request
        .semantic_candidate_categories
        .iter()
        .map(|category| (category.name.to_ascii_lowercase(), category))
        .collect();
    // Identify group (parent) categories — never accept suggestions for these.
    let group_ids: HashSet<CategoryId> = request
        .semantic_candidate_categories
        .iter()
        .filter_map(|cat| cat.parent_id)
        .collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let raw_count = parsed.suggestions.len();
    let mut dropped_unknown = 0usize;
    let mut dropped_duplicate = 0usize;
    let mut dropped_group = 0usize;

    for suggestion in parsed.suggestions.into_iter().take(3) {
        // Strip any parenthetical annotations the model may echo back,
        // e.g. "High (child of Priority)" → "High".
        let raw = suggestion.category.trim();
        let normalized = raw.find(" (").map(|pos| &raw[..pos]).unwrap_or(raw).trim();
        let key = normalized.to_ascii_lowercase();
        let Some(category) = category_map.get(&key) else {
            dropped_unknown += 1;
            continue;
        };
        if group_ids.contains(&category.id) {
            dropped_group += 1;
            continue;
        }
        if !seen.insert(category.id) {
            dropped_duplicate += 1;
            continue;
        }
        let confidence = suggestion.confidence.map(|value| value.clamp(0.0, 1.0));
        let rationale = suggestion
            .rationale
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty());
        out.push(ClassificationCandidate {
            item_id: request.item_id,
            assignment: CandidateAssignment::Category(category.id),
            provider: provider_id.to_string(),
            model: Some(model.to_string()),
            confidence,
            rationale,
            context_hash: "request:v1".to_string(),
            recurrence: None,
        });
    }

    ProviderClassificationResult {
        candidates: out.clone(),
        debug_summary: Some(format!(
            "semantic[{model}]: raw={raw_count} kept={} dropped_unknown={dropped_unknown} dropped_duplicate={dropped_duplicate} dropped_group={dropped_group}",
            out.len()
        )),
    }
}

/// Everything needed to run classification on a background thread.
/// All fields are `Send` — no Store or lifetime references.
pub struct BackgroundClassificationJob {
    pub item_id: ItemId,
    pub item_revision_hash: String,
    pub request: ClassificationRequest,
    pub config: ClassificationConfig,
    pub transport: Arc<dyn ChatTransport>,
    pub reference_date: Date,
    pub debug: bool,
}

impl BackgroundClassificationJob {
    /// Run every enabled provider against the prepared request. Touches no
    /// Store, so it is safe on a worker thread.
    pub fn run(&self) -> Result<(Vec<ClassificationCandidate>, Vec<String>)> {
        let classifier = crate::matcher::SubstringClassifier;
        let providers = classification_providers(
            &self.config,
            &classifier,
            Some(WhenParserProvider {
                parser: BasicDateParser::default(),
                reference_date: self.reference_date,
            }),
            Some(self.transport.as_ref()),
            self.debug,
        );
        execute_providers(&providers, &self.request)
    }
}

/// Build the provider list a config asks for. `when_parser` and `transport`
/// are `None` when the caller wants to leave date parsing or the LLM out.
pub fn classification_providers<'a>(
    cfg: &ClassificationConfig,
    classifier: &'a dyn Classifier,
    when_parser: Option<WhenParserProvider>,
    transport: Option<&'a dyn ChatTransport>,
    debug: bool,
) -> Vec<Box<dyn ClassificationProvider + 'a>> {
    let mut providers: Vec<Box<dyn ClassificationProvider + 'a>> = Vec::new();
    let literal = cfg.literal_mode != LiteralClassificationMode::Off;
    if literal && cfg.provider_enabled(PROVIDER_ID_IMPLICIT_STRING) {
        providers.push(Box::new(ImplicitStringProvider { classifier }));
    }
    if let Some(when_parser) = when_parser {
        if literal && cfg.provider_enabled(PROVIDER_ID_WHEN_PARSER) {
            providers.push(Box::new(when_parser));
        }
    }
    if let Some(transport) = transport {
        if cfg.semantic_mode == SemanticClassificationMode::SuggestReview {
            providers.push(Box::new(SemanticProvider {
                endpoint: cfg.semantic_endpoint(),
                transport,
                debug,
            }));
        }
    }
    providers
}

pub struct ClassificationService<'a> {
    store: &'a Store,
    providers: Vec<Box<dyn ClassificationProvider + 'a>>,
}

impl<'a> ClassificationService<'a> {
    pub fn new(store: &'a Store, providers: Vec<Box<dyn ClassificationProvider + 'a>>) -> Self {
        Self { store, providers }
    }

    pub fn has_providers(&self) -> bool {
        !self.providers.is_empty()
    }

    pub fn collect_candidates(
        &self,
        item_id: ItemId,
    ) -> Result<(Item, String, Vec<ClassificationCandidate>, Vec<String>)> {
        let (item, request, revision_hash) = self.prepare_request(item_id)?;
        let (candidates, debug_summaries) = execute_providers(&self.providers, &request)?;
        Ok((item, revision_hash, candidates, debug_summaries))
    }

    /// Read item from Store, build the classification request, and snapshot
    /// the item revision hash. This is the Store-dependent phase of
    /// classification — the returned request can be sent to another thread.
    pub fn prepare_request(
        &self,
        item_id: ItemId,
    ) -> Result<(Item, ClassificationRequest, String)> {
        let item = self.store.get_item(item_id)?;
        let request = self.build_request(&item)?;
        let revision_hash = item_revision_hash(&item);
        Ok((item, request, revision_hash))
    }

    fn build_request(&self, item: &Item) -> Result<ClassificationRequest> {
        let categories = self.store.get_hierarchy()?;
        let current_category_ids = item.assignments.keys().copied().collect();
        let numeric_values = item
            .assignments
            .iter()
            .filter_map(|(category_id, assignment)| {
                assignment.numeric_value.map(|value| (*category_id, value))
            })
            .collect();

        let all_category_names: HashMap<CategoryId, String> = categories
            .iter()
            .map(|cat| (cat.id, cat.name.clone()))
            .collect();

        let mut literal_candidate_categories = Vec::new();
        let mut semantic_candidate_categories = Vec::new();
        for category in categories {
            if is_reserved_category_name(&category.name) {
                continue;
            }
            // The engine assigns these, once every condition holds.
            let needs_all_conditions = category.needs_all_conditions();
            let descriptor = CategoryDescriptor {
                id: category.id,
                name: category.name,
                match_category_name: category.match_category_name,
                also_match: category.also_match,
                parent_id: category.parent,
                value_kind: category.value_kind,
                note: category.note,
            };
            if descriptor.value_kind == CategoryValueKind::Tag
                && category.enable_implicit_string
                && !needs_all_conditions
            {
                literal_candidate_categories.push(descriptor.clone());
            }
            if descriptor.value_kind == CategoryValueKind::Tag
                && category.enable_semantic_classification
                && !item.assignments.contains_key(&descriptor.id)
            {
                semantic_candidate_categories.push(descriptor);
            }
        }

        Ok(ClassificationRequest {
            item_id: item.id,
            text: item.text.clone(),
            note: item.note.clone(),
            when_date: item.when_date,
            current_category_ids,
            numeric_values,
            literal_candidate_categories,
            semantic_candidate_categories,
            all_category_names,
        })
    }
}

pub fn item_revision_hash(item: &Item) -> String {
    let mut manual_category_ids: Vec<String> = item
        .assignments
        .iter()
        .filter_map(|(category_id, assignment)| {
            (assignment.source() == AssignmentSource::Manual).then_some(category_id.to_string())
        })
        .collect();
    manual_category_ids.sort();

    format!(
        "text={:?};note={:?};when={:?};manual={}",
        item.text,
        item.note,
        item.when_date.map(|value| value.to_string()),
        manual_category_ids.join(",")
    )
}

/// Run classification providers against a prepared request. This is the
/// Store-independent phase of classification — safe to call from any thread.
pub fn execute_providers(
    providers: &[Box<dyn ClassificationProvider + '_>],
    request: &ClassificationRequest,
) -> Result<(Vec<ClassificationCandidate>, Vec<String>)> {
    let mut candidates = Vec::new();
    let mut debug_summaries = Vec::new();

    for provider in providers {
        let result = provider.classify(request)?;
        candidates.extend(result.candidates);
        if let Some(summary) = result.debug_summary {
            debug_summaries.push(summary);
        }
    }

    let identity = |candidate: &ClassificationCandidate| {
        (
            candidate.provider.clone(),
            candidate.assignment.stable_key(),
        )
    };
    candidates.sort_by_key(identity);
    candidates.dedup_by_key(|candidate| identity(candidate));

    Ok((candidates, debug_summaries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeChatTransport {
        response: Option<String>,
        fail: bool,
    }

    impl ChatTransport for FakeChatTransport {
        fn complete(
            &self,
            _endpoint: &ChatEndpoint,
            _api_key: Option<&str>,
            _system_prompt: &str,
            _user_prompt: &str,
        ) -> Result<Option<ChatCompletion>> {
            if self.fail {
                return Err(AgletError::StorageError {
                    source: Box::new(std::io::Error::other("boom")),
                });
            }
            Ok(self.response.clone().map(|content| ChatCompletion {
                content,
                usage: None,
            }))
        }
    }

    #[test]
    fn classification_config_deserializes_legacy_continuous_mode() {
        let json = r#"{"continuous_mode":"SuggestReview"}"#;
        let config: ClassificationConfig = serde_json::from_str(json).expect("deserialize config");
        assert_eq!(
            config.literal_mode,
            LiteralClassificationMode::SuggestReview
        );
        assert_eq!(
            config.semantic_mode,
            SemanticClassificationMode::SuggestReview
        );
    }

    #[test]
    fn classification_config_roundtrips_dual_modes_and_ollama_settings() {
        let mut config = ClassificationConfig {
            literal_mode: LiteralClassificationMode::Off,
            semantic_mode: SemanticClassificationMode::SuggestReview,
            ..ClassificationConfig::default()
        };
        config.ollama.enabled = true;
        config.ollama.base_url = "http://localhost:11434/v1".to_string();
        config.ollama.model = "mistral".to_string();
        config.ollama.timeout_secs = 30;
        config.set_provider_enabled(PROVIDER_ID_OLLAMA_OPENAI_COMPAT, true);

        let json = serde_json::to_string(&config).expect("serialize config");
        let decoded: ClassificationConfig =
            serde_json::from_str(&json).expect("deserialize config");

        assert_eq!(decoded.literal_mode, LiteralClassificationMode::Off);
        assert_eq!(
            decoded.semantic_mode,
            SemanticClassificationMode::SuggestReview
        );
        assert!(decoded.ollama.enabled);
        assert_eq!(decoded.ollama.base_url, "http://localhost:11434/v1");
        assert_eq!(decoded.ollama.model, "mistral");
        assert_eq!(decoded.ollama.timeout_secs, 30);
        assert!(decoded.provider_enabled(PROVIDER_ID_OLLAMA_OPENAI_COMPAT));
    }

    #[test]
    fn parse_ollama_suggestions_ignores_unknown_and_duplicate_categories() {
        let category_a = CategoryDescriptor {
            id: CategoryId::new_v4(),
            name: "Travel".to_string(),
            match_category_name: true,
            also_match: Vec::new(),
            parent_id: None,
            value_kind: CategoryValueKind::Tag,
            note: None,
        };
        let category_b = CategoryDescriptor {
            id: CategoryId::new_v4(),
            name: "Work".to_string(),
            match_category_name: true,
            also_match: Vec::new(),
            parent_id: None,
            value_kind: CategoryValueKind::Tag,
            note: None,
        };
        let request = ClassificationRequest {
            item_id: ItemId::new_v4(),
            text: "Book flights".to_string(),
            note: None,
            when_date: None,
            current_category_ids: Vec::new(),
            numeric_values: Vec::new(),
            literal_candidate_categories: Vec::new(),
            semantic_candidate_categories: vec![category_a.clone(), category_b.clone()],
            all_category_names: HashMap::new(),
        };

        let parsed = parse_semantic_suggestions(
            &request,
            r#"{"suggestions":[{"category":"Travel","confidence":0.8,"rationale":"trip"},{"category":"Unknown","confidence":0.2},{"category":"travel","confidence":0.9}]}"#,
            "mistral",
            PROVIDER_ID_OLLAMA_OPENAI_COMPAT,
        );
        assert_eq!(parsed.candidates.len(), 1);
        assert_eq!(
            parsed.candidates[0].assignment,
            CandidateAssignment::Category(category_a.id)
        );
        assert_eq!(
            parsed.debug_summary.as_deref(),
            Some("semantic[mistral]: raw=3 kept=1 dropped_unknown=1 dropped_duplicate=1 dropped_group=0")
        );
    }

    #[test]
    fn parse_ollama_suggestions_rejects_group_categories() {
        let parent = CategoryDescriptor {
            id: CategoryId::new_v4(),
            name: "Issue Type".to_string(),
            match_category_name: true,
            also_match: Vec::new(),
            parent_id: None,
            value_kind: CategoryValueKind::Tag,
            note: None,
        };
        let child_bug = CategoryDescriptor {
            id: CategoryId::new_v4(),
            name: "Bug".to_string(),
            match_category_name: true,
            also_match: Vec::new(),
            parent_id: Some(parent.id),
            value_kind: CategoryValueKind::Tag,
            note: None,
        };
        let child_feature = CategoryDescriptor {
            id: CategoryId::new_v4(),
            name: "Feature".to_string(),
            match_category_name: true,
            also_match: Vec::new(),
            parent_id: Some(parent.id),
            value_kind: CategoryValueKind::Tag,
            note: None,
        };
        let request = ClassificationRequest {
            item_id: ItemId::new_v4(),
            text: "fix crash on startup".to_string(),
            note: None,
            when_date: None,
            current_category_ids: Vec::new(),
            numeric_values: Vec::new(),
            literal_candidate_categories: Vec::new(),
            semantic_candidate_categories: vec![
                parent.clone(),
                child_bug.clone(),
                child_feature.clone(),
            ],
            all_category_names: HashMap::new(),
        };

        // Model suggests the group parent — should be dropped.
        let parsed = parse_semantic_suggestions(
            &request,
            r#"{"suggestions":[{"category":"Issue Type","confidence":0.9,"rationale":"it is an issue"},{"category":"Bug","confidence":0.8,"rationale":"crash is a bug"}]}"#,
            "mistral",
            PROVIDER_ID_OLLAMA_OPENAI_COMPAT,
        );
        assert_eq!(parsed.candidates.len(), 1);
        assert_eq!(
            parsed.candidates[0].assignment,
            CandidateAssignment::Category(child_bug.id)
        );
        assert_eq!(
            parsed.debug_summary.as_deref(),
            Some("semantic[mistral]: raw=2 kept=1 dropped_unknown=0 dropped_duplicate=0 dropped_group=1")
        );
    }

    #[test]
    fn semantic_prompt_uses_current_effective_assignments() {
        let high = CategoryDescriptor {
            id: CategoryId::new_v4(),
            name: "High".to_string(),
            match_category_name: true,
            also_match: Vec::new(),
            parent_id: None,
            value_kind: CategoryValueKind::Tag,
            note: None,
        };
        let request = ClassificationRequest {
            item_id: ItemId::new_v4(),
            text: "Refine TUI assignment UX".to_string(),
            note: None,
            when_date: None,
            current_category_ids: vec![high.id],
            numeric_values: Vec::new(),
            literal_candidate_categories: Vec::new(),
            semantic_candidate_categories: vec![high.clone()],
            all_category_names: HashMap::from([(high.id, high.name.clone())]),
        };

        let prompt = build_semantic_user_prompt(&request);

        assert!(prompt.contains("Already assigned: High"));
    }

    #[test]
    fn openai_provider_defaults_to_gpt_5_4_nano() {
        let settings = ClassificationConfig::default().openai;
        assert_eq!(settings.model, "gpt-5.4-nano");
    }

    #[test]
    fn semantic_prompt_puts_category_catalog_before_item_details_and_truncates_note() {
        let parent = CategoryDescriptor {
            id: CategoryId::new_v4(),
            name: "Priority".to_string(),
            match_category_name: true,
            also_match: Vec::new(),
            parent_id: None,
            value_kind: CategoryValueKind::Tag,
            note: None,
        };
        let child = CategoryDescriptor {
            id: CategoryId::new_v4(),
            name: "High".to_string(),
            match_category_name: true,
            also_match: vec!["urgent".to_string()],
            parent_id: Some(parent.id),
            value_kind: CategoryValueKind::Tag,
            note: Some("Use this for work that is important but not an outage.".to_string()),
        };
        let long_note = "A".repeat(600);
        let request = ClassificationRequest {
            item_id: ItemId::new_v4(),
            text: "Investigate caching".to_string(),
            note: Some(long_note),
            when_date: None,
            current_category_ids: vec![child.id],
            numeric_values: Vec::new(),
            literal_candidate_categories: Vec::new(),
            semantic_candidate_categories: vec![parent.clone(), child.clone()],
            all_category_names: HashMap::from([
                (parent.id, parent.name.clone()),
                (child.id, child.name.clone()),
            ]),
        };

        let prompt = build_semantic_user_prompt(&request);
        let allowed_idx = prompt
            .find("Allowed categories (ONLY return names from this list):")
            .expect("allowed categories");
        let item_idx = prompt.find("Item details:").expect("item details");
        assert!(allowed_idx < item_idx);

        let note_line = prompt
            .lines()
            .find(|line| line.starts_with("Note: "))
            .expect("trimmed note line");
        assert!(note_line.ends_with("[truncated]"));
        assert!(note_line.chars().count() <= "Note: ".chars().count() + SEMANTIC_NOTE_CHAR_LIMIT);
    }

    #[test]
    fn format_openai_usage_summary_includes_cached_and_reasoning_tokens() {
        let usage = OpenAiUsage {
            prompt_tokens: 1200,
            completion_tokens: 80,
            total_tokens: 1280,
            prompt_tokens_details: Some(OpenAiPromptTokensDetails {
                cached_tokens: Some(900),
            }),
            completion_tokens_details: Some(OpenAiCompletionTokensDetails {
                reasoning_tokens: Some(12),
            }),
        };

        assert_eq!(
            format_openai_usage_summary(&usage),
            "prompt_tokens=1200 cached_tokens=900 completion_tokens=80 reasoning_tokens=12 total_tokens=1280"
        );
    }

    #[test]
    fn log_completion_usage_debug_emits_usage_summary() {
        let completion = ChatCompletion {
            content: "{\"suggestions\":[]}".to_string(),
            usage: Some(OpenAiUsage {
                prompt_tokens: 200,
                completion_tokens: 20,
                total_tokens: 220,
                prompt_tokens_details: Some(OpenAiPromptTokensDetails {
                    cached_tokens: Some(150),
                }),
                completion_tokens_details: Some(OpenAiCompletionTokensDetails {
                    reasoning_tokens: Some(4),
                }),
            }),
        };
        let mut messages = Vec::new();
        log_completion_usage_debug(|msg: &str| messages.push(msg.to_string()), &completion);

        assert_eq!(messages.len(), 1);
        assert_eq!(
            messages[0],
            "usage: prompt_tokens=200 cached_tokens=150 completion_tokens=20 reasoning_tokens=4 total_tokens=220"
        );
    }

    #[test]
    fn ollama_provider_returns_empty_for_malformed_json() {
        let request = ClassificationRequest {
            item_id: ItemId::new_v4(),
            text: "Book flights".to_string(),
            note: None,
            when_date: None,
            current_category_ids: Vec::new(),
            numeric_values: Vec::new(),
            literal_candidate_categories: Vec::new(),
            semantic_candidate_categories: vec![CategoryDescriptor {
                id: CategoryId::new_v4(),
                name: "Travel".to_string(),
                match_category_name: true,
                also_match: Vec::new(),
                parent_id: None,
                value_kind: CategoryValueKind::Tag,
                note: None,
            }],
            all_category_names: HashMap::new(),
        };
        let settings = OllamaProviderSettings {
            enabled: true,
            ..OllamaProviderSettings::default()
        };
        let transport = FakeChatTransport {
            response: Some("not json".to_string()),
            fail: false,
        };
        let provider = SemanticProvider {
            endpoint: ClassificationConfig {
                ollama: settings.clone(),
                ..ClassificationConfig::default()
            }
            .semantic_endpoint(),
            transport: &transport,
            debug: false,
        };

        let out = provider.classify(&request).expect("classify");
        assert!(out.candidates.is_empty());
        assert_eq!(
            out.debug_summary.as_deref(),
            Some("semantic[mistral]: malformed JSON response")
        );
    }

    #[test]
    fn ollama_provider_returns_valid_category_candidate() {
        let travel = CategoryDescriptor {
            id: CategoryId::new_v4(),
            name: "Travel".to_string(),
            match_category_name: true,
            also_match: Vec::new(),
            parent_id: None,
            value_kind: CategoryValueKind::Tag,
            note: None,
        };
        let request = ClassificationRequest {
            item_id: ItemId::new_v4(),
            text: "Book flights".to_string(),
            note: Some("Need a hotel near the conference".to_string()),
            when_date: None,
            current_category_ids: Vec::new(),
            numeric_values: Vec::new(),
            literal_candidate_categories: Vec::new(),
            semantic_candidate_categories: vec![travel.clone()],
            all_category_names: HashMap::new(),
        };
        let settings = OllamaProviderSettings {
            enabled: true,
            model: "mistral".to_string(),
            ..OllamaProviderSettings::default()
        };
        let transport = FakeChatTransport {
            response: Some(
                r#"{"suggestions":[{"category":"Travel","confidence":0.91,"rationale":"travel planning task"}]}"#
                    .to_string(),
            ),
            fail: false,
        };
        let provider = SemanticProvider {
            endpoint: ClassificationConfig {
                ollama: settings.clone(),
                ..ClassificationConfig::default()
            }
            .semantic_endpoint(),
            transport: &transport,
            debug: false,
        };

        let out = provider.classify(&request).expect("classify");
        assert_eq!(out.candidates.len(), 1);
        assert_eq!(
            out.candidates[0].assignment,
            CandidateAssignment::Category(travel.id)
        );
        assert_eq!(out.candidates[0].provider, PROVIDER_ID_OLLAMA_OPENAI_COMPAT);
        assert_eq!(out.candidates[0].model.as_deref(), Some("mistral"));
        assert_eq!(out.candidates[0].confidence, Some(0.91));
        assert_eq!(
            out.candidates[0].rationale.as_deref(),
            Some("travel planning task")
        );
        assert_eq!(
            out.debug_summary.as_deref(),
            Some("semantic[mistral]: raw=1 kept=1 dropped_unknown=0 dropped_duplicate=0 dropped_group=0")
        );
    }

    #[test]
    fn ollama_provider_returns_empty_on_transport_error() {
        let request = ClassificationRequest {
            item_id: ItemId::new_v4(),
            text: "Book flights".to_string(),
            note: None,
            when_date: None,
            current_category_ids: Vec::new(),
            numeric_values: Vec::new(),
            literal_candidate_categories: Vec::new(),
            semantic_candidate_categories: vec![CategoryDescriptor {
                id: CategoryId::new_v4(),
                name: "Travel".to_string(),
                match_category_name: true,
                also_match: Vec::new(),
                parent_id: None,
                value_kind: CategoryValueKind::Tag,
                note: None,
            }],
            all_category_names: HashMap::new(),
        };
        let settings = OllamaProviderSettings {
            enabled: true,
            ..OllamaProviderSettings::default()
        };
        let transport = FakeChatTransport {
            response: None,
            fail: true,
        };
        let provider = SemanticProvider {
            endpoint: ClassificationConfig {
                ollama: settings.clone(),
                ..ClassificationConfig::default()
            }
            .semantic_endpoint(),
            transport: &transport,
            debug: false,
        };

        let out = provider
            .classify(&request)
            .expect("transport errors should be swallowed");
        assert!(out.candidates.is_empty());
        assert!(
            out.debug_summary
                .as_deref()
                .unwrap_or("")
                .starts_with("Ollama error:"),
            "transport error should surface as user-facing message: {:?}",
            out.debug_summary
        );
    }

    /// Reads one HTTP request, headers and body.
    fn read_request(stream: &mut std::net::TcpStream) {
        use std::io::{BufRead, Read};
        let mut reader = std::io::BufReader::new(stream);
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("header");
            let line = line.trim_end().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("content-length: ") {
                length = value.parse().expect("content length");
            }
        }
        reader.read_exact(&mut vec![0; length]).expect("body");
    }

    /// Send one request to a local server that writes `reply` and closes the
    /// connection, or that never answers when `reply` is `None`.
    fn request_error_from_server(reply: Option<&str>) -> AgletError {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let mut endpoint = ClassificationConfig::default().semantic_endpoint();
        endpoint.base_url = format!("http://{}", listener.local_addr().expect("address"));
        endpoint.timeout_secs = 1;
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let (mut stream, _) = listener.accept().expect("accept");
                if let Some(reply) = reply {
                    // A reply sent before the request is an error to the client.
                    read_request(&mut stream);
                    stream.write_all(reply.as_bytes()).expect("reply");
                    stream.shutdown(std::net::Shutdown::Write).expect("close");
                }
                // Drain the request until the client is done: closing with
                // bytes unread would reset the connection and lose the reply.
                let _ = std::io::copy(&mut stream, &mut std::io::sink());
            });
            ReqwestChatTransport
                .complete(&endpoint, None, "system", "user")
                .expect_err("no usable answer")
        })
    }

    #[test]
    fn a_request_without_an_answer_is_llm_unavailable() {
        for (reply, expected) in [
            (None, "timed out (1s)"),
            (
                Some("HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n{\"choi"),
                "error",
            ),
            (
                Some("HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n"),
                "401",
            ),
            (
                Some("HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\n\r\n"),
                "429",
            ),
        ] {
            let err = request_error_from_server(reply);
            assert!(
                matches!(&err, AgletError::LlmUnavailable { reason } if reason.contains(expected)),
                "{reply:?} gave {err:?}"
            );
        }

        let mut endpoint = ClassificationConfig::default().semantic_endpoint();
        endpoint.base_url = "http://127.0.0.1:1".to_string();
        let refused = ReqwestChatTransport.complete(&endpoint, None, "system", "user");
        assert!(
            matches!(&refused, Err(AgletError::LlmUnavailable { reason }) if reason.contains("not reachable")),
            "{refused:?}"
        );
    }

    #[test]
    fn a_bad_reply_is_not_llm_unavailable() {
        for reply in [
            "HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nnot json",
            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n",
        ] {
            let err = request_error_from_server(Some(reply));
            assert!(
                matches!(err, AgletError::StorageError { .. }),
                "{reply:?} gave {err:?}"
            );
        }
    }

    #[test]
    fn build_request_excludes_semantic_disabled_categories_from_semantic_candidates() {
        let store = Store::open_memory().expect("open in-memory store");

        let mut literal_only = crate::model::Category::new("LiteralOnly".to_string());
        literal_only.enable_semantic_classification = false;
        let mut semantic_enabled = crate::model::Category::new("SemanticEnabled".to_string());
        semantic_enabled.enable_implicit_string = false;
        let mut numeric = crate::model::Category::new("Estimate".to_string());
        numeric.value_kind = CategoryValueKind::Numeric;

        store
            .create_category(&literal_only)
            .expect("create literal-only category");
        store
            .create_category(&semantic_enabled)
            .expect("create semantic-enabled category");
        store
            .create_category(&numeric)
            .expect("create numeric category");

        let item = Item::new("Plan a trip".to_string());
        store.create_item(&item).expect("create item");

        let service = ClassificationService::new(&store, Vec::new());
        let stored_item = store.get_item(item.id).expect("reload item");
        let request = service.build_request(&stored_item).expect("build request");

        let semantic_names: Vec<&str> = request
            .semantic_candidate_categories
            .iter()
            .map(|category| category.name.as_str())
            .collect();
        assert!(semantic_names.contains(&"SemanticEnabled"));
        assert!(!semantic_names.contains(&"LiteralOnly"));
        assert!(!semantic_names.contains(&"Estimate"));

        let literal_names: Vec<&str> = request
            .literal_candidate_categories
            .iter()
            .map(|category| category.name.as_str())
            .collect();
        assert!(literal_names.contains(&"LiteralOnly"));
        assert!(!literal_names.contains(&"SemanticEnabled"));
        assert!(!literal_names.contains(&"Estimate"));
    }

    #[test]
    fn build_request_excludes_already_assigned_categories_from_semantic() {
        let store = Store::open_memory().expect("open in-memory store");

        let mut assigned_cat = crate::model::Category::new("Bug".to_string());
        assigned_cat.enable_semantic_classification = true;
        store
            .create_category(&assigned_cat)
            .expect("create assigned category");

        let mut unassigned_cat = crate::model::Category::new("Feature".to_string());
        unassigned_cat.enable_semantic_classification = true;
        store
            .create_category(&unassigned_cat)
            .expect("create unassigned category");

        let item = Item::new("fix crash on startup".to_string());
        store.create_item(&item).expect("create item");

        // Manually assign "Bug" to the item.
        store
            .assign_item(
                item.id,
                assigned_cat.id,
                &crate::model::Assignment {
                    assigned_at: Timestamp::now(),
                    sticky: true,
                    origin: Some("manual:test".to_string()),
                    explanation: crate::model::AssignmentExplanation::Manual { origin: None },
                    numeric_value: None,
                    date_value: None,
                },
            )
            .expect("assign category");

        let stored_item = store.get_item(item.id).expect("reload item");
        let service = ClassificationService::new(&store, Vec::new());
        let request = service.build_request(&stored_item).expect("build request");

        let semantic_names: Vec<&str> = request
            .semantic_candidate_categories
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert!(
            !semantic_names.contains(&"Bug"),
            "already-assigned category should be excluded from semantic candidates"
        );
        assert!(
            semantic_names.contains(&"Feature"),
            "unassigned category should remain in semantic candidates"
        );
    }
}
