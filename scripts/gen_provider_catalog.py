#!/usr/bin/env python3
"""Generate assets/providers_catalog.json for Harness.

Source: models.dev catalog (same catalog OpenCode uses) slimmed down to the
fields Harness needs (base URL, env vars, protocol, chat models, pricing,
reasoning effort levels), plus a curated list of local/aggregator providers
found in the user's OpenCode config.

Usage:
    python scripts/gen_provider_catalog.py            # fetch https://models.dev/api.json
    python scripts/gen_provider_catalog.py --input modelsdev.json
"""

from __future__ import annotations

import argparse
import json
import sys
import urllib.request
from pathlib import Path

MODELS_DEV_URL = "https://models.dev/api.json"

# Providers whose base URL is not present in models.dev because their official
# SDK hardcodes it. Values are (base_url, protocol).
BASE_URL_OVERRIDES: dict[str, tuple[str, str]] = {
    "openai": ("https://api.openai.com/v1", "openai"),
    "anthropic": ("https://api.anthropic.com/v1", "anthropic"),
    "google": ("https://generativelanguage.googleapis.com/v1beta/openai", "openai"),
    "groq": ("https://api.groq.com/openai/v1", "openai"),
    "mistral": ("https://api.mistral.ai/v1", "openai"),
    "xai": ("https://api.x.ai/v1", "openai"),
    "togetherai": ("https://api.together.xyz/v1", "openai"),
    "perplexity": ("https://api.perplexity.ai", "openai"),
    "cohere": ("https://api.cohere.ai/compatibility/v1", "openai"),
    "cerebras": ("https://api.cerebras.ai/v1", "openai"),
    "deepinfra": ("https://api.deepinfra.com/v1/openai", "openai"),
    "venice": ("https://api.venice.ai/api/v1", "openai"),
    "aihubmix": ("https://aihubmix.com/v1", "openai"),
    "vercel": ("https://ai-gateway.vercel.sh/v1", "openai"),
}

# Providers that need account-specific URLs or non-Bearer cloud auth (Bedrock,
# Vertex, Azure, WatsonX, GitLab, SAP AI Core, Cloudflare gateway, ...).
SKIP_PROVIDERS = {
    "azure",
    "azure-cognitive-services",
    "google-vertex",
    "google-vertex-anthropic",
    "amazon-bedrock",
    "watsonx",
    "gitlab",
    "sap-ai-core",
    "qvac",
    "salad-cloud",
    "cloudflare-ai-gateway",
}

EFFORT_MAP = {
    "minimal": "low",
    "low": "low",
    "medium": "medium",
    "high": "high",
    "xhigh": "xhigh",
    "max": "max",
}

