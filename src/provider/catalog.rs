//! Built-in provider catalog generated from models.dev plus local aggregators.
//!
//! Two embedded layers keep startup fast:
//! - `assets/providers_index.json` (~70 KB): provider id/name/base URL/env/protocol,
//!   model count and default model. Parsed lazily the first time provider metadata
//!   is needed (provider picker, `auth list`, default model resolution).
//! - `assets/providers_catalog.json` (~1.3 MB): full model list with context limits,
//!   pricing and reasoning effort levels. Parsed only when models are actually
//!   listed (`/models`, `/connect` after key input, pricing lookup).

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::provider::registry::{DiscoveredModel, EffortCapability};
use crate::provider::ReasoningEffort;
use crate::usage::meter::ModelRate;

pub const CATALOG_JSON: &str = include_str!("../../assets/providers_catalog.json");
pub const INDEX_JSON: &str = include_str!("../../assets/providers_index.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProviderProtocol {
    #[default]
    Openai,
    Anthropic,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogModel {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// 1 when the model supports reasoning / thinking.
    #[serde(default)]
    pub r: u8,
    #[serde(default)]
    pub ctx: Option<u64>,
    #[serde(default)]
    pub out: Option<u64>,
    /// Supported reasoning effort levels (lowercase).
    #[serde(default)]
    pub eff: Vec<String>,
    /// Input price in micro-USD per 1M tokens.
    #[serde(default)]
    pub ci: Option<u64>,
    /// Output price in micro-USD per 1M tokens.
    #[serde(default)]
    pub co: Option<u64>,
}

impl CatalogModel {
    pub fn effort_capability(&self) -> EffortCapability {
        if self.r == 0 {
            return EffortCapability {
                supported_levels: Vec::new(),
                default_level: None,
                intrinsic_label: "fixed (tanpa reasoning_effort)".to_string(),
                source: "catalog".to_string(),
            };
        }
        let mut levels: Vec<ReasoningEffort> = Vec::new();
        for raw in &self.eff {
            if let Ok(level) = ReasoningEffort::parse(raw) {
                if !levels.contains(&level) {
                    levels.push(level);
                }
            }
        }
        if levels.is_empty() {
            levels = vec![
                ReasoningEffort::Low,
                ReasoningEffort::Medium,
                ReasoningEffort::High,
            ];
        }
        let default_level = if levels.contains(&ReasoningEffort::Medium) {
            Some(ReasoningEffort::Medium)
        } else {
            levels.first().copied()
        };
        let joined = levels
            .iter()
            .map(|l| l.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        let intrinsic_label = match default_level {
            Some(def) => format!("{joined} (default: {def})"),
            None => joined,
        };
        EffortCapability {
            supported_levels: levels,
            default_level,
            intrinsic_label,
            source: "catalog".to_string(),
        }
    }

    pub fn to_discovered(&self) -> DiscoveredModel {
        DiscoveredModel {
            id: self.id.clone(),
            display_name: if self.name.trim().is_empty() {
                self.id.clone()
            } else {
                self.name.clone()
            },
            family: None,
            tier: None,
            description: None,
            context_length: self.ctx.map(|v| v as usize),
            input_micro_usd_per_million: self.ci,
            output_micro_usd_per_million: self.co,
            effort: self.effort_capability(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogProvider {
    pub id: String,
    pub name: String,
    /// Base URL for the provider's API.
    pub api: String,
    /// Environment variables that may hold the API key (first match wins).
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub protocol: ProviderProtocol,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub models: Vec<CatalogModel>,
}

impl CatalogProvider {
    pub fn models_as_discovered(&self) -> Vec<DiscoveredModel> {
        self.models
            .iter()
            .map(CatalogModel::to_discovered)
            .collect()
    }
}

/// Lightweight provider metadata parsed from `providers_index.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct ProviderSummary {
    pub id: String,
    pub name: String,
    pub api: String,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub protocol: ProviderProtocol,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub models: usize,
    #[serde(default)]
    pub default_model: Option<String>,
}

#[derive(Debug)]
pub struct ProviderIndex {
    providers: Vec<ProviderSummary>,
    index: HashMap<String, usize>,
}

impl ProviderIndex {
    fn parse(raw: &str) -> Result<Self, serde_json::Error> {
        let providers: Vec<ProviderSummary> = serde_json::from_str(raw)?;
        let mut index = HashMap::with_capacity(providers.len());
        for (idx, provider) in providers.iter().enumerate() {
            index.insert(provider.id.to_ascii_lowercase(), idx);
        }
        Ok(Self { providers, index })
    }

    pub fn providers(&self) -> &[ProviderSummary] {
        &self.providers
    }

    pub fn get(&self, id: &str) -> Option<&ProviderSummary> {
        let key = id.trim().to_ascii_lowercase();
        self.index
            .get(&key)
            .and_then(|&idx| self.providers.get(idx))
    }

    pub fn search(&self, query: &str) -> Vec<&ProviderSummary> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.providers.iter().collect();
        }
        self.providers
            .iter()
            .filter(|p| {
                p.id.to_ascii_lowercase().contains(&q)
                    || p.name.to_ascii_lowercase().contains(&q)
                    || p.api.to_ascii_lowercase().contains(&q)
                    || p.env.iter().any(|e| e.to_ascii_lowercase().contains(&q))
            })
            .collect()
    }
}

#[derive(Debug)]
pub struct Catalog {
    providers: Vec<CatalogProvider>,
    index: HashMap<String, usize>,
}

impl Catalog {
    fn parse(raw: &str) -> Result<Self, serde_json::Error> {
        let providers: Vec<CatalogProvider> = serde_json::from_str(raw)?;
        let mut index = HashMap::with_capacity(providers.len());
        for (idx, provider) in providers.iter().enumerate() {
            index.insert(provider.id.to_ascii_lowercase(), idx);
        }
        Ok(Self { providers, index })
    }

    pub fn providers(&self) -> &[CatalogProvider] {
        &self.providers
    }

    pub fn get(&self, id: &str) -> Option<&CatalogProvider> {
        let key = id.trim().to_ascii_lowercase();
        self.index
            .get(&key)
            .and_then(|&idx| self.providers.get(idx))
    }
}

/// Lazily parsed lightweight provider index (fast; used at startup and in pickers).
pub fn index() -> &'static ProviderIndex {
    static INDEX: OnceLock<ProviderIndex> = OnceLock::new();
    INDEX.get_or_init(|| {
        let parsed =
            ProviderIndex::parse(INDEX_JSON).expect("embedded providers_index.json must be valid");
        crate::brand::startup_trace("provider index parsed");
        parsed
    })
}

/// Lazily parsed full catalog with model metadata (shared for the whole process).
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let parsed =
            Catalog::parse(CATALOG_JSON).expect("embedded providers_catalog.json must be valid");
        crate::brand::startup_trace("provider catalog parsed");
        parsed
    })
}

