#!/usr/bin/env python3
"""Harness Web API: SQLite auth (scrypt + Resend OTP 5x/24h lockout + Google OAuth) & Plugin Directory."""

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
from contextlib import contextmanager
from pathlib import Path
from typing import Any, Callable
from urllib.parse import parse_qs, urlencode, urlparse

HOST = os.environ.get("HARNESS_API_HOST") or os.environ.get("DALANG_API_HOST", "127.0.0.1")
PORT = int(os.environ.get("HARNESS_API_PORT") or os.environ.get("DALANG_API_PORT", "8787"))
DB_PATH = os.environ.get("HARNESS_API_DB") or os.environ.get("DALANG_API_DB", "/var/lib/dalang-web/dalang_web.db")
PUBLIC_BASE_URL = (os.environ.get("HARNESS_PUBLIC_URL") or os.environ.get("DALANG_PUBLIC_URL", "https://dalangharness.web.id")).rstrip("/")
RESEND_API_KEY = os.environ.get("RESEND_API_KEY", "").strip()
RESEND_FROM = os.environ.get("RESEND_FROM", "Harness <noreply@dalangharness.web.id>").strip()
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

SLUG_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{1,48}$")
OTP_CODE_RE = re.compile(r"^\d{6}$")
CLI_STATE_RE = re.compile(r"^[A-Za-z0-9_-]{16,128}$")
# Server-side pepper for OTP hashes (set DALANG_OTP_PEPPER in production so hashes survive restarts).
OTP_PEPPER = (os.environ.get("HARNESS_OTP_PEPPER") or os.environ.get("DALANG_OTP_PEPPER", "")).strip().encode("utf-8") or secrets.token_bytes(32)


def is_valid_email(email: str) -> bool:
    """Linear-time email validation.

    Replaces the former backtracking-prone regex (`^[^@\\s]+@[^@\\s]+\\.[^@\\s]+$`) which was
    flagged as polynomial ReDoS (CWE-1333) on user-controlled input.
    """
    if not email or len(email) > 254 or any(ch.isspace() for ch in email):
        return False
    if email.count("@") != 1:
        return False
    local, _, domain = email.partition("@")
    if not local or not domain or len(local) > 64 or len(domain) > 253:
        return False
    if local.startswith(".") or local.endswith(".") or ".." in local:
        return False
    labels = domain.split(".")
    if len(labels) < 2:
        return False
    for label in labels:
        if not label or len(label) > 63:
            return False
        if label.startswith("-") or label.endswith("-"):
            return False
        if not all(ch.isalnum() or ch == "-" for ch in label):
            return False
    return len(labels[-1]) >= 2

# Curated catalog mirroring Dalang's Rust extensions (plugins.rs, mcp.rs, skills.rs)
CATALOG_PATH = Path(__file__).resolve().parent / "curated_catalog.json"


def _transport_label(transport: dict[str, Any]) -> str:
    if transport.get("kind") == "http":
        return f"HTTP ({transport.get('url', '')})"
    command = transport.get("command", "")
    args = " ".join(transport.get("args") or [])
    return f"Stdio ({command} {args})" if args else f"Stdio ({command})"


def _load_curated_catalog() -> list[dict[str, Any]]:
    """Builds the Web catalog from the shared curated_catalog.json.

    Functional data (transport, endpoint, OAuth provider/scopes) is taken from the canonical
    `plugins`/`mcps` entries that the Rust CLI also embeds at compile time; the `web` section
    only carries presentation copy. This keeps CLI and website from drifting apart.
    """
    with CATALOG_PATH.open("r", encoding="utf-8") as fh:
        data = json.load(fh)
    plugins = {p["id"]: p for p in data.get("plugins", [])}
    mcps = {m["id"]: m for m in data.get("mcps", [])}
    catalog: list[dict[str, Any]] = []
    for raw in data.get("web", []):
        entry = dict(raw)
        ref = entry.pop("ref", None)
        flow = entry.pop("oauth_flow", None)
        if ref:
            source = plugins.get(ref["id"]) if ref["kind"] == "plugin" else mcps.get(ref["id"])
            if source is None:
                raise RuntimeError(f"curated_catalog.json: referensi {ref} tidak ditemukan")
            if ref["kind"] == "mcp":
                transport = source["transport"]
                entry["transport"] = _transport_label(transport)
                entry["endpoint"] = transport.get("url") or " ".join(
                    [transport.get("command", ""), *(transport.get("args") or [])]
                ).strip()
            oauth = source.get("oauth")
            entry["oauth"] = (
                {
                    "provider_id": oauth["provider_id"],
                    "scopes": list(oauth.get("scopes") or []),
                    "flow": flow or "OAuth 2.0 + PKCE",
                }
                if oauth
                else None
            )
        catalog.append(entry)
    return catalog