# Extra providers from the local OpenCode config so Harness ships with the
# same aggregators/gateways out of the box. Models are (id, name, reasoning,
# context, output) tuples.
LOCAL_EXTRAS: list[dict] = [
    {
        "id": "9router",
        "name": "9Router (lokal)",
        "api": "http://localhost:20128/v1",
        "env": ["NINEROUTER_API_KEY"],
        "protocol": "openai",
        "doc": "https://github.com/decolua/9router",
        "models": [
            ("cbai/deepseek-v4.1-flash", "DeepSeek V4.1 Flash", True, 1_000_000, 384_000),
            ("bzl/auto:free", "BazaarLink Auto (free)", True, 200_000, 64_000),
            ("oc/mimo-v2.5-free", "MiMo v2.5 (free)", True, 200_000, 32_000),
            ("oc/mimo-v2.6-flash-free", "MiMo v2.6 Flash (free)", True, 200_000, 32_000),
            ("oc/nemotron-3-ultra-free", "Nemotron 3 Ultra (free)", True, 1_000_000, 128_000),
            ("openrouter/cohere/north-mini-code:free", "North Mini Code (free)", True, 200_000, 64_000),
            ("openrouter/google/gemma-4-26b-a4b-it:free", "Gemma 4 26B (free)", False, 128_000, 64_000),
            ("openrouter/inclusionai/ling-3.0-flash:free", "Ling 3.0 Flash (free)", True, 128_000, 64_000),
            ("openrouter/nvidia/nemotron-3-nano-30b-a3b:free", "Nemotron 3 Nano 30B (free)", True, 128_000, 64_000),
            ("openrouter/nvidia/nemotron-3-nano-omni-30b-a3b-reasoning:free", "Nemotron 3 Nano Omni (free)", True, 128_000, 64_000),
            ("openrouter/nvidia/nemotron-3-super-120b-a12b:free", "Nemotron 3 Super 120B (free)", True, 128_000, 64_000),
            ("openrouter/nvidia/nemotron-3-ultra-550b-a55b:free", "Nemotron 3 Ultra 550B (free)", True, 128_000, 64_000),
            ("openrouter/openai/gpt-oss-20b:free", "GPT-OSS 20B (free)", True, 128_000, 64_000),
            ("openrouter/openrouter/free", "OpenRouter Auto (free)", True, 200_000, 64_000),
            ("openrouter/poolside/laguna-s-2.1:free", "Laguna S 2.1 (free)", True, 200_000, 32_000),
            ("oc/hy4-flash-free", "Hunyuan 4 Flash (free)", True, 200_000, 32_000),
            ("oc/deepseek-v4.1-flash-free", "DeepSeek V4.1 Flash (free)", True, 1_000_000, 384_000),
            ("claude-opus-5.5", "Claude Opus 5.5", True, 1_000_000, 128_000),
        ],
    },
    {
        "id": "chatbai",
        "name": "B.ai (ChatBai)",
        "api": "https://api.b.ai/v1",
        "env": ["CHATBAI_API_KEY"],
        "protocol": "openai",
        "models": [
            ("deepseek-v4-flash-reasoning", "DeepSeek V4 Flash Reasoning", True, None, None),
            ("deepseek-v4-flash-vision-exp-reasoning", "DeepSeek V4 Flash Vision (exp)", True, None, None),
            ("mimo-v2.5-reasoning", "MiMo v2.5 Reasoning", True, None, None),
            ("hy3-reasoning", "Hunyuan 3 Reasoning", True, None, None),
            ("glm-5.3-flash", "GLM-5.3 Flash", True, None, None),
            ("qwen3.8-flash", "Qwen3.8 Flash", True, None, None),
        ],
    },
    {
        "id": "genspark",
        "name": "Genspark",
        "api": "https://www.genspark.ai/api/llm_proxy/v1",
        "env": ["GENSPARK_API_KEY"],
        "protocol": "openai",
        "models": [
            ("claude-fable-5", "Claude Fable 5", True, None, None),
            ("claude-opus-5", "Claude Opus 5", True, None, None),
            ("claude-opus-4-8", "Claude Opus 4.8", True, None, None),
            ("claude-opus-4-7", "Claude Opus 4.7", True, None, None),
            ("claude-opus-4-6", "Claude Opus 4.6", True, None, None),
            ("claude-opus-4-5", "Claude Opus 4.5", True, None, None),
            ("claude-sonnet-5", "Claude Sonnet 5", True, None, None),
            ("claude-sonnet-4-6", "Claude Sonnet 4.6", True, None, None),
            ("claude-sonnet-4-5", "Claude Sonnet 4.5", True, None, None),
            ("claude-haiku-4-5", "Claude Haiku 4.5", False, None, None),
            ("gpt-5", "GPT-5", True, None, None),
            ("gpt-5.1", "GPT-5.1", True, None, None),
            ("gpt-5.2", "GPT-5.2", True, None, None),
            ("gpt-5.4", "GPT-5.4", True, None, None),
            ("gpt-5.4-mini", "GPT-5.4 Mini", False, None, None),
            ("gpt-5.4-nano", "GPT-5.4 Nano", False, None, None),
            ("gpt-5.5", "GPT-5.5", True, None, None),
            ("gpt-5.6-sol", "GPT-5.6 Sol", True, None, None),
            ("gpt-5.6-terra", "GPT-5.6 Terra", True, None, None),
            ("gpt-5.6-luna", "GPT-5.6 Luna", True, None, None),
            ("gpt-5-mini", "GPT-5 Mini", False, None, None),
            ("gpt-5-nano", "GPT-5 Nano", False, None, None),
            ("gpt-5-codex", "GPT-5 Codex", False, None, None),
            ("gpt-5.2-codex", "GPT-5.2 Codex", False, None, None),
            ("gpt-5.3-codex", "GPT-5.3 Codex", False, None, None),
            ("grok-4.6", "Grok 4.6", True, None, None),
            ("grok-4.5", "Grok 4.5", True, None, None),
            ("deep-seek-v4-pro", "DeepSeek V4 Pro", True, None, None),
            ("deepseek-v4-pro-0813", "DeepSeek V4 Pro 0813", True, None, None),
            ("deep-seek-v4-flash", "DeepSeek V4 Flash", False, None, None),
            ("kimi-k3", "Kimi K3", True, None, None),
            ("minimax-m3", "MiniMax M3", False, None, None),
            ("minimax-m2p7", "MiniMax M2.7", False, None, None),
            ("glm-5p3-flash", "GLM-5.3 Flash", True, None, None),
            ("glm-5p2", "GLM-5.2", False, None, None),
            ("solar-pro4", "Solar Pro 4", True, None, None),
        ],
    },
    {
        "id": "xkiro",
        "name": "xkiro",
        "api": "https://api.xkiro.com/v1",
        "env": ["XKIRO_API_KEY"],
        "protocol": "openai",
        "models": [
            ("qwen/qwen3.8-omni-flash:free", "Qwen3.8 Omni Flash (Free)", True, 1_000_000, 65_536),
            ("qwen/qwen3.8-max:free", "Qwen3.8 Max (Free)", True, 1_000_000, 65_536),
            ("minimax/minimax-m3:free", "MiniMax M3 (Free)", True, 1_000_000, 65_536),
            ("deepseek/deepseek-v4-pro", "DeepSeek V4 Pro", True, 1_048_576, 65_536),
            ("deepseek/deepseek-v4-flash", "DeepSeek V4 Flash", True, 1_048_576, 65_536),
        ],
    },
    {
        "id": "aiytcliporg",
        "name": "ai.ytclip.org",
        "api": "https://ai-api.ytclip.org/v1",
        "env": ["AIYTCLIP_API_KEY"],
        "protocol": "openai",
        "models": [
            ("deepseek-v4.1-flash", "DeepSeek V4.1 Flash", True, 1_048_576, 65_536),
        ],
    },
    {
        "id": "dlh",
        "name": "DLH Inference",
        "api": "https://inference.dahl.global/v1",
        "env": ["DLH_API_KEY"],
        "protocol": "openai",
        "models": [
            ("deepseek-ai/DeepSeek-V4-Flash-0731", "DeepSeek V4 Flash 0731", True, None, None),
            ("zai-org/GLM-5.3-Flash", "GLM-5.3 Flash", True, None, None),
        ],
    },
    {
        "id": "bangunweb",
        "name": "BangunWeb",
        "api": "https://router.bangunweb.com/v1",
        "env": ["BANGUNWEB_API_KEY"],
        "protocol": "openai",
        "models": [
            ("gpt-6.2-sol", "GPT 6.2 Sol", True, 128_000, None),
            ("gpt-6.2-astra", "GPT 6.2 Astra", True, 128_000, None),
            ("deepseek-v4.1-flash", "DeepSeek V4.1 Flash", True, 128_000, None),
        ],
    },
]


