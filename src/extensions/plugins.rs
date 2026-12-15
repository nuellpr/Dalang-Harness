use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::extensions::mcp::{oauth_cfg, McpServerConfig, McpTransport};
use crate::extensions::oauth::OAuthConfig;
use crate::extensions::skills::write_skill_file;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundledSkill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
}

/// Plugin bundle combining MCP servers and Skills as one toggleable unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthConfig>,
    #[serde(default)]
    pub mcp_servers: Vec<McpServerConfig>,
    #[serde(default)]
    pub skills: Vec<BundledSkill>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPlugin {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub path: PathBuf,
}

/// Curated plugin catalog bundling popular MCP servers + domain skills.
pub fn featured_plugin_catalog() -> Vec<PluginManifest> {
    vec![
        PluginManifest {
            id: "github-workflow".into(),
            name: "GitHub Dev Suite".into(),
            version: "1.0.0".into(),
            description: "Paket GitHub MCP + skill PR Review & Issue Triage.".into(),
            category: "Developer".into(),
            oauth: Some(OAuthConfig {
                provider_id: "github".into(),
                authorize_url: Some("https://github.com/login/oauth/authorize".into()),
                token_url: Some("https://github.com/login/oauth/access_token".into()),
                client_id: None,
                scopes: vec!["repo".into(), "read:user".into()],
                env_token_var: Some("GITHUB_PERSONAL_ACCESS_TOKEN".into()),
            }),
            mcp_servers: vec![McpServerConfig {
                id: "github".into(),
                name: "GitHub Official".into(),
                description: "Akses PR, issue, dan repo GitHub.".into(),
                category: "Developer & Code".into(),
                transport: McpTransport::Stdio {
                    command: "npx".into(),
                    args: vec!["-y".into(), "@modelcontextprotocol/server-github".into()],
                },
                required_env: vec!["GITHUB_PERSONAL_ACCESS_TOKEN".into()],
                oauth: Some(OAuthConfig {
                    provider_id: "github".into(),
                    authorize_url: Some("https://github.com/login/oauth/authorize".into()),
                    token_url: Some("https://github.com/login/oauth/access_token".into()),
                    client_id: None,
                    scopes: vec!["repo".into(), "read:user".into()],
                    env_token_var: Some("GITHUB_PERSONAL_ACCESS_TOKEN".into()),
                }),
                enabled: true,
                discovered_tools: vec![],
            }],
            skills: vec![BundledSkill {
                id: "pr-review".into(),
                name: "PR Review".into(),
                description: "Audit diff PR untuk risiko regresi, keamanan, dan cakupan tes.".into(),
                instructions: "Saat meninjau PR:\n- Cek breaking change, error handling, dan tes.\n- Ringkas temuan berdasarkan prioritas (blocker vs saran).".into(),
            }],
        },
        PluginManifest {
            id: "web-qa-suite".into(),
            name: "Web QA & A11y Suite".into(),
            version: "1.0.0".into(),
            description: "Playwright MCP + skill audit aksesibilitas & performa web.".into(),
            category: "Web & QA".into(),
            oauth: None,
            mcp_servers: vec![McpServerConfig {
                id: "playwright".into(),
                name: "Playwright Browser".into(),
                description: "Inspeksi DOM, screenshot, dan otomasi browser.".into(),
                category: "Web & Search".into(),
                transport: McpTransport::Stdio {
                    command: "npx".into(),
                    args: vec!["-y".into(), "@playwright/mcp@latest".into()],
                },
                required_env: vec![],
                oauth: None,
                enabled: true,
                discovered_tools: vec![],
            }],
            skills: vec![BundledSkill {
                id: "a11y-check".into(),
                name: "A11y & UX Check".into(),
                description: "Periksa semantic HTML, fokus keyboard, ARIA, dan kontras warna.".into(),
                instructions: "Saat meninjau antarmuka web:\n- Pastikan kontrol interaktif punya label ARIA dan navigasi keyboard.\n- Verifikasi kontras warna memenuhi WCAG AA.".into(),
            }],
        },
        PluginManifest {
            id: "cloudflare-stack".into(),
            name: "Cloudflare Workers Suite".into(),
            version: "1.0.0".into(),
            description: "Cloudflare Docs MCP + skill best practices Workers/D1/R2.".into(),
            category: "Cloud".into(),
            oauth: None,
            mcp_servers: vec![McpServerConfig {
                id: "cloudflare".into(),
                name: "Cloudflare Docs".into(),
                description: "Referensi resmi Cloudflare Workers, D1, R2, dan KV.".into(),
                category: "Cloud & Data".into(),
                transport: McpTransport::Http {
                    url: "https://docs.mcp.cloudflare.com/mcp".into(),
                },
                required_env: vec![],
                oauth: None,
                enabled: true,
                discovered_tools: vec![],
            }],
            skills: vec![BundledSkill {
                id: "workers-best-practices".into(),
                name: "Workers Best Practices".into(),
                description: "Pola produksi untuk Cloudflare Workers, bindings, dan batas CPU.".into(),
                instructions: "Saat membangun Cloudflare Workers:\n- Gunakan streaming untuk payload besar dan hindari state global antar request.\n- Simpan secret melalui Wrangler secrets, bukan wrangler.toml.".into(),
            }],
        },
        PluginManifest {
            id: "fullstack-data".into(),
            name: "Database & Backend Suite".into(),
            version: "1.0.0".into(),
            description: "PostgreSQL + SQLite MCP + skill review migrasi skema aman.".into(),
            category: "Data".into(),
            oauth: None,
            mcp_servers: vec![
                McpServerConfig {
                    id: "postgres".into(),
                    name: "PostgreSQL".into(),
                    description: "Inspeksi skema & kueri read-only PostgreSQL.".into(),
                    category: "Cloud & Data".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec!["-y".into(), "@modelcontextprotocol/server-postgres".into()],
                    },
                    required_env: vec!["POSTGRES_URL".into()],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "sqlite".into(),
                    name: "SQLite".into(),
                    description: "Analisis database SQLite lokal.".into(),
                    category: "Cloud & Data".into(),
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
                enabled: true,
                    discovered_tools: vec![],
                },
            ],
            skills: vec![BundledSkill {
                id: "safe-migrations".into(),
                name: "Safe SQL Migrations".into(),
                description: "Pastikan migrasi SQL idempoten, berindeks, dan tanpa kehilangan data.".into(),
                instructions: "Saat menulis migrasi SQL:\n- Gunakan constraint FK/UNIQUE yang jelas dan indeks pada kolom query utama.\n- Hindari DROP kolom/tabel destruktif tanpa rencana migrasi data.".into(),
            }],
        },
        PluginManifest {
            id: "docs-research".into(),
            name: "Deep Docs & Research Suite".into(),
            version: "1.0.0".into(),
            description: "Context7 + Web Fetch MCP + skill sintesis dokumentasi teknis.".into(),
            category: "Research".into(),
            oauth: None,
            mcp_servers: vec![
                McpServerConfig {
                    id: "context7".into(),
                    name: "Context7 Docs".into(),
                    description: "Dokumentasi API framework & library terkini.".into(),
                    category: "Developer & Code".into(),
                    transport: McpTransport::Http {
                        url: "https://mcp.context7.com/mcp".into(),
                    },
                    required_env: vec![],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "fetch".into(),
                    name: "Web Fetch".into(),
                    description: "Ambil halaman dokumentasi web ke Markdown.".into(),
                    category: "Web & Search".into(),
                    transport: McpTransport::Stdio {
                        command: "uvx".into(),
                        args: vec!["mcp-server-fetch".into()],
                    },
                    required_env: vec![],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
            ],
            skills: vec![BundledSkill {
                id: "docs-first".into(),
                name: "Docs-First Accuracy".into(),
                description: "Verifikasi signature API dari dokumentasi resmi sebelum menulis kode.".into(),
                instructions: "Jangan menebak signature API library eksternal; rujuk dokumentasi versi yang dipakai di manifest proyek.".into(),
            }],
        },
        PluginManifest {
            id: "security-hardening".into(),
            name: "AppSec & Hardening Suite".into(),
            version: "1.0.0".into(),
            description: "Skill audit OWASP Top 10 + pemeriksaan keamanan diff sebelum apply.".into(),
            category: "Security".into(),
            oauth: None,
            mcp_servers: vec![],
            skills: vec![BundledSkill {
                id: "owasp-guard".into(),
                name: "OWASP Guard".into(),
                description: "Deteksi injeksi, broken access control, SSRF, dan kebocoran secret.".into(),
                instructions: "Periksa setiap perubahan kode terhadap OWASP Top 10: validasi batas kepercayaan, cegah path traversal, dan jangan log rahasia/API key.".into(),
            }],
        },
        PluginManifest {
            id: "nextjs-vercel-suite".into(),
            name: "Next.js & Vercel Suite".into(),
            version: "1.0.0".into(),
            description: "Vercel + Context7 MCP + skill arsitektur Next.js App Router & caching.".into(),
            category: "Fullstack".into(),
            oauth: Some(oauth_cfg("vercel", None, None, &["openid", "profile"], None)),
            mcp_servers: vec![
                McpServerConfig {
                    id: "vercel".into(),
                    name: "Vercel".into(),
                    description: "Kelola project, deployment, log, dan dokumentasi Vercel.".into(),
                    category: "Developer & Code".into(),
                    transport: McpTransport::Http {
                        url: "https://mcp.vercel.com".into(),
                    },
                    required_env: vec![],
                    oauth: Some(oauth_cfg("vercel", None, None, &["openid", "profile"], None)),
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "context7".into(),
                    name: "Context7 Docs".into(),
                    description: "Dokumentasi Next.js, React, dan ekosistem terbaru.".into(),
                    category: "Developer & Code".into(),
                    transport: McpTransport::Http {
                        url: "https://mcp.context7.com/mcp".into(),
                    },
                    required_env: vec![],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
            ],
            skills: vec![BundledSkill {
                id: "nextjs-app-router".into(),
                name: "Next.js App Router".into(),
                description: "Pola Server Components, Server Actions, caching, dan edge routing.".into(),
                instructions: "Prioritaskan Server Components secara default, tandai `'use client'` hanya pada batas interaktif, dan validasi seluruh input Server Actions di sisi server.".into(),
            }],
        },
        PluginManifest {
            id: "supabase-backend".into(),
            name: "Supabase Backend Suite".into(),
            version: "1.0.0".into(),
            description: "Supabase + PostgreSQL MCP + skill keamanan RLS & Auth.".into(),
            category: "Data".into(),
            oauth: Some(oauth_cfg(
                "supabase",
                Some("https://api.supabase.com/v1/oauth/authorize"),
                Some("https://api.supabase.com/v1/oauth/token"),
                &["all"],
                Some("SUPABASE_ACCESS_TOKEN"),
            )),
            mcp_servers: vec![
                McpServerConfig {
                    id: "supabase".into(),
                    name: "Supabase".into(),
                    description: "Kelola proyek, migrasi, edge functions, dan skema Supabase.".into(),
                    category: "Cloud & Data".into(),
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
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "postgres".into(),
                    name: "PostgreSQL".into(),
                    description: "Inspeksi skema & kueri SQL read-only PostgreSQL.".into(),
                    category: "Cloud & Data".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec!["-y".into(), "@modelcontextprotocol/server-postgres".into()],
                    },
                    required_env: vec!["POSTGRES_URL".into()],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
            ],
            skills: vec![BundledSkill {
                id: "supabase-rls-guard".into(),
                name: "Supabase RLS & Auth Guard".into(),
                description: "Pastikan setiap tabel publik memiliki Row Level Security (RLS) yang ketat.".into(),
                instructions: "Aktifkan RLS di setiap tabel skema publik, verifikasi policy `auth.uid()` pada SELECT/INSERT/UPDATE/DELETE, dan jangan pernah mengekspos `service_role` key di sisi klien.".into(),
            }],
        },
        PluginManifest {
            id: "frontend-design-studio".into(),
            name: "Frontend Design Studio".into(),
            version: "1.0.0".into(),
            description: "Figma + Playwright MCP + skill desain UI modern & verifikasi visual.".into(),
            category: "Design".into(),
            oauth: Some(oauth_cfg(
                "figma",
                Some("https://www.figma.com/oauth"),
                Some("https://api.figma.com/v1/oauth/token"),
                &["file_read"],
                Some("FIGMA_API_KEY"),
            )),
            mcp_servers: vec![
                McpServerConfig {
                    id: "figma".into(),
                    name: "Figma Dev Mode".into(),
                    description: "Baca design context, token warna, dan struktur layer Figma.".into(),
                    category: "Design & Productivity".into(),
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
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "playwright".into(),
                    name: "Playwright Browser".into(),
                    description: "Verifikasi tampilan responsif & interaksi UI di browser.".into(),
                    category: "Web & Search".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec!["-y".into(), "@playwright/mcp@latest".into()],
                    },
                    required_env: vec![],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
            ],
            skills: vec![BundledSkill {
                id: "ui-craft".into(),
                name: "UI Craft & Polish".into(),
                description: "Tipografi tajam, hierarki visual jelas, responsif mobile/desktop, dan aksesibel.".into(),
                instructions: "Gunakan sistem spacing & skala tipografi yang konsisten, pastikan kontras teks >= 4.5:1 (WCAG AA), dan uji tata letak di viewport mobile maupun desktop.".into(),
            }],
        },
        PluginManifest {
            id: "devops-observability".into(),
            name: "DevOps & Observability Suite".into(),
            version: "1.0.0".into(),
            description: "Sentry + Docker MCP + skill root-cause debugging & reliabilitas produksi.".into(),
            category: "DevOps".into(),
            oauth: None,
            mcp_servers: vec![
                McpServerConfig {
                    id: "sentry".into(),
                    name: "Sentry".into(),
                    description: "Inspeksi error, stack trace, dan release issue di Sentry.".into(),
                    category: "Developer & Code".into(),
                    transport: McpTransport::Http {
                        url: "https://mcp.sentry.dev/mcp".into(),
                    },
                    required_env: vec![],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "docker".into(),
                    name: "Docker".into(),
                    description: "Kelola container, image, dan log Docker lokal.".into(),
                    category: "Developer & Code".into(),
                    transport: McpTransport::Stdio {
                        command: "uvx".into(),
                        args: vec!["docker-mcp".into()],
                    },
                    required_env: vec![],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
            ],
            skills: vec![BundledSkill {
                id: "incident-triage".into(),
                name: "Incident Root-Cause Triage".into(),
                description: "Lacak akar masalah dari log & stack trace sebelum menulis patch.".into(),
                instructions: "Reproduksi bug atau verifikasi dari stack trace/log terlebih dahulu, perbaiki akar masalah (bukan gejala), lalu tambahkan tes regresi.".into(),
            }],
        },
        PluginManifest {
            id: "product-pm-suite".into(),
            name: "Product & PM Suite".into(),
            version: "1.0.0".into(),
            description: "Linear + Notion + Slack MCP + skill penulisan spec & triase issue.".into(),
            category: "Productivity".into(),
            oauth: Some(oauth_cfg(
                "linear",
                Some("https://linear.app/oauth/authorize"),
                Some("https://api.linear.app/oauth/token"),
                &["read", "write"],
                None,
            )),
            mcp_servers: vec![
                McpServerConfig {
                    id: "linear".into(),
                    name: "Linear".into(),
                    description: "Kelola issue, cycle, dan roadmap di Linear.".into(),
                    category: "Developer & Code".into(),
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
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "notion".into(),
                    name: "Notion".into(),
                    description: "Baca dan perbarui dokumen & database Notion.".into(),
                    category: "Design & Productivity".into(),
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
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "slack".into(),
                    name: "Slack".into(),
                    description: "Baca thread dan kirim ringkasan status ke Slack.".into(),
                    category: "Design & Productivity".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec!["-y".into(), "@modelcontextprotocol/server-slack".into()],
                    },
                    required_env: vec!["SLACK_BOT_TOKEN".into()],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
            ],
            skills: vec![BundledSkill {
                id: "spec-writer".into(),
                name: "PRD & Issue Spec".into(),
                description: "Susun spesifikasi singkat dengan acceptance criteria yang terukur.".into(),
                instructions: "Setiap dokumen spec atau tiket harus memuat: konteks masalah, ruang lingkup (in/out), acceptance criteria yang dapat diuji, dan risiko utama.".into(),
            }],
        },
        PluginManifest {
            id: "deep-research-pro".into(),
            name: "Deep Web Research Pro".into(),
            version: "1.0.0".into(),
            description: "Exa + Firecrawl + Web Fetch MCP + skill sintesis riset bersumber.".into(),
            category: "Research".into(),
            oauth: None,
            mcp_servers: vec![
                McpServerConfig {
                    id: "exa".into(),
                    name: "Exa AI Search".into(),
                    description: "Pencarian semantik web/kode/makalah dengan Exa.".into(),
                    category: "Web & Search".into(),
                    transport: McpTransport::Http {
                        url: "https://mcp.exa.ai/mcp".into(),
                    },
                    required_env: vec!["EXA_API_KEY".into()],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "firecrawl".into(),
                    name: "Firecrawl".into(),
                    description: "Crawl halaman web & ekstrak konten terstruktur.".into(),
                    category: "Web & Search".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec!["-y".into(), "firecrawl-mcp".into()],
                    },
                    required_env: vec!["FIRECRAWL_API_KEY".into()],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "fetch".into(),
                    name: "Web Fetch".into(),
                    description: "Ambil konten halaman web ke Markdown bersih.".into(),
                    category: "Web & Search".into(),
                    transport: McpTransport::Stdio {
                        command: "uvx".into(),
                        args: vec!["mcp-server-fetch".into()],
                    },
                    required_env: vec![],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
            ],
            skills: vec![BundledSkill {
                id: "cited-synthesis".into(),
                name: "Cited Research Synthesis".into(),
                description: "Bandingkan sumber primer dan sertakan rujukan URL di setiap klaim.".into(),
                instructions: "Utamakan dokumentasi resmi atau sumber primer, bandingkan tanggal rilis/versi, dan cantumkan URL sumber pada setiap kesimpulan penting.".into(),
            }],
        },
        PluginManifest {
            id: "knowledge-second-brain".into(),
            name: "Knowledge & Second Brain".into(),
            version: "1.0.0".into(),
            description: "Obsidian + Memory + Sequential Thinking MCP + skill kurasi catatan.".into(),
            category: "Productivity".into(),
            oauth: None,
            mcp_servers: vec![
                McpServerConfig {
                    id: "obsidian".into(),
                    name: "Obsidian Vault".into(),
                    description: "Cari, baca, dan perbarui catatan Markdown di vault Obsidian.".into(),
                    category: "Design & Productivity".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec!["-y".into(), "mcp-obsidian".into()],
                    },
                    required_env: vec!["OBSIDIAN_API_KEY".into()],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "memory".into(),
                    name: "Knowledge Graph Memory".into(),
                    description: "Memori graf entitas & relasi persisten lintas sesi.".into(),
                    category: "Design & Productivity".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec!["-y".into(), "@modelcontextprotocol/server-memory".into()],
                    },
                    required_env: vec![],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
                McpServerConfig {
                    id: "sequential-thinking".into(),
                    name: "Sequential Thinking".into(),
                    description: "Penalaran bertahap untuk analisis arsitektur & keputusan.".into(),
                    category: "Design & Productivity".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec![
                            "-y".into(),
                            "@modelcontextprotocol/server-sequential-thinking".into(),
                        ],
                    },
                    required_env: vec![],
                    oauth: None,
                enabled: true,
                    discovered_tools: vec![],
                },
            ],
            skills: vec![BundledSkill {
                id: "atomic-notes".into(),
                name: "Atomic Knowledge Notes".into(),
                description: "Simpan keputusan teknis dan temuan penting secara ringkas & tertaut.".into(),
                instructions: "Tulis catatan dengan satu topik inti per catatan, tautkan konsep terkait, dan pisahkan fakta terverifikasi dari asumsi.".into(),
            }],
        },
        PluginManifest {
            id: "payments-fintech".into(),
            name: "Payments & Billing Suite".into(),
            version: "1.0.0".into(),
            description: "Stripe MCP + skill webhook idempoten & keamanan transaksi.".into(),
            category: "Business".into(),
            oauth: None,
            mcp_servers: vec![McpServerConfig {
                id: "stripe".into(),
                name: "Stripe".into(),
                description: "Kelola produk, pelanggan, invoice, dan webhook Stripe.".into(),
                category: "Cloud & Data".into(),
                transport: McpTransport::Stdio {
                    command: "npx".into(),
                    args: vec!["-y".into(), "@stripe/mcp".into()],
                },
                required_env: vec!["STRIPE_SECRET_KEY".into()],
                oauth: None,
                enabled: true,
                discovered_tools: vec![],
            }],
            skills: vec![BundledSkill {
                id: "idempotent-billing".into(),
                name: "Idempotent Webhooks & Billing".into(),
                description: "Verifikasi signature webhook, gunakan idempotency key, dan hindari floating-point uang.".into(),
                instructions: "Selalu verifikasi signature webhook dari raw body, simpan event ID untuk mencegah proses ganda, dan representasikan nominal uang dalam integer unit terkecil (sen/rupiah).".into(),
            }],
        },
        PluginManifest {
            id: "google-workspace-suite".into(),
            name: "Google Workspace OAuth Suite".into(),
            version: "1.0.0".into(),
            description: "Google Workspace MCP + skill Docs, Calendar & Gmail berbasis OAuth 2.0.".into(),
            category: "Productivity".into(),
            oauth: Some(OAuthConfig {
                provider_id: "google-workspace".into(),
                authorize_url: Some("https://accounts.google.com/o/oauth2/v2/auth".into()),
                token_url: Some("https://oauth2.googleapis.com/token".into()),
                client_id: None,
                scopes: vec![
                    "https://www.googleapis.com/auth/drive.readonly".into(),
                    "https://www.googleapis.com/auth/gmail.readonly".into(),
                    "https://www.googleapis.com/auth/calendar.readonly".into(),
                ],
                env_token_var: Some("GOOGLE_OAUTH_ACCESS_TOKEN".into()),
            }),
            mcp_servers: vec![McpServerConfig {
                id: "google-workspace".into(),
                name: "Google Workspace (OAuth)".into(),
                description: "Akses Gmail, Calendar, Docs, dan Drive via OAuth 2.0.".into(),
                category: "Design & Productivity".into(),
                transport: McpTransport::Stdio {
                    command: "npx".into(),
                    args: vec!["-y".into(), "@modelcontextprotocol/server-gdrive".into()],
                },
                required_env: vec![],
                oauth: Some(OAuthConfig {
                    provider_id: "google-workspace".into(),
                    authorize_url: Some("https://accounts.google.com/o/oauth2/v2/auth".into()),
                    token_url: Some("https://oauth2.googleapis.com/token".into()),
                    client_id: None,
                    scopes: vec![
                        "https://www.googleapis.com/auth/drive.readonly".into(),
                        "https://www.googleapis.com/auth/gmail.readonly".into(),
                        "https://www.googleapis.com/auth/calendar.readonly".into(),
                    ],
                    env_token_var: Some("GOOGLE_OAUTH_ACCESS_TOKEN".into()),
                }),
                enabled: true,
                discovered_tools: vec![],
            }],
            skills: vec![BundledSkill {
                id: "workspace-oauth-assistant".into(),
                name: "Workspace OAuth Assistant".into(),
                description: "Panduan aman mengakses dokumen, email, dan jadwal Google Workspace via OAuth.".into(),
                instructions: "Gunakan token OAuth terhubung (jangan pernah mencetak token ke output); minta izin pengguna sebelum membaca atau mengirim data sensitif.".into(),
            }],
        },
    ]
}

