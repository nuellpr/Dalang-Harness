#!/usr/bin/env python3
"""Dalang Web API: SQLite auth (scrypt + Resend OTP 5x/24h lockout + Google OAuth) & Plugin Directory."""

from __future__ import annotations

import base64
import hashlib
import hmac
import html
import json
import os
import re
import secrets
import sqlite3
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from http import cookies
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any, Callable
from urllib.parse import parse_qs, urlencode, urlparse

HOST = os.environ.get("DALANG_API_HOST", "127.0.0.1")
PORT = int(os.environ.get("DALANG_API_PORT", "8787"))
DB_PATH = os.environ.get("DALANG_API_DB", "/var/lib/dalang-web/dalang_web.db")
PUBLIC_BASE_URL = os.environ.get("DALANG_PUBLIC_URL", "https://dalangharness.web.id").rstrip("/")
RESEND_API_KEY = os.environ.get("RESEND_API_KEY", "").strip()
RESEND_FROM = os.environ.get("RESEND_FROM", "Dalang Harness <noreply@dalangharness.web.id>").strip()
GOOGLE_CLIENT_ID = os.environ.get("GOOGLE_CLIENT_ID", "").strip()
GOOGLE_CLIENT_SECRET = os.environ.get("GOOGLE_CLIENT_SECRET", "").strip()
GOOGLE_REDIRECT_URI = os.environ.get(
    "GOOGLE_REDIRECT_URI", f"{PUBLIC_BASE_URL}/api/auth/google/callback"
).strip()

SESSION_COOKIE = "dalang_sid"
SESSION_TTL_SECS = 60 * 60 * 24 * 30  # 30 days
OTP_TTL_SECS = 60 * 10  # 10 minutes
OTP_MAX_ATTEMPTS = 5
OTP_LOCKOUT_SECS = 60 * 60 * 24  # 24 hours
OTP_RESEND_COOLDOWN_SECS = 45
OAUTH_STATE_TTL_SECS = 60 * 10  # 10 minutes
CLI_CODE_TTL_SECS = 120
MAX_BODY_BYTES = 64 * 1024

EMAIL_RE = re.compile(r"^[^@\s]+@[^@\s]+\.[^@\s]+$")
SLUG_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{1,48}$")
OTP_CODE_RE = re.compile(r"^\d{6}$")
CLI_STATE_RE = re.compile(r"^[A-Za-z0-9_-]{16,128}$")

