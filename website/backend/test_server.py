#!/usr/bin/env python3
"""Self-check tests for Dalang Web API (OTP 5x/24h lockout, Google OAuth, plugins)."""

from __future__ import annotations

import json
import os
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from http.server import ThreadingHTTPServer

import server as api


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


_OPENER = urllib.request.build_opener(_NoRedirect)


def _request(
    base_url: str,
    method: str,
    path: str,
    body: dict | None = None,
    cookie: str | None = None,
    extra_headers: dict | None = None,
) -> tuple[int, dict, dict]:
    data = json.dumps(body).encode("utf-8") if body is not None else None
    headers = {"Content-Type": "application/json"} if data is not None else {}
    if cookie:
        headers["Cookie"] = cookie
        # Browsers send Origin on same-origin POST/DELETE fetches; mirror that in tests.
        headers.setdefault("Origin", base_url)
    if extra_headers:
        headers.update(extra_headers)
    req = urllib.request.Request(f"{base_url}{path}", data=data, headers=headers, method=method)
    try:
        with _OPENER.open(req, timeout=5) as resp:
            raw = resp.read().decode("utf-8")
            return resp.status, json.loads(raw) if raw else {}, dict(resp.headers)
    except urllib.error.HTTPError as err:
        raw = err.read().decode("utf-8")
        parsed = {}
        if raw.startswith("{"):
            parsed = json.loads(raw)
        return err.code, parsed, dict(err.headers)


def _extract_sid(headers: dict) -> str:
    sc = headers.get("Set-Cookie") or headers.get("set-cookie")
    assert sc and "dalang_sid=" in sc, f"Missing session cookie: {headers}"
    return sc.split(";", 1)[0]