pub fn is_valid_plugin_id(id: &str) -> bool {
    if id.is_empty()
        || id.len() > 64
        || id == "."
        || id == ".."
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return false;
    }
    !matches!(
        id.to_ascii_lowercase().as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

pub fn install_plugin(
    plugins_dir: &Path,
    manifest: &PluginManifest,
) -> std::io::Result<InstalledPlugin> {
    if !is_valid_plugin_id(&manifest.id) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("ID plugin tidak valid: '{}'", manifest.id),
        ));
    }
    let dir = plugins_dir.join(&manifest.id);
    fs::create_dir_all(&dir)?;
    let manifest_path = dir.join("plugin.json");
    let json =
        serde_json::to_string_pretty(manifest).map_err(|e| std::io::Error::other(e.to_string()))?;
    crate::extensions::atomic_write_file(&manifest_path, json.as_bytes(), false)?;

    let skills_dir = dir.join("skills");
    for s in &manifest.skills {
        let _ = write_skill_file(&skills_dir, &s.id, &s.name, &s.description, &s.instructions);
    }

    Ok(InstalledPlugin {
        manifest: manifest.clone(),
        enabled: true,
        path: manifest_path,
    })
}

pub fn uninstall_plugin(plugins_dir: &Path, plugin_id: &str) -> std::io::Result<()> {
    if !is_valid_plugin_id(plugin_id) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("ID plugin tidak valid: '{plugin_id}'"),
        ));
    }
    let dir = plugins_dir.join(plugin_id);
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

