use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::provider::catalog::{self, ProviderProtocol};
use crate::provider::primary::{PrimaryProvider, PRIMARY_PROVIDER_NAME};
use crate::provider::secondary::{SecondaryProvider, SECONDARY_PROVIDER_NAME};
use crate::provider::{ModelRef, ProviderAdapter, ProviderError, ReasoningEffort};
use crate::usage::meter::{ModelRate, PricingTable};

/// True reasoning-effort capability of a discovered model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffortCapability {
    /// Selectable `reasoning_effort` values accepted by the model. Empty means fixed / non-selectable.
    pub supported_levels: Vec<ReasoningEffort>,
    pub default_level: Option<ReasoningEffort>,
    pub intrinsic_label: String,
    /// `"api-metadata"` when declared in `/models` JSON, `"model-architecture"` when inferred from family/ID.
    pub source: String,
}

impl EffortCapability {
    pub fn supports_selectable_effort(&self) -> bool {
        !self.supported_levels.is_empty()
    }

    pub fn supports_level(&self, level: ReasoningEffort) -> bool {
        self.supported_levels.contains(&level)
    }

    pub fn compact_badge(&self) -> String {
        if self.supported_levels.is_empty() {
            if self.intrinsic_label.starts_with("mode ") {
                self.intrinsic_label.clone()
            } else {
                "fixed".to_string()
            }
        } else {
            self.supported_levels
                .iter()
                .map(|e| e.as_str())
                .collect::<Vec<_>>()
                .join("|")
        }
    }
}

/// Chat-capable model discovered from an OpenAI-compatible `/models` endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredModel {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub family: Option<String>,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub context_length: Option<usize>,
    #[serde(default)]
    pub input_micro_usd_per_million: Option<u64>,
    #[serde(default)]
    pub output_micro_usd_per_million: Option<u64>,
    pub effort: EffortCapability,
}

impl DiscoveredModel {
    pub fn max_context_chars(&self) -> usize {
        self.context_length
            .map(|tokens| tokens.saturating_mul(4))
            .filter(|&c| c > 0)
            .unwrap_or(120_000)
    }

    pub fn pricing_summary(&self) -> String {
        match (
            self.input_micro_usd_per_million,
            self.output_micro_usd_per_million,
        ) {
            (Some(in_m), Some(out_m)) => {
                let in_usd = in_m as f64 / 1_000_000.0;
                let out_usd = out_m as f64 / 1_000_000.0;
                format!("USD {in_usd:.4} / {out_usd:.4} per 1M token")
            }
            _ => "tidak dilaporkan".to_string(),
        }
    }

    pub fn context_summary(&self) -> String {
        match self.context_length {
            Some(n) if n >= 1_000_000 => format!("{}M", n / 1_000_000),
            Some(n) if n >= 1_000 => format!("{}k", n / 1_000),
            Some(n) => format!("{n}"),
            None => "-".to_string(),
        }
    }
}

/// Non-secret metadata persisted in `~/.harness/providers.json`.
/// API keys are NEVER stored here or in project `.harness/state.db`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomProviderEntry {
    pub name: String,
    pub base_url: String,
    pub env_key_var: String,
    #[serde(default)]
    pub models: Vec<DiscoveredModel>,
    #[serde(default)]
    pub model_efforts: HashMap<String, ReasoningEffort>,
}

/// Normalizes and validates a custom provider name (lowercase `[a-z0-9_-]+`).
pub fn normalize_provider_name(raw: &str) -> Result<String, ProviderError> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return Err(ProviderError::UnsupportedProvider(
            "Nama provider tidak boleh kosong.".into(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(ProviderError::UnsupportedProvider(format!(
            "Nama provider '{raw}' hanya boleh berisi huruf kecil, angka, '-' atau '_'."
        )));
    }
    Ok(trimmed)
}

pub fn env_var_for_provider(provider_name: &str) -> String {
    if provider_name.eq_ignore_ascii_case(PRIMARY_PROVIDER_NAME) {
        "HARNESS_OPENAI_API_KEY".to_string()
    } else if provider_name.eq_ignore_ascii_case(SECONDARY_PROVIDER_NAME) {
        "HARNESS_ANTHROPIC_API_KEY".to_string()
    } else {
        format!(
            "HARNESS_PROVIDER_{}_API_KEY",
            provider_name.to_ascii_uppercase().replace('-', "_")
        )
    }
}

/// Environment variable names that may hold a provider's API key, in priority order:
/// the Harness-managed `.env` slot first, then the provider's conventional env vars
/// declared by the catalog (e.g. `DEEPSEEK_API_KEY`).
pub fn api_key_env_candidates(provider_name: &str) -> Vec<String> {
    let mut vars = vec![env_var_for_provider(provider_name)];
    if let Some(provider) = catalog::find_provider(provider_name) {
        for env_key in &provider.env {
            if !vars.contains(env_key) {
                vars.push(env_key.clone());
            }
        }
    }
    vars
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Default, Deserialize)]
struct RawModelsEnvelope {
    data: Vec<RawModelItem>,
}