CURATED_CATALOG: list[dict[str, Any]] = _load_curated_catalog()

CURATED_BY_ID = {item["id"]: item for item in CURATED_CATALOG}

_RATE_LOCK = threading.Lock()
_RATE_BUCKETS: dict[str, list[float]] = {}
_OTP_EMAIL_LOCKS_GUARD = threading.Lock()
# email -> [threading.Lock, refcount]; entries are removed only when no thread references them.
_OTP_EMAIL_LOCKS: dict[str, list[Any]] = {}
# Bound concurrent scrypt work so login floods cannot exhaust CPU/memory.
_SCRYPT_SEM = threading.BoundedSemaphore(
    max(1, int(os.environ.get("HARNESS_SCRYPT_MAX_CONCURRENCY") or os.environ.get("DALANG_SCRYPT_MAX_CONCURRENCY", "4")))
)
# Minimum response time for forgot-password so unknown emails are not trivially distinguishable
# by response latency from registered ones (which synchronously call the email provider).
FORGOT_PASSWORD_MIN_SECS = 0.35


@contextmanager
def _otp_email_lock(email: str):
    """Per-email mutex with reference counting (safe against eviction races)."""
    key = email.strip().lower()
    with _OTP_EMAIL_LOCKS_GUARD:
        entry = _OTP_EMAIL_LOCKS.get(key)
        if entry is None:
            entry = [threading.Lock(), 0]
            _OTP_EMAIL_LOCKS[key] = entry
        entry[1] += 1
        lock = entry[0]
    lock.acquire()
    try:
        yield
    finally:
        lock.release()
        with _OTP_EMAIL_LOCKS_GUARD:
            cur = _OTP_EMAIL_LOCKS.get(key)
            if cur is entry:
                entry[1] -= 1
                if entry[1] <= 0:
                    _OTP_EMAIL_LOCKS.pop(key, None)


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


def _scrypt(password: str, salt: bytes) -> bytes:
    with _SCRYPT_SEM:
        return hashlib.scrypt(password.encode("utf-8"), salt=salt, n=16384, r=8, p=1, dklen=32)


def _hash_password(password: str, salt: bytes | None = None) -> str:
    salt = salt or secrets.token_bytes(16)
    dk = _scrypt(password, salt)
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
    dk = _scrypt(password, salt)
    return hmac.compare_digest(dk, expected)


_INVALID_LOGIN_MSG = (
    "Email atau kata sandi salah. Jika akun Anda terdaftar lewat Google, "
    "gunakan tombol 'Lanjutkan dengan Google'."
)
# Fixed scrypt hash used to equalize timing when the account does not exist / has no password.
_DUMMY_PASSWORD_HASH = _hash_password("dalang-dummy-password-for-timing")


def _hash_token(token: str) -> str:
    return hashlib.sha256(token.encode("utf-8")).hexdigest()