# Curated catalog mirroring Dalang's Rust extensions (plugins.rs, mcp.rs, skills.rs)
CURATED_CATALOG: list[dict[str, Any]] = [
    {
        "id": "github-workflow",
        "name": "GitHub Dev Suite",
        "kind": "plugin",
        "category": "Developer",
        "author": "Dalang Official",
        "official": True,
        "popular": True,
        "icon": "GH",
        "accent": "#8b949e",
        "summary": "Review PR, cari kode lintas repo, dan kelola issue GitHub langsung dari sesi Dalang.",
        "description": "Bundel lengkap untuk alur kerja GitHub: menyertakan GitHub Official MCP (HTTP + OAuth 2.0 PKCE) dan skill PR Review untuk audit diff terstruktur.",
        "oauth": {"provider_id": "github", "scopes": ["repo", "read:user"], "flow": "OAuth 2.0 + PKCE (S256)"},
        "transport": "HTTP MCP + Skill",
        "components": {"mcps": ["github (https://api.githubcopilot.com/mcp/)"], "skills": ["pr-review"]},
        "cli_hint": "dalang → F8 /plugins → GitHub Dev Suite (Ctrl+L login)",
    },
    {
        "id": "google-workspace-suite",
        "name": "Google Workspace Suite",
        "kind": "plugin",
        "category": "Productivity",
        "author": "Dalang Official",
        "official": True,
        "popular": True,
        "icon": "GW",
        "accent": "#4285f4",
        "summary": "Integrasi Docs, Drive, Calendar, dan Gmail dengan login OAuth 2.0 + PKCE.",
        "description": "Hubungkan akun Google Workspace secara aman untuk membaca dokumen spesifikasi, mencari file Drive, serta menjalankan skill google-workspace-oauth.",
        "oauth": {
            "provider_id": "google-workspace",
            "scopes": ["openid", "email", "drive.readonly", "documents.readonly"],
            "flow": "OAuth 2.0 + PKCE (S256)",
        },
        "transport": "HTTP/Stdio MCP + Skill",
        "components": {"mcps": ["google-workspace"], "skills": ["google-workspace-oauth"]},
        "cli_hint": "dalang → F8 /plugins → Google Workspace Suite (Ctrl+L login)",
    },
    {
        "id": "nextjs-vercel-suite",
        "name": "Next.js & Vercel Suite",
        "kind": "plugin",
        "category": "Fullstack",
        "author": "Dalang Official",
        "official": True,
        "popular": True,
        "icon": "VC",
        "accent": "#e2e8f0",
        "summary": "Deploy, cek runtime logs Vercel, dan panduan Next.js App Router terbaru via Context7.",
        "description": "Menggabungkan Vercel MCP (OAuth 2.0), Context7 Docs MCP, dan skill Next.js App Router untuk pengembangan fullstack produksi.",
        "oauth": {"provider_id": "vercel", "scopes": ["deployments:read", "projects:read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP MCP + Skill",
        "components": {"mcps": ["vercel", "context7"], "skills": ["nextjs-app-router"]},
        "cli_hint": "dalang → F8 /plugins → Next.js & Vercel Suite",
    },
    {
        "id": "supabase-backend",
        "name": "Supabase Backend Suite",
        "kind": "plugin",
        "category": "Cloud & Data",
        "author": "Dalang Official",
        "official": True,
        "popular": True,
        "icon": "SB",
        "accent": "#3ecf8e",
        "summary": "Kelola skema Postgres, migrasi, edge functions, dan audit RLS Supabase.",
        "description": "Menyertakan Supabase MCP (OAuth 2.0), PostgreSQL MCP, serta skill Supabase RLS & Auth Guard agar setiap tabel aman dari kebocoran akses.",
        "oauth": {"provider_id": "supabase", "scopes": ["projects:read", "database:write"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP + Stdio MCP + Skill",
        "components": {"mcps": ["supabase", "postgres"], "skills": ["supabase-rls-guard"]},
        "cli_hint": "dalang → F8 /plugins → Supabase Backend Suite",
    },
    {
        "id": "frontend-design-studio",
        "name": "Frontend Design Studio",
        "kind": "plugin",
        "category": "Design",
        "author": "Dalang Official",
        "official": True,
        "popular": True,
        "icon": "FG",
        "accent": "#a259ff",
        "summary": "Ambil token desain langsung dari Figma Dev Mode dan verifikasi UI via Playwright.",
        "description": "Alur design-to-code lengkap: tarik konteks desain Figma (OAuth 2.0), uji tampilan live di browser lewat Playwright, dan terapkan standar skill UI Craft & Polish.",
        "oauth": {"provider_id": "figma", "scopes": ["file_content:read", "file_variables:read"], "flow": "OAuth 2.0 + PKCE"},
        "transport": "HTTP + Stdio MCP + Skill",
        "components": {"mcps": ["figma", "playwright"], "skills": ["ui-craft"]},
        "cli_hint": "dalang → F8 /plugins → Frontend Design Studio",
    },
    {
        "id": "product-pm-suite",
        "name": "Product & PM Suite",
        "kind": "plugin",
        "category": "Productivity",
        "author": "Dalang Official",
        "official": True,
        "popular": False,
        "icon": "PM",
        "accent": "#5e6ad2",
        "summary": "Sinkronkan issue Linear, dokumen Notion, dan update Slack dalam satu alur kerja.",
        "description": "Bundel manajemen produk yang menggabungkan Linear MCP (OAuth), Notion MCP (OAuth), Slack MCP, serta skill PRD & Issue Spec.",
        "oauth": {"provider_id": "linear", "scopes": ["read", "issues:create"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP + Stdio MCP + Skill",
        "components": {"mcps": ["linear", "notion", "slack"], "skills": ["spec-writer"]},
        "cli_hint": "dalang → F8 /plugins → Product & PM Suite",
    },
    {
        "id": "web-qa-suite",
        "name": "Web QA & A11y Suite",
        "kind": "plugin",
        "category": "Web & Search",
        "author": "Dalang Official",
        "official": True,
        "popular": False,
        "icon": "QA",
        "accent": "#2ead33",
        "summary": "Otomasi pengujian browser Playwright dan audit aksesibilitas WCAG.",
        "description": "Menjalankan inspeksi DOM, screenshot, pengujian alur end-to-end dengan Playwright Browser MCP, serta checklist aksesibilitas A11y & UX Check.",
        "oauth": None,
        "transport": "Stdio MCP + Skill",
        "components": {"mcps": ["playwright"], "skills": ["a11y-check"]},
        "cli_hint": "dalang → F8 /plugins → Web QA & A11y Suite",
    },
    {
        "id": "cloudflare-stack",
        "name": "Cloudflare Workers Suite",
        "kind": "plugin",
        "category": "Cloud & Data",
        "author": "Dalang Official",
        "official": True,
        "popular": False,
        "icon": "CF",
        "accent": "#f38020",
        "summary": "Referensi resmi Workers, D1, R2, Durable Objects, dan pola arsitektur edge.",
        "description": "Paket untuk developer Cloudflare Workers berisi Cloudflare Docs MCP dan skill Workers Best Practices.",
        "oauth": None,
        "transport": "HTTP MCP + Skill",
        "components": {"mcps": ["cloudflare"], "skills": ["workers-best-practices"]},
        "cli_hint": "dalang → F8 /plugins → Cloudflare Workers Suite",
    },
    {
        "id": "security-hardening",
        "name": "AppSec & Hardening Suite",
        "kind": "plugin",
        "category": "Security",
        "author": "Dalang Official",
        "official": True,
        "popular": True,
        "icon": "SC",
        "accent": "#ef6f6c",
        "summary": "Audit OWASP Top 10, validasi input, dan pencegahan kebocoran secret.",
        "description": "Paket khusus keamanan aplikasi dengan skill OWASP Guard untuk review autentikasi, injeksi SQL/shell, path traversal, dan manajemen kredensial.",
        "oauth": None,
        "transport": "Skill Suite",
        "components": {"mcps": [], "skills": ["owasp-guard"]},
        "cli_hint": "dalang → F8 /plugins → AppSec & Hardening Suite",
    },
    {
        "id": "deep-research-pro",
        "name": "Deep Web Research Pro",
        "kind": "plugin",
        "category": "Research",
        "author": "Dalang Official",
        "official": True,
        "popular": False,
        "icon": "DR",
        "accent": "#ecb062",
        "summary": "Pencarian semantik Exa AI dan scraping bersih Firecrawl untuk riset teknis.",
        "description": "Cocok untuk riset arsitektur, perbandingan pustaka, dan analisis dokumentasi eksternal dengan sitasi sumber yang akurat.",
        "oauth": None,
        "transport": "Stdio/HTTP MCP",
        "components": {"mcps": ["exa", "firecrawl"], "skills": ["docs-first"]},
        "cli_hint": "dalang → F8 /plugins → Deep Web Research Pro",
    },
    {
        "id": "mcp-linear",
        "name": "Linear MCP",
        "kind": "mcp",
        "category": "Productivity",
        "author": "Linear",
        "official": True,
        "popular": True,
        "icon": "LN",
        "accent": "#5e6ad2",
        "summary": "Baca, buat, dan perbarui issue, cycle, serta project Linear via OAuth 2.0.",
        "description": "Server MCP remote resmi Linear dengan discovery RFC 9728 / RFC 8414 dan Dynamic Client Registration otomatis.",
        "oauth": {"provider_id": "linear", "scopes": ["read", "write"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.linear.app/mcp)",
        "components": {"mcps": ["linear"], "skills": []},
        "cli_hint": "dalang → F7 /market → Linear → Enter / Ctrl+L",
    },
    {
        "id": "mcp-atlassian",
        "name": "Atlassian (Jira & Confluence)",
        "kind": "mcp",
        "category": "Productivity",
        "author": "Atlassian",
        "official": True,
        "popular": False,
        "icon": "AT",
        "accent": "#0052cc",
        "summary": "Akses tiket Jira dan halaman wiki Confluence dengan autentikasi OAuth 2.0.",
        "description": "Hubungkan workspace Atlassian Cloud melalui remote MCP server resmi untuk menelusuri backlog sprint dan spesifikasi Confluence.",
        "oauth": {
            "provider_id": "atlassian",
            "scopes": ["read:jira-work", "read:confluence-content.all"],
            "flow": "OAuth 2.0 + PKCE (DCR)",
        },
        "transport": "HTTP (https://mcp.atlassian.com/v1/sse)",
        "components": {"mcps": ["atlassian"], "skills": []},
        "cli_hint": "dalang → F7 /market → Atlassian → Enter / Ctrl+L",
    },
    {
        "id": "mcp-notion",
        "name": "Notion MCP",
        "kind": "mcp",
        "category": "Productivity",
        "author": "Notion",
        "official": True,
        "popular": True,
        "icon": "NT",
        "accent": "#d8dee9",
        "summary": "Cari, baca, dan perbarui halaman serta database Notion langsung dari Dalang.",
        "description": "Server MCP remote resmi Notion dengan alur OAuth 2.0 + PKCE sehingga tidak perlu menyalin integration token manual.",
        "oauth": {"provider_id": "notion", "scopes": ["read_content", "update_content"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.notion.com/mcp)",
        "components": {"mcps": ["notion"], "skills": []},
        "cli_hint": "dalang → F7 /market → Notion → Enter / Ctrl+L",
    },
    {
        "id": "mcp-canva",
        "name": "Canva MCP",
        "kind": "mcp",
        "category": "Design",
        "author": "Canva",
        "official": True,
        "popular": False,
        "icon": "CV",
        "accent": "#00c4cc",
        "summary": "Cari desain, ekspor aset, dan kelola brand kit Canva via OAuth 2.0.",
        "description": "Integrasi resmi Canva MCP dengan dukungan OAuth PKCE untuk mengakses desain, folder, dan template brand.",
        "oauth": {"provider_id": "canva", "scopes": ["design:meta:read", "asset:read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.canva.com/mcp)",
        "components": {"mcps": ["canva"], "skills": []},
        "cli_hint": "dalang → F7 /market → Canva → Enter / Ctrl+L",
    },
    {
        "id": "mcp-context7",
        "name": "Context7 Docs",
        "kind": "mcp",
        "category": "Developer",
        "author": "Upstash / Context7",
        "official": True,
        "popular": True,
        "icon": "C7",
        "accent": "#69d18e",
        "summary": "Ambil dokumentasi pustaka versi terbaru secara real-time tanpa halusinasi API.",
        "description": "Zero-config MCP untuk mengambil contoh kode dan referensi API mutakhir untuk Rust, React, Next.js, Tailwind, dan ratusan library lainnya.",
        "oauth": None,
        "transport": "HTTP (https://mcp.context7.com/mcp)",
        "components": {"mcps": ["context7"], "skills": []},
        "cli_hint": "dalang → F7 /market → Context7 Docs → Enter",
    },
    {
        "id": "mcp-postgres",
        "name": "PostgreSQL MCP",
        "kind": "mcp",
        "category": "Cloud & Data",
        "author": "MCP Official",
        "official": True,
        "popular": False,
        "icon": "PG",
        "accent": "#336791",
        "summary": "Inspeksi skema tabel dan jalankan query read-only ke database PostgreSQL.",
        "description": "Terhubung melalui stdio dengan variabel environment `DATABASE_URL` yang terisolasi aman di `~/.dalang/.env`.",
        "oauth": None,
        "transport": "Stdio (npx @modelcontextprotocol/server-postgres)",
        "components": {"mcps": ["postgres"], "skills": []},
        "cli_hint": "dalang → F7 /market → PostgreSQL → Enter",
    },
    {
        "id": "mcp-stripe",
        "name": "Stripe",
        "kind": "mcp",
        "category": "CRM & Business",
        "author": "Stripe",
        "official": True,
        "popular": True,
        "icon": "ST",
        "accent": "#635bff",
        "summary": "Inspeksi produk, harga, pelanggan, invoice, dan webhook billing Stripe.",
        "description": "Konektor MCP resmi Stripe untuk operasi pembayaran, langganan, dan debugging transaksi dengan persetujuan eksplisit.",
        "oauth": {"provider_id": "stripe", "scopes": ["read_write"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.stripe.com)",
        "components": {"mcps": ["stripe"], "skills": []},
        "cli_hint": "dalang → F7 /market → Stripe → Enter",
    },
    {
        "id": "mcp-github",
        "name": "GitHub",
        "kind": "mcp",
        "category": "Developer",
        "author": "GitHub",
        "official": True,
        "popular": True,
        "icon": "GH",
        "accent": "#f0f6fc",
        "summary": "Cari kode, tinjau pull request, kelola issue, dan inspeksi workflow GitHub.",
        "description": "Server MCP remote resmi GitHub dengan OAuth 2.0 + PKCE langsung dari workspace Dalang.",
        "oauth": {"provider_id": "github", "scopes": ["repo", "read:user"], "flow": "OAuth 2.0 + PKCE"},
        "transport": "HTTP (https://api.githubcopilot.com/mcp/)",
        "components": {"mcps": ["github"], "skills": []},
        "cli_hint": "dalang → F7 /market → GitHub Official → Enter / Ctrl+L",
    },
    {
        "id": "mcp-gmail",
        "name": "Gmail",
        "kind": "mcp",
        "category": "Productivity",
        "author": "Google",
        "official": True,
        "popular": True,
        "icon": "GM",
        "accent": "#ea4335",
        "summary": "Cari, baca, dan rangkum thread email Gmail langsung dengan OAuth 2.0.",
        "description": "Konektor MCP Gmail untuk menelusuri kotak masuk, merangkum diskusi penting, dan menyusun draf balasan.",
        "oauth": {"provider_id": "google-gmail", "scopes": ["gmail.readonly"], "flow": "OAuth 2.0 + PKCE"},
        "transport": "HTTP (https://gmail.mcp.claude.com/mcp)",
        "components": {"mcps": ["gmail"], "skills": []},
        "cli_hint": "dalang → F7 /market → Gmail → Enter / Ctrl+L",
    },
    {
        "id": "mcp-google-calendar",
        "name": "Google Calendar",
        "kind": "mcp",
        "category": "Productivity",
        "author": "Google",
        "official": True,
        "popular": True,
        "icon": "GC",
        "accent": "#4285f4",
        "summary": "Cek jadwal rapat, cari slot kosong, dan kelola agenda Google Calendar.",
        "description": "Konektor MCP Google Calendar dengan OAuth 2.0 untuk membaca jadwal harian dan merencanakan pertemuan.",
        "oauth": {"provider_id": "google-calendar", "scopes": ["calendar.readonly"], "flow": "OAuth 2.0 + PKCE"},
        "transport": "HTTP (https://gcal.mcp.claude.com/mcp)",
        "components": {"mcps": ["google-calendar"], "skills": []},
        "cli_hint": "dalang → F7 /market → Google Calendar → Enter / Ctrl+L",
    },
    {
        "id": "mcp-google-drive",
        "name": "Google Drive",
        "kind": "mcp",
        "category": "Productivity",
        "author": "Google",
        "official": True,
        "popular": True,
        "icon": "GD",
        "accent": "#0f9d58",
        "summary": "Cari dan baca Google Docs, Sheets, Slides, serta file PDF di Google Drive.",
        "description": "Konektor MCP Google Drive untuk menarik spesifikasi proyek dan dokumen tim langsung ke konteks percakapan.",
        "oauth": {"provider_id": "google-workspace", "scopes": ["drive.readonly"], "flow": "OAuth 2.0 + PKCE"},
        "transport": "Stdio / OAuth 2.0",
        "components": {"mcps": ["google-drive"], "skills": []},
        "cli_hint": "dalang → F7 /market → Google Drive → Enter / Ctrl+L",
    },
    {
        "id": "mcp-slack",
        "name": "Slack",
        "kind": "mcp",
        "category": "Productivity",
        "author": "Slack",
        "official": True,
        "popular": True,
        "icon": "SL",
        "accent": "#e01e5a",
        "summary": "Cari pesan channel, rangkum thread diskusi, dan kirim update tim di Slack.",
        "description": "Konektor MCP Slack untuk menelusuri riwayat kanal proyek dan sinkronisasi konteks diskusi teknis.",
        "oauth": {"provider_id": "slack", "scopes": ["channels:history", "search:read"], "flow": "OAuth 2.0 + PKCE"},
        "transport": "Stdio / Remote MCP",
        "components": {"mcps": ["slack"], "skills": []},
        "cli_hint": "dalang → F7 /market → Slack → Enter",
    },
    {
        "id": "mcp-figma",
        "name": "Figma",
        "kind": "mcp",
        "category": "Design",
        "author": "Figma",
        "official": True,
        "popular": True,
        "icon": "FG",
        "accent": "#a259ff",
        "summary": "Ambil design context, variabel token, dan screenshot frame Figma Dev Mode.",
        "description": "Server MCP resmi Figma dengan OAuth 2.0 untuk konversi desain ke kode yang presisi.",
        "oauth": {"provider_id": "figma", "scopes": ["file_content:read", "file_variables:read"], "flow": "OAuth 2.0 + PKCE"},
        "transport": "HTTP (https://mcp.figma.com/mcp)",
        "components": {"mcps": ["figma"], "skills": []},
        "cli_hint": "dalang → F7 /market → Figma Dev Mode → Enter / Ctrl+L",
    },
    {
        "id": "mcp-vercel",
        "name": "Vercel",
        "kind": "mcp",
        "category": "Developer",
        "author": "Vercel",
        "official": True,
        "popular": True,
        "icon": "VC",
        "accent": "#f8fafc",
        "summary": "Pantau deployment, baca runtime logs, dan kelola proyek Vercel via MCP.",
        "description": "Konektor MCP remote resmi Vercel dengan Dynamic Client Registration OAuth 2.0.",
        "oauth": {"provider_id": "vercel", "scopes": ["deployments:read", "projects:read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.vercel.com)",
        "components": {"mcps": ["vercel"], "skills": []},
        "cli_hint": "dalang → F7 /market → Vercel → Enter / Ctrl+L",
    },
    {
        "id": "mcp-supabase",
        "name": "Supabase",
        "kind": "mcp",
        "category": "Cloud & Data",
        "author": "Supabase",
        "official": True,
        "popular": True,
        "icon": "SB",
        "accent": "#3ecf8e",
        "summary": "Kelola tabel Postgres, migrasi SQL, edge functions, dan advisor keamanan Supabase.",
        "description": "Server MCP remote resmi Supabase dengan autentikasi OAuth 2.0.",
        "oauth": {"provider_id": "supabase", "scopes": ["projects:read", "database:write"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.supabase.com/mcp)",
        "components": {"mcps": ["supabase"], "skills": []},
        "cli_hint": "dalang → F7 /market → Supabase → Enter / Ctrl+L",
    },
    {
        "id": "mcp-cloudflare",
        "name": "Cloudflare",
        "kind": "mcp",
        "category": "Cloud & Data",
        "author": "Cloudflare",
        "official": True,
        "popular": False,
        "icon": "CF",
        "accent": "#f38020",
        "summary": "Kelola Workers, KV, D1, R2, dan cari dokumentasi resmi Cloudflare.",
        "description": "Konektor MCP Cloudflare untuk pengembangan aplikasi serverless di jaringan edge global.",
        "oauth": {"provider_id": "cloudflare", "scopes": ["workers:read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://docs.mcp.cloudflare.com/mcp)",
        "components": {"mcps": ["cloudflare"], "skills": []},
        "cli_hint": "dalang → F7 /market → Cloudflare Docs → Enter",
    },
    {
        "id": "mcp-playwright",
        "name": "Playwright",
        "kind": "mcp",
        "category": "Web & Search",
        "author": "Microsoft",
        "official": True,
        "popular": True,
        "icon": "PW",
        "accent": "#2ead33",
        "summary": "Otomasi browser, inspeksi DOM/aksesibilitas, dan screenshot halaman web live.",
        "description": "Server MCP Playwright untuk verifikasi UI end-to-end dan pengujian web interaktif.",
        "oauth": None,
        "transport": "Stdio (npx @playwright/mcp@latest)",
        "components": {"mcps": ["playwright"], "skills": []},
        "cli_hint": "dalang → F7 /market → Playwright Browser → Enter",
    },
    {
        "id": "mcp-sentry",
        "name": "Sentry",
        "kind": "mcp",
        "category": "Developer",
        "author": "Sentry",
        "official": True,
        "popular": True,
        "icon": "SN",
        "accent": "#7c5cff",
        "summary": "Investigasi stack trace, error produksi, dan root-cause insiden Sentry.",
        "description": "Konektor MCP resmi Sentry dengan OAuth 2.0 untuk triase bug dan analisis performa aplikasi.",
        "oauth": {"provider_id": "sentry", "scopes": ["project:read", "event:read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.sentry.dev/mcp)",
        "components": {"mcps": ["sentry"], "skills": []},
        "cli_hint": "dalang → F7 /market → Sentry → Enter / Ctrl+L",
    },
    {
        "id": "mcp-asana",
        "name": "Asana",
        "kind": "mcp",
        "category": "Productivity",
        "author": "Asana",
        "official": True,
        "popular": True,
        "icon": "AS",
        "accent": "#f06a6a",
        "summary": "Kelola tugas, proyek, timeline, dan update status tim Asana via OAuth 2.0.",
        "description": "Konektor MCP resmi Asana seperti di Claude untuk menyinkronkan rencana kerja dan tugas proyek.",
        "oauth": {"provider_id": "asana", "scopes": ["default"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.asana.com/sse)",
        "components": {"mcps": ["asana"], "skills": []},
        "cli_hint": "dalang → F7 /market → Asana → Enter / Ctrl+L",
    },
    {
        "id": "mcp-zapier",
        "name": "Zapier",
        "kind": "mcp",
        "category": "Automation",
        "author": "Zapier",
        "official": True,
        "popular": True,
        "icon": "ZP",
        "accent": "#ff4f00",
        "summary": "Picu ribuan aksi otomatisasi lintas aplikasi melalui jembatan MCP Zapier.",
        "description": "Konektor MCP resmi Zapier untuk menghubungkan Dalang ke lebih dari 7.000 aplikasi SaaS.",
        "oauth": {"provider_id": "zapier", "scopes": ["mcp:execute"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.zapier.com/api/mcp/mcp)",
        "components": {"mcps": ["zapier"], "skills": []},
        "cli_hint": "dalang → F7 /market → Zapier → Enter / Ctrl+L",
    },
    {
        "id": "mcp-intercom",
        "name": "Intercom",
        "kind": "mcp",
        "category": "CRM & Business",
        "author": "Intercom",
        "official": True,
        "popular": False,
        "icon": "IC",
        "accent": "#286efa",
        "summary": "Telusuri percakapan pelanggan, kontak, dan tiket dukungan di Intercom.",
        "description": "Konektor MCP resmi Intercom dengan OAuth 2.0 untuk analisis keluhan pelanggan dan riset produk.",
        "oauth": {"provider_id": "intercom", "scopes": ["read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.intercom.com/sse)",
        "components": {"mcps": ["intercom"], "skills": []},
        "cli_hint": "dalang → F7 /market → Intercom → Enter / Ctrl+L",
    },
    {
        "id": "mcp-hubspot",
        "name": "HubSpot",
        "kind": "mcp",
        "category": "CRM & Business",
        "author": "HubSpot",
        "official": True,
        "popular": True,
        "icon": "HS",
        "accent": "#ff7a59",
        "summary": "Analisis kontak, perusahaan, pipeline deal, dan laporan CRM HubSpot.",
        "description": "Konektor MCP resmi HubSpot dengan OAuth 2.0 untuk operasional sales dan CRM.",
        "oauth": {"provider_id": "hubspot", "scopes": ["crm.objects.contacts.read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.hubspot.com)",
        "components": {"mcps": ["hubspot"], "skills": []},
        "cli_hint": "dalang → F7 /market → HubSpot → Enter / Ctrl+L",
    },
    {
        "id": "mcp-paypal",
        "name": "PayPal",
        "kind": "mcp",
        "category": "CRM & Business",
        "author": "PayPal",
        "official": True,
        "popular": False,
        "icon": "PP",
        "accent": "#0070ba",
        "summary": "Kelola invoice, transaksi, dan operasional pembayaran PayPal via MCP.",
        "description": "Konektor MCP resmi PayPal untuk memeriksa pembayaran, katalog, dan tagihan bisnis.",
        "oauth": {"provider_id": "paypal", "scopes": ["openid"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.paypal.com/sse)",
        "components": {"mcps": ["paypal"], "skills": []},
        "cli_hint": "dalang → F7 /market → PayPal → Enter / Ctrl+L",
    },
    {
        "id": "mcp-square",
        "name": "Square",
        "kind": "mcp",
        "category": "CRM & Business",
        "author": "Square",
        "official": True,
        "popular": False,
        "icon": "SQ",
        "accent": "#e2e8f0",
        "summary": "Akses katalog produk, order, dan pembayaran POS Square via MCP.",
        "description": "Konektor MCP resmi Square untuk manajemen inventaris, penjualan, dan transaksi merchant.",
        "oauth": {"provider_id": "square", "scopes": ["MERCHANT_PROFILE_READ"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.squareup.com/sse)",
        "components": {"mcps": ["square"], "skills": []},
        "cli_hint": "dalang → F7 /market → Square → Enter / Ctrl+L",
    },
    {
        "id": "mcp-box",
        "name": "Box",
        "kind": "mcp",
        "category": "Productivity",
        "author": "Box",
        "official": True,
        "popular": False,
        "icon": "BX",
        "accent": "#0061d5",
        "summary": "Cari, baca, dan rangkum dokumen enterprise langsung dari Box.",
        "description": "Konektor MCP resmi Box dengan OAuth 2.0 untuk akses file dan kontrak perusahaan.",
        "oauth": {"provider_id": "box", "scopes": ["root_readonly"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.box.com)",
        "components": {"mcps": ["box"], "skills": []},
        "cli_hint": "dalang → F7 /market → Box → Enter / Ctrl+L",
    },
    {
        "id": "mcp-monday",
        "name": "monday.com",
        "kind": "mcp",
        "category": "Productivity",
        "author": "monday.com",
        "official": True,
        "popular": False,
        "icon": "MN",
        "accent": "#ff3d57",
        "summary": "Kelola board, item sprint, dan alur kerja tim di monday.com via MCP.",
        "description": "Konektor MCP resmi monday.com untuk memperbarui status proyek dan melacak deliverables.",
        "oauth": {"provider_id": "monday", "scopes": ["boards:read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.monday.com/sse)",
        "components": {"mcps": ["monday"], "skills": []},
        "cli_hint": "dalang → F7 /market → monday.com → Enter / Ctrl+L",
    },
    {
        "id": "mcp-miro",
        "name": "Miro",
        "kind": "mcp",
        "category": "Design",
        "author": "Miro",
        "official": True,
        "popular": False,
        "icon": "MR",
        "accent": "#ffd02f",
        "summary": "Baca dan buat diagram whiteboard, sticky notes, dan alur sistem di Miro.",
        "description": "Konektor MCP resmi Miro untuk kolaborasi arsitektur visual dan brainstorming tim.",
        "oauth": {"provider_id": "miro", "scopes": ["boards:read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.miro.com)",
        "components": {"mcps": ["miro"], "skills": []},
        "cli_hint": "dalang → F7 /market → Miro → Enter / Ctrl+L",
    },
    {
        "id": "mcp-datadog",
        "name": "Datadog",
        "kind": "mcp",
        "category": "Developer",
        "author": "Datadog",
        "official": True,
        "popular": False,
        "icon": "DD",
        "accent": "#632ca6",
        "summary": "Investigasi log, metrik APM, trace, dan monitor insiden Datadog.",
        "description": "Konektor MCP resmi Datadog untuk pemantauan produksi dan triase insiden real-time.",
        "oauth": {"provider_id": "datadog", "scopes": ["logs_read_data"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.datadoghq.com/api/unstable/mcp-server/mcp)",
        "components": {"mcps": ["datadog"], "skills": []},
        "cli_hint": "dalang → F7 /market → Datadog → Enter / Ctrl+L",
    },
    {
        "id": "mcp-honeycomb",
        "name": "Honeycomb",
        "kind": "mcp",
        "category": "Developer",
        "author": "Honeycomb",
        "official": True,
        "popular": False,
        "icon": "HC",
        "accent": "#f5a623",
        "summary": "Query trace terdistribusi, SLO, dan observabilitas produksi di Honeycomb.",
        "description": "Konektor MCP resmi Honeycomb untuk analisis latensi dan debugging sistem terdistribusi.",
        "oauth": {"provider_id": "honeycomb", "scopes": ["queries:read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.honeycomb.io/mcp)",
        "components": {"mcps": ["honeycomb"], "skills": []},
        "cli_hint": "dalang → F7 /market → Honeycomb → Enter / Ctrl+L",
    },
    {
        "id": "mcp-airtable",
        "name": "Airtable",
        "kind": "mcp",
        "category": "Cloud & Data",
        "author": "Airtable",
        "official": True,
        "popular": True,
        "icon": "AB",
        "accent": "#18bfff",
        "summary": "Baca skema base, cari record, dan perbarui tabel Airtable via MCP.",
        "description": "Konektor MCP resmi Airtable dengan OAuth 2.0 untuk pengelolaan data operasional.",
        "oauth": {"provider_id": "airtable", "scopes": ["data.records:read"], "flow": "OAuth 2.0 + PKCE (DCR)"},
        "transport": "HTTP (https://mcp.airtable.com/mcp)",
        "components": {"mcps": ["airtable"], "skills": []},
        "cli_hint": "dalang → F7 /market → Airtable → Enter / Ctrl+L",
    },
    {
        "id": "mcp-obsidian",
        "name": "Obsidian Vault",
        "kind": "mcp",
        "category": "Research",
        "author": "Community",
        "official": False,
        "popular": False,
        "icon": "OB",
        "accent": "#9b6bff",
        "summary": "Cari dan baca catatan Second Brain lokal langsung dari vault Obsidian Anda.",
        "description": "Menghubungkan folder vault Markdown lokal sehingga Dalang dapat mereferensikan catatan arsitektur dan riset pribadi.",
        "oauth": None,
        "transport": "Stdio (local vault path)",
        "components": {"mcps": ["obsidian"], "skills": []},
        "cli_hint": "dalang → F7 /market → Obsidian Vault → Enter",
    },
    {
        "id": "skill-google-workspace-oauth",
        "name": "Google Workspace OAuth Skill",
        "kind": "skill",
        "category": "Productivity",
        "author": "Dalang Official",
        "official": True,
        "popular": False,
        "icon": "SK",
        "accent": "#ecb062",
        "summary": "Template SKILL.md dengan frontmatter OAuth untuk membaca dokumen & Drive.",
        "description": "Menunjukkan cara mendefinisikan `oauth_provider`, `oauth_authorize_url`, `oauth_token_url`, dan `oauth_scopes` langsung pada frontmatter `SKILL.md`.",
        "oauth": {
            "provider_id": "google-workspace",
            "scopes": ["openid", "email", "drive.readonly"],
            "flow": "OAuth 2.0 + PKCE (SKILL.md frontmatter)",
        },
        "transport": "SKILL.md (~/.dalang/skills/)",
        "components": {"mcps": [], "skills": ["google-workspace-oauth"]},
        "cli_hint": "dalang → F9 /skills → Template: google-workspace-oauth",
    },
    {
        "id": "skill-rust-clean-code",
        "name": "Rust Idiomatic & Safety",
        "kind": "skill",
        "category": "Developer",
        "author": "Dalang Official",
        "official": True,
        "popular": True,
        "icon": "RS",
        "accent": "#d27248",
        "summary": "Pedoman Rust idiomatik: error handling bersih, zero-clippy, dan tes atomik.",
        "description": "Skill lokal/global untuk menegakkan standar kode Rust bebas `unwrap()` di path produksi, struktur modul rapi, dan verifikasi `cargo clippy -D warnings`.",
        "oauth": None,
        "transport": "SKILL.md (~/.dalang/skills/)",
        "components": {"mcps": [], "skills": ["rust-clean-code"]},
        "cli_hint": "dalang → F9 /skills → rust-clean-code",
    },
]

CURATED_BY_ID = {item["id"]: item for item in CURATED_CATALOG}

_RATE_LOCK = threading.Lock()
_RATE_BUCKETS: dict[str, list[float]] = {}
_OTP_EMAIL_LOCKS_GUARD = threading.Lock()
_OTP_EMAIL_LOCKS: dict[str, threading.Lock] = {}


def _otp_email_lock(email: str) -> threading.Lock:
    key = email.strip().lower()
    with _OTP_EMAIL_LOCKS_GUARD:
        if len(_OTP_EMAIL_LOCKS) > 2000:
            stale = [k for k, lk in _OTP_EMAIL_LOCKS.items() if not lk.locked()]
            for k in stale:
                _OTP_EMAIL_LOCKS.pop(k, None)
        lk = _OTP_EMAIL_LOCKS.get(key)
        if lk is None:
            lk = threading.Lock()
            _OTP_EMAIL_LOCKS[key] = lk
        return lk


def _check_rate_limit(key: str, limit: int = 25, window_secs: int = 60) -> bool:
    now = time.time()
    with _RATE_LOCK:
        if len(_RATE_BUCKETS) > 1000:
            stale = [
                k for k, ts_list in _RATE_BUCKETS.items()
                if not ts_list or (now - ts_list[-1] >= window_secs)
            ]
            for k in stale:
                _RATE_BUCKETS.pop(k, None)
        bucket = [ts for ts in _RATE_BUCKETS.get(key, []) if now - ts < window_secs]
        if len(bucket) >= limit:
            _RATE_BUCKETS[key] = bucket
            return False
        bucket.append(now)
        _RATE_BUCKETS[key] = bucket
        return True


def _hash_password(password: str, salt: bytes | None = None) -> str:
    salt = salt or secrets.token_bytes(16)
    dk = hashlib.scrypt(password.encode("utf-8"), salt=salt, n=16384, r=8, p=1, dklen=32)
    return f"scrypt${salt.hex()}${dk.hex()}"


def _verify_password(password: str, stored: str) -> bool:
    if not stored:
        return False
    parts = stored.split("$")
    if len(parts) != 3 or parts[0] != "scrypt":
        return False
    try:
        salt = bytes.fromhex(parts[1])
        expected = bytes.fromhex(parts[2])
    except ValueError:
        return False
    dk = hashlib.scrypt(password.encode("utf-8"), salt=salt, n=16384, r=8, p=1, dklen=32)
    return hmac.compare_digest(dk, expected)


def _hash_token(token: str) -> str:
    return hashlib.sha256(token.encode("utf-8")).hexdigest()


def _hash_otp(challenge_id: str, code: str) -> str:
    return hmac.new(challenge_id.encode("utf-8"), code.encode("utf-8"), hashlib.sha256).hexdigest()


def _pkce_challenge(verifier: str) -> str:
    digest = hashlib.sha256(verifier.encode("ascii")).digest()
    return base64.urlsafe_b64encode(digest).rstrip(b"=").decode("ascii")


def _format_duration_id(seconds: int) -> str:
    secs = max(60, int(seconds))
    hours, rem = divmod(secs, 3600)
    mins = (rem + 59) // 60
    if hours > 0 and mins > 0:
        return f"{hours} jam {mins} menit"
    if hours > 0:
        return f"{hours} jam"
    return f"{mins} menit"


def _safe_next_path(raw: str | None) -> str:
    if not raw or not raw.startswith("/") or raw.startswith("//") or "\\" in raw:
        return "/plugins"
    if any(ord(c) < 32 or ord(c) >= 127 for c in raw):
        return "/plugins"
    return raw[:120]


def send_otp_email_via_resend(to_email: str, code: str, purpose: str, display_name: str = "") -> None:
    if not RESEND_API_KEY:
        raise RuntimeError("Layanan email OTP (RESEND_API_KEY) belum dikonfigurasi di server.")

    action_label = {
        "register": "Pendaftaran Akun",
        "login": "Masuk ke Akun",
        "google": "Masuk dengan Google",
        "reset": "Reset Kata Sandi",
    }.get(purpose, "Verifikasi Akun")
    greeting = f"Halo {html.escape(display_name)}," if display_name else "Halo,"
    subject = f"{code} — Kode OTP {action_label} Dalang Harness"
    html_body = f"""
    <div style="font-family:'Plus Jakarta Sans',Arial,sans-serif;background:#0c0e13;color:#f3f5f8;padding:32px;border-radius:14px;max-width:520px;margin:0 auto;border:1px solid #262e3d;">
      <div style="font-size:13px;letter-spacing:0.12em;color:#ecb062;font-weight:700;margin-bottom:8px;">DALANG HARNESS</div>
      <h2 style="margin:0 0 12px;font-size:20px;color:#f3f5f8;">Kode Verifikasi {action_label}</h2>
      <p style="margin:0 0 18px;color:#b0bcce;line-height:1.6;">{greeting} gunakan kode 6 digit berikut untuk menyelesaikan proses {action_label.lower()} di <strong>dalangharness.web.id</strong>:</p>
      <div style="background:#141923;border:1px solid rgba(236,176,98,0.45);border-radius:12px;padding:18px;text-align:center;font-family:'JetBrains Mono',monospace;font-size:32px;letter-spacing:0.28em;font-weight:700;color:#ecb062;margin-bottom:18px;">
        {html.escape(code)}
      </div>
      <p style="margin:0 0 8px;font-size:13px;color:#b0bcce;">Kode berlaku selama <strong>10 menit</strong>. Maksimal <strong>5 kali percobaan</strong> (setelah 5 kali salah, akun terkunci otomatis selama 24 jam).</p>
      <p style="margin:0;font-size:12px;color:#768396;">Jika Anda tidak meminta kode ini, abaikan email ini dengan aman.</p>
    </div>
    """.strip()
    text_body = (
        f"Kode OTP {action_label} Dalang Harness: {code}\n"
        f"Berlaku 10 menit. Maksimal 5 kali percobaan (cooldown 24 jam jika gagal 5x).\n"
        f"Abaikan email ini jika bukan Anda yang meminta."
    )

    payload = json.dumps(
        {
            "from": RESEND_FROM,
            "to": [to_email],
            "subject": subject,
            "html": html_body,
            "text": text_body,
        }
    ).encode("utf-8")

    req = urllib.request.Request(
        "https://api.resend.com/emails",
        data=payload,
        headers={
            "Authorization": f"Bearer {RESEND_API_KEY}",
            "Content-Type": "application/json",
            "User-Agent": "DalangHarnessWeb/1.0",
        },
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            if resp.status < 200 or resp.status >= 300:
                raise RuntimeError(f"Resend menolak pengiriman email (HTTP {resp.status}).")
    except urllib.error.HTTPError as err:
        detail = err.read().decode("utf-8", errors="replace")[:240]
        print(f"[dalang-api] Resend HTTP {err.code}: {detail}")
        raise RuntimeError(f"Gagal mengirim email OTP via Resend (HTTP {err.code}).") from err
    except urllib.error.URLError as err:
        print(f"[dalang-api] Resend URL error: {err.reason}")
        raise RuntimeError("Gagal terhubung ke layanan email OTP.") from err


def exchange_google_code(code: str, verifier: str, redirect_uri: str) -> dict[str, Any]:
    form = urlencode(
        {
            "grant_type": "authorization_code",
            "code": code,
            "client_id": GOOGLE_CLIENT_ID,
            "client_secret": GOOGLE_CLIENT_SECRET,
            "redirect_uri": redirect_uri,
            "code_verifier": verifier,
        }
    ).encode("utf-8")
    req = urllib.request.Request(
        "https://oauth2.googleapis.com/token",
        data=form,
        headers={"Content-Type": "application/x-www-form-urlencoded", "Accept": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            tok = json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as err:
        detail = err.read().decode("utf-8", errors="replace")[:240]
        raise RuntimeError(f"Penukaran token Google gagal (HTTP {err.code}): {detail}") from err

    access_token = tok.get("access_token")
    if not access_token:
        raise RuntimeError("Token akses Google tidak ditemukan.")

    info_req = urllib.request.Request(
        "https://openidconnect.googleapis.com/v1/userinfo",
        headers={"Authorization": f"Bearer {access_token}", "Accept": "application/json"},
        method="GET",
    )
    with urllib.request.urlopen(info_req, timeout=15) as resp:
        return json.loads(resp.read().decode("utf-8"))


def init_db(db_path: str = DB_PATH) -> None:
    parent = os.path.dirname(os.path.abspath(db_path))
    if parent:
        os.makedirs(parent, exist_ok=True)
    conn = sqlite3.connect(db_path)
    try:
        conn.execute("PRAGMA journal_mode=WAL;")
        conn.execute("PRAGMA foreign_keys=ON;")
        conn.executescript(
            """
            CREATE TABLE IF NOT EXISTS users (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                email TEXT NOT NULL UNIQUE,
                password_hash TEXT NOT NULL,
                google_sub TEXT,
                email_verified INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS sessions (
                token_hash TEXT PRIMARY KEY,
                user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                created_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS otp_challenges (
                id TEXT PRIMARY KEY,
                purpose TEXT NOT NULL,
                email TEXT NOT NULL,
                name TEXT,
                password_hash TEXT,
                user_id INTEGER,
                code_hash TEXT NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0,
                last_sent_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS otp_lockouts (
                email TEXT PRIMARY KEY,
                failed_attempts INTEGER NOT NULL DEFAULT 0,
                locked_until INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS oauth_states (
                state_hash TEXT PRIMARY KEY,
                verifier TEXT NOT NULL,
                next_path TEXT NOT NULL,
                expires_at INTEGER NOT NULL,
                cli_port INTEGER,
                cli_state TEXT
            );

            CREATE TABLE IF NOT EXISTS cli_login_codes (
                code_hash TEXT PRIMARY KEY,
                user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                expires_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS user_plugins (
                user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                plugin_id TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                oauth_connected INTEGER NOT NULL DEFAULT 0,
                connected_account TEXT,
                installed_at INTEGER NOT NULL,
                PRIMARY KEY (user_id, plugin_id)
            );

            CREATE TABLE IF NOT EXISTS custom_plugins (
                id TEXT NOT NULL,
                user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                category TEXT NOT NULL,
                summary TEXT NOT NULL,
                transport TEXT NOT NULL,
                endpoint TEXT NOT NULL,
                oauth_provider TEXT,
                created_at INTEGER NOT NULL,
                PRIMARY KEY (user_id, id)
            );
            """
        )
        # Safe schema migration for existing DBs created before Google OAuth / OTP columns
        cols = {row[1] for row in conn.execute("PRAGMA table_info(users)")}
        if "google_sub" not in cols:
            conn.execute("ALTER TABLE users ADD COLUMN google_sub TEXT")
        if "email_verified" not in cols:
            conn.execute("ALTER TABLE users ADD COLUMN email_verified INTEGER NOT NULL DEFAULT 0")
        conn.execute("CREATE UNIQUE INDEX IF NOT EXISTS idx_users_google_sub ON users(google_sub) WHERE google_sub IS NOT NULL")
        oauth_cols = {row[1] for row in conn.execute("PRAGMA table_info(oauth_states)")}
        if "cli_port" not in oauth_cols:
            conn.execute("ALTER TABLE oauth_states ADD COLUMN cli_port INTEGER")
        if "cli_state" not in oauth_cols:
            conn.execute("ALTER TABLE oauth_states ADD COLUMN cli_state TEXT")
        conn.commit()
    finally:
        conn.close()
    try:
        os.chmod(db_path, 0o600)
    except OSError:
        pass


def open_db(db_path: str) -> sqlite3.Connection:
    conn = sqlite3.connect(db_path, timeout=10)
    conn.row_factory = sqlite3.Row
    conn.execute("PRAGMA foreign_keys=ON;")
    return conn


class DalangAPIHandler(BaseHTTPRequestHandler):
    db_path: str = DB_PATH
    otp_sender: Callable[[str, str, str, str], None] = staticmethod(send_otp_email_via_resend)
    google_exchanger: Callable[[str, str, str], dict[str, Any]] = staticmethod(exchange_google_code)

    def setup(self) -> None:
        self.request.settimeout(15)
        super().setup()

    def log_message(self, format: str, *args: Any) -> None:
        print(f"[dalang-api] {self.client_address[0]} {self.command} {self.path} :: {format % args}")

    def _client_ip(self) -> str:
        real_ip = self.headers.get("X-Real-IP", "").strip()
        if real_ip:
            return real_ip
        return self.client_address[0]

    def _is_https(self) -> bool:
        return self.headers.get("X-Forwarded-Proto", "").lower() == "https"

    def _public_origin(self) -> str:
        host = self.headers.get("Host", "").strip()
        if host:
            scheme = "https" if self._is_https() else "http"
            return f"{scheme}://{host}"
        return PUBLIC_BASE_URL

    def _google_enabled(self) -> bool:
        return bool(GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET)

    def _check_same_origin(self) -> bool:
        origin = self.headers.get("Origin")
        if not origin:
            return True
        host = self.headers.get("Host", "")
        parsed = urlparse(origin)
        expected_scheme = "https" if self._is_https() else "http"
        return parsed.scheme == expected_scheme and parsed.netloc == host

    def _read_json(self) -> dict[str, Any] | None:
        try:
            length = int(self.headers.get("Content-Length", "0"))
        except ValueError:
            self._send_json(400, {"error": "Header Content-Length tidak valid."})
            return None
        if length < 0 or length > MAX_BODY_BYTES:
            self._send_json(413, {"error": "Payload terlalu besar."})
            return None
        raw = self.rfile.read(length) if length > 0 else b"{}"
        try:
            data = json.loads(raw.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError):
            self._send_json(400, {"error": "Body JSON tidak valid."})
            return None
        if not isinstance(data, dict):
            self._send_json(400, {"error": "Payload harus berupa objek JSON."})
            return None
        return data

    def _send_json(
        self,
        status: int,
        payload: dict[str, Any],
        extra_headers: list[tuple[str, str]] | None = None,
    ) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Content-Security-Policy", "default-src 'none'; frame-ancestors 'none'")
        if extra_headers:
            for k, v in extra_headers:
                self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)

    def _send_redirect(self, location: str, extra_headers: list[tuple[str, str]] | None = None) -> None:
        self.send_response(302)
        self.send_header("Location", location)
        self.send_header("Cache-Control", "no-store")
        if extra_headers:
            for k, v in extra_headers:
                self.send_header(k, v)
        self.end_headers()

    def _cookie_header(self, token: str, max_age: int) -> tuple[str, str]:
        parts = [
            f"{SESSION_COOKIE}={token}",
            "Path=/",
            f"Max-Age={max_age}",
            "HttpOnly",
            "SameSite=Lax",
        ]
        if self._is_https():
            parts.append("Secure")
        return ("Set-Cookie", "; ".join(parts))

    def _session_token(self) -> str | None:
        auth_hdr = self.headers.get("Authorization", "").strip()
        if auth_hdr.lower().startswith("bearer "):
            tok = auth_hdr[7:].strip()
            if tok:
                return tok
        raw_cookie = self.headers.get("Cookie")
        if not raw_cookie:
            return None
        jar = cookies.SimpleCookie()
        try:
            jar.load(raw_cookie)
        except cookies.CookieError:
            return None
        morsel = jar.get(SESSION_COOKIE)
        return morsel.value if morsel and morsel.value else None

    def _current_user(self, conn: sqlite3.Connection) -> dict[str, Any] | None:
        token = self._session_token()
        if not token:
            return None
        now = int(time.time())
        row = conn.execute(
            """
            SELECT u.id, u.name, u.email, u.google_sub, u.created_at
            FROM sessions s
            JOIN users u ON u.id = s.user_id
            WHERE s.token_hash = ? AND s.expires_at > ?
            """,
            (_hash_token(token), now),
        ).fetchone()
        if not row:
            return None
        return {
            "id": row["id"],
            "name": row["name"],
            "email": row["email"],
            "google_linked": bool(row["google_sub"]),
            "created_at": row["created_at"],
        }

    def _create_session(self, conn: sqlite3.Connection, user_id: int) -> str:
        token = secrets.token_urlsafe(32)
        now = int(time.time())
        conn.execute("DELETE FROM sessions WHERE expires_at <= ?", (now,))
        conn.execute(
            "INSERT INTO sessions(token_hash, user_id, created_at, expires_at) VALUES (?, ?, ?, ?)",
            (_hash_token(token), user_id, now, now + SESSION_TTL_SECS),
        )
        return token

    def _get_lockout_state(self, conn: sqlite3.Connection, email: str, now: int) -> tuple[int, int]:
        """Returns (failed_attempts, locked_until). Resets expired lockouts automatically."""
        row = conn.execute(
            "SELECT failed_attempts, locked_until FROM otp_lockouts WHERE email = ?",
            (email,),
        ).fetchone()
        if not row:
            return 0, 0
        failed = int(row["failed_attempts"])
        locked_until = int(row["locked_until"])
        if locked_until > 0 and locked_until <= now:
            conn.execute(
                "UPDATE otp_lockouts SET failed_attempts = 0, locked_until = 0, updated_at = ? WHERE email = ?",
                (now, email),
            )
            return 0, 0
        return failed, locked_until

    def _issue_otp_challenge(
        self,
        conn: sqlite3.Connection,
        *,
        purpose: str,
        email: str,
        name: str | None = None,
        password_hash: str | None = None,
        user_id: int | None = None,
    ) -> dict[str, Any] | None:
        with _otp_email_lock(email):
            now = int(time.time())
            lock_key = f"reset:{email}" if purpose == "reset" else email
            failed, locked_until = self._get_lockout_state(conn, lock_key, now)
            if locked_until > now:
                rem = locked_until - now
                self._send_json(
                    429,
                    {
                        "error": f"Akun terkunci sementara selama 24 jam karena 5 kali percobaan OTP gagal. Coba lagi dalam {_format_duration_id(rem)}.",
                        "locked_until": locked_until,
                        "attempts_remaining": 0,
                    },
                )
                return None

            existing_ch = conn.execute(
                "SELECT last_sent_at FROM otp_challenges WHERE email = ? AND purpose = ? AND expires_at > ? ORDER BY last_sent_at DESC LIMIT 1",
                (email, purpose, now),
            ).fetchone()
            if existing_ch:
                wait = OTP_RESEND_COOLDOWN_SECS - (now - int(existing_ch["last_sent_at"]))
                if wait > 0:
                    self._send_json(429, {"error": f"Tunggu {wait} detik sebelum meminta kode OTP baru."})
                    return None

            code = f"{secrets.randbelow(1_000_000):06d}"
            challenge_id = secrets.token_urlsafe(24)

            try:
                self.otp_sender(email, code, purpose, name or "")
            except Exception as exc:
                self._send_json(502, {"error": str(exc)})
                return None

            conn.execute("DELETE FROM otp_challenges WHERE expires_at <= ? OR (email = ? AND purpose = ?)", (now, email, purpose))
            conn.execute(
                """
                INSERT INTO otp_challenges(
                    id, purpose, email, name, password_hash, user_id, code_hash, attempts, last_sent_at, expires_at, created_at
                ) VALUES (?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?)
                """,
                (
                    challenge_id,
                    purpose,
                    email,
                    name,
                    password_hash,
                    user_id,
                    _hash_otp(challenge_id, code),
                    now,
                    now + OTP_TTL_SECS,
                    now,
                ),
            )
            conn.commit()
            return {
                "otp_required": True,
                "challenge_id": challenge_id,
                "email": email,
                "purpose": purpose,
                "expires_in": OTP_TTL_SECS,
                "resend_cooldown": OTP_RESEND_COOLDOWN_SECS,
                "attempts_remaining": max(1, OTP_MAX_ATTEMPTS - failed),
            }

    def _merged_plugins(
        self, conn: sqlite3.Connection, user: dict[str, Any] | None
    ) -> list[dict[str, Any]]:
        user_states: dict[str, sqlite3.Row] = {}
        custom_rows: list[sqlite3.Row] = []
        if user:
            for r in conn.execute(
                "SELECT plugin_id, enabled, oauth_connected, connected_account, installed_at FROM user_plugins WHERE user_id = ?",
                (user["id"],),
            ):
                user_states[r["plugin_id"]] = r
            custom_rows = list(
                conn.execute(
                    "SELECT * FROM custom_plugins WHERE user_id = ? ORDER BY created_at DESC",
                    (user["id"],),
                )
            )

        items: list[dict[str, Any]] = []
        for base in CURATED_CATALOG:
            st = user_states.get(base["id"])
            entry = dict(base)
            entry["personal"] = False
            entry["installed"] = st is not None
            entry["enabled"] = bool(st["enabled"]) if st is not None else False
            entry["oauth_connected"] = bool(st["oauth_connected"]) if st is not None else False
            entry["connected_account"] = st["connected_account"] if st is not None else None
            items.append(entry)

        for r in custom_rows:
            st = user_states.get(r["id"])
            oauth_cfg = (
                {"provider_id": r["oauth_provider"], "scopes": ["read", "write"], "flow": "OAuth 2.0 + PKCE (Custom)"}
                if r["oauth_provider"]
                else None
            )
            items.append(
                {
                    "id": r["id"],
                    "name": r["name"],
                    "kind": r["kind"],
                    "category": r["category"],
                    "author": user["name"] if user else "Personal",
                    "official": False,
                    "popular": False,
                    "personal": True,
                    "icon": r["name"][:2].upper(),
                    "accent": "#ecb062",
                    "summary": r["summary"],
                    "description": f"Plugin pribadi di workspace Anda ({r['transport']} · {r['endpoint']}).",
                    "oauth": oauth_cfg,
                    "transport": f"{r['transport']} ({r['endpoint']})",
                    "endpoint": r["endpoint"],
                    "components": {
                        "mcps": [r["endpoint"]] if r["kind"] in ("mcp", "plugin") else [],
                        "skills": [r["id"]] if r["kind"] == "skill" else [],
                    },
                    "cli_hint": f"dalang → F7 /market → Ctrl+N (Custom: {r['name']})",
                    "installed": st is not None,
                    "enabled": bool(st["enabled"]) if st is not None else False,
                    "oauth_connected": bool(st["oauth_connected"]) if st is not None else False,
                    "connected_account": st["connected_account"] if st is not None else None,
                }
            )
        return items

    def _plugin_exists_for_user(
        self, conn: sqlite3.Connection, user_id: int, plugin_id: str
    ) -> tuple[bool, bool]:
        if plugin_id in CURATED_BY_ID:
            return True, CURATED_BY_ID[plugin_id]["oauth"] is not None
        row = conn.execute(
            "SELECT oauth_provider FROM custom_plugins WHERE user_id = ? AND id = ?",
            (user_id, plugin_id),
        ).fetchone()
        if row:
            return True, bool(row["oauth_provider"])
        return False, False

    def do_HEAD(self) -> None:
        parsed = urlparse(self.path)
        path = parsed.path.rstrip("/") or "/"
        if path == "/api/health":
            self.send_response(200)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            return
        self.send_response(404)
        self.end_headers()

    def do_GET(self) -> None:
        parsed = urlparse(self.path)
        path = parsed.path.rstrip("/") or "/"
        qs = parse_qs(parsed.query)

        if path == "/api/health":
            self._send_json(
                200,
                {
                    "ok": True,
                    "service": "dalang-web-api",
                    "google_oauth": self._google_enabled(),
                    "otp_enabled": bool(RESEND_API_KEY),
                },
            )
            return

        if path == "/api/auth/providers":
            self._send_json(200, {"google": self._google_enabled(), "otp": True})
            return

        conn = open_db(self.db_path)
        try:
            if path == "/api/auth/google/start":
                if not _check_rate_limit(f"google_start:{self._client_ip()}", limit=20, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                next_path = _safe_next_path((qs.get("next") or ["/plugins"])[0])
                cli_port_raw = (qs.get("cli_port") or [""])[0].strip()
                cli_state_raw = (qs.get("cli_state") or [""])[0].strip()
                cli_port: int | None = None
                cli_state: str | None = None
                if cli_port_raw or cli_state_raw:
                    try:
                        parsed_port = int(cli_port_raw)
                    except ValueError:
                        self._send_json(400, {"error": "Parameter login CLI tidak valid."})
                        return
                    if parsed_port < 1024 or parsed_port > 65535 or not CLI_STATE_RE.match(cli_state_raw):
                        self._send_json(400, {"error": "Parameter login CLI tidak valid."})
                        return
                    cli_port = parsed_port
                    cli_state = cli_state_raw
                if not self._google_enabled():
                    if cli_port is not None and cli_state is not None:
                        self._send_redirect(
                            f"http://127.0.0.1:{cli_port}/callback?error=google_not_configured&state={urllib.parse.quote(cli_state)}"
                        )
                        return
                    sep = "&" if "?" in next_path else "?"
                    self._send_redirect(f"{next_path}{sep}auth_error=google_not_configured")
                    return
                now = int(time.time())
                state = secrets.token_urlsafe(24)
                verifier = secrets.token_urlsafe(48)
                conn.execute("DELETE FROM oauth_states WHERE expires_at <= ?", (now,))
                conn.execute(
                    "INSERT INTO oauth_states(state_hash, verifier, next_path, expires_at, cli_port, cli_state) VALUES (?, ?, ?, ?, ?, ?)",
                    (_hash_token(state), verifier, next_path, now + OAUTH_STATE_TTL_SECS, cli_port, cli_state),
                )
                conn.commit()
                redirect_uri = GOOGLE_REDIRECT_URI or f"{self._public_origin()}/api/auth/google/callback"
                auth_url = "https://accounts.google.com/o/oauth2/v2/auth?" + urlencode(
                    {
                        "response_type": "code",
                        "client_id": GOOGLE_CLIENT_ID,
                        "redirect_uri": redirect_uri,
                        "scope": "openid email profile",
                        "state": state,
                        "code_challenge": _pkce_challenge(verifier),
                        "code_challenge_method": "S256",
                        "prompt": "select_account",
                    }
                )
                self._send_redirect(auth_url)
                return

            if path == "/api/auth/google/callback":
                err_param = (qs.get("error") or [""])[0]
                code = (qs.get("code") or [""])[0]
                state = (qs.get("state") or [""])[0]
                if err_param:
                    if state:
                        now = int(time.time())
                        row = conn.execute(
                            "SELECT next_path, expires_at, cli_port, cli_state FROM oauth_states WHERE state_hash = ?",
                            (_hash_token(state),),
                        ).fetchone()
                        conn.execute("DELETE FROM oauth_states WHERE state_hash = ?", (_hash_token(state),))
                        conn.commit()
                        if row and int(row["expires_at"]) > now:
                            if row["cli_port"] is not None and row["cli_state"]:
                                self._send_redirect(
                                    f"http://127.0.0.1:{int(row['cli_port'])}/callback?error={urllib.parse.quote(err_param)}&state={urllib.parse.quote(str(row['cli_state']))}"
                                )
                                return
                            next_path = _safe_next_path(row["next_path"])
                            sep = "&" if "?" in next_path else "?"
                            self._send_redirect(f"{next_path}{sep}auth_error={urllib.parse.quote(err_param)}")
                            return
                    self._send_redirect(f"/plugins?auth_error={urllib.parse.quote(err_param)}")
                    return
                if not code or not state:
                    self._send_redirect("/plugins?auth_error=invalid_callback")
                    return

                now = int(time.time())
                row = conn.execute(
                    "SELECT verifier, next_path, expires_at, cli_port, cli_state FROM oauth_states WHERE state_hash = ?",
                    (_hash_token(state),),
                ).fetchone()
                conn.execute("DELETE FROM oauth_states WHERE state_hash = ?", (_hash_token(state),))
                conn.commit()
                if not row or int(row["expires_at"]) <= now:
                    self._send_redirect("/plugins?auth_error=state_expired")
                    return

                next_path = _safe_next_path(row["next_path"])
                cli_port = int(row["cli_port"]) if row["cli_port"] is not None else None
                cli_state = str(row["cli_state"]) if row["cli_state"] else None

                def _fail_google_redirect(err_code: str) -> None:
                    if cli_port is not None and cli_state is not None:
                        self._send_redirect(
                            f"http://127.0.0.1:{cli_port}/callback?error={urllib.parse.quote(err_code)}&state={urllib.parse.quote(cli_state)}"
                        )
                    else:
                        sep = "&" if "?" in next_path else "?"
                        self._send_redirect(f"{next_path}{sep}auth_error={urllib.parse.quote(err_code)}")

                redirect_uri = GOOGLE_REDIRECT_URI or f"{self._public_origin()}/api/auth/google/callback"
                try:
                    profile = self.google_exchanger(code, row["verifier"], redirect_uri)
                except Exception as exc:
                    print(f"[dalang-api] google oauth exchange error: {exc}")
                    _fail_google_redirect("google_exchange_failed")
                    return

                sub = str(profile.get("sub", "")).strip()
                email = str(profile.get("email", "")).strip().lower()
                email_verified = bool(profile.get("email_verified", False))
                name = str(profile.get("name") or email.split("@")[0] or "Pengguna Google").strip()[:60]
                if not sub or not EMAIL_RE.match(email) or not email_verified:
                    _fail_google_redirect("google_email_unverified")
                    return

                user_row = conn.execute(
                    "SELECT id, name FROM users WHERE google_sub = ? OR email = ?",
                    (sub, email),
                ).fetchone()
                if user_row:
                    user_id = int(user_row["id"])
                    user_name = str(user_row["name"] or name)
                    conn.execute(
                        "UPDATE users SET google_sub = ?, email_verified = 1 WHERE id = ?",
                        (sub, user_id),
                    )
                else:
                    cur = conn.execute(
                        "INSERT INTO users(name, email, password_hash, google_sub, email_verified, created_at) VALUES (?, ?, '', ?, 1, ?)",
                        (name, email, sub, now),
                    )
                    user_id = int(cur.lastrowid)
                    user_name = name

                failed, locked_until = self._get_lockout_state(conn, email, now)
                if locked_until > now:
                    conn.commit()
                    _fail_google_redirect("otp_locked")
                    return

                if cli_port is not None and cli_state is not None:
                    cli_code = secrets.token_urlsafe(32)
                    conn.execute("DELETE FROM cli_login_codes WHERE expires_at <= ?", (now,))
                    conn.execute(
                        "INSERT INTO cli_login_codes(code_hash, user_id, expires_at) VALUES (?, ?, ?)",
                        (_hash_token(cli_code), user_id, now + CLI_CODE_TTL_SECS),
                    )
                    conn.commit()
                    self._send_redirect(
                        f"http://127.0.0.1:{cli_port}/callback?code={urllib.parse.quote(cli_code)}&state={urllib.parse.quote(cli_state)}"
                    )
                    return

                with _otp_email_lock(email):
                    now = int(time.time())
                    existing_gch = conn.execute(
                        "SELECT last_sent_at FROM otp_challenges WHERE email = ? AND purpose = 'google' AND expires_at > ? ORDER BY last_sent_at DESC LIMIT 1",
                        (email, now),
                    ).fetchone()
                    if existing_gch and (OTP_RESEND_COOLDOWN_SECS - (now - int(existing_gch["last_sent_at"]))) > 0:
                        conn.commit()
                        _fail_google_redirect("otp_cooldown")
                        return

                    otp_code = f"{secrets.randbelow(1_000_000):06d}"
                    challenge_id = secrets.token_urlsafe(24)
                    try:
                        self.otp_sender(email, otp_code, "google", user_name)
                    except Exception as exc:
                        print(f"[dalang-api] google otp send error: {exc}")
                        conn.commit()
                        sep = "&" if "?" in next_path else "?"
                        self._send_redirect(f"{next_path}{sep}auth_error=otp_send_failed")
                        return

                    conn.execute(
                        "DELETE FROM otp_challenges WHERE expires_at <= ? OR (email = ? AND purpose = 'google')",
                        (now, email),
                    )
                    conn.execute(
                        """
                        INSERT INTO otp_challenges(
                            id, purpose, email, name, password_hash, user_id, code_hash, attempts, last_sent_at, expires_at, created_at
                        ) VALUES (?, 'google', ?, ?, NULL, ?, ?, 0, ?, ?, ?)
                        """,
                        (
                            challenge_id,
                            email,
                            user_name,
                            user_id,
                            _hash_otp(challenge_id, otp_code),
                            now,
                            now + OTP_TTL_SECS,
                            now,
                        ),
                    )
                    conn.commit()
                sep = "&" if "?" in next_path else "?"
                self._send_redirect(f"{next_path}{sep}otp_challenge={urllib.parse.quote(challenge_id)}")
                return

            if path == "/api/auth/otp-challenge":
                if not _check_rate_limit(f"otp_get:{self._client_ip()}", limit=30, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                cid = (qs.get("id") or [""])[0].strip()
                now = int(time.time())
                ch = conn.execute(
                    "SELECT id, purpose, email, last_sent_at, expires_at FROM otp_challenges WHERE id = ?",
                    (cid,),
                ).fetchone()
                if not ch or int(ch["expires_at"]) <= now:
                    self._send_json(404, {"error": "Sesi OTP tidak ditemukan atau sudah kedaluwarsa."})
                    return
                lock_key = f"reset:{ch['email']}" if ch["purpose"] == "reset" else ch["email"]
                failed, locked_until = self._get_lockout_state(conn, lock_key, now)
                conn.commit()
                if locked_until > now:
                    rem = locked_until - now
                    self._send_json(
                        429,
                        {
                            "error": f"Akun terkunci sementara selama 24 jam karena 5 kali percobaan OTP gagal. Coba lagi dalam {_format_duration_id(rem)}.",
                            "locked_until": locked_until,
                            "attempts_remaining": 0,
                        },
                    )
                    return
                resend_wait = max(0, OTP_RESEND_COOLDOWN_SECS - (now - int(ch["last_sent_at"])))
                self._send_json(
                    200,
                    {
                        "challenge_id": ch["id"],
                        "email": ch["email"],
                        "purpose": ch["purpose"],
                        "attempts_remaining": max(1, OTP_MAX_ATTEMPTS - failed),
                        "resend_cooldown": resend_wait,
                    },
                )
                return

            user = self._current_user(conn)

            if path == "/api/auth/me":
                installed_count = 0
                if user:
                    installed_count = conn.execute(
                        "SELECT COUNT(*) FROM user_plugins WHERE user_id = ?",
                        (user["id"],),
                    ).fetchone()[0]
                self._send_json(
                    200,
                    {
                        "user": user,
                        "installed_count": installed_count,
                        "google_enabled": self._google_enabled(),
                    },
                )
                return

            if path == "/api/plugins":
                items = self._merged_plugins(conn, user)
                self._send_json(200, {"user": user, "plugins": items})
                return

            if path == "/api/plugins/export":
                if not user:
                    self._send_json(401, {"error": "Silakan masuk terlebih dahulu."})
                    return
                items = [p for p in self._merged_plugins(conn, user) if p["installed"] and p["enabled"]]
                export_obj = {
                    "schema": "dalang.workspace.plugins.v1",
                    "account": user["email"],
                    "exported_at": int(time.time()),
                    "plugins": [
                        {
                            "id": p["id"],
                            "name": p["name"],
                            "kind": p["kind"],
                            "personal": bool(p.get("personal", False)),
                            "transport": p["transport"],
                            "endpoint": p.get("endpoint"),
                            "summary": p.get("summary", ""),
                            "oauth_provider": p["oauth"]["provider_id"] if p.get("oauth") else None,
                            "oauth_connected": p["oauth_connected"],
                        }
                        for p in items
                    ],
                }
                self._send_json(200, export_obj)
                return

            self._send_json(404, {"error": "Endpoint tidak ditemukan."})
        finally:
            conn.close()

    def do_POST(self) -> None:
        if not self._check_same_origin():
            self._send_json(403, {"error": "Origin tidak diizinkan."})
            return

        parsed = urlparse(self.path)
        path = parsed.path.rstrip("/") or "/"
        data = self._read_json()
        if data is None:
            return

        conn = open_db(self.db_path)
        try:
            if path == "/api/auth/register":
                if not _check_rate_limit(f"auth:{self._client_ip()}", limit=25, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak percobaan. Coba lagi sebentar."})
                    return
                name = str(data.get("name", "")).strip()
                email = str(data.get("email", "")).strip().lower()
                password = str(data.get("password", ""))
                if len(name) < 2 or len(name) > 60:
                    self._send_json(400, {"error": "Nama harus 2–60 karakter."})
                    return
                if not EMAIL_RE.match(email) or len(email) > 120:
                    self._send_json(400, {"error": "Format email tidak valid."})
                    return
                if len(password) < 8 or len(password) > 128:
                    self._send_json(400, {"error": "Kata sandi minimal 8 karakter."})
                    return
                existing = conn.execute("SELECT id FROM users WHERE email = ?", (email,)).fetchone()
                if existing:
                    self._send_json(409, {"error": "Email sudah terdaftar. Silakan masuk."})
                    return
                pw_hash = _hash_password(password)
                result = self._issue_otp_challenge(
                    conn,
                    purpose="register",
                    email=email,
                    name=name,
                    password_hash=pw_hash,
                )
                if result is not None:
                    self._send_json(200, result)
                return

            if path == "/api/auth/login":
                if not _check_rate_limit(f"auth:{self._client_ip()}", limit=25, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak percobaan login. Coba lagi nanti."})
                    return
                email = str(data.get("email", "")).strip().lower()
                password = str(data.get("password", ""))
                row = conn.execute(
                    "SELECT id, name, email, password_hash, google_sub FROM users WHERE email = ?",
                    (email,),
                ).fetchone()
                if not row:
                    self._send_json(401, {"error": "Email atau kata sandi salah."})
                    return
                if not row["password_hash"] and row["google_sub"]:
                    self._send_json(401, {"error": "Akun ini terdaftar lewat Google. Gunakan tombol Lanjutkan dengan Google."})
                    return
                if not _verify_password(password, row["password_hash"]):
                    self._send_json(401, {"error": "Email atau kata sandi salah."})
                    return
                result = self._issue_otp_challenge(
                    conn,
                    purpose="login",
                    email=row["email"],
                    name=row["name"],
                    user_id=int(row["id"]),
                )
                if result is not None:
                    self._send_json(200, result)
                return

            if path == "/api/auth/verify-otp":
                if not _check_rate_limit(f"otp_verify:{self._client_ip()}", limit=25, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                challenge_id = str(data.get("challenge_id", "")).strip()
                code = str(data.get("code", "")).strip()
                if not challenge_id or not OTP_CODE_RE.match(code):
                    self._send_json(400, {"error": "Kode OTP harus berupa 6 digit angka."})
                    return

                now = int(time.time())
                conn.execute("BEGIN IMMEDIATE")
                ch = conn.execute("SELECT * FROM otp_challenges WHERE id = ?", (challenge_id,)).fetchone()
                if not ch or ch["purpose"] == "reset":
                    conn.rollback()
                    self._send_json(400, {"error": "Sesi OTP tidak ditemukan atau sudah berakhir. Silakan minta kode baru."})
                    return

                email = ch["email"]
                failed, locked_until = self._get_lockout_state(conn, email, now)
                if locked_until > now:
                    conn.rollback()
                    rem = locked_until - now
                    self._send_json(
                        429,
                        {
                            "error": f"Akun terkunci sementara selama 24 jam karena 5 kali percobaan OTP gagal. Coba lagi dalam {_format_duration_id(rem)}.",
                            "locked_until": locked_until,
                            "attempts_remaining": 0,
                        },
                    )
                    return

                if int(ch["expires_at"]) <= now:
                    conn.execute("DELETE FROM otp_challenges WHERE id = ?", (challenge_id,))
                    conn.commit()
                    self._send_json(400, {"error": "Kode OTP sudah kedaluwarsa. Silakan kirim ulang kode."})
                    return

                expected_hash = ch["code_hash"]
                if not hmac.compare_digest(_hash_otp(challenge_id, code), expected_hash):
                    conn.execute(
                        """
                        INSERT INTO otp_lockouts(email, failed_attempts, locked_until, updated_at)
                        VALUES (?, 1, 0, ?)
                        ON CONFLICT(email) DO UPDATE SET
                            failed_attempts = CASE
                                WHEN otp_lockouts.locked_until > ? THEN otp_lockouts.failed_attempts
                                ELSE otp_lockouts.failed_attempts + 1
                            END,
                            locked_until = CASE
                                WHEN otp_lockouts.locked_until > ? THEN otp_lockouts.locked_until
                                WHEN otp_lockouts.failed_attempts + 1 >= ? THEN ?
                                ELSE 0
                            END,
                            updated_at = excluded.updated_at
                        """,
                        (email, now, now, now, OTP_MAX_ATTEMPTS, now + OTP_LOCKOUT_SECS),
                    )
                    row_lock = conn.execute(
                        "SELECT failed_attempts, locked_until FROM otp_lockouts WHERE email = ?",
                        (email,),
                    ).fetchone()
                    new_failed = int(row_lock["failed_attempts"]) if row_lock else (failed + 1)
                    new_locked_until = int(row_lock["locked_until"]) if row_lock else 0
                    conn.execute("UPDATE otp_challenges SET attempts = attempts + 1 WHERE id = ?", (challenge_id,))
                    if new_locked_until > now:
                        conn.execute("DELETE FROM otp_challenges WHERE email = ?", (email,))
                        conn.commit()
                        self._send_json(
                            429,
                            {
                                "error": "Kode OTP salah 5 kali. Demi keamanan, akun terkunci selama 24 jam.",
                                "locked_until": new_locked_until,
                                "attempts_remaining": 0,
                            },
                        )
                        return
                    conn.commit()
                    remaining = max(0, OTP_MAX_ATTEMPTS - new_failed)
                    self._send_json(
                        400,
                        {
                            "error": f"Kode OTP salah. Sisa percobaan: {remaining} dari {OTP_MAX_ATTEMPTS} sebelum cooldown 24 jam.",
                            "attempts_remaining": remaining,
                        },
                    )
                    return

                # OTP valid -> clear lockout & consume challenge atomically
                del_cur = conn.execute("DELETE FROM otp_challenges WHERE id = ?", (challenge_id,))
                if del_cur.rowcount != 1:
                    conn.rollback()
                    self._send_json(400, {"error": "Sesi OTP sudah digunakan."})
                    return
                conn.execute(
                    "INSERT INTO otp_lockouts(email, failed_attempts, locked_until, updated_at) VALUES (?, 0, 0, ?) "
                    "ON CONFLICT(email) DO UPDATE SET failed_attempts = 0, locked_until = 0, updated_at = excluded.updated_at",
                    (email, now),
                )

                if ch["purpose"] == "register":
                    try:
                        cur = conn.execute(
                            "INSERT INTO users(name, email, password_hash, email_verified, created_at) VALUES (?, ?, ?, 1, ?)",
                            (ch["name"], email, ch["password_hash"], now),
                        )
                        user_id = int(cur.lastrowid)
                    except sqlite3.IntegrityError:
                        conn.commit()
                        self._send_json(409, {"error": "Email sudah terdaftar. Silakan masuk."})
                        return
                    user_obj = {"id": user_id, "name": ch["name"], "email": email, "google_linked": False, "created_at": now}
                    status_code = 201
                else:
                    u = conn.execute(
                        "SELECT id, name, email, google_sub, created_at FROM users WHERE id = ?",
                        (ch["user_id"],),
                    ).fetchone()
                    if not u:
                        conn.commit()
                        self._send_json(404, {"error": "Akun tidak ditemukan."})
                        return
                    conn.execute("UPDATE users SET email_verified = 1 WHERE id = ?", (u["id"],))
                    user_id = int(u["id"])
                    user_obj = {
                        "id": user_id,
                        "name": u["name"],
                        "email": u["email"],
                        "google_linked": bool(u["google_sub"]),
                        "created_at": u["created_at"],
                    }
                    status_code = 200

                token = self._create_session(conn, user_id)
                conn.commit()
                self._send_json(
                    status_code,
                    {"user": user_obj},
                    extra_headers=[self._cookie_header(token, SESSION_TTL_SECS)],
                )
                return

            if path == "/api/auth/resend-otp":
                if not _check_rate_limit(f"otp_resend:{self._client_ip()}", limit=15, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                challenge_id = str(data.get("challenge_id", "")).strip()
                ch_peek = conn.execute("SELECT email FROM otp_challenges WHERE id = ?", (challenge_id,)).fetchone()
                if not ch_peek:
                    self._send_json(400, {"error": "Sesi OTP tidak ditemukan. Ulangi proses masuk/daftar."})
                    return
                with _otp_email_lock(ch_peek["email"]):
                    ch = conn.execute("SELECT * FROM otp_challenges WHERE id = ?", (challenge_id,)).fetchone()
                    if not ch:
                        self._send_json(400, {"error": "Sesi OTP tidak ditemukan. Ulangi proses masuk/daftar."})
                        return
                    now = int(time.time())
                    if int(ch["expires_at"]) <= now:
                        conn.execute("DELETE FROM otp_challenges WHERE id = ?", (challenge_id,))
                        conn.commit()
                        self._send_json(400, {"error": "Sesi OTP sudah kedaluwarsa. Ulangi proses masuk/daftar."})
                        return
                    lock_key = f"reset:{ch['email']}" if ch["purpose"] == "reset" else ch["email"]
                    failed, locked_until = self._get_lockout_state(conn, lock_key, now)
                    if locked_until > now:
                        rem = locked_until - now
                        self._send_json(
                            429,
                            {
                                "error": f"Akun sedang dalam cooldown 24 jam. Coba lagi dalam {_format_duration_id(rem)}.",
                                "locked_until": locked_until,
                                "attempts_remaining": 0,
                            },
                        )
                        return
                    wait = OTP_RESEND_COOLDOWN_SECS - (now - int(ch["last_sent_at"]))
                    if wait > 0:
                        self._send_json(429, {"error": f"Tunggu {wait} detik sebelum mengirim ulang kode OTP."})
                        return
                    code = f"{secrets.randbelow(1_000_000):06d}"
                    try:
                        self.otp_sender(ch["email"], code, ch["purpose"], ch["name"] or "")
                    except Exception as exc:
                        self._send_json(502, {"error": str(exc)})
                        return
                    conn.execute(
                        "UPDATE otp_challenges SET code_hash = ?, last_sent_at = ?, expires_at = ? WHERE id = ?",
                        (_hash_otp(challenge_id, code), now, now + OTP_TTL_SECS, challenge_id),
                    )
                    conn.commit()
                self._send_json(
                    200,
                    {
                        "ok": True,
                        "resend_cooldown": OTP_RESEND_COOLDOWN_SECS,
                        "attempts_remaining": max(1, OTP_MAX_ATTEMPTS - failed),
                    },
                )
                return

            if path == "/api/auth/logout":
                token = self._session_token()
                if token:
                    conn.execute("DELETE FROM sessions WHERE token_hash = ?", (_hash_token(token),))
                    conn.commit()
                self._send_json(200, {"ok": True}, extra_headers=[self._cookie_header("", 0)])
                return

            if path == "/api/auth/forgot-password":
                if not _check_rate_limit(f"auth:{self._client_ip()}", limit=15, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                email = str(data.get("email", "")).strip().lower()
                if not EMAIL_RE.match(email):
                    self._send_json(400, {"error": "Format email tidak valid."})
                    return
                row = conn.execute(
                    "SELECT id, name, email FROM users WHERE email = ?",
                    (email,),
                ).fetchone()
                if not row:
                    self._send_json(404, {"error": "Email tidak terdaftar di Dalang Harness."})
                    return
                result = self._issue_otp_challenge(
                    conn,
                    purpose="reset",
                    email=row["email"],
                    name=row["name"],
                    user_id=int(row["id"]),
                )
                if result is not None:
                    self._send_json(200, result)
                return

            if path == "/api/auth/reset-password":
                if not _check_rate_limit(f"otp_reset:{self._client_ip()}", limit=25, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                challenge_id = str(data.get("challenge_id", "")).strip()
                code = str(data.get("code", "")).strip()
                new_password = str(data.get("new_password", ""))
                if not challenge_id or not OTP_CODE_RE.match(code):
                    self._send_json(400, {"error": "Kode OTP harus berupa 6 digit angka."})
                    return
                if len(new_password) < 8 or len(new_password) > 128:
                    self._send_json(400, {"error": "Kata sandi baru minimal 8 karakter."})
                    return

                now = int(time.time())
                conn.execute("BEGIN IMMEDIATE")
                ch = conn.execute(
                    "SELECT * FROM otp_challenges WHERE id = ? AND purpose = 'reset'",
                    (challenge_id,),
                ).fetchone()
                if not ch:
                    conn.rollback()
                    self._send_json(400, {"error": "Sesi reset kata sandi tidak ditemukan atau sudah berakhir."})
                    return

                email = ch["email"]
                lock_key = f"reset:{email}"
                failed, locked_until = self._get_lockout_state(conn, lock_key, now)
                if locked_until > now:
                    conn.rollback()
                    rem = locked_until - now
                    self._send_json(
                        429,
                        {
                            "error": f"Permintaan reset kata sandi terkunci sementara selama 24 jam karena 5 kali percobaan OTP gagal. Coba lagi dalam {_format_duration_id(rem)}.",
                            "locked_until": locked_until,
                            "attempts_remaining": 0,
                        },
                    )
                    return

                if int(ch["expires_at"]) <= now:
                    conn.execute("DELETE FROM otp_challenges WHERE id = ?", (challenge_id,))
                    conn.commit()
                    self._send_json(400, {"error": "Kode OTP sudah kedaluwarsa. Silakan minta ulang."})
                    return

                if not hmac.compare_digest(_hash_otp(challenge_id, code), ch["code_hash"]):
                    conn.execute(
                        """
                        INSERT INTO otp_lockouts(email, failed_attempts, locked_until, updated_at)
                        VALUES (?, 1, 0, ?)
                        ON CONFLICT(email) DO UPDATE SET
                            failed_attempts = CASE
                                WHEN otp_lockouts.locked_until > ? THEN otp_lockouts.failed_attempts
                                ELSE otp_lockouts.failed_attempts + 1
                            END,
                            locked_until = CASE
                                WHEN otp_lockouts.locked_until > ? THEN otp_lockouts.locked_until
                                WHEN otp_lockouts.failed_attempts + 1 >= ? THEN ?
                                ELSE 0
                            END,
                            updated_at = excluded.updated_at
                        """,
                        (lock_key, now, now, now, OTP_MAX_ATTEMPTS, now + OTP_LOCKOUT_SECS),
                    )
                    row_lock = conn.execute(
                        "SELECT failed_attempts, locked_until FROM otp_lockouts WHERE email = ?",
                        (lock_key,),
                    ).fetchone()
                    new_failed = int(row_lock["failed_attempts"]) if row_lock else (failed + 1)
                    new_locked_until = int(row_lock["locked_until"]) if row_lock else 0
                    if new_locked_until > now:
                        conn.execute("DELETE FROM otp_challenges WHERE id = ?", (challenge_id,))
                        conn.commit()
                        self._send_json(
                            429,
                            {
                                "error": "Kode OTP salah 5 kali. Demi keamanan, reset kata sandi terkunci selama 24 jam.",
                                "locked_until": new_locked_until,
                                "attempts_remaining": 0,
                            },
                        )
                        return
                    conn.commit()
                    remaining = max(0, OTP_MAX_ATTEMPTS - new_failed)
                    self._send_json(
                        400,
                        {
                            "error": f"Kode OTP salah. Sisa percobaan: {remaining} dari {OTP_MAX_ATTEMPTS} sebelum cooldown 24 jam.",
                            "attempts_remaining": remaining,
                        },
                    )
                    return

                del_cur = conn.execute("DELETE FROM otp_challenges WHERE id = ?", (challenge_id,))
                if del_cur.rowcount != 1:
                    conn.rollback()
                    self._send_json(400, {"error": "Sesi reset kata sandi sudah digunakan."})
                    return
                new_hash = _hash_password(new_password)
                conn.execute(
                    "UPDATE users SET password_hash = ?, email_verified = 1 WHERE id = ?",
                    (new_hash, ch["user_id"]),
                )
                conn.execute("DELETE FROM sessions WHERE user_id = ?", (ch["user_id"],))
                conn.execute(
                    "INSERT INTO otp_lockouts(email, failed_attempts, locked_until, updated_at) VALUES (?, 0, 0, ?) "
                    "ON CONFLICT(email) DO UPDATE SET failed_attempts = 0, locked_until = 0, updated_at = excluded.updated_at",
                    (lock_key, now),
                )
                u = conn.execute(
                    "SELECT id, name, email, google_sub, created_at FROM users WHERE id = ?",
                    (ch["user_id"],),
                ).fetchone()
                if not u:
                    conn.commit()
                    self._send_json(404, {"error": "Akun tidak ditemukan."})
                    return
                token = self._create_session(conn, int(u["id"]))
                conn.commit()
                self._send_json(
                    200,
                    {
                        "user": {
                            "id": u["id"],
                            "name": u["name"],
                            "email": u["email"],
                            "google_linked": bool(u["google_sub"]),
                            "created_at": u["created_at"],
                        }
                    },
                    extra_headers=[self._cookie_header(token, SESSION_TTL_SECS)],
                )
                return

            if path == "/api/auth/cli-exchange":
                if not _check_rate_limit(f"cli_exch:{self._client_ip()}", limit=20, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                code = str(data.get("code", "")).strip()
                if not code:
                    self._send_json(400, {"error": "Kode login CLI wajib diisi."})
                    return
                now = int(time.time())
                code_hash = _hash_token(code)
                conn.execute("BEGIN IMMEDIATE")
                row = conn.execute(
                    "SELECT user_id, expires_at FROM cli_login_codes WHERE code_hash = ?",
                    (code_hash,),
                ).fetchone()
                if not row:
                    conn.rollback()
                    self._send_json(400, {"error": "Kode login CLI tidak valid atau sudah digunakan."})
                    return
                del_cur = conn.execute("DELETE FROM cli_login_codes WHERE code_hash = ?", (code_hash,))
                if del_cur.rowcount != 1:
                    conn.rollback()
                    self._send_json(400, {"error": "Kode login CLI sudah digunakan."})
                    return
                if int(row["expires_at"]) <= now:
                    conn.commit()
                    self._send_json(400, {"error": "Kode login CLI sudah kedaluwarsa."})
                    return
                u = conn.execute(
                    "SELECT id, name, email, google_sub, created_at FROM users WHERE id = ?",
                    (row["user_id"],),
                ).fetchone()
                if not u or not u["google_sub"]:
                    conn.commit()
                    self._send_json(403, {"error": "Akun belum terhubung dengan Google."})
                    return
                token = self._create_session(conn, int(u["id"]))
                conn.commit()
                self._send_json(
                    200,
                    {
                        "token": token,
                        "user": {
                            "id": u["id"],
                            "name": u["name"],
                            "email": u["email"],
                            "google_linked": True,
                            "created_at": u["created_at"],
                        },
                    },
                )
                return

            user = self._current_user(conn)
            if not user:
                self._send_json(401, {"error": "Silakan masuk terlebih dahulu untuk mengelola plugin."})
                return

            if path == "/api/auth/cli-token":
                if not _check_rate_limit(f"cli_token:{self._client_ip()}", limit=15, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                token = self._create_session(conn, user["id"])
                conn.commit()
                self._send_json(
                    200,
                    {
                        "token": token,
                        "login_command": f"dalang --login-web --web-token {token}",
                        "sync_command": "dalang --sync-plugins",
                    },
                )
                return

            if path == "/api/auth/profile":
                if not _check_rate_limit(f"profile:{self._client_ip()}", limit=15, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                new_name = str(data.get("name", "")).strip()
                current_pw = str(data.get("current_password", ""))
                new_pw = str(data.get("new_password", ""))
                if new_name:
                    if len(new_name) < 2 or len(new_name) > 60:
                        self._send_json(400, {"error": "Nama harus 2–60 karakter."})
                        return
                    conn.execute("UPDATE users SET name = ? WHERE id = ?", (new_name, user["id"]))
                if new_pw:
                    if len(new_pw) < 8 or len(new_pw) > 128:
                        self._send_json(400, {"error": "Kata sandi baru minimal 8 karakter."})
                        return
                    pw_row = conn.execute("SELECT password_hash FROM users WHERE id = ?", (user["id"],)).fetchone()
                    if pw_row and pw_row["password_hash"]:
                        if not _verify_password(current_pw, pw_row["password_hash"]):
                            self._send_json(401, {"error": "Kata sandi saat ini tidak cocok."})
                            return
                    conn.execute("UPDATE users SET password_hash = ? WHERE id = ?", (_hash_password(new_pw), user["id"]))
                    cur_tok = self._session_token()
                    if cur_tok:
                        conn.execute(
                            "DELETE FROM sessions WHERE user_id = ? AND token_hash != ?",
                            (user["id"], _hash_token(cur_tok)),
                        )
                    else:
                        conn.execute("DELETE FROM sessions WHERE user_id = ?", (user["id"],))
                conn.commit()
                updated = conn.execute(
                    "SELECT id, name, email, google_sub, created_at FROM users WHERE id = ?",
                    (user["id"],),
                ).fetchone()
                self._send_json(
                    200,
                    {
                        "user": {
                            "id": updated["id"],
                            "name": updated["name"],
                            "email": updated["email"],
                            "google_linked": bool(updated["google_sub"]),
                            "created_at": updated["created_at"],
                        }
                    },
                )
                return

            if path == "/api/plugins/install":
                plugin_id = str(data.get("plugin_id", "")).strip()
                exists, _ = self._plugin_exists_for_user(conn, user["id"], plugin_id)
                if not exists:
                    self._send_json(404, {"error": "Plugin tidak ditemukan."})
                    return
                conn.execute(
                    """
                    INSERT INTO user_plugins(user_id, plugin_id, enabled, oauth_connected, connected_account, installed_at)
                    VALUES (?, ?, 1, 0, NULL, ?)
                    ON CONFLICT(user_id, plugin_id) DO UPDATE SET enabled = 1
                    """,
                    (user["id"], plugin_id, int(time.time())),
                )
                conn.commit()
                self._send_json(200, {"ok": True, "plugin_id": plugin_id, "installed": True, "enabled": True})
                return

            if path == "/api/plugins/toggle":
                plugin_id = str(data.get("plugin_id", "")).strip()
                enabled = 1 if bool(data.get("enabled", True)) else 0
                cur = conn.execute(
                    "UPDATE user_plugins SET enabled = ? WHERE user_id = ? AND plugin_id = ?",
                    (enabled, user["id"], plugin_id),
                )
                if cur.rowcount == 0:
                    self._send_json(404, {"error": "Plugin belum terpasang di akun Anda."})
                    return
                conn.commit()
                self._send_json(200, {"ok": True, "plugin_id": plugin_id, "enabled": bool(enabled)})
                return

            if path == "/api/plugins/connect":
                plugin_id = str(data.get("plugin_id", "")).strip()
                exists, supports_oauth = self._plugin_exists_for_user(conn, user["id"], plugin_id)
                if not exists:
                    self._send_json(404, {"error": "Plugin tidak ditemukan."})
                    return
                if not supports_oauth:
                    self._send_json(400, {"error": "Plugin ini tidak menggunakan koneksi OAuth."})
                    return
                account_label = str(data.get("account_label") or user["email"]).strip()[:80]
                now = int(time.time())
                conn.execute(
                    """
                    INSERT INTO user_plugins(user_id, plugin_id, enabled, oauth_connected, connected_account, installed_at)
                    VALUES (?, ?, 1, 1, ?, ?)
                    ON CONFLICT(user_id, plugin_id) DO UPDATE SET
                        enabled = 1,
                        oauth_connected = 1,
                        connected_account = excluded.connected_account
                    """,
                    (user["id"], plugin_id, account_label, now),
                )
                conn.commit()
                self._send_json(
                    200,
                    {
                        "ok": True,
                        "plugin_id": plugin_id,
                        "installed": True,
                        "enabled": True,
                        "oauth_connected": True,
                        "connected_account": account_label,
                    },
                )
                return

            if path == "/api/plugins/disconnect":
                plugin_id = str(data.get("plugin_id", "")).strip()
                conn.execute(
                    "UPDATE user_plugins SET oauth_connected = 0, connected_account = NULL WHERE user_id = ? AND plugin_id = ?",
                    (user["id"], plugin_id),
                )
                conn.commit()
                self._send_json(200, {"ok": True, "plugin_id": plugin_id, "oauth_connected": False})
                return

            if path == "/api/plugins/custom":
                if not _check_rate_limit(f"plugin_custom:{self._client_ip()}", limit=20, window_secs=60):
                    self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                    return
                name = str(data.get("name", "")).strip()
                kind = str(data.get("kind", "mcp")).strip().lower()
                category = str(data.get("category", "Developer")).strip()[:40] or "Developer"
                summary = str(data.get("summary", "")).strip()
                transport = str(data.get("transport", "HTTP")).strip()[:20] or "HTTP"
                endpoint = str(data.get("endpoint", "")).strip()
                oauth_provider = str(data.get("oauth_provider", "")).strip().lower() or None

                if len(name) < 2 or len(name) > 60:
                    self._send_json(400, {"error": "Nama plugin harus 2–60 karakter."})
                    return
                if kind not in ("mcp", "plugin", "skill"):
                    self._send_json(400, {"error": "Tipe harus salah satu dari: mcp, plugin, skill."})
                    return
                if transport not in ("HTTP", "Stdio", "SKILL.md"):
                    self._send_json(400, {"error": "Transport harus salah satu dari: HTTP, Stdio, SKILL.md."})
                    return
                if len(summary) < 4 or len(summary) > 180:
                    self._send_json(400, {"error": "Ringkasan harus 4–180 karakter."})
                    return
                if len(endpoint) < 2 or len(endpoint) > 200:
                    self._send_json(400, {"error": "Endpoint / perintah tidak boleh kosong."})
                    return
                if transport == "HTTP":
                    ep_parsed = urlparse(endpoint)
                    if ep_parsed.scheme not in ("http", "https") or not ep_parsed.netloc:
                        self._send_json(400, {"error": "Endpoint HTTP harus berupa URL http:// atau https:// yang valid."})
                        return
                if oauth_provider and not SLUG_RE.match(oauth_provider):
                    self._send_json(400, {"error": "Provider OAuth hanya boleh huruf kecil, angka, '-', '_'."})
                    return

                slug_base = re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")[:32] or "custom"
                plugin_id = f"custom-{slug_base}-{secrets.token_hex(2)}"
                now = int(time.time())
                conn.execute(
                    """
                    INSERT INTO custom_plugins(id, user_id, name, kind, category, summary, transport, endpoint, oauth_provider, created_at)
                    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                    """,
                    (plugin_id, user["id"], name, kind, category, summary, transport, endpoint, oauth_provider, now),
                )
                conn.execute(
                    """
                    INSERT INTO user_plugins(user_id, plugin_id, enabled, oauth_connected, connected_account, installed_at)
                    VALUES (?, ?, 1, 0, NULL, ?)
                    """,
                    (user["id"], plugin_id, now),
                )
                conn.commit()
                self._send_json(201, {"ok": True, "plugin_id": plugin_id})
                return

            self._send_json(404, {"error": "Endpoint tidak ditemukan."})
        finally:
            conn.close()

    def do_DELETE(self) -> None:
        if not self._check_same_origin():
            self._send_json(403, {"error": "Origin tidak diizinkan."})
            return

        parsed = urlparse(self.path)
        path = parsed.path.rstrip("/")

        if path == "/api/auth/account":
            if not _check_rate_limit(f"account_del:{self._client_ip()}", limit=10, window_secs=60):
                self._send_json(429, {"error": "Terlalu banyak permintaan. Coba lagi nanti."})
                return
            data = self._read_json()
            if data is None:
                return
            conn = open_db(self.db_path)
            try:
                user = self._current_user(conn)
                if not user:
                    self._send_json(401, {"error": "Silakan masuk terlebih dahulu."})
                    return
                confirm_email = str(data.get("confirm_email", "")).strip().lower()
                if confirm_email != user["email"].lower():
                    self._send_json(400, {"error": "Konfirmasi email tidak cocok dengan akun Anda."})
                    return
                pw_row = conn.execute(
                    "SELECT password_hash FROM users WHERE id = ?",
                    (user["id"],),
                ).fetchone()
                if pw_row and pw_row["password_hash"]:
                    current_pw = str(data.get("current_password", ""))
                    if not _verify_password(current_pw, pw_row["password_hash"]):
                        self._send_json(
                            401,
                            {"error": "Kata sandi saat ini wajib diisi dan cocok untuk menghapus akun."},
                        )
                        return
                conn.execute("DELETE FROM otp_challenges WHERE email = ?", (user["email"],))
                conn.execute("DELETE FROM otp_lockouts WHERE email IN (?, ?)", (user["email"], f"reset:{user['email']}"))
                conn.execute("DELETE FROM users WHERE id = ?", (user["id"],))
                conn.commit()
                self._send_json(200, {"ok": True, "deleted": True}, extra_headers=[self._cookie_header("", 0)])
            finally:
                conn.close()
            return

        if not path.startswith("/api/plugins/"):
            self._send_json(404, {"error": "Endpoint tidak ditemukan."})
            return
        plugin_id = path[len("/api/plugins/") :].strip()
        if not plugin_id or "/" in plugin_id:
            self._send_json(400, {"error": "ID plugin tidak valid."})
            return

        conn = open_db(self.db_path)
        try:
            user = self._current_user(conn)
            if not user:
                self._send_json(401, {"error": "Silakan masuk terlebih dahulu."})
                return
            conn.execute(
                "DELETE FROM user_plugins WHERE user_id = ? AND plugin_id = ?",
                (user["id"], plugin_id),
            )
            conn.execute(
                "DELETE FROM custom_plugins WHERE user_id = ? AND id = ?",
                (user["id"], plugin_id),
            )
            conn.commit()
            self._send_json(200, {"ok": True, "plugin_id": plugin_id, "installed": False})
        finally:
            conn.close()


def run_server(host: str = HOST, port: int = PORT, db_path: str = DB_PATH) -> None:
    init_db(db_path)

    class Handler(DalangAPIHandler):
        pass

    Handler.db_path = db_path
    httpd = ThreadingHTTPServer((host, port), Handler)
    print(f"[dalang-api] listening on http://{host}:{port} (db={db_path}, google={bool(GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET)}, resend={bool(RESEND_API_KEY)})")
    httpd.serve_forever()


if __name__ == "__main__":
    run_server()
