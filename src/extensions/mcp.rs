use std::collections::HashSet;
use std::process::Stdio;
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use crate::extensions::oauth::OAuthConfig;

pub const OFFICIAL_MCP_REGISTRY_URL: &str = "https://registry.modelcontextprotocol.io/v0/servers";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum McpTransport {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
    },
    Http {
        url: String,
    },
}

impl McpTransport {
    pub fn summary(&self) -> String {
        match self {
            McpTransport::Stdio { command, args } => {
                if args.is_empty() {
                    format!("stdio: {command}")
                } else {
                    format!("stdio: {command} {}", args.join(" "))
                }
            }
            McpTransport::Http { url } => format!("http: {url}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub input_schema: Option<Value>,
}

/// Persisted MCP server entry in `~/.dalang/mcp.json`.
/// Never holds secret values — only env variable names in `required_env`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub transport: McpTransport,
    #[serde(default)]
    pub required_env: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthConfig>,
    pub enabled: bool,
    #[serde(default)]
    pub discovered_tools: Vec<McpToolInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpMarketplaceEntry {
    pub id: String,
    pub name: String,
    pub shelf: String,
    pub description: String,
    pub version: String,
    pub transport: McpTransport,
    #[serde(default)]
    pub required_env: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthConfig>,
    pub official: bool,
}

impl McpMarketplaceEntry {
    pub fn with_oauth(mut self, oauth: OAuthConfig) -> Self {
        self.oauth = Some(oauth);
        self
    }

    pub fn to_server_config(&self) -> McpServerConfig {
        McpServerConfig {
            id: self.id.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            category: self.shelf.clone(),
            transport: self.transport.clone(),
            required_env: self.required_env.clone(),
            oauth: self.oauth.clone(),
            enabled: true,
            discovered_tools: Vec::new(),
        }
    }
}

pub(super) fn oauth_cfg(
    provider_id: &str,
    auth_url: Option<&str>,
    token_url: Option<&str>,
    scopes: &[&str],
    env_var: Option<&str>,
) -> OAuthConfig {
    OAuthConfig {
        provider_id: provider_id.to_string(),
        authorize_url: auth_url.map(str::to_string),
        token_url: token_url.map(str::to_string),
        client_id: None,
        scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
        env_token_var: env_var.map(str::to_string),
    }
}

/// Curated featured MCP Marketplace grouped into big-provider shelves (works offline too).
pub fn featured_mcp_marketplace() -> Vec<McpMarketplaceEntry> {
    vec![
        // Shelf 1: Developer & Code
        McpMarketplaceEntry {
            id: "github".into(),
            name: "GitHub Official".into(),
            shelf: "Developer & Code".into(),
            description: "Akses repositori, Pull Request, Issues, dan pencarian kode GitHub."
                .into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-github".into()],
            },
            required_env: vec!["GITHUB_PERSONAL_ACCESS_TOKEN".into()],
            oauth: Some(oauth_cfg(
                "github",
                Some("https://github.com/login/oauth/authorize"),
                Some("https://github.com/login/oauth/access_token"),
                &["repo", "read:user"],
                Some("GITHUB_PERSONAL_ACCESS_TOKEN"),
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "context7".into(),
            name: "Context7 Docs".into(),
            shelf: "Developer & Code".into(),
            description: "Dokumentasi library & framework terbaru langsung dari sumber resmi."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.context7.com/mcp".into(),
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "git".into(),
            name: "Git Repository".into(),
            shelf: "Developer & Code".into(),
            description: "Inspeksi git status, diff, log, branch, dan riwayat commit lokal.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "uvx".into(),
                args: vec!["mcp-server-git".into()],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "filesystem".into(),
            name: "Scoped Filesystem".into(),
            shelf: "Developer & Code".into(),
            description: "Operasi baca/pencarian direktori terbatas untuk integrasi MCP standar."
                .into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec![
                    "-y".into(),
                    "@modelcontextprotocol/server-filesystem".into(),
                    ".".into(),
                ],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "vercel".into(),
            name: "Vercel".into(),
            shelf: "Developer & Code".into(),
            description: "Kelola project, deployment, log runtime, dan dokumentasi resmi Vercel."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.vercel.com".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "vercel",
                None,
                None,
                &["openid", "profile"],
                None,
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "linear".into(),
            name: "Linear".into(),
            shelf: "Developer & Code".into(),
            description: "Baca dan kelola issue, cycle, project, dan roadmap tim di Linear.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.linear.app/mcp".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "linear",
                Some("https://linear.app/oauth/authorize"),
                Some("https://api.linear.app/oauth/token"),
                &["read", "write"],
                None,
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "sentry".into(),
            name: "Sentry".into(),
            shelf: "Developer & Code".into(),
            description: "Inspeksi error, stack trace, dan release issue produksi di Sentry."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.sentry.dev/mcp".into(),
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "gitlab".into(),
            name: "GitLab".into(),
            shelf: "Developer & Code".into(),
            description: "Akses repositori, Merge Request, pipeline, dan issue GitLab.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-gitlab".into()],
            },
            required_env: vec!["GITLAB_PERSONAL_ACCESS_TOKEN".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "docker".into(),
            name: "Docker".into(),
            shelf: "Developer & Code".into(),
            description: "Kelola container, image, compose stack, dan log Docker lokal.".into(),
            version: "community".into(),
            transport: McpTransport::Stdio {
                command: "uvx".into(),
                args: vec!["docker-mcp".into()],
            },
            required_env: vec![],
            oauth: None,
            official: false,
        },
        McpMarketplaceEntry {
            id: "atlassian".into(),
            name: "Atlassian (Jira & Confluence)".into(),
            shelf: "Developer & Code".into(),
            description: "Cari tiket Jira, halaman Confluence, dan konteks sprint tim.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.atlassian.com/v1/mcp".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "atlassian",
                Some("https://auth.atlassian.com/authorize"),
                Some("https://auth.atlassian.com/oauth/token"),
                &[
                    "read:jira-work",
                    "read:confluence-content.all",
                    "offline_access",
                ],
                None,
            )),
            official: true,
        },
        // Shelf 2: Web & Search
        McpMarketplaceEntry {
            id: "playwright".into(),
            name: "Playwright Browser".into(),
            shelf: "Web & Search".into(),
            description: "Otomasi browser, snapshot DOM, konsol, dan pengujian UI web.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@playwright/mcp@latest".into()],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "fetch".into(),
            name: "Web Fetch".into(),
            shelf: "Web & Search".into(),
            description: "Ambil konten halaman web dan konversi ke Markdown bersih.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "uvx".into(),
                args: vec!["mcp-server-fetch".into()],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "brave-search".into(),
            name: "Brave Search".into(),
            shelf: "Web & Search".into(),
            description: "Pencarian web & lokal real-time menggunakan Brave Search API.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec![
                    "-y".into(),
                    "@modelcontextprotocol/server-brave-search".into(),
                ],
            },
            required_env: vec!["BRAVE_API_KEY".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "exa".into(),
            name: "Exa AI Search".into(),
            shelf: "Web & Search".into(),
            description: "Riset mendalam dan pencarian semantik web/kode/makalah dengan Exa."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.exa.ai/mcp".into(),
            },
            required_env: vec!["EXA_API_KEY".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "firecrawl".into(),
            name: "Firecrawl".into(),
            shelf: "Web & Search".into(),
            description: "Crawl situs web, ekstrak data terstruktur, dan konversi ke Markdown."
                .into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "firecrawl-mcp".into()],
            },
            required_env: vec!["FIRECRAWL_API_KEY".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "tavily".into(),
            name: "Tavily Search".into(),
            shelf: "Web & Search".into(),
            description: "Pencarian web dan ekstraksi konten yang dioptimalkan untuk AI agent."
                .into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "tavily-mcp@latest".into()],
            },
            required_env: vec!["TAVILY_API_KEY".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "puppeteer".into(),
            name: "Puppeteer Browser".into(),
            shelf: "Web & Search".into(),
            description: "Otomasi Chrome/Puppeteer, screenshot, dan inspeksi halaman web.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-puppeteer".into()],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "perplexity".into(),
            name: "Perplexity Ask".into(),
            shelf: "Web & Search".into(),
            description: "Riset web dengan sitasi real-time menggunakan Perplexity Sonar API."
                .into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "server-perplexity-ask".into()],
            },
            required_env: vec!["PERPLEXITY_API_KEY".into()],
            oauth: None,
            official: true,
        },
        // Shelf 3: Cloud & Data
        McpMarketplaceEntry {
            id: "cloudflare".into(),
            name: "Cloudflare Docs".into(),
            shelf: "Cloud & Data".into(),
            description: "Dokumentasi Cloudflare Workers, D1, R2, Durable Objects, dan Zero Trust."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://docs.mcp.cloudflare.com/mcp".into(),
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "postgres".into(),
            name: "PostgreSQL".into(),
            shelf: "Cloud & Data".into(),
            description: "Inspeksi skema tabel dan kueri SQL read-only pada PostgreSQL.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-postgres".into()],
            },
            required_env: vec!["POSTGRES_URL".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "sqlite".into(),
            name: "SQLite".into(),
            shelf: "Cloud & Data".into(),
            description: "Eksplorasi skema dan analisis tabel database SQLite lokal.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec![
                    "-y".into(),
                    "mcp-server-sqlite-npx".into(),
                    ".dalang/state.db".into(),
                ],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "supabase".into(),
            name: "Supabase".into(),
            shelf: "Cloud & Data".into(),
            description: "Kelola proyek, migrasi, edge functions, dan skema Supabase.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@supabase/mcp-server-supabase@latest".into()],
            },
            required_env: vec!["SUPABASE_ACCESS_TOKEN".into()],
            oauth: Some(oauth_cfg(
                "supabase",
                Some("https://api.supabase.com/v1/oauth/authorize"),
                Some("https://api.supabase.com/v1/oauth/token"),
                &["all"],
                Some("SUPABASE_ACCESS_TOKEN"),
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "neon".into(),
            name: "Neon Postgres".into(),
            shelf: "Cloud & Data".into(),
            description: "Kelola branch database serverless, skema, dan query Neon Postgres."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.neon.tech/mcp".into(),
            },
            required_env: vec!["NEON_API_KEY".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "upstash".into(),
            name: "Upstash Redis".into(),
            shelf: "Cloud & Data".into(),
            description: "Kelola database Redis/Vector Upstash, cache, dan rate limiter.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@upstash/mcp-server".into()],
            },
            required_env: vec!["UPSTASH_API_KEY".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "mongodb".into(),
            name: "MongoDB".into(),
            shelf: "Cloud & Data".into(),
            description: "Inspeksi koleksi, indeks, dan agregasi database MongoDB.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "mongodb-mcp-server".into()],
            },
            required_env: vec!["MDB_MCP_CONNECTION_STRING".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "firebase".into(),
            name: "Firebase".into(),
            shelf: "Cloud & Data".into(),
            description: "Kelola Firestore, Auth, Hosting, dan proyek Firebase resmi.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec![
                    "-y".into(),
                    "firebase-tools@latest".into(),
                    "experimental:mcp".into(),
                ],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "aws-docs".into(),
            name: "AWS Documentation".into(),
            shelf: "Cloud & Data".into(),
            description: "Pencarian dan pembacaan dokumentasi resmi layanan AWS.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "uvx".into(),
                args: vec!["awslabs.aws-documentation-mcp-server@latest".into()],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "stripe".into(),
            name: "Stripe".into(),
            shelf: "Cloud & Data".into(),
            description: "Kelola produk, pelanggan, invoice, dan webhook Stripe.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@stripe/mcp".into()],
            },
            required_env: vec!["STRIPE_SECRET_KEY".into()],
            oauth: None,
            official: true,
        },
        // Shelf 4: Design & Productivity
        McpMarketplaceEntry {
            id: "figma".into(),
            name: "Figma Dev Mode".into(),
            shelf: "Design & Productivity".into(),
            description: "Baca design context, variabel token, dan struktur layer Figma.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.figma.com/mcp".into(),
            },
            required_env: vec!["FIGMA_API_KEY".into()],
            oauth: Some(oauth_cfg(
                "figma",
                Some("https://www.figma.com/oauth"),
                Some("https://api.figma.com/v1/oauth/token"),
                &["file_read"],
                Some("FIGMA_API_KEY"),
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "obsidian".into(),
            name: "Obsidian Vault".into(),
            shelf: "Design & Productivity".into(),
            description: "Cari, baca, dan perbarui catatan Markdown di vault Obsidian.".into(),
            version: "partner".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "mcp-obsidian".into()],
            },
            required_env: vec!["OBSIDIAN_API_KEY".into()],
            oauth: None,
            official: false,
        },
        McpMarketplaceEntry {
            id: "memory".into(),
            name: "Knowledge Graph Memory".into(),
            shelf: "Design & Productivity".into(),
            description: "Memori graf entitas & relasi persisten lintas sesi.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-memory".into()],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "sequential-thinking".into(),
            name: "Sequential Thinking".into(),
            shelf: "Design & Productivity".into(),
            description: "Alat penalaran bertahap terstruktur untuk pemecahan masalah kompleks."
                .into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec![
                    "-y".into(),
                    "@modelcontextprotocol/server-sequential-thinking".into(),
                ],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "notion".into(),
            name: "Notion".into(),
            shelf: "Design & Productivity".into(),
            description: "Cari, baca, dan perbarui halaman serta database Notion workspace.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.notion.com/mcp".into(),
            },
            required_env: vec!["NOTION_TOKEN".into()],
            oauth: Some(oauth_cfg(
                "notion",
                Some("https://api.notion.com/v1/oauth/authorize"),
                Some("https://api.notion.com/v1/oauth/token"),
                &[],
                Some("NOTION_TOKEN"),
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "slack".into(),
            name: "Slack".into(),
            shelf: "Design & Productivity".into(),
            description: "Baca channel, thread, dan kirim pesan ringkasan ke Slack.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-slack".into()],
            },
            required_env: vec!["SLACK_BOT_TOKEN".into()],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "google-drive".into(),
            name: "Google Drive".into(),
            shelf: "Design & Productivity".into(),
            description: "Cari dan baca dokumen, spreadsheet, dan file di Google Drive.".into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-gdrive".into()],
            },
            required_env: vec![],
            oauth: None,
            official: true,
        },
        McpMarketplaceEntry {
            id: "canva".into(),
            name: "Canva".into(),
            shelf: "Design & Productivity".into(),
            description: "Cari, baca, dan kelola desain serta aset brand di Canva.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.canva.com/mcp".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "canva",
                None,
                None,
                &["design:content:read"],
                None,
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "google-workspace".into(),
            name: "Google Workspace (OAuth)".into(),
            shelf: "Design & Productivity".into(),
            description: "Akses Gmail, Google Calendar, Docs, Sheets, dan Drive via OAuth 2.0."
                .into(),
            version: "official".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-gdrive".into()],
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "google-workspace",
                Some("https://accounts.google.com/o/oauth2/v2/auth"),
                Some("https://oauth2.googleapis.com/token"),
                &[
                    "https://www.googleapis.com/auth/drive.readonly",
                    "https://www.googleapis.com/auth/gmail.readonly",
                    "https://www.googleapis.com/auth/calendar.readonly",
                ],
                Some("GOOGLE_OAUTH_ACCESS_TOKEN"),
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "gmail".into(),
            name: "Gmail".into(),
            shelf: "Design & Productivity".into(),
            description: "Cari, baca, dan buat draf email Gmail melalui OAuth 2.0.".into(),
            version: "official".into(),
            transport: McpTransport::Http {
                url: "https://gmail.mcp.claude.com/mcp".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "google-gmail",
                Some("https://accounts.google.com/o/oauth2/v2/auth"),
                Some("https://oauth2.googleapis.com/token"),
                &["https://www.googleapis.com/auth/gmail.readonly"],
                Some("GOOGLE_OAUTH_ACCESS_TOKEN"),
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "google-calendar".into(),
            name: "Google Calendar".into(),
            shelf: "Design & Productivity".into(),
            description: "Lihat jadwal rapat, cari slot kosong, dan kelola agenda kalender.".into(),
            version: "official".into(),
            transport: McpTransport::Http {
                url: "https://gcal.mcp.claude.com/mcp".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "google-calendar",
                Some("https://accounts.google.com/o/oauth2/v2/auth"),
                Some("https://oauth2.googleapis.com/token"),
                &["https://www.googleapis.com/auth/calendar.readonly"],
                Some("GOOGLE_OAUTH_ACCESS_TOKEN"),
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "asana".into(),
            name: "Asana".into(),
            shelf: "Design & Productivity".into(),
            description: "Kelola tugas, proyek, timeline, dan status tim Asana via remote MCP."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.asana.com/sse".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg("asana", None, None, &["default"], None)),
            official: true,
        },
        McpMarketplaceEntry {
            id: "zapier".into(),
            name: "Zapier".into(),
            shelf: "Automation & Business".into(),
            description: "Hubungkan ribuan aplikasi dan jalankan otomatisasi Zapier via MCP."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.zapier.com/api/mcp/mcp".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg("zapier", None, None, &["mcp:execute"], None)),
            official: true,
        },
        McpMarketplaceEntry {
            id: "intercom".into(),
            name: "Intercom".into(),
            shelf: "Automation & Business".into(),
            description: "Telusuri percakapan pelanggan, kontak, dan tiket dukungan Intercom."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.intercom.com/sse".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg("intercom", None, None, &["read"], None)),
            official: true,
        },
        McpMarketplaceEntry {
            id: "hubspot".into(),
            name: "HubSpot".into(),
            shelf: "Automation & Business".into(),
            description: "Analisis pipeline CRM, kontak, perusahaan, dan deal HubSpot.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.hubspot.com".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "hubspot",
                None,
                None,
                &["crm.objects.contacts.read"],
                None,
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "paypal".into(),
            name: "PayPal".into(),
            shelf: "Automation & Business".into(),
            description: "Kelola invoice, transaksi, dan operasional pembayaran PayPal via MCP."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.paypal.com/sse".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg("paypal", None, None, &["openid"], None)),
            official: true,
        },
        McpMarketplaceEntry {
            id: "square".into(),
            name: "Square".into(),
            shelf: "Automation & Business".into(),
            description: "Akses katalog produk, order, dan pembayaran POS Square via MCP.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.squareup.com/sse".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "square",
                None,
                None,
                &["MERCHANT_PROFILE_READ"],
                None,
            )),
            official: true,
        },
        McpMarketplaceEntry {
            id: "box".into(),
            name: "Box".into(),
            shelf: "Design & Productivity".into(),
            description: "Cari, baca, dan rangkum dokumen enterprise langsung dari Box.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.box.com".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg("box", None, None, &["root_readonly"], None)),
            official: true,
        },
        McpMarketplaceEntry {
            id: "monday".into(),
            name: "monday.com".into(),
            shelf: "Design & Productivity".into(),
            description: "Kelola board, item sprint, dan alur kerja tim di monday.com.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.monday.com/sse".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg("monday", None, None, &["boards:read"], None)),
            official: true,
        },
        McpMarketplaceEntry {
            id: "miro".into(),
            name: "Miro".into(),
            shelf: "Design & Productivity".into(),
            description: "Baca dan buat diagram whiteboard, sticky notes, dan alur di Miro.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.miro.com".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg("miro", None, None, &["boards:read"], None)),
            official: true,
        },
        McpMarketplaceEntry {
            id: "datadog".into(),
            name: "Datadog".into(),
            shelf: "Developer & Code".into(),
            description: "Investigasi log, metrik APM, trace, dan monitor insiden Datadog.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.datadoghq.com/api/unstable/mcp-server/mcp".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg("datadog", None, None, &["logs_read_data"], None)),
            official: true,
        },
        McpMarketplaceEntry {
            id: "honeycomb".into(),
            name: "Honeycomb".into(),
            shelf: "Developer & Code".into(),
            description:
                "Query trace terdistribusi, SLO, dan observabilitas produksi di Honeycomb.".into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.honeycomb.io/mcp".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg("honeycomb", None, None, &["queries:read"], None)),
            official: true,
        },
        McpMarketplaceEntry {
            id: "airtable".into(),
            name: "Airtable".into(),
            shelf: "Cloud & Data".into(),
            description: "Baca skema base, cari record, dan perbarui tabel Airtable via MCP."
                .into(),
            version: "hosted".into(),
            transport: McpTransport::Http {
                url: "https://mcp.airtable.com/mcp".into(),
            },
            required_env: vec![],
            oauth: Some(oauth_cfg(
                "airtable",
                None,
                None,
                &["data.records:read"],
                None,
            )),
            official: true,
        },
    ]
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            other => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{other:02X}");
            }
        }
    }
    out
}