def _hash_otp(challenge_id: str, code: str) -> str:
    return hmac.new(
        OTP_PEPPER,
        f"{challenge_id}:{code}".encode("utf-8"),
        hashlib.sha256,
    ).hexdigest()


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
    subject = f"{code} — Kode OTP {action_label} Harness"
    html_body = f"""
    <div style="font-family:'Plus Jakarta Sans',Arial,sans-serif;background:#0c0e13;color:#f3f5f8;padding:32px;border-radius:14px;max-width:520px;margin:0 auto;border:1px solid #262e3d;">
      <div style="font-size:13px;letter-spacing:0.12em;color:#ecb062;font-weight:700;margin-bottom:8px;">HARNESS</div>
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
        f"Kode OTP {action_label} Harness: {code}\n"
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
            "User-Agent": "HarnessWeb/1.0",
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
        # Redact query strings so OAuth codes/state and OTP challenge IDs never reach logs.
        safe_path = self.path.split("?", 1)[0].split("#", 1)[0]
        detail = re.sub(r'\?[^\s"]*', "", format % args)
        print(f"[dalang-api] {self.client_address[0]} {self.command} {safe_path} :: {detail}")

    def _client_ip(self) -> str:
        # Only trust the proxy header when the request arrives from the local reverse proxy
        # (nginx on loopback); direct clients can never spoof their IP for rate limits/lockouts.
        peer = self.client_address[0]
        if peer in ("127.0.0.1", "::1"):
            real_ip = self.headers.get("X-Real-IP", "").strip()
            if real_ip:
                return real_ip
        return peer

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
        host = self.headers.get("Host", "")
        if not origin:
            # Cookie-authenticated state-changing requests must carry Origin (CSRF defense).
            # Non-browser clients (CLI Bearer tokens, curl) send no cookie and stay unaffected.
            return not self.headers.get("Cookie")
        parsed = urlparse(origin)
        expected_scheme = "https" if self._is_https() else "http"
        return parsed.scheme == expected_scheme and parsed.netloc == host

    def _reset_lock_key(self, email: str) -> str:
        # Scope password-reset lockouts per client IP so a third party cannot lock a victim's
        # reset flow for 24h by submitting wrong codes from their own address.
        return f"reset:{email}:{self._client_ip()}"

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
        # Defense-in-depth against HTTP response splitting (CWE-113): never emit CR/LF in the
        # Location header, regardless of how `location` was constructed by the caller.
        safe_location = location.replace("\r", "").replace("\n", "")
        if not safe_location:
            safe_location = "/plugins"
        self.send_response(302)
        self.send_header("Location", safe_location)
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
            lock_key = self._reset_lock_key(email) if purpose == "reset" else email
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
                    "cli_hint": f"harness → F7 /market → Ctrl+N (Custom: {r['name']})",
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
                if not sub or not is_valid_email(email) or not email_verified:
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
                lock_key = (
                    self._reset_lock_key(ch["email"])
                    if ch["purpose"] == "reset"
                    else ch["email"]
                )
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
                if not is_valid_email(email) or len(email) > 120:
                    self._send_json(400, {"error": "Format email tidak valid."})
                    return
                if len(password) < 8 or len(password) > 128:
                    self._send_json(400, {"error": "Kata sandi minimal 8 karakter."})
                    return
                # Always issue an OTP challenge (no early 409) so registration cannot be used
                # to enumerate registered emails; the duplicate is only revealed after the
                # requester proves control of the inbox via OTP.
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
                    _verify_password(password, _DUMMY_PASSWORD_HASH)
                    self._send_json(401, {"error": _INVALID_LOGIN_MSG})
                    return
                if not row["password_hash"]:
                    _verify_password(password, _DUMMY_PASSWORD_HASH)
                    self._send_json(401, {"error": _INVALID_LOGIN_MSG})
                    return
                if not _verify_password(password, row["password_hash"]):
                    self._send_json(401, {"error": _INVALID_LOGIN_MSG})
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
                    lock_key = (
                        self._reset_lock_key(ch["email"])
                        if ch["purpose"] == "reset"
                        else ch["email"]
                    )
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
                started_at = time.monotonic()
                email = str(data.get("email", "")).strip().lower()
                if not is_valid_email(email):
                    self._send_json(400, {"error": "Format email tidak valid."})
                    return
                row = conn.execute(
                    "SELECT id, name, email FROM users WHERE email = ?",
                    (email,),
                ).fetchone()
                if not row:
                    # Uniform response (and padded latency) to avoid leaking which emails are registered.
                    elapsed = time.monotonic() - started_at
                    if elapsed < FORGOT_PASSWORD_MIN_SECS:
                        time.sleep(FORGOT_PASSWORD_MIN_SECS - elapsed)
                    self._send_json(
                        200,
                        {
                            "ok": True,
                            "generic": True,
                            "message": "Jika email tersebut terdaftar, kode OTP reset telah dikirim. Periksa Inbox atau folder Spam.",
                        },
                    )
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
                lock_key = self._reset_lock_key(email)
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
                        # Prefer the environment variable so the token never appears in the
                        # process list or shell history.
                        "login_command": f"HARNESS_WEB_TOKEN={token} harness --login-web",
                        "login_command_powershell": f"$env:HARNESS_WEB_TOKEN='{token}'; harness --login-web",
                        "sync_command": "harness --sync-plugins",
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
                # Validate every field BEFORE mutating anything so a rejected password change
                # never silently rolls back a valid name update.
                if new_name and (len(new_name) < 2 or len(new_name) > 60):
                    self._send_json(400, {"error": "Nama harus 2–60 karakter."})
                    return
                if new_pw:
                    if len(new_pw) < 8 or len(new_pw) > 128:
                        self._send_json(400, {"error": "Kata sandi baru minimal 8 karakter."})
                        return
                    pw_row = conn.execute(
                        "SELECT password_hash FROM users WHERE id = ?", (user["id"],)
                    ).fetchone()
                    if pw_row and pw_row["password_hash"]:
                        if not _verify_password(current_pw, pw_row["password_hash"]):
                            self._send_json(401, {"error": "Kata sandi saat ini tidak cocok."})
                            return
                if new_name:
                    conn.execute("UPDATE users SET name = ? WHERE id = ?", (new_name, user["id"]))
                if new_pw:
                    conn.execute(
                        "UPDATE users SET password_hash = ? WHERE id = ?",
                        (_hash_password(new_pw), user["id"]),
                    )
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
                        "label_only": True,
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
                    ep_host = (ep_parsed.hostname or "").lower()
                    is_https_url = ep_parsed.scheme == "https" and bool(ep_parsed.netloc)
                    is_loopback_http = (
                        ep_parsed.scheme == "http"
                        and bool(ep_parsed.netloc)
                        and ep_host in ("localhost", "127.0.0.1", "::1")
                    )
                    if not (is_https_url or is_loopback_http):
                        self._send_json(
                            400,
                            {
                                "error": "Endpoint HTTP harus https:// (http:// hanya diizinkan untuk localhost)."
                            },
                        )
                        return
                if oauth_provider and not SLUG_RE.match(oauth_provider):
                    self._send_json(400, {"error": "Provider OAuth hanya boleh huruf kecil, angka, '-', '_'."})
                    return

                slug_base = re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")[:32] or "custom"
                now = int(time.time())
                created_id: str | None = None
                for _ in range(4):
                    candidate_id = f"custom-{slug_base}-{secrets.token_hex(4)}"
                    try:
                        conn.execute(
                            """
                            INSERT INTO custom_plugins(id, user_id, name, kind, category, summary, transport, endpoint, oauth_provider, created_at)
                            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                            """,
                            (candidate_id, user["id"], name, kind, category, summary, transport, endpoint, oauth_provider, now),
                        )
                    except sqlite3.IntegrityError:
                        conn.rollback()
                        continue
                    created_id = candidate_id
                    break
                if created_id is None:
                    self._send_json(500, {"error": "Gagal membuat ID plugin unik. Coba lagi."})
                    return
                conn.execute(
                    """
                    INSERT INTO user_plugins(user_id, plugin_id, enabled, oauth_connected, connected_account, installed_at)
                    VALUES (?, ?, 1, 0, NULL, ?)
                    """,
                    (user["id"], created_id, now),
                )
                conn.commit()
                self._send_json(201, {"ok": True, "plugin_id": created_id})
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
                conn.execute(
                    "DELETE FROM otp_lockouts WHERE email = ? OR email = ? OR email LIKE ?",
                    (user["email"], f"reset:{user['email']}", f"reset:{user['email']}:%"),
                )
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