def slim_model(model_id: str, raw: dict) -> dict | None:
    """Returns a compact model entry, or None for non-chat / non-text models."""
    model_type = raw.get("type")
    if model_type and model_type != "chat":
        return None
    if raw.get("tool_call") is False:
        return None
    output_modalities = (raw.get("modalities") or {}).get("output") or []
    if output_modalities and "text" not in output_modalities:
        return None

    out: dict = {
        "id": model_id,
        "name": raw.get("name") or model_id,
        "r": 1 if raw.get("reasoning") else 0,
    }
    limit = raw.get("limit") or {}
    if limit.get("context"):
        out["ctx"] = int(limit["context"])
    if limit.get("output"):
        out["out"] = int(limit["output"])

    if raw.get("reasoning"):
        levels: list[str] = []
        for option in raw.get("reasoning_options") or []:
            if option.get("type") != "effort":
                continue
            for value in option.get("values") or []:
                level = EFFORT_MAP.get(str(value).lower())
                if level and level not in levels:
                    levels.append(level)
        if levels:
            out["eff"] = levels

    cost = raw.get("cost") or {}
    cost_in, cost_out = cost.get("input"), cost.get("output")
    if (
        isinstance(cost_in, (int, float))
        and isinstance(cost_out, (int, float))
        and cost_in >= 0
        and cost_out >= 0
    ):
        # USD per 1M tokens -> micro-USD per 1M tokens (Harness PricingTable unit).
        out["ci"] = int(round(cost_in * 1_000_000))
        out["co"] = int(round(cost_out * 1_000_000))
    return out