#[derive(Debug, Default, Deserialize)]
struct RegistryEnvelope {
    #[serde(default)]
    servers: Vec<RegistryServerRow>,
}

#[derive(Debug, Default, Deserialize)]
struct RegistryServerRow {
    #[serde(default)]
    server: RegistryServerDef,
}

#[derive(Debug, Default, Deserialize)]
struct RegistryServerDef {
    #[serde(default)]
    name: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    remotes: Vec<RegistryRemote>,
    #[serde(default)]
    packages: Vec<RegistryPackage>,
}

#[derive(Debug, Default, Deserialize)]
struct RegistryRemote {
    #[serde(default)]
    url: String,
}

#[derive(Debug, Default, Deserialize)]
struct RegistryPackage {
    #[serde(rename = "registryType", default)]
    registry_type: String,
    #[serde(default)]
    identifier: String,
    #[serde(rename = "environmentVariables", default)]
    environment_variables: Vec<RegistryEnvVar>,
}

#[derive(Debug, Default, Deserialize)]
struct RegistryEnvVar {
    #[serde(default)]
    name: String,
}

/// Searches the Official MCP Registry (`https://registry.modelcontextprotocol.io/v0/servers`)
/// and converts matching entries into installable `McpMarketplaceEntry` items.
pub async fn search_official_mcp_registry(
    base_registry_url: &str,
    query: &str,
) -> Result<Vec<McpMarketplaceEntry>, String> {
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client: {e}"))?;

    let base = base_registry_url.trim_end_matches('/');
    let url = if query.trim().is_empty() {
        format!("{base}?limit=20")
    } else {
        format!(
            "{base}?search={}&limit=20",
            percent_encode_query(query.trim())
        )
    };

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Gagal menghubungi Official MCP Registry: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Official MCP Registry mengembalikan HTTP {}",
            resp.status().as_u16()
        ));
    }

    let env: RegistryEnvelope = resp
        .json()
        .await
        .map_err(|e| format!("JSON MCP Registry tidak valid: {e}"))?;

    // Keep latest entry per server name (registry returns older versions before newer ones).
    let mut ordered_names = Vec::new();
    let mut by_name: std::collections::HashMap<String, McpMarketplaceEntry> =
        std::collections::HashMap::new();

    for row in env.servers {
        let s = row.server;
        if s.name.trim().is_empty() {
            continue;
        }
        let mut required_env = Vec::new();
        let transport = if let Some(remote) = s.remotes.iter().find(|r| !r.url.trim().is_empty()) {
            McpTransport::Http {
                url: remote.url.trim().to_string(),
            }
        } else if let Some(pkg) = s.packages.first() {
            for ev in &pkg.environment_variables {
                if !ev.name.trim().is_empty() {
                    required_env.push(ev.name.trim().to_string());
                }
            }
            let ident = pkg.identifier.trim();
            if ident.is_empty() || ident.starts_with('-') || has_shell_metachars(ident) {
                continue;
            }
            match pkg.registry_type.to_ascii_lowercase().as_str() {
                "npm" => McpTransport::Stdio {
                    command: "npx".into(),
                    args: vec!["-y".into(), ident.to_string()],
                },
                "pypi" => McpTransport::Stdio {
                    command: "uvx".into(),
                    args: vec![ident.to_string()],
                },
                _ => continue,
            }
        } else {
            continue;
        };

        let slug = s
            .name
            .replace('/', "-")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect::<String>();

        let entry = McpMarketplaceEntry {
            id: slug,
            name: s
                .title
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| s.name.clone()),
            shelf: "Official Registry".into(),
            description: s
                .description
                .filter(|d| !d.trim().is_empty())
                .unwrap_or_else(|| "Server dari Official MCP Registry.".into()),
            version: s.version.unwrap_or_else(|| "latest".into()),
            transport,
            required_env,
            oauth: None,
            official: false,
        };

        if !by_name.contains_key(&s.name) {
            ordered_names.push(s.name.clone());
        }
        by_name.insert(s.name, entry);
    }

    let mut seen_ids = HashSet::new();
    let mut results = Vec::new();
    for name in ordered_names {
        if let Some(entry) = by_name.remove(&name) {
            if seen_ids.insert(entry.id.clone()) {
                results.push(entry);
            }
        }
    }
    Ok(results)
}

