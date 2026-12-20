## What & Why

<!-- What does this PR change and why? Link the issue or audit finding (e.g. M-1, L-4). -->

- 
- 

## Type

- [ ] `feat` — new behaviour
- [ ] `fix` — bug fix
- [ ] `refactor` — behaviour-preserving
- [ ] `docs` — documentation only
- [ ] `build` / `chore` — dependencies, CI, tooling
- [ ] `hotfix` — production incident (link: )

## Risk & Security Note

<!-- Required for security-sensitive paths (see CODE_REVIEW.md §2.2): trust boundary touched, threat considered, why it is safe. -->

- Trust boundary / sensitive paths touched:
- Risk level: low / medium / high
- Rollback plan (if user-visible or data-touching):

## Test Evidence

<!-- Commands run and results. Paste key output or describe new tests. -->

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --locked --all-targets -- -D warnings`
- [ ] `cargo test --locked --all-targets` — result:
- [ ] `python3 website/backend/test_server.py` (if Web API touched)
- [ ] `node --check website/*.js` + `bash -n install.sh website/deploy-vps.sh` (if JS/shell touched)
- Manual verification:

## Author Self-Review (required before requesting review)

- [ ] Diff read end-to-end; no debug code, no secrets, no unrelated files
- [ ] Single-purpose and within size guidance (≤ 400 lines, or labelled `size:exception` with reason)
- [ ] Tests added/updated for every behaviour change; regression test for bug fixes
- [ ] Docs updated where user-visible behaviour/flags/env/endpoints changed
- [ ] PR title follows conventional commits

## Review Checklists (reviewer completes; mark N/A with reason)

### Correctness
- [ ] Implements the stated intent, nothing extra
- [ ] Edge cases handled (empty/None/zero/Unicode/long/duplicate/re-entrant)
- [ ] Errors surfaced, no silent partial failures; state cleaned up on all paths
- [ ] CLI ⇄ TUI parity for shared rules (approval, budget, plan mode, tool queue)
- [ ] Tests assert behaviour and would fail without the fix

### Readability & Maintainability
- [ ] Names describe intent; functions focused; comments explain why
- [ ] No duplicated logic where a shared helper exists; code in the right module
- [ ] Backward compatibility of APIs/persisted formats/migrations
- [ ] No panics/unwraps on user- or model-controlled data

### Security (required for sensitive paths)
- [ ] Workspace containment, traversal/symlink/ADS checks, sensitive-file policy intact
- [ ] Secrets never logged, never in errors/args/URLs; `Debug` redacts tokens
- [ ] Auth/OTP/session/CSRF/rate-limit/enumeration controls intact (`server.py`)
- [ ] OAuth/MCP URL, token binding, env scrubbing, size/time caps intact
- [ ] Shell guard & approval flow intact; terminal output sanitized
- [ ] Untrusted input validated/escaped; CSP-safe DOM; negative tests added
- [ ] If a control is weakened: documented in `SECURITY.md` and accepted by maintainer

### Performance
- [ ] No blocking I/O or heavy CPU on async runtime / UI thread
- [ ] Buffers, caches, channels, histories bounded; timeouts and body caps present
- [ ] Hot paths avoid needless allocation/clone; DB queries bounded/indexed

## Reviewer Decision

- [ ] Approved — all criteria in `CODE_REVIEW.md` §6 met
- [ ] Changes requested — see comments tagged `[blocker]` / `[major]` / `[minor]` / `[nit]` / `[question]`

<!-- Severity tags: [blocker] must fix; [major] fix or defer with linked issue + maintainer agreement; [minor] should fix; [nit] optional; [question] needs an answer; [teach] non-blocking growth note (pattern + reference) — required at least once on non-trivial PRs; [praise] call out good work. -->