#[derive(Debug, Default, Deserialize)]
struct RawModelItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    context_length: Option<usize>,
    #[serde(default)]
    max_context_length: Option<usize>,
    #[serde(default)]
    architecture: Option<RawArchitecture>,
    #[serde(default)]
    capabilities: Option<RawCapabilities>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    supported_parameters: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    supported_reasoning_efforts: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    reasoning_efforts: Vec<String>,
    #[serde(default)]
    reasoning_effort: Option<String>,
    #[serde(default)]
    default_reasoning_effort: Option<String>,
    #[serde(default)]
    thinking: Option<Value>,
    #[serde(default)]
    pricing_usd: Option<RawPricingUsd>,
    #[serde(default)]
    pricing: Option<RawOpenRouterPricing>,
    #[serde(default)]
    bangunweb: Option<RawBangunWebMeta>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawArchitecture {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    output_modalities: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawCapabilities {
    #[serde(default)]
    reasoning: Option<bool>,
    #[serde(default)]
    thinking: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct RawPricingUsd {
    #[serde(default)]
    input_per_million: Option<f64>,
    #[serde(default)]
    output_per_million: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
struct RawOpenRouterPricing {
    #[serde(default)]
    prompt: Option<Value>,
    #[serde(default)]
    completion: Option<Value>,
}

#[derive(Debug, Default, Deserialize)]
struct RawBangunWebMeta {
    #[serde(default)]
    mode: Option<bool>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    tagline: Option<String>,
    #[serde(default)]
    serves: Option<String>,
    #[serde(default)]
    family: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

fn value_as_f64(val: &Value) -> Option<f64> {
    match val {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn is_chat_model(raw: &RawModelItem) -> bool {
    if raw.id.trim().is_empty() {
        return false;
    }
    if let Some(bw) = &raw.bangunweb {
        if let Some(kind) = &bw.kind {
            if !kind.eq_ignore_ascii_case("text") {
                return false;
            }
        }
    }
    if let Some(arch) = &raw.architecture {
        if !arch.output_modalities.is_empty()
            && !arch
                .output_modalities
                .iter()
                .any(|m| m.eq_ignore_ascii_case("text"))
        {
            return false;
        }
    }
    let id_lower = raw.id.to_ascii_lowercase();
    let blocked = [
        "embedding",
        "whisper",
        "tts-",
        "dall-e",
        "moderation",
        "flux-",
        "stable-diffusion",
        "rerank",
        "midjourney",
        "sora",
    ];
    !blocked.iter().any(|pat| id_lower.contains(pat))
}

fn extract_pricing_micro_usd(raw: &RawModelItem) -> (Option<u64>, Option<u64>) {
    if let Some(p) = &raw.pricing_usd {
        if let (Some(i), Some(o)) = (p.input_per_million, p.output_per_million) {
            if i.is_finite() && o.is_finite() && i >= 0.0 && o >= 0.0 {
                return (
                    Some((i * 1_000_000.0).round() as u64),
                    Some((o * 1_000_000.0).round() as u64),
                );
            }
        }
    }
    if let Some(p) = &raw.pricing {
        if let (Some(iv), Some(ov)) = (&p.prompt, &p.completion) {
            if let (Some(i), Some(o)) = (value_as_f64(iv), value_as_f64(ov)) {
                if i.is_finite() && o.is_finite() && i >= 0.0 && o >= 0.0 {
                    // OpenRouter pricing is USD per single token -> multiply by 1e12 for micro-USD per 1M tokens.
                    return (
                        Some((i * 1_000_000_000_000.0).round() as u64),
                        Some((o * 1_000_000_000_000.0).round() as u64),
                    );
                }
            }
        }
    }
    (None, None)
}

fn classify_model_effort(raw: &RawModelItem) -> EffortCapability {
    // 1. Explicit reasoning effort list declared by the provider API.
    let declared_list = if !raw.supported_reasoning_efforts.is_empty() {
        &raw.supported_reasoning_efforts
    } else {
        &raw.reasoning_efforts
    };
    if !declared_list.is_empty() {
        let mut levels = Vec::new();
        for item in declared_list {
            if let Ok(lvl) = ReasoningEffort::parse(item) {
                if !levels.contains(&lvl) {
                    levels.push(lvl);
                }
            }
        }
        if !levels.is_empty() {
            let default_level = raw
                .default_reasoning_effort
                .as_deref()
                .or(raw.reasoning_effort.as_deref())
                .and_then(|s| ReasoningEffort::parse(s).ok())
                .or_else(|| {
                    if levels.contains(&ReasoningEffort::Medium) {
                        Some(ReasoningEffort::Medium)
                    } else {
                        levels.first().copied()
                    }
                });
            let joined = levels
                .iter()
                .map(|e| e.as_str())
                .collect::<Vec<_>>()
                .join(" | ");
            let intrinsic_label = match default_level {
                Some(def) => format!("{joined} (default: {def})"),
                None => joined,
            };
            return EffortCapability {
                supported_levels: levels,
                default_level,
                intrinsic_label,
                source: "api-metadata".to_string(),
            };
        }
    }

    // 2. OpenRouter / LiteLLM `supported_parameters` or capability flags.
    let param_supports_reasoning = raw
        .supported_parameters
        .iter()
        .any(|p| p.eq_ignore_ascii_case("reasoning") || p.eq_ignore_ascii_case("reasoning_effort"));
    let cap_reasoning = raw
        .capabilities
        .as_ref()
        .is_some_and(|c| c.reasoning == Some(true) || c.thinking == Some(true));
    let explicit_thinking = raw
        .thinking
        .as_ref()
        .is_some_and(|v| !matches!(v, Value::Bool(false) | Value::Null));
    if param_supports_reasoning || cap_reasoning || explicit_thinking {
        let default_level = raw
            .default_reasoning_effort
            .as_deref()
            .or(raw.reasoning_effort.as_deref())
            .and_then(|s| ReasoningEffort::parse(s).ok())
            .or(Some(ReasoningEffort::Medium));
        let def_str = default_level.map(|d| d.as_str()).unwrap_or("medium");
        return EffortCapability {
            supported_levels: vec![
                ReasoningEffort::Low,
                ReasoningEffort::Medium,
                ReasoningEffort::High,
            ],
            default_level,
            intrinsic_label: format!("low | medium | high (default: {def_str})"),
            source: "api-metadata".to_string(),
        };
    }

    // 3. Router mode aliases (e.g. BangunWeb `bw-swift`, `bw-focus`, `bw-pro`, `bw-apex`).
    if let Some(bw) = &raw.bangunweb {
        if bw.mode == Some(true) {
            let mode_name = bw.name.as_deref().unwrap_or(&raw.id);
            let serves = bw.serves.as_deref().unwrap_or("router");
            return EffortCapability {
                supported_levels: Vec::new(),
                default_level: None,
                intrinsic_label: format!("mode {mode_name} -> {serves}"),
                source: "api-metadata".to_string(),
            };
        }
    }

    // 4. Architecture/family classification based on model ID and description.
    let id_lower = raw.id.to_ascii_lowercase();
    let desc_lower = raw
        .bangunweb
        .as_ref()
        .and_then(|b| b.description.as_deref())
        .or(raw.description.as_deref())
        .unwrap_or("")
        .to_ascii_lowercase();

    if id_lower.contains("uncensored")
        || id_lower.contains("creative")
        || id_lower.starts_with("venice-")
    {
        return EffortCapability {
            supported_levels: Vec::new(),
            default_level: None,
            intrinsic_label: "fixed (kreatif/non-reasoning)".to_string(),
            source: "model-architecture".to_string(),
        };
    }

    let is_frontier_reasoning = id_lower.starts_with("o3")
        || id_lower.contains("/o3")
        || id_lower.starts_with("o4")
        || id_lower.contains("/o4")
        || id_lower.contains("gpt-6")
        || id_lower.contains("gpt-5")
        || id_lower.contains("claude-opus-4")
        || id_lower.contains("claude-opus-5")
        || id_lower.contains("claude-fable");

    if is_frontier_reasoning {
        let default_level = if id_lower.contains("luna") || id_lower.contains("mini") {
            ReasoningEffort::Low
        } else {
            ReasoningEffort::Medium
        };
        return EffortCapability {
            supported_levels: vec![
                ReasoningEffort::Low,
                ReasoningEffort::Medium,
                ReasoningEffort::High,
                ReasoningEffort::XHigh,
            ],
            default_level: Some(default_level),
            intrinsic_label: format!("low | medium | high | xhigh (default: {default_level})"),
            source: "model-architecture".to_string(),
        };
    }

    let is_standard_reasoning = id_lower.starts_with("o1")
        || id_lower.contains("/o1")
        || id_lower.contains("deepseek-r1")
        || id_lower.contains("deepseek-reasoner")
        || id_lower.contains("deepseek-v4-pro")
        || id_lower.contains("qwq")
        || id_lower.contains("claude-sonnet-4")
        || id_lower.contains("claude-sonnet-5")
        || id_lower.contains("claude-3-7-sonnet")
        || id_lower.contains("claude-3.7-sonnet")
        || id_lower.contains("gemini-2.5")
        || id_lower.contains("gemini-3")
        || id_lower.contains("gemini-4")
        || id_lower.contains("grok-3-mini")
        || id_lower.contains("grok-4")
        || id_lower.contains("glm-z1")
        || (id_lower.contains("kimi")
            && (id_lower.contains("thinking") || id_lower.contains("code")))
        || desc_lower.contains("penalaran");

    if is_standard_reasoning {
        return EffortCapability {
            supported_levels: vec![
                ReasoningEffort::Low,
                ReasoningEffort::Medium,
                ReasoningEffort::High,
            ],
            default_level: Some(ReasoningEffort::Medium),
            intrinsic_label: "low | medium | high (default: medium)".to_string(),
            source: "model-architecture".to_string(),
        };
    }

    let tier_suffix = raw
        .bangunweb
        .as_ref()
        .and_then(|b| b.tier.as_deref())
        .map(|t| format!(" · {t}"))
        .unwrap_or_default();

    EffortCapability {
        supported_levels: Vec::new(),
        default_level: None,
        intrinsic_label: format!("fixed (tanpa reasoning_effort{tier_suffix})"),
        source: "model-architecture".to_string(),
    }
}

fn parse_models_payload(body: &str) -> Result<Vec<DiscoveredModel>, ProviderError> {
    let items: Vec<RawModelItem> = if let Ok(env) = serde_json::from_str::<RawModelsEnvelope>(body)
    {
        env.data
    } else if let Ok(list) = serde_json::from_str::<Vec<RawModelItem>>(body) {
        list
    } else {
        return Err(ProviderError::InvalidResponse(
            "Format JSON /models tidak dikenali (harus memuat array 'data').".into(),
        ));
    };

    let mut models = Vec::new();
    for raw in items {
        if !is_chat_model(&raw) {
            continue;
        }
        let effort = classify_model_effort(&raw);
        let (in_m, out_m) = extract_pricing_micro_usd(&raw);
        let display_name = raw
            .display_name
            .or(raw.name)
            .unwrap_or_else(|| raw.id.clone());
        let family = raw.bangunweb.as_ref().and_then(|b| b.family.clone());
        let tier = raw.bangunweb.as_ref().and_then(|b| b.tier.clone());
        let description = raw
            .bangunweb
            .as_ref()
            .and_then(|b| b.description.clone().or_else(|| b.tagline.clone()))
            .or(raw.description);
        let context_length = raw.context_length.or(raw.max_context_length);

        models.push(DiscoveredModel {
            id: raw.id,
            display_name,
            family,
            tier,
            description,
            context_length,
            input_micro_usd_per_million: in_m,
            output_micro_usd_per_million: out_m,
            effort,
        });
    }
    Ok(models)
}

/// Fetches usable chat models and their true effort profiles from an OpenAI-compatible `/models` endpoint.
/// Automatically falls back to `{base_url}/v1/models` once if `{base_url}/models` returns HTTP 404.
pub async fn discover_openai_models(
    base_url: &str,
    api_key: &str,
) -> Result<(String, Vec<DiscoveredModel>), ProviderError> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || !crate::provider::is_allowed_provider_base_url(trimmed) {
        return Err(ProviderError::Http(
            "Base URL wajib https:// (http:// hanya diizinkan untuk localhost/127.0.0.1)".into(),
        ));
    }
    let key = api_key.trim();
    if key.is_empty() {
        return Err(ProviderError::MissingCredentials {
            provider: "custom".to_string(),
            env_var: "API_KEY".to_string(),
            guidance: "Masukkan API key terlebih dahulu.".to_string(),
        });
    }

    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| ProviderError::Http(format!("Gagal membuat HTTP client: {e}")))?;

    let mut effective_base = trimmed.to_string();
    let mut resp = client
        .get(format!("{effective_base}/models"))
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                ProviderError::Timeout
            } else {
                ProviderError::Http(format!("Gagal menghubungi endpoint /models: {e}"))
            }
        })?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND && !effective_base.ends_with("/v1") {
        let fallback_base = format!("{effective_base}/v1");
        let retry = client
            .get(format!("{fallback_base}/models"))
            .bearer_auth(key)
            .send()
            .await
            .map_err(|e| ProviderError::Http(format!("Gagal menghubungi /v1/models: {e}")))?;
        if retry.status() != reqwest::StatusCode::NOT_FOUND {
            effective_base = fallback_base;
            resp = retry;
        }
    }

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(ProviderError::Http(format!(
            "Autentikasi ditolak oleh endpoint /models (HTTP {}). Periksa API key Anda.",
            status.as_u16()
        )));
    }
    if !status.is_success() {
        return Err(ProviderError::Http(format!(
            "Endpoint /models mengembalikan HTTP {}",
            status.as_u16()
        )));
    }

    let body = resp
        .text()
        .await
        .map_err(|e| ProviderError::InvalidResponse(format!("Gagal membaca body /models: {e}")))?;
    let models = parse_models_payload(&body)?;
    if models.is_empty() {
        return Err(ProviderError::InvalidResponse(
            "Endpoint /models berhasil dihubungi tetapi tidak ada model teks yang tersedia.".into(),
        ));
    }

    Ok((effective_base, models))
}