fn parse_tools_from_jsonrpc_value(val: &Value) -> Option<Vec<McpToolInfo>> {
    let tools = val.get("result")?.get("tools")?.as_array()?;
    let mut out = Vec::with_capacity(tools.len());
    for t in tools {
        if let Some(name) = t.get("name").and_then(Value::as_str) {
            let description = t
                .get("description")
                .and_then(Value::as_str)
                .map(|s| s.to_string());
            let input_schema = t.get("inputSchema").cloned();
            out.push(McpToolInfo {
                name: name.to_string(),
                description,
                input_schema,
            });
        }
    }
    Some(out)
}

fn has_shell_metachars(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c,
            '&' | '|' | ';' | '>' | '<' | '^' | '%' | '`' | '"' | '!' | '(' | ')' | '\n' | '\r'
        )
    })
}

fn validate_stdio_command(command: &str, args: &[String]) -> Result<(), String> {
    if command.trim().is_empty()
        || has_shell_metachars(command)
        || (cfg!(windows) && command.chars().any(char::is_whitespace))
    {
        return Err(format!(
            "Perintah MCP stdio '{command}' mengandung karakter tidak diizinkan."
        ));
    }
    for a in args {
        if has_shell_metachars(a) {
            return Err(format!(
                "Argumen MCP stdio '{a}' mengandung karakter shell tidak diizinkan."
            ));
        }
    }
    Ok(())
}