pub fn discover_installed_plugins(plugins_dir: &Path) -> Vec<InstalledPlugin> {
    const MAX_PLUGIN_MANIFEST_BYTES: u64 = 256 * 1024;
    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let entry_path = entry.path();
        if fs::symlink_metadata(&entry_path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(true)
        {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().to_string();
        let manifest_path = entry_path.join("plugin.json");
        let Ok(meta) = fs::symlink_metadata(&manifest_path) else {
            continue;
        };
        if meta.file_type().is_symlink()
            || !meta.is_file()
            || meta.len() > MAX_PLUGIN_MANIFEST_BYTES
        {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&manifest_path) {
            if let Ok(manifest) = serde_json::from_str::<PluginManifest>(&raw) {
                if !is_valid_plugin_id(&manifest.id) || manifest.id != dir_name {
                    continue;
                }
                out.push(InstalledPlugin {
                    manifest,
                    enabled: false,
                    path: manifest_path,
                });
            }
        }
    }
    out.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_discovers_and_uninstalls_plugin_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = featured_plugin_catalog();
        let target = &catalog[0];
        let installed = install_plugin(dir.path(), target).unwrap();
        assert!(installed.path.exists());

        let found = discover_installed_plugins(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].manifest.id, target.id);
        assert!(dir
            .path()
            .join(&target.id)
            .join("skills")
            .join(&target.skills[0].id)
            .join("SKILL.md")
            .exists());

        uninstall_plugin(dir.path(), &target.id).unwrap();
        assert!(discover_installed_plugins(dir.path()).is_empty());
    }

    #[test]
    fn featured_plugin_catalog_has_unique_ids() {
        let catalog = featured_plugin_catalog();
        assert!(catalog.len() >= 14);
        let mut seen = std::collections::HashSet::new();
        for p in catalog {
            assert!(seen.insert(p.id.clone()), "Duplicate plugin id: {}", p.id);
        }
    }

    #[test]
    fn rejects_path_traversal_plugin_ids() {
        let dir = tempfile::tempdir().unwrap();
        assert!(uninstall_plugin(dir.path(), "../escape").is_err());
        assert!(uninstall_plugin(dir.path(), "").is_err());
        assert!(uninstall_plugin(dir.path(), "a/b").is_err());

        let mut bad = featured_plugin_catalog()[0].clone();
        bad.id = "../../evil".into();
        assert!(install_plugin(dir.path(), &bad).is_err());

        for reserved in ["con", "NUL", "com1", "LPT9"] {
            assert!(!is_valid_plugin_id(reserved), "{reserved} must be rejected");
        }
    }
}