/// Manages custom OpenAI-compatible providers under the user's private `~/.harness/` directory (legacy `~/.dalang/` read fallback).
/// Secrets are written ONLY to `~/.harness/.env` + process env, never to project SQLite DB.
#[derive(Debug, Clone)]
pub struct ProviderRegistry {
    config_dir: PathBuf,
    legacy_dir: Option<PathBuf>,
    entries: Vec<CustomProviderEntry>,
}

impl ProviderRegistry {
    pub fn default_config_dir() -> Option<PathBuf> {
        crate::brand::config_dir()
    }

    pub fn load_default() -> Self {
        let Some(dir) = Self::default_config_dir() else {
            return Self {
                config_dir: PathBuf::new(),
                legacy_dir: None,
                entries: Vec::new(),
            };
        };
        let legacy = crate::brand::legacy_config_dir().filter(|l| l != &dir);
        Self::load_with_legacy(dir, legacy)
    }

    pub fn load_from(config_dir: PathBuf) -> Self {
        Self::load_with_legacy(config_dir, None)
    }

    fn load_with_legacy(config_dir: PathBuf, legacy_dir: Option<PathBuf>) -> Self {
        fn read_entries(
            dir: &std::path::Path,
            backup_dir: &std::path::Path,
        ) -> Option<Vec<CustomProviderEntry>> {
            let path = dir.join("providers.json");
            let raw = fs::read_to_string(&path).ok()?;
            match serde_json::from_str::<Vec<CustomProviderEntry>>(&raw) {
                Ok(parsed) => Some(parsed),
                Err(_) => {
                    let _ = fs::create_dir_all(backup_dir);
                    let _ = fs::copy(&path, backup_dir.join("providers.json.corrupt.bak"));
                    Some(Vec::new())
                }
            }
        }
        let entries = read_entries(&config_dir, &config_dir)
            .or_else(|| {
                legacy_dir
                    .as_deref()
                    .and_then(|dir| read_entries(dir, &config_dir))
            })
            .unwrap_or_default();
        Self {
            config_dir,
            legacy_dir,
            entries,
        }
    }