fn is_safe_bearer_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    parsed.scheme() == "https"
        || (parsed.scheme() == "http"
            && matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1"))
}

fn scrub_stdio_env(cmd: &mut Command, required_env: &[String]) {
    let allowed: HashSet<&str> = required_env.iter().map(String::as_str).collect();
    for (k, _) in std::env::vars() {
        if allowed.contains(k.as_str()) {
            continue;
        }
        let upper = k.to_ascii_uppercase();
        if upper.starts_with("DALANG_")
            || upper.starts_with("SECRET_")
            || upper.ends_with("_API_KEY")
            || upper.ends_with("_KEY")
            || upper.ends_with("_TOKEN")
            || upper.ends_with("_SECRET")
            || upper.ends_with("_PASSWORD")
            || upper.ends_with("_CONNECTION_STRING")
            || upper.ends_with("_DSN")
            || matches!(
                upper.as_str(),
                "DATABASE_URL"
                    | "POSTGRES_URL"
                    | "MYSQL_URL"
                    | "REDIS_URL"
                    | "MONGO_URL"
                    | "MONGODB_URI"
            )
            || upper.contains("PRIVATE_KEY")
        {
            cmd.env_remove(&k);
        }
    }
    for var in required_env {
        if let Some(val) = crate::extensions::resolve_secret_env(var) {
            cmd.env(var, val);
        }
    }
}

async fn read_line_capped<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .await
            .map_err(|e| format!("Gagal membaca stdout MCP stdio: {e}"))?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            return String::from_utf8(buf)
                .map(Some)
                .map_err(|e| format!("Respons MCP stdio bukan UTF-8 valid: {e}"));
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if buf.len() + pos + 1 > max_bytes {
                return Err("Baris respons MCP stdio melebihi batas ukuran.".into());
            }
            buf.extend_from_slice(&available[..=pos]);
            reader.consume(pos + 1);
            return String::from_utf8(buf)
                .map(Some)
                .map_err(|e| format!("Respons MCP stdio bukan UTF-8 valid: {e}"));
        }
        if buf.len() + available.len() > max_bytes {
            return Err("Baris respons MCP stdio melebihi batas ukuran.".into());
        }
        let len = available.len();
        buf.extend_from_slice(available);
        reader.consume(len);
    }
}