def main() -> None:
    sent_otps: list[tuple[str, str, str]] = []
    api.GOOGLE_CLIENT_ID = "test-google-cid"
    api.GOOGLE_CLIENT_SECRET = "test-google-secret"

    with tempfile.TemporaryDirectory() as tmp:
        db_path = os.path.join(tmp, "test.db")
        api.init_db(db_path)

        class TestHandler(api.DalangAPIHandler):
            @staticmethod
            def otp_sender(to_email: str, code: str, purpose: str, display_name: str) -> None:
                sent_otps.append((to_email, code, purpose))

            @staticmethod
            def google_exchanger(code: str, verifier: str, redirect_uri: str) -> dict:
                assert code == "g_code_ok" and len(verifier) > 20
                return {
                    "sub": "google-sub-999",
                    "email": "googleuser@example.com",
                    "email_verified": True,
                    "name": "Google Dev",
                }

        TestHandler.db_path = db_path
        httpd = ThreadingHTTPServer(("127.0.0.1", 0), TestHandler)
        port = httpd.server_address[1]
        thread = threading.Thread(target=httpd.serve_forever, daemon=True)
        thread.start()
        base = f"http://127.0.0.1:{port}"

        try:
            # 1. Register triggers OTP (no session yet)
            st, body, hdrs = _request(
                base,
                "POST",
                "/api/auth/register",
                {"name": "Nuel", "email": "nuel@example.com", "password": "Password123!"},
            )
            assert st == 200 and body["otp_required"] is True and body["attempts_remaining"] == 5
            assert "Set-Cookie" not in hdrs
            cid = body["challenge_id"]
            assert len(sent_otps) == 1 and sent_otps[-1][0] == "nuel@example.com"
            otp_code = sent_otps[-1][1]

            # 2. Wrong OTP decrements attempts, right OTP creates account + session
            st, body, _ = _request(base, "POST", "/api/auth/verify-otp", {"challenge_id": cid, "code": "000000"})
            if otp_code != "000000":
                assert st == 400 and body["attempts_remaining"] == 4

            st, body, hdrs = _request(base, "POST", "/api/auth/verify-otp", {"challenge_id": cid, "code": otp_code})
            assert st == 201 and body["user"]["email"] == "nuel@example.com" and body["user"]["google_linked"] is False
            sid = _extract_sid(hdrs)

            # 3. Login also requires OTP
            st, body, _ = _request(
                base, "POST", "/api/auth/login", {"email": "nuel@example.com", "password": "Password123!"}
            )
            assert st == 200 and body["otp_required"] is True
            login_cid = body["challenge_id"]
            login_code = sent_otps[-1][1]

            # 4. 5 wrong OTP attempts trigger 24-hour lockout
            wrong = "999999" if login_code != "999999" else "888888"
            for attempt in range(1, 5):
                st, body, _ = _request(
                    base, "POST", "/api/auth/verify-otp", {"challenge_id": login_cid, "code": wrong}
                )
                assert st == 400 and body["attempts_remaining"] == 5 - attempt

            st, body, _ = _request(
                base, "POST", "/api/auth/verify-otp", {"challenge_id": login_cid, "code": wrong}
            )
            assert st == 429 and body["attempts_remaining"] == 0
            assert body["locked_until"] >= int(time.time()) + 86300

            # Subsequent login attempt for locked email is blocked with 429
            st, body, _ = _request(
                base, "POST", "/api/auth/login", {"email": "nuel@example.com", "password": "Password123!"}
            )
            assert st == 429 and body["attempts_remaining"] == 0

            # 5. Google OAuth start -> callback -> requires OTP -> verify OTP -> logged-in session
            st, _, hdrs = _request(base, "GET", "/api/auth/google/start?next=/plugins")
            assert st == 302
            loc = hdrs["Location"]
            parsed_loc = urllib.parse.urlparse(loc)
            state_val = urllib.parse.parse_qs(parsed_loc.query)["state"][0]
            assert parsed_loc.scheme == "https" and parsed_loc.hostname == "accounts.google.com"

            st, _, hdrs = _request(base, "GET", f"/api/auth/google/callback?code=g_code_ok&state={state_val}")
            assert st == 302 and hdrs["Location"].startswith("/plugins?otp_challenge=")
            assert "Set-Cookie" not in hdrs
            g_cid = urllib.parse.parse_qs(urllib.parse.urlparse(hdrs["Location"]).query)["otp_challenge"][0]
            assert sent_otps[-1][0] == "googleuser@example.com" and sent_otps[-1][2] == "google"
            g_otp_code = sent_otps[-1][1]

            st, ch_info, _ = _request(base, "GET", f"/api/auth/otp-challenge?id={g_cid}")
            assert st == 200 and ch_info["email"] == "googleuser@example.com" and ch_info["purpose"] == "google"

            st, body, hdrs = _request(
                base, "POST", "/api/auth/verify-otp", {"challenge_id": g_cid, "code": g_otp_code}
            )
            assert st == 200 and body["user"]["email"] == "googleuser@example.com" and body["user"]["google_linked"] is True
            g_sid = _extract_sid(hdrs)

            st, me, _ = _request(base, "GET", "/api/auth/me", cookie=g_sid)
            assert st == 200 and me["user"]["email"] == "googleuser@example.com" and me["user"]["google_linked"] is True

            # 5b. CLI Google OAuth flow: start?cli_port&cli_state -> callback -> cli-exchange (one-time)
            st, _, hdrs = _request(
                base,
                "GET",
                "/api/auth/google/start?cli_port=54321&cli_state=AbCdEfGh12345678",
            )
            assert st == 302
            cli_oauth_state = urllib.parse.parse_qs(urllib.parse.urlparse(hdrs["Location"]).query)["state"][0]
            st, _, hdrs = _request(
                base,
                "GET",
                f"/api/auth/google/callback?code=g_code_ok&state={cli_oauth_state}",
            )
            assert st == 302
            cb_parsed = urllib.parse.urlparse(hdrs["Location"])
            assert cb_parsed.scheme == "http" and cb_parsed.netloc == "127.0.0.1:54321"
            cb_qs = urllib.parse.parse_qs(cb_parsed.query)
            assert cb_qs["state"][0] == "AbCdEfGh12345678"
            cli_code = cb_qs["code"][0]

            st, exch_body, _ = _request(base, "POST", "/api/auth/cli-exchange", {"code": cli_code})
            assert st == 200 and exch_body["token"] and exch_body["user"]["google_linked"] is True

            st, _, _ = _request(base, "POST", "/api/auth/cli-exchange", {"code": cli_code})
            assert st == 400

            req_cli_me = urllib.request.Request(
                f"{base}/api/auth/me",
                headers={"Authorization": f"Bearer {exch_body['token']}"},
                method="GET",
            )
            with urllib.request.urlopen(req_cli_me) as resp:
                cli_me = json.loads(resp.read().decode("utf-8"))
                assert cli_me["user"]["google_linked"] is True

            # 6. Existing session still works for plugin install + CLI Bearer token sync
            st, res, _ = _request(
                base, "POST", "/api/plugins/install", {"plugin_id": "github-workflow"}, cookie=sid
            )
            assert st == 200 and res["installed"] is True

            st, cli_tok_res, _ = _request(base, "POST", "/api/auth/cli-token", {}, cookie=sid)
            assert st == 200 and cli_tok_res["token"]
            assert cli_tok_res["login_command"].startswith("HARNESS_WEB_TOKEN=")
            assert "--web-token" not in cli_tok_res["login_command"]
            assert cli_tok_res["login_command_powershell"].startswith("$env:HARNESS_WEB_TOKEN=")
            req = urllib.request.Request(
                f"{base}/api/plugins/export",
                headers={"Authorization": f"Bearer {cli_tok_res['token']}"},
                method="GET",
            )
            with _OPENER.open(req, timeout=5) as resp:
                exp = json.loads(resp.read().decode("utf-8"))
                assert resp.status == 200 and len(exp["plugins"]) == 1

            # 7. Forgot password + reset password OTP + profile update + account delete
            st, body, _ = _request(base, "POST", "/api/auth/forgot-password", {"email": "googleuser@example.com"})
            assert st == 200 and body["otp_required"] is True
            reset_cid = body["challenge_id"]
            reset_code = sent_otps[-1][1]

            st, body, hdrs = _request(
                base,
                "POST",
                "/api/auth/reset-password",
                {"challenge_id": reset_cid, "code": reset_code, "new_password": "NewPassword789!"},
            )
            assert st == 200 and body["user"]["email"] == "googleuser@example.com" and body["user"]["google_linked"] is True
            new_sid = _extract_sid(hdrs)

            st, body, _ = _request(
                base, "POST", "/api/auth/profile", {"name": "Google Dev Updated"}, cookie=new_sid
            )
            assert st == 200 and body["user"]["name"] == "Google Dev Updated" and body["user"]["google_linked"] is True

            # Regression 1: reset challenge must be rejected at /api/auth/verify-otp
            st, body, _ = _request(
                base, "POST", "/api/auth/forgot-password", {"email": "googleuser@example.com"}
            )
            assert st == 200
            bad_reset_cid = body["challenge_id"]
            bad_reset_code = sent_otps[-1][1]
            st, _, _ = _request(
                base, "POST", "/api/auth/verify-otp", {"challenge_id": bad_reset_cid, "code": bad_reset_code}
            )
            assert st == 400

            # Regression 2: password change via /api/auth/profile revokes other sessions
            st, cli_body, _ = _request(base, "POST", "/api/auth/cli-token", {}, cookie=new_sid)
            assert st == 200
            other_tok = cli_body["token"]
            st, _, _ = _request(
                base,
                "POST",
                "/api/auth/profile",
                {"current_password": "NewPassword789!", "new_password": "NewPassword999!"},
                cookie=new_sid,
            )
            assert st == 200
            req_me = urllib.request.Request(
                f"{base}/api/auth/me",
                headers={"Authorization": f"Bearer {other_tok}"},
                method="GET",
            )
            with urllib.request.urlopen(req_me) as resp:
                assert json.loads(resp.read().decode("utf-8"))["user"] is None

            # Regression 2b: a rejected password change must NOT partially persist the name update
            st, _, _ = _request(
                base,
                "POST",
                "/api/auth/profile",
                {
                    "name": "Should Not Persist",
                    "current_password": "wrong-password",
                    "new_password": "ValidPassword123!",
                },
                cookie=new_sid,
            )
            assert st == 401
            st, me_after, _ = _request(base, "GET", "/api/auth/me", cookie=new_sid)
            assert st == 200 and me_after["user"]["name"] == "Google Dev Updated"
            # Invalid new password (too short) with a valid name must also not persist the name
            st, _, _ = _request(
                base,
                "POST",
                "/api/auth/profile",
                {"name": "Also Not Persisted", "new_password": "short"},
                cookie=new_sid,
            )
            assert st == 400
            st, me_after2, _ = _request(base, "GET", "/api/auth/me", cookie=new_sid)
            assert st == 200 and me_after2["user"]["name"] == "Google Dev Updated"

            # Regression 3: expired OTP challenge cannot be revived via /api/auth/resend-otp
            conn = api.open_db(db_path)
            conn.execute("UPDATE otp_challenges SET expires_at = 1 WHERE id = ?", (bad_reset_cid,))
            conn.commit()
            conn.close()
            st, _, _ = _request(base, "POST", "/api/auth/resend-otp", {"challenge_id": bad_reset_cid})
            assert st == 400

            # Regression 4: X-Forwarded-For spoofing is ignored by _client_ip() for rate limiting
            api._RATE_BUCKETS.clear()
            got_429 = False
            for i in range(25):
                st_rl, _, _ = _request(
                    base,
                    "GET",
                    "/api/auth/google/start?next=/plugins",
                    extra_headers={"X-Forwarded-For": f"203.0.113.{i + 1}"},
                )
                if st_rl == 429:
                    got_429 = True
                    break
            assert got_429, "Expected 429 rate limit despite rotating X-Forwarded-For headers"
            api._RATE_BUCKETS.clear()

            # Regression 5: _safe_next_path rejects CRLF, control chars, and non-ASCII
            assert api._safe_next_path("/plugins") == "/plugins"
            assert api._safe_next_path("/") == "/"
            assert api._safe_next_path("/plugins\r\nSet-Cookie: evil=1") == "/plugins"
            assert api._safe_next_path("/plugins\nX-Test: 1") == "/plugins"
            assert api._safe_next_path("/plugins\x00evil") == "/plugins"
            assert api._safe_next_path("/plugins\x7f") == "/plugins"
            assert api._safe_next_path("/plugins/é") == "/plugins"
            assert api._safe_next_path("//evil.com") == "/plugins"

            # Regression 5b: linear-time email validation rejects malformed input quickly
            # (guards against the former polynomial-ReDoS regex flagged by CodeQL).
            assert api.is_valid_email("user@example.com") is True
            assert api.is_valid_email("first.last+tag@sub.example.co.id") is True
            assert api.is_valid_email("user@localhost") is False
            assert api.is_valid_email("user@@example.com") is False
            assert api.is_valid_email("user name@example.com") is False
            assert api.is_valid_email("user@example.com\r\nBcc: x@y.z") is False
            assert api.is_valid_email("") is False
            pathological = "!@!." + "!." * 20000
            t0 = time.monotonic()
            assert api.is_valid_email(pathological) is False
            assert time.monotonic() - t0 < 0.5, "email validation must stay linear-time"

            # Regression 5c: _send_redirect strips CR/LF from Location (HTTP response splitting).
            class _HeaderCaptureHandler(api.DalangAPIHandler):
                def __init__(self) -> None:  # noqa: D107 - test stub, no socket setup
                    self.captured: list[tuple[str, object]] = []

                def send_response(self, code: int) -> None:
                    self.captured.append(("status", code))

                def send_header(self, key: str, value: str) -> None:
                    self.captured.append((key, value))

                def end_headers(self) -> None:
                    pass

            probe = _HeaderCaptureHandler()
            probe._send_redirect("/plugins?x=1\r\nSet-Cookie: evil=1\nX-Injected: 1")
            locations = [v for k, v in probe.captured if k == "Location"]
            assert len(locations) == 1
            assert "\r" not in locations[0] and "\n" not in locations[0]
            assert all(k != "Set-Cookie" and k != "X-Injected" for k, _ in probe.captured)

            # Regression 6: _check_same_origin verifies scheme matches request protocol
            st, _, _ = _request(
                base,
                "POST",
                "/api/auth/logout",
                {},
                extra_headers={"Origin": f"https://127.0.0.1:{port}"},
            )
            assert st == 403

            # Regression 7: custom plugin transport & HTTP endpoint scheme validation
            st, _, _ = _request(
                base,
                "POST",
                "/api/plugins/custom",
                {
                    "name": "Bad Transport",
                    "kind": "mcp",
                    "summary": "Testing invalid transport",
                    "transport": "FTP",
                    "endpoint": "ftp://example.com",
                },
                cookie=new_sid,
            )
            assert st == 400
            st, _, _ = _request(
                base,
                "POST",
                "/api/plugins/custom",
                {
                    "name": "Bad HTTP Endpoint",
                    "kind": "mcp",
                    "summary": "Testing invalid HTTP URL scheme",
                    "transport": "HTTP",
                    "endpoint": "javascript:alert(1)",
                },
                cookie=new_sid,
            )
            assert st == 400
            st, _, _ = _request(
                base,
                "POST",
                "/api/plugins/custom",
                {
                    "name": "Good Transport",
                    "kind": "mcp",
                    "summary": "Testing valid HTTP transport",
                    "transport": "HTTP",
                    "endpoint": "https://example.com/mcp",
                },
                cookie=new_sid,
            )
            assert st == 201

            # Catalog provider_id matches Rust CLI (google-gmail / google-calendar)
            assert api.CURATED_BY_ID["mcp-gmail"]["oauth"]["provider_id"] == "google-gmail"
            assert api.CURATED_BY_ID["mcp-google-calendar"]["oauth"]["provider_id"] == "google-calendar"

            # Catalog single source of truth: web entries resolve to canonical Rust entries
            raw_catalog = json.loads(api.CATALOG_PATH.read_text(encoding="utf-8"))
            canonical_plugins = {p["id"]: p for p in raw_catalog["plugins"]}
            canonical_mcps = {m["id"]: m for m in raw_catalog["mcps"]}
            catalog_ids = [e["id"] for e in api.CURATED_CATALOG]
            assert len(catalog_ids) == len(set(catalog_ids)), "duplicate curated catalog ids"
            for entry in api.CURATED_CATALOG:
                assert entry.get("transport"), f"missing transport for {entry['id']}"
                if entry.get("oauth"):
                    assert entry["oauth"].get("provider_id"), f"missing provider_id for {entry['id']}"
                if entry["kind"] == "plugin":
                    source = canonical_plugins.get(entry["id"])
                elif entry["kind"] == "mcp":
                    mid = entry["id"][4:] if entry["id"].startswith("mcp-") else entry["id"]
                    source = canonical_mcps.get(mid)
                else:
                    source = None
                if source is None:
                    continue
                canon_oauth = source.get("oauth")
                if canon_oauth:
                    assert entry["oauth"]["provider_id"] == canon_oauth["provider_id"]
                    assert entry["oauth"]["scopes"] == list(canon_oauth.get("scopes") or [])
                else:
                    assert entry["oauth"] is None, f"{entry['id']} should not advertise OAuth"
                if entry["kind"] == "mcp":
                    assert entry["transport"] == api._transport_label(source["transport"])

            # Regression 8: Google OAuth callback ?error= redirects to CLI loopback when state is CLI login
            st, _, hdrs = _request(
                base,
                "GET",
                "/api/auth/google/start?cli_port=54322&cli_state=CliErrState123456",
            )
            assert st == 302
            cli_err_oauth_state = urllib.parse.parse_qs(urllib.parse.urlparse(hdrs["Location"]).query)["state"][0]
            st, _, hdrs = _request(
                base,
                "GET",
                f"/api/auth/google/callback?error=access_denied&state={cli_err_oauth_state}",
            )
            assert st == 302
            err_cb = urllib.parse.urlparse(hdrs["Location"])
            err_qs = urllib.parse.parse_qs(err_cb.query)
            assert err_cb.scheme == "http" and err_cb.netloc == "127.0.0.1:54322"
            assert err_qs["error"][0] == "access_denied" and err_qs["state"][0] == "CliErrState123456"

            # Regression 9: _issue_otp_challenge enforces cooldown & reset lockout key consistency across endpoints
            st, body, _ = _request(base, "POST", "/api/auth/forgot-password", {"email": "googleuser@example.com"})
            assert st == 200
            lock_reset_cid = body["challenge_id"]
            lock_reset_code = sent_otps[-1][1]

            # Immediate second forgot-password within cooldown must return 429
            st, _, _ = _request(base, "POST", "/api/auth/forgot-password", {"email": "googleuser@example.com"})
            assert st == 429

            # 5 wrong attempts on reset-password lock reset:<email>
            wrong_reset = "111111" if lock_reset_code != "111111" else "222222"
            for attempt in range(1, 5):
                st, body, _ = _request(
                    base,
                    "POST",
                    "/api/auth/reset-password",
                    {"challenge_id": lock_reset_cid, "code": wrong_reset, "new_password": "AnotherPassword1!"},
                )
                assert st == 400 and body["attempts_remaining"] == 5 - attempt
            st, body, _ = _request(
                base,
                "POST",
                "/api/auth/reset-password",
                {"challenge_id": lock_reset_cid, "code": wrong_reset, "new_password": "AnotherPassword1!"},
            )
            assert st == 429 and body["attempts_remaining"] == 0

            # Subsequent forgot-password must see the reset:<email> lockout and return 429
            st, body, _ = _request(base, "POST", "/api/auth/forgot-password", {"email": "googleuser@example.com"})
            assert st == 429 and body["attempts_remaining"] == 0

            # And resend-otp for a reset challenge must also see the reset:<email> lockout
            now_ts = int(time.time())
            conn = api.open_db(db_path)
            conn.execute(
                "INSERT INTO otp_challenges(id, purpose, email, name, password_hash, user_id, code_hash, attempts, last_sent_at, expires_at, created_at) "
                "VALUES ('dummy-reset-ch', 'reset', 'googleuser@example.com', 'Google Dev', NULL, 2, 'deadbeef', 0, ?, ?, ?)",
                (now_ts - 120, now_ts + 300, now_ts - 120),
            )
            conn.commit()
            conn.close()
            st, body, _ = _request(base, "POST", "/api/auth/resend-otp", {"challenge_id": "dummy-reset-ch"})
            assert st == 429 and body["attempts_remaining"] == 0

            st, _, _ = _request(
                base,
                "DELETE",
                "/api/auth/account",
                {"confirm_email": "googleuser@example.com", "current_password": "wrong"},
                cookie=new_sid,
            )
            assert st == 401

            st, body, _ = _request(
                base,
                "DELETE",
                "/api/auth/account",
                {"confirm_email": "googleuser@example.com", "current_password": "NewPassword999!"},
                cookie=new_sid,
            )
            assert st == 200 and body["deleted"] is True

            st, me, hdrs = _request(base, "GET", "/api/auth/me", cookie=new_sid)
            assert st == 200 and me["user"] is None
            csp = hdrs.get("Content-Security-Policy") or hdrs.get("content-security-policy") or ""
            assert "default-src 'none'" in csp and "frame-ancestors 'none'" in csp, f"Missing CSP header: {hdrs}"

            # Regression 10: DELETE /api/auth/account also removes otp_lockouts rows
            conn = api.open_db(db_path)
            rem_locks = conn.execute(
                "SELECT COUNT(*) FROM otp_lockouts WHERE email IN ('googleuser@example.com', 'reset:googleuser@example.com')"
            ).fetchone()[0]
            conn.close()
            assert rem_locks == 0, f"Expected otp_lockouts cleanup on account delete, found {rem_locks}"

            # Regression 11: Web Google OAuth callback enforces OTP cooldown
            st, _, hdrs = _request(base, "GET", "/api/auth/google/start?next=/plugins")
            assert st == 302
            s1 = urllib.parse.parse_qs(urllib.parse.urlparse(hdrs["Location"]).query)["state"][0]
            st, _, hdrs = _request(base, "GET", f"/api/auth/google/callback?code=g_code_ok&state={s1}")
            assert st == 302 and "otp_challenge=" in hdrs["Location"]

            st, _, hdrs = _request(base, "GET", "/api/auth/google/start?next=/plugins")
            assert st == 302
            s2 = urllib.parse.parse_qs(urllib.parse.urlparse(hdrs["Location"]).query)["state"][0]
            otps_before = len(sent_otps)
            st, _, hdrs = _request(base, "GET", f"/api/auth/google/callback?code=g_code_ok&state={s2}")
            assert st == 302 and "auth_error=otp_cooldown" in hdrs["Location"], f"Expected otp_cooldown redirect, got {hdrs}"
            assert len(sent_otps) == otps_before

            # Regression 12: Concurrent OTP requests for same email cannot bypass cooldown
            orig_sender = TestHandler.otp_sender
            race_results: list[int] = []

            def slow_sender(to_email: str, code: str, purpose: str, display_name: str) -> None:
                time.sleep(0.15)
                orig_sender(to_email, code, purpose, display_name)

            TestHandler.otp_sender = staticmethod(slow_sender)
            try:
                otps_before_race = len(sent_otps)

                def _fire_reg() -> None:
                    st_r, _, _ = _request(
                        base,
                        "POST",
                        "/api/auth/register",
                        {"name": "Race User", "email": "race@example.com", "password": "Password123!"},
                    )
                    race_results.append(st_r)

                t1 = threading.Thread(target=_fire_reg)
                t2 = threading.Thread(target=_fire_reg)
                t1.start()
                t2.start()
                t1.join(timeout=5)
                t2.join(timeout=5)
                assert sorted(race_results) == [200, 429], f"Expected [200, 429], got {race_results}"
                assert len(sent_otps) == otps_before_race + 1
            finally:
                TestHandler.otp_sender = orig_sender

            print("ALL_AUTH_OTP_GOOGLE_TESTS_PASSED")
        finally:
            httpd.shutdown()


if __name__ == "__main__":
    main()