    pub fn entries(&self) -> &[CustomProviderEntry] {
        &self.entries
    }

    pub fn get(&self, name: &str) -> Option<&CustomProviderEntry> {
        let lower = name.trim().to_ascii_lowercase();
        self.entries.iter().find(|e| e.name == lower)
    }

    /// Returns metadata for a built-in catalog provider (including `openai`/`anthropic`).
    pub fn catalog_provider(&self, name: &str) -> Option<&'static catalog::ProviderSummary> {
        catalog::find_provider(name)
    }

    /// Finds model metadata from custom entries first, then the embedded catalog.
    pub fn find_model(&self, model: &ModelRef) -> Option<DiscoveredModel> {
        if let Some(entry) = self.get(&model.provider) {
            if let Some(found) = entry.models.iter().find(|m| m.id == model.model) {
                return Some(found.clone());
            }
        }
        catalog::catalog_model(&model.provider, &model.model)
    }

    /// Models known for a provider: custom entry models, else catalog models.
    pub fn known_models(&self, provider_name: &str) -> Vec<DiscoveredModel> {
        if let Some(entry) = self.get(provider_name) {
            if !entry.models.is_empty() {
                return entry.models.clone();
            }
        }
        catalog::catalog_models(provider_name)
    }

    pub fn saved_effort(&self, model: &ModelRef) -> Option<ReasoningEffort> {
        self.get(&model.provider)?
            .model_efforts
            .get(&model.model)
            .copied()
    }

    pub fn set_saved_effort(&mut self, model: &ModelRef, effort: Option<ReasoningEffort>) {
        let lower = model.provider.to_ascii_lowercase();
        if let Some(entry) = self.entries.iter_mut().find(|e| e.name == lower) {
            match effort {
                Some(e) => {
                    entry.model_efforts.insert(model.model.clone(), e);
                }
                None => {
                    entry.model_efforts.remove(&model.model);
                }
            }
            let _ = self.save_metadata();
        }
    }

    /// Persists the preferred global default `provider:model` for future new projects.
    pub fn set_default_model(&self, model: &ModelRef) {
        if self.config_dir.as_os_str().is_empty() {
            return;
        }
        let _ = crate::extensions::atomic_write_file(
            &self.config_dir.join("default_model.txt"),
            model.as_id().as_bytes(),
            false,
        );
    }

    /// Chooses the best starting `provider:model` for a new project using saved user preferences,
    /// configured custom providers, then catalog providers that have an API key available.
    pub fn default_model(&self) -> ModelRef {
        if !self.config_dir.as_os_str().is_empty() {
            let raw_opt = fs::read_to_string(self.config_dir.join("default_model.txt"))
                .ok()
                .or_else(|| {
                    self.legacy_dir
                        .as_ref()
                        .and_then(|dir| fs::read_to_string(dir.join("default_model.txt")).ok())
                });
            if let Some(raw) = raw_opt {
                if let Ok(m) = ModelRef::parse(raw.trim()) {
                    if self.resolve_api_key(&m.provider).is_some() {
                        return m;
                    }
                }
            }
        }

        for entry in &self.entries {
            if entry.models.is_empty() || self.resolve_api_key(&entry.name).is_none() {
                continue;
            }
            let mut effort_keys: Vec<&String> = entry
                .model_efforts
                .keys()
                .filter(|id| entry.models.iter().any(|m| &m.id == *id))
                .collect();
            effort_keys.sort();
            if let Some(model_id) = effort_keys.first() {
                return ModelRef::new(entry.name.clone(), (*model_id).clone());
            }
            return ModelRef::new(entry.name.clone(), entry.models[0].id.clone());
        }

        // Built-in catalog providers in curated priority order.
        for provider in catalog::index().providers() {
            if self.resolve_api_key(&provider.id).is_none() {
                continue;
            }
            if let Some(model_id) = catalog::default_model_for(&provider.id) {
                return ModelRef::new(provider.id.clone(), model_id);
            }
        }

        for entry in &self.entries {
            if !entry.models.is_empty() {
                return ModelRef::new(entry.name.clone(), entry.models[0].id.clone());
            }
        }

        if let Some(model_id) = catalog::default_model_for(PRIMARY_PROVIDER_NAME) {
            return ModelRef::new(PRIMARY_PROVIDER_NAME, model_id);
        }
        ModelRef::new(PRIMARY_PROVIDER_NAME, "gpt-4o-mini")
    }

    pub fn provider_base_url(&self, provider_name: &str) -> Option<String> {
        let lower = provider_name.trim().to_ascii_lowercase();
        if let Some(entry) = self.get(&lower) {
            return Some(entry.base_url.clone());
        }
        if lower == PRIMARY_PROVIDER_NAME {
            if let Some(url) = crate::extensions::resolve_secret_env("HARNESS_OPENAI_BASE_URL") {
                if !url.trim().is_empty() {
                    return Some(url.trim().to_string());
                }
            }
        }
        if lower == SECONDARY_PROVIDER_NAME {
            if let Some(url) = crate::extensions::resolve_secret_env("HARNESS_ANTHROPIC_BASE_URL") {
                if !url.trim().is_empty() {
                    return Some(url.trim().to_string());
                }
            }
        }
        if let Some(provider) = catalog::find_provider(&lower) {
            return Some(provider.api.clone());
        }
        match lower.as_str() {
            PRIMARY_PROVIDER_NAME => Some("https://api.openai.com/v1".to_string()),
            SECONDARY_PROVIDER_NAME => Some("https://api.anthropic.com/v1".to_string()),
            _ => None,
        }
    }

    pub fn provider_protocol(&self, provider_name: &str) -> ProviderProtocol {
        let lower = provider_name.trim().to_ascii_lowercase();
        if lower == SECONDARY_PROVIDER_NAME {
            return ProviderProtocol::Anthropic;
        }
        if let Some(provider) = catalog::find_provider(&lower) {
            return provider.protocol;
        }
        ProviderProtocol::Openai
    }

    pub fn provider_display_name(&self, provider_name: &str) -> String {
        let lower = provider_name.trim().to_ascii_lowercase();
        if let Some(provider) = catalog::find_provider(&lower) {
            return provider.name.clone();
        }
        match lower.as_str() {
            PRIMARY_PROVIDER_NAME => "OpenAI".to_string(),
            SECONDARY_PROVIDER_NAME => "Anthropic".to_string(),
            _ => provider_name.to_string(),
        }
    }

    pub fn resolve_api_key(&self, provider_name: &str) -> Option<String> {
        let lower = provider_name.trim().to_ascii_lowercase();
        if let Some(entry) = self.get(&lower) {
            if let Some(v) = crate::extensions::resolve_secret_env(&entry.env_key_var) {
                let trimmed = v.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        for env_key in api_key_env_candidates(&lower) {
            if let Some(v) = crate::extensions::resolve_secret_env(&env_key) {
                let trimmed = v.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        match lower.as_str() {
            PRIMARY_PROVIDER_NAME => crate::extensions::resolve_secret_env("OPENAI_API_KEY")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            SECONDARY_PROVIDER_NAME => crate::extensions::resolve_secret_env("ANTHROPIC_API_KEY")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            _ => None,
        }
    }

    pub fn has_api_key(&self, provider_name: &str) -> bool {
        self.resolve_api_key(provider_name).is_some()
    }

    /// Stores an API key in `~/.harness/.env` + in-memory overlay and returns the env var used.
    pub fn save_api_key(
        &mut self,
        provider_name: &str,
        api_key: &str,
    ) -> Result<String, ProviderError> {
        let name = normalize_provider_name(provider_name)?;
        let key = api_key.trim();
        if key.is_empty() {
            return Err(ProviderError::MissingCredentials {
                provider: name.clone(),
                env_var: env_var_for_provider(&name),
                guidance: "API key tidak boleh kosong.".to_string(),
            });
        }
        let env_key = self
            .get(&name)
            .map(|entry| entry.env_key_var.clone())
            .unwrap_or_else(|| env_var_for_provider(&name));
        crate::extensions::set_secret_overlay(&env_key, key);
        if !self.config_dir.as_os_str().is_empty() {
            crate::extensions::upsert_env_entry(&self.config_dir.join(".env"), &env_key, key)
                .map_err(|e| {
                    ProviderError::InvalidResponse(format!(
                        "Gagal menyimpan kredensial ke .env: {e}"
                    ))
                })?;
        }
        Ok(env_key)
    }

    /// Removes stored API keys for a provider from the overlay, process environment, and
    /// `~/.harness/.env`.
    pub fn remove_api_key(&mut self, provider_name: &str) -> Result<bool, ProviderError> {
        let name = normalize_provider_name(provider_name)?;
        let mut candidates = api_key_env_candidates(&name);
        if let Some(entry) = self.get(&name) {
            if !candidates.contains(&entry.env_key_var) {
                candidates.push(entry.env_key_var.clone());
            }
        }
        let mut removed = false;
        for env_key in candidates {
            crate::extensions::remove_secret_overlay(&env_key);
            // `load_global_dotenv()` copies ~/.harness/.env into the process environment at startup;
            // clear it too so `resolve_secret_env()` does not keep returning a stale logged-out key.
            if std::env::var_os(&env_key).is_some() {
                std::env::remove_var(&env_key);
            }
            if let Some(legacy) = crate::brand::legacy_env_key(&env_key) {
                if std::env::var_os(&legacy).is_some() {
                    std::env::remove_var(legacy);
                }
            }
            if !self.config_dir.as_os_str().is_empty()
                && crate::extensions::remove_env_entry(&self.config_dir.join(".env"), &env_key)
                    .map_err(|e| {
                        ProviderError::InvalidResponse(format!("Gagal menghapus dari .env: {e}"))
                    })?
            {
                removed = true;
            }
        }
        Ok(removed)
    }

    /// Saves provider metadata to `~/.harness/providers.json` and writes API key ONLY to `~/.harness/.env` + in-memory overlay.
    pub fn upsert_provider(
        &mut self,
        raw_name: &str,
        base_url: &str,
        api_key: Option<&str>,
        models: Vec<DiscoveredModel>,
    ) -> Result<&CustomProviderEntry, ProviderError> {
        let name = normalize_provider_name(raw_name)?;
        let env_key_var = env_var_for_provider(&name);
        let clean_url = base_url.trim().trim_end_matches('/').to_string();

        if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
            crate::extensions::set_secret_overlay(&env_key_var, key);
            if !self.config_dir.as_os_str().is_empty() {
                crate::extensions::upsert_env_entry(
                    &self.config_dir.join(".env"),
                    &env_key_var,
                    key,
                )
                .map_err(|e| {
                    ProviderError::InvalidResponse(format!(
                        "Gagal menyimpan kredensial ke .env: {e}"
                    ))
                })?;
            }
        }
        if name == PRIMARY_PROVIDER_NAME {
            crate::extensions::set_secret_overlay("HARNESS_OPENAI_BASE_URL", &clean_url);
            if !self.config_dir.as_os_str().is_empty() {
                crate::extensions::upsert_env_entry(
                    &self.config_dir.join(".env"),
                    "HARNESS_OPENAI_BASE_URL",
                    &clean_url,
                )
                .map_err(|e| {
                    ProviderError::InvalidResponse(format!("Gagal menyimpan base URL ke .env: {e}"))
                })?;
            }
        }

        if let Some(existing) = self.entries.iter_mut().find(|e| e.name == name) {
            existing.base_url = clean_url;
            existing.env_key_var = env_key_var;
            existing.models = models;
        } else {
            self.entries.push(CustomProviderEntry {
                name: name.clone(),
                base_url: clean_url,
                env_key_var,
                models,
                model_efforts: HashMap::new(),
            });
        }

        self.save_metadata().map_err(|e| {
            ProviderError::InvalidResponse(format!("Gagal menyimpan providers.json: {e}"))
        })?;
        Ok(self.get(&name).expect("just inserted"))
    }

    fn save_metadata(&self) -> std::io::Result<()> {
        if self.config_dir.as_os_str().is_empty() {
            return Ok(());
        }
        fs::create_dir_all(&self.config_dir)?;
        let json = serde_json::to_string_pretty(&self.entries)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        crate::extensions::atomic_write_file(
            &self.config_dir.join("providers.json"),
            json.as_bytes(),
            false,
        )
    }

    /// Injects dynamically discovered USD model pricing into `PricingTable`.
    pub fn augment_pricing(&self, table: &mut PricingTable) {
        for entry in &self.entries {
            for m in &entry.models {
                if let (Some(in_m), Some(out_m)) = (
                    m.input_micro_usd_per_million,
                    m.output_micro_usd_per_million,
                ) {
                    let key = format!("{}:{}", entry.name, m.id);
                    table.set_rate(key, ModelRate::new(in_m, out_m));
                }
            }
        }
    }

    /// Resolves a `ProviderAdapter` for a custom provider, a built-in catalog provider
    /// (OpenAI-compatible or Anthropic Messages), or the legacy `openai`/`anthropic` names.
    pub fn resolve_adapter(
        &self,
        model: &ModelRef,
    ) -> Result<Box<dyn ProviderAdapter>, ProviderError> {
        let lower = model.provider.trim().to_ascii_lowercase();
        if let Some(entry) = self.get(&lower) {
            let api_key = self.resolve_api_key(&entry.name).ok_or_else(|| {
                ProviderError::MissingCredentials {
                    provider: entry.name.clone(),
                    env_var: entry.env_key_var.clone(),
                    guidance: format!(
                        "Jalankan `harness auth login {}` atau tekan F5 / `/connect` di TUI untuk memasang API key.",
                        entry.name
                    ),
                }
            })?;
            let max_chars = entry
                .models
                .iter()
                .find(|m| m.id == model.model)
                .map(DiscoveredModel::max_context_chars)
                .unwrap_or(120_000);
            if entry.name == SECONDARY_PROVIDER_NAME
                || self.provider_protocol(&entry.name) == ProviderProtocol::Anthropic
            {
                return Ok(Box::new(SecondaryProvider::with_config(
                    api_key,
                    entry.base_url.clone(),
                    max_chars,
                )?));
            }
            return Ok(Box::new(PrimaryProvider::with_named_config(
                entry.name.clone(),
                api_key,
                entry.base_url.clone(),
                max_chars,
            )?));
        }

        let known = matches!(
            lower.as_str(),
            PRIMARY_PROVIDER_NAME | SECONDARY_PROVIDER_NAME
        ) || catalog::find_provider(&lower).is_some();
        if !known {
            return Err(ProviderError::UnsupportedProvider(format!(
                "Penyedia '{lower}' tidak dikenal. Jalankan `harness auth login {}` atau pilih provider di F5 / `/connect`.",
                lower
            )));
        }

        let env_var = env_var_for_provider(&lower);
        let api_key = self.resolve_api_key(&lower).ok_or_else(|| {
            ProviderError::MissingCredentials {
                provider: lower.clone(),
                env_var: env_var.clone(),
                guidance: format!(
                    "Jalankan `harness auth login {lower}` atau tekan F5 / `/connect` di TUI untuk memasang API key."
                ),
            }
        })?;
        let base_url = self.provider_base_url(&lower).ok_or_else(|| {
            ProviderError::UnsupportedProvider(format!(
                "Base URL untuk penyedia '{lower}' tidak tersedia."
            ))
        })?;
        let max_chars = self
            .find_model(model)
            .map(|m| m.max_context_chars())
            .unwrap_or(120_000);
        match self.provider_protocol(&lower) {
            ProviderProtocol::Anthropic => Ok(Box::new(SecondaryProvider::with_config(
                api_key, base_url, max_chars,
            )?)),
            ProviderProtocol::Openai => Ok(Box::new(PrimaryProvider::with_named_config(
                lower, api_key, base_url, max_chars,
            )?)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn discovers_models_classifies_true_efforts_and_falls_back_to_v1() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("authorization", "Bearer test-secret-key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "object": "list",
                "data": [
                    {
                        "id": "gpt-6.2-sol",
                        "display_name": "GPT 6.2 Sol",
                        "context_length": 128000,
                        "pricing_usd": { "input_per_million": 0.008776, "output_per_million": 0.013165 },
                        "bangunweb": { "family": "GPT", "kind": "text", "tier": "hemat" }
                    },
                    {
                        "id": "bw-swift",
                        "display_name": "BangunWeb Swift",
                        "context_length": 128000,
                        "bangunweb": { "mode": true, "name": "Swift", "serves": "deepseek-v4.1-flash", "kind": "text" }
                    },
                    {
                        "id": "custom-reasoner",
                        "supported_reasoning_efforts": ["low", "medium", "high"],
                        "default_reasoning_effort": "high"
                    },
                    {
                        "id": "venice-roleplay-uncensored",
                        "context_length": 128000,
                        "bangunweb": { "family": "Creative", "kind": "text" }
                    },
                    {
                        "id": "flux-pro-image",
                        "bangunweb": { "kind": "image" }
                    }
                ]
            })))
            .mount(&server)
            .await;

        // Pass root URL without `/v1` -> 404 on `/models` should fallback cleanly to `/v1/models`.
        let (effective_url, models) = discover_openai_models(&server.uri(), "test-secret-key")
            .await
            .expect("models discovered");
        assert!(effective_url.ends_with("/v1"));
        // flux-pro-image must be filtered out.
        assert_eq!(models.len(), 4);

        let sol = models.iter().find(|m| m.id == "gpt-6.2-sol").unwrap();
        assert_eq!(
            sol.effort.supported_levels,
            vec![
                ReasoningEffort::Low,
                ReasoningEffort::Medium,
                ReasoningEffort::High,
                ReasoningEffort::XHigh
            ]
        );
        assert_eq!(sol.input_micro_usd_per_million, Some(8_776));
        assert_eq!(sol.output_micro_usd_per_million, Some(13_165));

        let swift = models.iter().find(|m| m.id == "bw-swift").unwrap();
        assert!(swift.effort.supported_levels.is_empty());
        assert!(swift.effort.intrinsic_label.contains("mode Swift"));

        let custom = models.iter().find(|m| m.id == "custom-reasoner").unwrap();
        assert_eq!(custom.effort.source, "api-metadata");
        assert_eq!(custom.effort.default_level, Some(ReasoningEffort::High));

        let venice = models
            .iter()
            .find(|m| m.id == "venice-roleplay-uncensored")
            .unwrap();
        assert!(venice.effort.supported_levels.is_empty());
    }

    #[test]
    fn providers_json_never_contains_api_key_and_augments_pricing() {
        let dir = tempfile::tempdir().unwrap();
        let mut reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        let model = DiscoveredModel {
            id: "gpt-6.2-sol".into(),
            display_name: "GPT 6.2 Sol".into(),
            family: Some("GPT".into()),
            tier: Some("hemat".into()),
            description: None,
            context_length: Some(128_000),
            input_micro_usd_per_million: Some(8_776),
            output_micro_usd_per_million: Some(13_165),
            effort: EffortCapability {
                supported_levels: vec![ReasoningEffort::Low, ReasoningEffort::High],
                default_level: Some(ReasoningEffort::Medium),
                intrinsic_label: "low | high".into(),
                source: "model-architecture".into(),
            },
        };

        reg.upsert_provider(
            "bangunweb_test_reg",
            "https://router.bangunweb.com/v1",
            Some("super-secret-xyz-999"),
            vec![model],
        )
        .unwrap();

        let providers_raw = fs::read_to_string(dir.path().join("providers.json")).unwrap();
        assert!(!providers_raw.contains("super-secret-xyz-999"));
        let env_raw = fs::read_to_string(dir.path().join(".env")).unwrap();
        assert!(
            env_raw.contains("HARNESS_PROVIDER_BANGUNWEB_TEST_REG_API_KEY=super-secret-xyz-999")
        );

        let mut pricing = PricingTable::empty();
        reg.augment_pricing(&mut pricing);
        let est = pricing.estimate_micro_usd(
            "bangunweb_test_reg:gpt-6.2-sol",
            crate::provider::TokenUsage {
                input_tokens: Some(1_000_000),
                output_tokens: Some(1_000_000),
            },
        );
        assert_eq!(est, Some(8_776 + 13_165));
    }

    #[test]
    fn default_model_prefers_saved_provider_and_persisted_choice() {
        let dir = tempfile::tempdir().unwrap();
        let mut reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        let make_model = |id: &str| DiscoveredModel {
            id: id.into(),
            display_name: id.into(),
            family: None,
            tier: None,
            description: None,
            context_length: Some(128_000),
            input_micro_usd_per_million: None,
            output_micro_usd_per_million: None,
            effort: EffortCapability {
                supported_levels: vec![],
                default_level: None,
                intrinsic_label: String::new(),
                source: String::new(),
            },
        };

        reg.upsert_provider(
            "bagunweb_def_test",
            "https://router.bangunweb.com/v1",
            Some("test-key-123"),
            vec![make_model("gpt-6.2-sol"), make_model("gpt-6.2-astra")],
        )
        .unwrap();

        let first = reg.default_model();
        assert_eq!(first.as_id(), "bagunweb_def_test:gpt-6.2-sol");

        reg.set_default_model(&ModelRef::new("bagunweb_def_test", "gpt-6.2-astra"));
        let reloaded = ProviderRegistry::load_from(dir.path().to_path_buf());
        assert_eq!(
            reloaded.default_model().as_id(),
            "bagunweb_def_test:gpt-6.2-astra"
        );
    }

    #[tokio::test]
    async fn handles_null_arrays_thinking_false_and_401_v1_fallback() {
        let parsed = parse_models_payload(
            r#"{"data":[{"id":"gpt-plain","thinking":false,"supported_parameters":null,"supported_reasoning_efforts":null,"reasoning_efforts":null,"architecture":{"output_modalities":null}}]}"#,
        )
        .unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].effort.supported_levels.is_empty());

        assert!(parse_models_payload(r#"{"models":[]}"#).is_err());

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;

        let err = discover_openai_models(&server.uri(), "bad-key")
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("401"));
    }

    #[test]
    fn catalog_provider_resolves_base_url_protocol_models_and_adapter() {
        let dir = tempfile::tempdir().unwrap();
        let reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        assert_eq!(
            reg.provider_base_url("deepseek").as_deref(),
            Some("https://api.deepseek.com")
        );
        assert_eq!(reg.provider_protocol("deepseek"), ProviderProtocol::Openai);
        assert_eq!(
            reg.provider_protocol("anthropic"),
            ProviderProtocol::Anthropic
        );
        assert_eq!(
            reg.provider_base_url("anthropic").as_deref(),
            Some("https://api.anthropic.com/v1")
        );
        assert!(!reg.known_models("openrouter").is_empty());
        assert!(reg
            .known_models("deepseek")
            .iter()
            .any(|m| m.id == "deepseek-v4-pro"));
        assert!(reg
            .find_model(&ModelRef::new("deepseek", "deepseek-v4-pro"))
            .is_some());
        assert!(reg.find_model(&ModelRef::new("deepseek", "nope")).is_none());

        crate::extensions::set_secret_overlay(
            "HARNESS_PROVIDER_MISTRAL_API_KEY",
            "sk-test-mistral",
        );
        assert!(reg
            .resolve_adapter(&ModelRef::new("mistral", "mistral-large-latest"))
            .is_ok());
        crate::extensions::remove_secret_overlay("HARNESS_PROVIDER_MISTRAL_API_KEY");
    }

    #[test]
    fn save_and_remove_api_key_roundtrip_uses_harness_env_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        let env_key = reg.save_api_key("my_test_gw", "sk-roundtrip").unwrap();
        assert_eq!(env_key, "HARNESS_PROVIDER_MY_TEST_GW_API_KEY");
        assert_eq!(
            reg.resolve_api_key("my_test_gw").as_deref(),
            Some("sk-roundtrip")
        );
        let env_raw = fs::read_to_string(dir.path().join(".env")).unwrap();
        assert!(env_raw.contains("HARNESS_PROVIDER_MY_TEST_GW_API_KEY=sk-roundtrip"));
        assert!(reg.remove_api_key("my_test_gw").unwrap());
        assert_eq!(reg.resolve_api_key("my_test_gw"), None);
        let env_raw = fs::read_to_string(dir.path().join(".env")).unwrap();
        assert!(!env_raw.contains("sk-roundtrip"));
    }

    #[test]
    fn remove_api_key_clears_process_env_loaded_from_dotenv() {
        let dir = tempfile::tempdir().unwrap();
        let mut reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        let env_key = reg
            .save_api_key("logout_env_test_gw", "sk-env-roundtrip")
            .unwrap();
        assert_eq!(env_key, "HARNESS_PROVIDER_LOGOUT_ENV_TEST_GW_API_KEY");
        // Simulate load_global_dotenv(): the key also exists in the process environment.
        std::env::set_var(&env_key, "sk-env-roundtrip");
        assert_eq!(
            reg.resolve_api_key("logout_env_test_gw").as_deref(),
            Some("sk-env-roundtrip")
        );
        assert!(reg.remove_api_key("logout_env_test_gw").unwrap());
        assert!(std::env::var_os(&env_key).is_none());
        assert_eq!(reg.resolve_api_key("logout_env_test_gw"), None);
    }

    #[test]
    fn builtin_provider_matching_is_case_insensitive() {
        assert_eq!(env_var_for_provider("OpenAI"), "HARNESS_OPENAI_API_KEY");
        assert_eq!(
            env_var_for_provider("ANTHROPIC"),
            "HARNESS_ANTHROPIC_API_KEY"
        );

        let dir = tempfile::tempdir().unwrap();
        let reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        assert!(reg.provider_base_url("OpenAI").is_some());
        assert!(reg.provider_base_url("Anthropic").is_some());

        let res = reg.resolve_adapter(&ModelRef::new("OpenAI", "gpt-4o-mini"));
        assert!(!matches!(res, Err(ProviderError::UnsupportedProvider(_))));
        let res2 = reg.resolve_adapter(&ModelRef::new("ANTHROPIC", "claude-sonnet-4-0"));
        assert!(!matches!(res2, Err(ProviderError::UnsupportedProvider(_))));
    }
}