async fn read_http_body_capped(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<String, String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Gagal membaca respons HTTP MCP: {e}"))?
    {
        if buf.len() + chunk.len() > max_bytes {
            return Err(format!(
                "Respons HTTP MCP melebihi batas ukuran {} byte.",
                max_bytes
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf).map_err(|_| "Respons HTTP MCP bukan UTF-8 yang valid.".into())
}

async fn kill_mcp_child(pid: Option<u32>, child: &mut tokio::process::Child) {
    #[cfg(windows)]
    if let Some(pid) = pid {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    #[cfg(not(windows))]
    if let Some(pid) = pid {
        let _ = Command::new("kill")
            .args(["-9", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

fn check_jsonrpc_error(val: &Value) -> Result<(), String> {
    if let Some(err) = val.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Kesalahan JSON-RPC MCP");
        return Err(msg.to_string());
    }
    Ok(())
}

fn parse_jsonrpc_http_body(body: &str, expected_id: Option<i64>) -> Result<Value, String> {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        return Ok(v);
    }
    // Streamable HTTP servers may reply with text/event-stream `data: ...` events.
    let mut events = Vec::new();
    let mut current_data = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            if !current_data.is_empty() {
                let joined = current_data.join("\n");
                if let Ok(v) = serde_json::from_str::<Value>(&joined) {
                    events.push(v);
                }
                current_data.clear();
            }
            continue;
        }
        if let Some(data) = trimmed.trim_start().strip_prefix("data:") {
            current_data.push(data.trim_start().to_string());
        }
    }
    if !current_data.is_empty() {
        let joined = current_data.join("\n");
        if let Ok(v) = serde_json::from_str::<Value>(&joined) {
            events.push(v);
        }
    }

    if let Some(id) = expected_id {
        if let Some(matched) = events
            .iter()
            .rev()
            .find(|v| v.get("id").and_then(Value::as_i64) == Some(id))
        {
            return Ok(matched.clone());
        }
    }
    if let Some(resp) = events
        .into_iter()
        .rev()
        .find(|v| v.get("result").is_some() || v.get("error").is_some())
    {
        return Ok(resp);
    }
    Err("Respons MCP bukan JSON-RPC atau SSE yang valid.".into())
}

/// Probes an MCP server via JSON-RPC 2.0 (`initialize` -> `tools/list`) over HTTP or stdio.
/// Only triggered explicitly by the user (never auto-executed by the AI model).
pub async fn probe_mcp_server(server: &McpServerConfig) -> Result<Vec<McpToolInfo>, String> {
    match &server.transport {
        McpTransport::Http { url } => {
            probe_mcp_http(url, &server.required_env, server.oauth.as_ref()).await
        }
        McpTransport::Stdio { command, args } => {
            probe_mcp_stdio(command, args, &server.required_env, server.oauth.as_ref()).await
        }
    }
}

async fn resolve_http_bearer(
    url: &str,
    required_env: &[String],
    oauth: Option<&OAuthConfig>,
) -> Option<String> {
    if !is_safe_bearer_url(url) {
        return None;
    }
    if let Some(ocfg) = oauth {
        if let Some(tok) = crate::extensions::resolve_oauth_access_token(&ocfg.provider_id).await {
            return Some(tok);
        }
    }
    required_env
        .first()
        .and_then(|var| crate::extensions::resolve_secret_env(var))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

async fn inject_stdio_oauth_env(cmd: &mut Command, oauth: Option<&OAuthConfig>) {
    let Some(ocfg) = oauth else {
        return;
    };
    if let Some(tok) = crate::extensions::resolve_oauth_access_token(&ocfg.provider_id).await {
        let generic_key = format!(
            "DALANG_OAUTH_{}_TOKEN",
            ocfg.provider_id
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_uppercase()
                    } else {
                        '_'
                    }
                })
                .collect::<String>()
        );
        cmd.env(generic_key, &tok);
        if let Some(var) = &ocfg.env_token_var {
            if !var.trim().is_empty() {
                cmd.env(var.trim(), &tok);
            }
        }
    }
}

fn format_mcp_http_status_err(op: &str, status: u16) -> String {
    if status == 401 {
        format!(
            "MCP HTTP {op} ditolak (HTTP 401 — belum login OAuth atau token kedaluwarsa; buka F7 /oauth lalu tekan Ctrl+L untuk login)"
        )
    } else {
        format!("MCP HTTP {op} ditolak (HTTP {status})")
    }
}

async fn probe_mcp_http(
    url: &str,
    required_env: &[String],
    oauth: Option<&OAuthConfig>,
) -> Result<Vec<McpToolInfo>, String> {
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client: {e}"))?;

    const MAX_MCP_BODY_BYTES: usize = 4 * 1024 * 1024;
    let bearer = resolve_http_bearer(url, required_env, oauth).await;

    let init_payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "dalang", "version": env!("CARGO_PKG_VERSION") }
        }
    });

    let mut init_req = client
        .post(url)
        .header("Accept", "application/json, text/event-stream")
        .json(&init_payload);
    if let Some(tok) = &bearer {
        init_req = init_req.bearer_auth(tok);
    }

    let init_resp = init_req
        .send()
        .await
        .map_err(|e| format!("Gagal initialize MCP HTTP: {e}"))?;
    if !init_resp.status().is_success() {
        let status = init_resp.status().as_u16();
        if url.trim_end_matches('/').ends_with("/sse") && matches!(status, 404 | 405) {
            return Err(format!(
                "Server MCP menggunakan endpoint legacy HTTP+SSE (/sse, HTTP {status}). Gunakan endpoint Streamable HTTP (/mcp) atau bridge stdio lokal seperti `npx mcp-remote {url}`."
            ));
        }
        return Err(format_mcp_http_status_err("initialize", status));
    }
    let session_id = init_resp
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let init_body = read_http_body_capped(init_resp, MAX_MCP_BODY_BYTES).await?;
    if !init_body.trim().is_empty() {
        if let Ok(init_val) = parse_jsonrpc_http_body(&init_body, Some(1)) {
            check_jsonrpc_error(&init_val)?;
        }
    }

    let initialized_payload = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    });
    let mut initialized_req = client
        .post(url)
        .header("Accept", "application/json, text/event-stream")
        .json(&initialized_payload);
    if let Some(tok) = &bearer {
        initialized_req = initialized_req.bearer_auth(tok);
    }
    if let Some(sid) = &session_id {
        initialized_req = initialized_req.header("mcp-session-id", sid);
    }
    let _ = initialized_req.send().await;

    let list_payload = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list",
        "params": {}
    });
    let mut list_req = client
        .post(url)
        .header("Accept", "application/json, text/event-stream")
        .json(&list_payload);
    if let Some(tok) = &bearer {
        list_req = list_req.bearer_auth(tok);
    }
    if let Some(sid) = &session_id {
        list_req = list_req.header("mcp-session-id", sid);
    }

    let list_resp = list_req
        .send()
        .await
        .map_err(|e| format!("Gagal memanggil tools/list MCP HTTP: {e}"))?;
    if !list_resp.status().is_success() {
        return Err(format_mcp_http_status_err(
            "tools/list",
            list_resp.status().as_u16(),
        ));
    }

    let body = read_http_body_capped(list_resp, MAX_MCP_BODY_BYTES).await?;
    let parsed = parse_jsonrpc_http_body(&body, Some(2))?;
    check_jsonrpc_error(&parsed)?;
    parse_tools_from_jsonrpc_value(&parsed)
        .ok_or_else(|| "Respons tools/list tidak memuat array result.tools".into())
}