def build_catalog(models_dev: dict) -> list[dict]:
    providers: list[dict] = []
    seen: set[str] = set()

    for provider_id, raw in models_dev.items():
        if provider_id in SKIP_PROVIDERS:
            continue
        api = raw.get("api")
        protocol = "anthropic" if raw.get("npm") == "@ai-sdk/anthropic" else "openai"
        if provider_id in BASE_URL_OVERRIDES:
            api, protocol = BASE_URL_OVERRIDES[provider_id]
        if not api or "${" in api:
            continue

        models = []
        for model_id, model_raw in (raw.get("models") or {}).items():
            slim = slim_model(model_id, model_raw)
            if slim is not None:
                models.append(slim)
        if not models:
            continue

        entry = {
            "id": provider_id,
            "name": raw.get("name") or provider_id,
            "api": api,
            "env": raw.get("env") or [],
            "protocol": protocol,
            "models": models,
        }
        if raw.get("doc"):
            entry["doc"] = raw["doc"]
        providers.append(entry)
        seen.add(provider_id)

    for extra in LOCAL_EXTRAS:
        if extra["id"] in seen:
            continue
        models = []
        for model_id, name, reasoning, ctx, out_tokens in extra["models"]:
            model = {
                "id": model_id,
                "name": name,
                "r": 1 if reasoning else 0,
            }
            if ctx:
                model["ctx"] = int(ctx)
            if out_tokens:
                model["out"] = int(out_tokens)
            models.append(model)
        entry = {
            "id": extra["id"],
            "name": extra["name"],
            "api": extra["api"],
            "env": extra["env"],
            "protocol": extra["protocol"],
            "models": models,
        }
        if extra.get("doc"):
            entry["doc"] = extra["doc"]
        providers.append(entry)
        seen.add(extra["id"])

    # Deterministic order: core providers first, then alphabetical.
    priority = [
        "openai",
        "anthropic",
        "google",
        "openrouter",
        "deepseek",
        "groq",
        "mistral",
        "xai",
        "opencode",
        "tokenharbor",
        "9router",
        "chatbai",
        "genspark",
        "xkiro",
        "aiytcliporg",
        "dlh",
        "bangunweb",
    ]
    rank = {pid: idx for idx, pid in enumerate(priority)}
    providers.sort(key=lambda p: (rank.get(p["id"], len(priority)), p["name"].lower()))
    return providers


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--input", help="Path to models.dev api.json (default: fetch)")
    parser.add_argument(
        "--output",
        default=str(Path(__file__).resolve().parent.parent / "assets" / "providers_catalog.json"),
    )
    args = parser.parse_args()

    if args.input:
        raw = json.loads(Path(args.input).read_text(encoding="utf-8"))
    else:
        print(f"Fetching {MODELS_DEV_URL} ...", file=sys.stderr)
        request = urllib.request.Request(MODELS_DEV_URL, headers={"User-Agent": "harness-catalog-gen"})
        with urllib.request.urlopen(request, timeout=60) as resp:
            raw = json.loads(resp.read().decode("utf-8"))

    providers = build_catalog(raw)
    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(
        json.dumps(providers, ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )

    # Lightweight index parsed at startup (base URL, env vars, model count,
    # default model) so the full 9k-model catalog is only parsed on demand.
    index = []
    for p in providers:
        entry = {
            "id": p["id"],
            "name": p["name"],
            "api": p["api"],
            "env": p.get("env", []),
            "protocol": p.get("protocol", "openai"),
            "models": len(p["models"]),
        }
        if p.get("doc"):
            entry["doc"] = p["doc"]
        if p["models"]:
            entry["default_model"] = p["models"][0]["id"]
        index.append(entry)
    index_path = output.with_name("providers_index.json")
    index_path.write_text(
        json.dumps(index, ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )

    model_count = sum(len(p["models"]) for p in providers)
    print(
        f"Wrote {output} ({len(providers)} providers, {model_count} models, {output.stat().st_size} bytes)"
    )
    print(f"Wrote {index_path} ({index_path.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