pub fn find_provider(id: &str) -> Option<&'static ProviderSummary> {
    index().get(id)
}

pub fn catalog_models(provider_id: &str) -> Vec<DiscoveredModel> {
    catalog()
        .get(provider_id)
        .map(CatalogProvider::models_as_discovered)
        .unwrap_or_default()
}

pub fn catalog_model(provider_id: &str, model_id: &str) -> Option<DiscoveredModel> {
    catalog().get(provider_id).and_then(|p| {
        p.models
            .iter()
            .find(|m| m.id == model_id)
            .map(CatalogModel::to_discovered)
    })
}

/// Looks up a catalog rate for a `provider:model` reference.
pub fn pricing_rate(model_ref: &str) -> Option<ModelRate> {
    let (provider, model) = model_ref.split_once(':')?;
    // Avoid parsing the full catalog for custom/legacy providers that are not in the index.
    index().get(provider)?;
    let provider = catalog().get(provider)?;
    let model = provider.models.iter().find(|m| m.id == model)?;
    match (model.ci, model.co) {
        (Some(ci), Some(co)) => Some(ModelRate::new(ci, co)),
        _ => None,
    }
}

/// Default model id for a provider: first model in the catalog entry.
pub fn default_model_for(provider_id: &str) -> Option<String> {
    find_provider(provider_id).and_then(|p| p.default_model.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalog_parses_and_contains_core_and_local_providers() {
        let idx = index();
        assert!(idx.providers().len() >= 300, "catalog should be large");
        for id in [
            "openai",
            "anthropic",
            "google",
            "openrouter",
            "deepseek",
            "groq",
            "mistral",
            "xai",
            "tokenharbor",
            "9router",
            "chatbai",
            "genspark",
            "xkiro",
            "bangunweb",
        ] {
            let p = idx
                .get(id)
                .unwrap_or_else(|| panic!("missing provider {id}"));
            assert!(crate::provider::is_allowed_provider_base_url(&p.api));
            assert!(p.models > 0);
            assert!(p.default_model.is_some());
        }
        assert_eq!(
            idx.get("anthropic").unwrap().protocol,
            ProviderProtocol::Anthropic
        );
        assert_eq!(idx.get("openai").unwrap().api, "https://api.openai.com/v1");
        assert_eq!(idx.get("OpenAI").unwrap().id, "openai");

        let full = catalog();
        assert_eq!(
            full.get("openai").unwrap().models.len(),
            idx.get("openai").unwrap().models
        );
        assert_eq!(full.providers().len(), idx.providers().len());
    }

    #[test]
    fn catalog_model_maps_effort_pricing_and_context() {
        let openai = catalog().get("openai").unwrap();
        let with_reasoning = openai.models.iter().find(|m| m.r == 1).unwrap();
        let discovered = with_reasoning.to_discovered();
        assert!(!discovered.effort.supported_levels.is_empty());
        assert_eq!(discovered.effort.source, "catalog");
        assert!(discovered.context_length.unwrap_or(0) > 0);

        let fixed = CatalogModel {
            id: "m".into(),
            name: "M".into(),
            r: 0,
            ctx: Some(128_000),
            out: None,
            eff: vec![],
            ci: Some(1_000_000),
            co: Some(2_000_000),
        };
        let d = fixed.to_discovered();
        assert!(d.effort.supported_levels.is_empty());
        assert_eq!(d.input_micro_usd_per_million, Some(1_000_000));
        assert_eq!(d.max_context_chars(), 128_000 * 4);
    }

    #[test]
    fn search_matches_id_name_and_env() {
        let idx = index();
        assert!(idx.search("deepseek").iter().any(|p| p.id == "deepseek"));
        assert!(idx
            .search("openrouter")
            .iter()
            .any(|p| p.id == "openrouter"));
        assert!(idx.search("zzz-not-a-provider").is_empty());
    }

    #[test]
    fn pricing_rate_reads_catalog_costs() {
        let rate = pricing_rate("deepseek:deepseek-v4-pro");
        assert!(rate.is_some());
        assert!(pricing_rate("deepseek:not-a-model").is_none());
        assert!(pricing_rate("no-colon").is_none());
    }
}