fn is_safe_postgres_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if !matches!(parsed.scheme(), "postgres" | "postgresql") {
        return false;
    }
    !url.chars().any(|c| {
        matches!(
            c,
            '|' | ';' | '>' | '<' | '^' | '`' | '"' | '!' | '(' | ')' | '\n' | '\r' | '\0'
        ) || c.is_whitespace()
    })
}

fn resolve_stdio_runtime_args(
    args: &[String],
    required_env: &[String],
) -> Result<Vec<String>, String> {
    let mut effective_args = args.to_vec();
    if args
        .iter()
        .any(|a| a.contains("@modelcontextprotocol/server-postgres"))
        && !args
            .iter()
            .any(|a| a.starts_with("postgres://") || a.starts_with("postgresql://"))
    {
        let env_var = required_env
            .first()
            .map(String::as_str)
            .unwrap_or("POSTGRES_URL");
        let url = crate::extensions::resolve_secret_env(env_var)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                format!(
                    "MCP PostgreSQL memerlukan env {env_var} (mis. postgresql://user:pass@host:5432/db)."
                )
            })?;
        if !is_safe_postgres_url(&url) {
            return Err(format!(
                "Nilai {env_var} bukan URL PostgreSQL yang valid atau mengandung karakter tidak diizinkan."
            ));
        }
        effective_args.push(url);
    }
    Ok(effective_args)
}

#[cfg(windows)]
fn resolve_windows_stdio_executable(
    command: &str,
) -> Option<(std::path::PathBuf, Vec<std::ffi::OsString>)> {
    use std::ffi::OsString;
    use std::path::PathBuf;

    let lower = command.to_ascii_lowercase();
    if lower.ends_with(".exe") || command.contains('\\') || command.contains('/') {
        return None;
    }
    let path_var = std::env::var_os("PATH")?;
    let mut cmd_fallback: Option<PathBuf> = None;
    for dir in std::env::split_paths(&path_var) {
        let exe = dir.join(format!("{command}.exe"));
        if exe.is_file() {
            return Some((exe, Vec::new()));
        }
        if cmd_fallback.is_none() {
            for ext in ["cmd", "bat"] {
                let candidate = dir.join(format!("{command}.{ext}"));
                if candidate.is_file() {
                    if lower == "npx" {
                        let node_exe = dir.join("node.exe");
                        let npx_cli = dir
                            .join("node_modules")
                            .join("npm")
                            .join("bin")
                            .join("npx-cli.js");
                        if node_exe.is_file() && npx_cli.is_file() {
                            return Some((node_exe, vec![OsString::from(npx_cli)]));
                        }
                    }
                    cmd_fallback = Some(candidate);
                    break;
                }
            }
        }
    }
    cmd_fallback.map(|p| (p, Vec::new()))
}

fn build_stdio_command(command: &str, effective_args: &[String]) -> Command {
    #[cfg(windows)]
    {
        if let Some((exe, prefix_args)) = resolve_windows_stdio_executable(command) {
            let mut c = Command::new(exe);
            c.args(prefix_args).args(effective_args);
            return c;
        }
        let mut c = Command::new(command);
        c.args(effective_args);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new(command);
        c.args(effective_args);
        #[cfg(unix)]
        {
            c.process_group(0);
        }
        c
    }
}

async fn probe_mcp_stdio(
    command: &str,
    args: &[String],
    required_env: &[String],
    oauth: Option<&OAuthConfig>,
) -> Result<Vec<McpToolInfo>, String> {
    validate_stdio_command(command, args)?;
    let effective_args = resolve_stdio_runtime_args(args, required_env)?;
    let mut cmd = build_stdio_command(command, &effective_args);

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    scrub_stdio_env(&mut cmd, required_env);
    inject_stdio_oauth_env(&mut cmd, oauth).await;

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Gagal menjalankan server MCP '{command}': {e}"))?;
    let pid = child.id();

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Gagal membuka stdin server MCP".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Gagal membuka stdout server MCP".to_string())?;

    let init_line = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "dalang", "version": env!("CARGO_PKG_VERSION") }
        }
    })
    .to_string();
    let initialized_line = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    })
    .to_string();
    let list_line = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list",
        "params": {}
    })
    .to_string();

    const MAX_LINE_BYTES: usize = 2 * 1024 * 1024;
    let mut reader = BufReader::new(stdout);
    let probe_res = tokio::time::timeout(Duration::from_secs(30), async {
        stdin
            .write_all(format!("{init_line}\n").as_bytes())
            .await
            .map_err(|e| format!("Gagal menulis initialize ke stdin MCP: {e}"))?;
        let _ = stdin.flush().await;

        let mut init_acked = false;
        while let Some(line) = read_line_capped(&mut reader, MAX_LINE_BYTES).await? {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                let msg_id = val.get("id").and_then(Value::as_i64);
                if !init_acked && msg_id == Some(1) {
                    check_jsonrpc_error(&val)?;
                    init_acked = true;
                    let rest = format!("{initialized_line}\n{list_line}\n");
                    stdin
                        .write_all(rest.as_bytes())
                        .await
                        .map_err(|e| format!("Gagal menulis tools/list ke stdin MCP: {e}"))?;
                    let _ = stdin.flush().await;
                    continue;
                }
                if msg_id == Some(2) {
                    check_jsonrpc_error(&val)?;
                    if let Some(tools) = parse_tools_from_jsonrpc_value(&val) {
                        return Ok(tools);
                    }
                    return Err("Respons tools/list stdio tidak memuat result.tools".to_string());
                }
            }
        }
        Err("Server MCP stdio menutup stdout sebelum mengembalikan tools/list.".to_string())
    })
    .await;

    kill_mcp_child(pid, &mut child).await;
    match probe_res {
        Ok(res) => res,
        Err(_) => Err("Timeout 30 detik menunggu tools/list dari server MCP stdio.".to_string()),
    }
}

fn format_tool_call_result(val: &Value) -> Result<String, String> {
    check_jsonrpc_error(val)?;
    let Some(result) = val.get("result") else {
        return Err("Respons tools/call tidak memuat field 'result'.".into());
    };
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        let mut texts = Vec::new();
        for item in content {
            if let Some(t) = item.get("text").and_then(Value::as_str) {
                texts.push(t.to_string());
            } else {
                texts.push(item.to_string());
            }
        }
        if !texts.is_empty() {
            let joined = texts.join("\n");
            return if is_error { Err(joined) } else { Ok(joined) };
        }
    }
    let formatted = serde_json::to_string_pretty(result)
        .map_err(|e| format!("Gagal memformat hasil MCP: {e}"))?;
    if is_error {
        Err(formatted)
    } else {
        Ok(formatted)
    }
}

/// Invokes a specific MCP tool (`tools/call`) via JSON-RPC 2.0 over HTTP/SSE or stdio.
/// Caller MUST obtain explicit user approval before invoking this function.
pub async fn call_mcp_tool(
    server: &McpServerConfig,
    tool_name: &str,
    arguments: Value,
) -> Result<String, String> {
    match &server.transport {
        McpTransport::Http { url } => {
            call_mcp_tool_http(
                url,
                &server.required_env,
                server.oauth.as_ref(),
                tool_name,
                arguments,
            )
            .await
        }
        McpTransport::Stdio { command, args } => {
            call_mcp_tool_stdio(
                command,
                args,
                &server.required_env,
                server.oauth.as_ref(),
                tool_name,
                arguments,
            )
            .await
        }
    }
}

async fn call_mcp_tool_http(
    url: &str,
    required_env: &[String],
    oauth: Option<&OAuthConfig>,
    tool_name: &str,
    arguments: Value,
) -> Result<String, String> {
    let client = Client::builder()
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client: {e}"))?;

    const MAX_MCP_BODY_BYTES: usize = 4 * 1024 * 1024;
    let bearer = resolve_http_bearer(url, required_env, oauth).await;

    let init_payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "dalang", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    let mut init_req = client
        .post(url)
        .header("Accept", "application/json, text/event-stream")
        .json(&init_payload);
    if let Some(tok) = &bearer {
        init_req = init_req.bearer_auth(tok);
    }
    let init_resp = init_req
        .send()
        .await
        .map_err(|e| format!("Gagal initialize MCP HTTP: {e}"))?;
    if !init_resp.status().is_success() {
        let status = init_resp.status().as_u16();
        if url.trim_end_matches('/').ends_with("/sse") && matches!(status, 404 | 405) {
            return Err(format!(
                "Server MCP menggunakan endpoint legacy HTTP+SSE (/sse, HTTP {status}). Gunakan endpoint Streamable HTTP (/mcp) atau bridge stdio lokal seperti `npx mcp-remote {url}`."
            ));
        }
        return Err(format_mcp_http_status_err("initialize", status));
    }
    let session_id = init_resp
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let init_body = read_http_body_capped(init_resp, MAX_MCP_BODY_BYTES).await?;
    if !init_body.trim().is_empty() {
        if let Ok(init_val) = parse_jsonrpc_http_body(&init_body, Some(1)) {
            check_jsonrpc_error(&init_val)?;
        }
    }

    let initialized_payload = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    });
    let mut initialized_req = client
        .post(url)
        .header("Accept", "application/json, text/event-stream")
        .json(&initialized_payload);
    if let Some(tok) = &bearer {
        initialized_req = initialized_req.bearer_auth(tok);
    }
    if let Some(sid) = &session_id {
        initialized_req = initialized_req.header("mcp-session-id", sid);
    }
    let _ = initialized_req.send().await;

    let call_payload = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": tool_name,
            "arguments": if arguments.is_null() { json!({}) } else { arguments }
        }
    });
    let mut call_req = client
        .post(url)
        .header("Accept", "application/json, text/event-stream")
        .json(&call_payload);
    if let Some(tok) = &bearer {
        call_req = call_req.bearer_auth(tok);
    }
    if let Some(sid) = &session_id {
        call_req = call_req.header("mcp-session-id", sid);
    }

    let call_resp = call_req
        .send()
        .await
        .map_err(|e| format!("Gagal memanggil tools/call MCP HTTP: {e}"))?;
    if !call_resp.status().is_success() {
        return Err(format_mcp_http_status_err(
            "tools/call",
            call_resp.status().as_u16(),
        ));
    }

    let body = read_http_body_capped(call_resp, MAX_MCP_BODY_BYTES).await?;
    let parsed = parse_jsonrpc_http_body(&body, Some(3))?;
    format_tool_call_result(&parsed)
}

async fn call_mcp_tool_stdio(
    command: &str,
    args: &[String],
    required_env: &[String],
    oauth: Option<&OAuthConfig>,
    tool_name: &str,
    arguments: Value,
) -> Result<String, String> {
    validate_stdio_command(command, args)?;
    let effective_args = resolve_stdio_runtime_args(args, required_env)?;
    let mut cmd = build_stdio_command(command, &effective_args);

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    scrub_stdio_env(&mut cmd, required_env);
    inject_stdio_oauth_env(&mut cmd, oauth).await;

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Gagal menjalankan server MCP '{command}': {e}"))?;
    let pid = child.id();
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Gagal membuka stdin server MCP".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Gagal membuka stdout server MCP".to_string())?;

    let init_line = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "dalang", "version": env!("CARGO_PKG_VERSION") }
        }
    })
    .to_string();
    let initialized_line = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    })
    .to_string();
    let call_line = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": tool_name,
            "arguments": if arguments.is_null() { json!({}) } else { arguments }
        }
    })
    .to_string();

    const MAX_LINE_BYTES: usize = 2 * 1024 * 1024;
    let mut reader = BufReader::new(stdout);
    let res = tokio::time::timeout(Duration::from_secs(45), async {
        stdin
            .write_all(format!("{init_line}\n").as_bytes())
            .await
            .map_err(|e| format!("Gagal menulis initialize ke stdin MCP: {e}"))?;
        let _ = stdin.flush().await;

        let mut init_acked = false;
        let mut writer_handle: Option<
            tokio::task::JoinHandle<Result<tokio::process::ChildStdin, String>>,
        > = None;
        while let Some(line) = read_line_capped(&mut reader, MAX_LINE_BYTES).await? {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                let msg_id = val.get("id").and_then(Value::as_i64);
                if !init_acked && msg_id == Some(1) {
                    check_jsonrpc_error(&val)?;
                    init_acked = true;
                    let rest = format!("{initialized_line}\n{call_line}\n");
                    let mut st = stdin;
                    writer_handle = Some(tokio::spawn(async move {
                        st.write_all(rest.as_bytes())
                            .await
                            .map_err(|e| format!("Gagal menulis tools/call ke stdin MCP: {e}"))?;
                        let _ = st.flush().await;
                        Ok(st)
                    }));
                    break;
                }
            }
        }
        if !init_acked {
            return Err("Server MCP stdio menutup stdout sebelum initialize selesai.".to_string());
        }
        let mut kept_stdin: Option<tokio::process::ChildStdin> = None;
        while let Some(line) = read_line_capped(&mut reader, MAX_LINE_BYTES).await? {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                if val.get("id").and_then(Value::as_i64) == Some(3) {
                    if let Some(h) = writer_handle.take() {
                        match h.await {
                            Ok(Ok(st)) => kept_stdin = Some(st),
                            Ok(Err(e)) => return Err(e),
                            Err(_) => {}
                        }
                    }
                    drop(kept_stdin);
                    return format_tool_call_result(&val);
                }
            }
        }
        if let Some(h) = writer_handle.take() {
            h.abort();
        }
        Err("Server MCP stdio menutup stdout sebelum mengembalikan hasil tools/call.".to_string())
    })
    .await;

    kill_mcp_child(pid, &mut child).await;
    match res {
        Ok(r) => r,
        Err(_) => Err("Timeout 45 detik menunggu tools/call dari server MCP stdio.".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn parses_official_mcp_registry_remotes_and_npm_packages() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v0/servers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "servers": [
                    {
                        "server": {
                            "name": "io.example/remote-search",
                            "title": "Remote Search MCP",
                            "description": "Search via HTTP",
                            "version": "1.2.0",
                            "remotes": [{ "type": "streamable-http", "url": "https://example.com/mcp" }]
                        }
                    },
                    {
                        "server": {
                            "name": "io.example/npm-tool",
                            "description": "Stdio tool",
                            "version": "0.5.0",
                            "packages": [{
                                "registryType": "npm",
                                "identifier": "@example/mcp-tool",
                                "environmentVariables": [{ "name": "EXAMPLE_TOKEN" }]
                            }]
                        }
                    }
                ]
            })))
            .mount(&server)
            .await;

        let url = format!("{}/v0/servers", server.uri());
        let entries = search_official_mcp_registry(&url, "search").await.unwrap();
        assert_eq!(entries.len(), 2);
        assert!(matches!(entries[0].transport, McpTransport::Http { .. }));
        assert_eq!(entries[1].required_env, vec!["EXAMPLE_TOKEN"]);
        assert!(matches!(
            &entries[1].transport,
            McpTransport::Stdio { command, .. } if command == "npx"
        ));
    }

    #[tokio::test]
    async fn probes_http_and_sse_mcp_tools_list() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/mcp"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(
                        "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[{\"name\":\"search_docs\",\"description\":\"Search library docs\"}]}}\n\n",
                    ),
            )
            .mount(&server)
            .await;

        let cfg = McpServerConfig {
            id: "test-http".into(),
            name: "Test HTTP".into(),
            description: "desc".into(),
            category: "Developer".into(),
            transport: McpTransport::Http {
                url: format!("{}/mcp", server.uri()),
            },
            required_env: vec![],
            oauth: None,
            enabled: true,
            discovered_tools: vec![],
        };

        let tools = probe_mcp_server(&cfg).await.expect("probed tools");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "search_docs");
    }

    #[tokio::test]
    async fn executes_http_mcp_tools_call_and_extracts_text() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/mcp"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "jsonrpc": "2.0",
                "id": 3,
                "result": {
                    "content": [{ "type": "text", "text": "Docs v2.0 ditemukan." }]
                }
            })))
            .mount(&server)
            .await;

        let cfg = McpServerConfig {
            id: "docs".into(),
            name: "Docs".into(),
            description: "desc".into(),
            category: "Dev".into(),
            transport: McpTransport::Http {
                url: format!("{}/mcp", server.uri()),
            },
            required_env: vec![],
            oauth: None,
            enabled: true,
            discovered_tools: vec![],
        };

        let out = call_mcp_tool(&cfg, "search_docs", json!({"q": "ratatui"}))
            .await
            .expect("tool output");
        assert_eq!(out, "Docs v2.0 ditemukan.");
    }

    #[test]
    fn featured_marketplace_has_unique_ids_and_rich_catalog() {
        let items = featured_mcp_marketplace();
        assert!(items.len() >= 30);
        let mut seen = HashSet::new();
        for item in &items {
            assert!(
                seen.insert(item.id.clone()),
                "Duplicate MCP id: {}",
                item.id
            );
        }
        let pid_of = |id: &str| {
            items
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| e.oauth.as_ref())
                .map(|o| o.provider_id.as_str())
        };
        assert_eq!(pid_of("google-workspace"), Some("google-workspace"));
        assert_eq!(pid_of("gmail"), Some("google-gmail"));
        assert_eq!(pid_of("google-calendar"), Some("google-calendar"));
    }

    #[tokio::test]
    async fn call_mcp_tool_stdio_keeps_stdin_open_until_response() {
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let script_path = dir.path().join("mock_mcp.js");
        std::fs::write(
            &script_path,
            r#"const rl=require("readline").createInterface({input:process.stdin});
rl.on("line",l=>{const m=JSON.parse(l);if(m.id===1)console.log(JSON.stringify({jsonrpc:"2.0",id:1,result:{}}));else if(m.id===3){setTimeout(()=>{if(process.stdin.readableEnded)process.exit(2);console.log(JSON.stringify({jsonrpc:"2.0",id:3,result:{content:[{type:"text",text:"STDIN_KEPT_OPEN"}]}}))},150)}});
rl.on("close",()=>process.exit(3));"#,
        )
        .unwrap();
        let cfg = McpServerConfig {
            id: "stdio-test".into(),
            name: "Stdio Test".into(),
            description: "desc".into(),
            category: "Dev".into(),
            transport: McpTransport::Stdio {
                command: "node".into(),
                args: vec![script_path.to_string_lossy().into()],
            },
            required_env: vec![],
            oauth: None,
            enabled: true,
            discovered_tools: vec![],
        };
        let out = call_mcp_tool(&cfg, "ping", json!({}))
            .await
            .expect("stdio tool output");
        assert_eq!(out, "STDIN_KEPT_OPEN");
    }

    #[test]
    fn resolve_stdio_runtime_args_appends_postgres_url_from_overlay() {
        let base_args = vec!["-y".into(), "@modelcontextprotocol/server-postgres".into()];
        let req_env = vec!["DALANG_TEST_POSTGRES_URL_ARG".into()];
        let err = resolve_stdio_runtime_args(&base_args, &req_env).unwrap_err();
        assert!(err.contains("DALANG_TEST_POSTGRES_URL_ARG"));

        crate::extensions::set_secret_overlay(
            "DALANG_TEST_POSTGRES_URL_ARG",
            "postgresql://user:pass@127.0.0.1:5432/appdb",
        );
        let resolved = resolve_stdio_runtime_args(&base_args, &req_env).unwrap();
        assert_eq!(
            resolved,
            vec![
                "-y",
                "@modelcontextprotocol/server-postgres",
                "postgresql://user:pass@127.0.0.1:5432/appdb"
            ]
        );

        let encoded_url =
            "postgresql://user:p%40ss@127.0.0.1:5432/appdb?sslmode=require&connect_timeout=10";
        crate::extensions::set_secret_overlay("DALANG_TEST_POSTGRES_URL_ARG", encoded_url);
        let resolved_encoded = resolve_stdio_runtime_args(&base_args, &req_env).unwrap();
        assert_eq!(
            resolved_encoded.last().map(String::as_str),
            Some(encoded_url)
        );

        crate::extensions::set_secret_overlay(
            "DALANG_TEST_POSTGRES_URL_ARG",
            "postgresql://user:pass@127.0.0.1:5432/appdb;whoami",
        );
        assert!(resolve_stdio_runtime_args(&base_args, &req_env).is_err());
    }

    #[tokio::test]
    async fn build_stdio_command_passes_ampersand_and_percent_literally() {
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("echo_arg.js");
        std::fs::write(&script, "process.stdout.write(process.argv[2] || '');").unwrap();
        let literal_url =
            "postgresql://user:p%USERNAME%40@127.0.0.1:5432/appdb?sslmode=require&connect_timeout=10";
        let args = vec![
            script.to_string_lossy().into_owned(),
            literal_url.to_string(),
        ];
        let mut cmd = build_stdio_command("node", &args);
        let out = cmd
            .output()
            .await
            .expect("spawn node via build_stdio_command");
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), literal_url);
    }
}
