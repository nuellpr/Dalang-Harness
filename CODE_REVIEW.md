# Code Review Standard & Process — Dalang Harness

| Field | Value |
| :--- | :--- |
| Owner | Maintainer (`@nuellpr`) |
| Version | 1.1 (2026-12-20) |
| Applies to | `nuellpr/Dalang-Harness` — Rust CLI/TUI (`src/`), Web API (`website/backend/`), static site (`website/`), installers, CI/CD, docs |
| Related documents | `SECURITY.md`, `SECURITY_AUDIT.md`, `AUDIT_2026-12-20.md`, `docs/CAPABILITY_PLAN.md` (mentorship & skill growth), `.github/pull_request_template.md`, `.github/CODEOWNERS`, `scripts/review_metrics.py`, `scripts/quality_gate.sh` |

---

## 1. Purpose & Principles

**Goal:** make code quality predictable and independent of who happens to write or merge a change.

1. **Review the change, not the person.** Comments target code, risk, and evidence.
2. **Automate the mechanical, review the semantic.** Formatting, lint, tests, dependency audit, syntax checks, and SAST belong to CI. Humans focus on correctness, design, security boundaries, and edge cases a machine cannot judge.
3. **Risk-proportional depth.** A typo fix in a docs file and a change to OAuth token handling must not receive the same scrutiny. Section 3 defines trigger tiers.
4. **Small, single-purpose changes.** Review quality collapses above ~400 changed lines. Split refactors from behaviour changes.
5. **Every blocking comment is actionable.** State severity, why it matters, and a concrete direction.
6. **Evidence over assertion.** "Tests pass" means the PR shows which tests were added/run and CI is green.
7. **The standard evolves.** Repeated review comments are a signal to add a lint, test, or checklist item (Section 9.4).

---

## 2. Review Scope

### 2.1 In scope (requires review before merge)

Everything that lands on `main`: source code, tests, migrations, website assets, CI workflows, deploy scripts, installers, configuration, and documentation.

### 2.2 Triggers and required depth

| Trigger | Examples | Minimum review | Required reviewers |
| :--- | :--- | :--- | :--- |
| **Standard change** | Feature, bug fix, refactor, test-only change, docs | Full checklist (Section 5) | 1 non-author reviewer |
| **Security-sensitive change** | Anything under `src/context/`, `src/change/`, `src/tools/`, `src/extensions/oauth.rs`, `src/extensions/mcp.rs`, `src/extensions/mod.rs`, `src/provider/`, `src/session/restore.rs`, `website/backend/server.py`, installers, `.github/`, auth/OAuth/OTP/CSRF/rate-limit code, secret handling, shell execution, file-path validation | Full checklist + **Security checklist** (5.5) | Security reviewer **and** maintainer |
| **TUI/CLI behaviour change** | Tool approval flow, agent loop, budget enforcement, session resume, model switch | Full checklist + parity check CLI ⇄ TUI | 1 non-author reviewer |
| **Dependency bump** | Dependabot PR (`build(deps)`) | CI green (`cargo test`, `cargo audit`, CodeQL) + release notes read for major/minor bumps | 1 non-author reviewer; **major** bump requires maintainer |
| **CI / release / ruleset change** | `.github/workflows/*`, release scripts, deploy scripts | Full checklist + Security checklist | Maintainer |
| **Docs-only** | `*.md`, `website/docs.html` text only | Accuracy + link/command check | 1 non-author reviewer |
| **Hotfix** | Production incident, security patch | CI green + focused checklist (5.1–5.5) | Maintainer; post-merge review within 2 business days (Section 8.5) |
| **Release tag** | `v*` tag triggering `release.yml` | Verify the merged state of `main` + changelog | Maintainer |

### 2.3 Out of scope / lightweight path

- Generated artifacts (`target/`, `Cargo.lock` inside a Dependabot PR, `__pycache__/`) — never hand-reviewed; verify provenance instead.
- Pure `cargo fmt` output with no semantic change (label `fmt-only`, single reviewer spot-check).
- Draft PRs and experimental branches — no review required until marked **Ready for review**; drafts must never be merged.

### 2.4 Change size guidance

| Size (additions + deletions, excluding lockfiles) | Expectation |
| :--- | :--- |
| ≤ 250 lines | Ideal. Normal review depth. |
| 251–400 lines | Acceptable if single-purpose. |
| 401–800 lines | Split, or justify in PR description and add label `size:exception`. |
| > 800 lines | Must be split (stacked PRs allowed) unless mechanical (rename, generated catalog) or an emergency hotfix. |

PRs mixing a refactor with a behaviour change are split even if small: refactor PR first (behaviour-preserving, tests unchanged), behaviour PR second.

### 2.5 Required artifacts per PR

- **Tests** for any behaviour change or bug fix (regression test reproducing the bug first).
- **Docs** updated when CLI flags, env vars, slash commands, endpoints, or user-visible behaviour change (`README.md`, `website/docs.html`, `SECURITY.md`).
- **Security note** in the PR description for security-sensitive changes: threat considered, boundary touched, why it is safe.
- **No secrets, credentials, `.env` contents, or local paths** in code, tests, or PR text.

---

## 3. Roles & Responsibilities

| Role | Who | Responsibilities |
| :--- | :--- | :--- |
| **Author** | Anyone opening a PR | Keep PR small and single-purpose; self-review the diff before requesting review; ensure CI is green; write a complete PR description (what/why/risk/evidence); add tests and docs; respond to every comment; re-request review after substantive changes. |
| **Primary reviewer** | Any maintainer or trusted contributor (assigned via `CODEOWNERS` or requested) | Read the whole diff; apply the relevant checklists; respond within SLA; classify every comment by severity; approve only when Section 6 criteria are met; verify claims (tests, manual checks) rather than trusting the description. |
| **Security reviewer** | Maintainer (and any contributor who has completed a security review of the area, e.g. prior audit author) | Required for security-sensitive paths (Section 2.2). Verifies trust boundaries, input validation, secret handling, error paths, and that tests cover abuse cases. Can place `security:hold`. |
| **Maintainer / Approver** | `@nuellpr` (merge rights) | Final approval and merge; resolves disagreements; owns ruleset, CI, and this standard; reassigns stale reviews; conducts post-incident reviews. |
| **Automation (CI bots)** | GitHub Actions, CodeQL, Dependabot, `cargo audit`, `test_server.py` | Enforce the mechanical baseline; block merge on failure. Automation never replaces human approval on security-sensitive paths. |

### 3.1 Reviewer assignment

1. `CODEOWNERS` requests the path owner automatically.
2. The author may suggest a reviewer in the PR description but cannot approve their own PR.
3. If the assigned reviewer is unavailable (OOO, conflict of interest), the maintainer reassigns within 1 business day.
4. For cross-cutting changes (e.g. provider + TUI + tests), one reviewer reads the whole diff; a second domain reviewer may be added for the sensitive part only.

### 3.2 Solo-maintainer fallback

When no second qualified reviewer is available:

- Standard and docs PRs: the author completes the **self-review checklist** in the PR body and waits for green CI; label `review:solo`.
- Security-sensitive PRs: prefer an external reviewer (second maintainer, trusted contributor, or a documented security review pass). If impossible, apply a **1 business day cooling-off** between opening and merge, record the reason in the PR, and label `review:solo` + `security:cooling-off`. Hotfixes are exempt from cooling-off but require a post-merge review within 2 business days.

### 3.3 RACI summary

| Activity | Author | Reviewer | Security reviewer | Maintainer |
| :--- | :---: | :---: | :---: | :---: |
| PR description, tests, docs | R | C | I | I |
| Code review & checklist | C | R | C (sensitive) | A |
| Security sign-off | I | C | R | A |
| Approval & merge | I | C | C | R/A |
| Escalation decision | I | C | C | R/A |
| Metrics & process update | C | C | C | R/A |

R = responsible, A = accountable, C = consulted, I = informed.

---

## 4. Review Workflow & SLAs

### 4.1 States

```
Draft ──► Ready for review ──► CI green ──► In review ──► Changes requested ──► Re-review ──► Approved ──► Squash merge ──► Branch auto-deleted
                                    │                         │
                                    └── CI red: author fixes   └── author pushes fixes + replies to every thread
```

1. **Self-review before requesting.** Author reads `git diff main...HEAD` end-to-end, removes debug code, checks the PR template, confirms CI is green.
2. **Request review.** Mark ready, fill the template, request the reviewer(s) from `CODEOWNERS`.
3. **Review.** Reviewer reads the diff top to bottom, applies Section 5, posts one consolidated review (not a drip of single comments), and chooses Approve / Request changes / Comment.
4. **Author responds.** Every comment gets a reply: fixed (with commit), or disagreed with reasoning. Resolve threads only after the reply is posted.
5. **Re-review.** Reviewer verifies fixes and unresolved threads; approves or requests further changes.
6. **Merge.** Approver confirms Section 6, then **Squash and merge** (or Rebase and merge) — merge commits are disabled by repo settings; linear history is required.

### 4.2 Service levels

| Event | Target | Breach action |
| :--- | :--- | :--- |
| First human response after "Ready for review" | ≤ 4 working hours (max 1 business day) | Author pings; maintainer reassigns (Section 8.3) |
| Complete review (approve / request changes) | ≤ 1 business day for ≤ 400 lines; ≤ 2 business days for larger or security-sensitive PRs | Escalate to maintainer |
| Re-review after author pushes fixes | ≤ 1 business day | Escalate |
| Security review | ≤ 2 business days (≤ 4 hours for hotfix/security patch) | Escalate to security reviewer / maintainer |
| Dependabot PR merge | ≤ 3 business days after green CI | Maintainer batch-handles weekly |
| Hotfix | Review started ≤ 2 hours, merged same day when CI green | Post-incident review within 2 business days |

### 4.3 Re-review rules

- Any new commit after approval requires re-approval **if** it changes logic, tests, or security-relevant files.
- Typo/doc-only follow-ups may be merged on the existing approval if the reviewer confirms in a comment.
- Force-pushes after review are not allowed on a PR under active review (they hide which comments were addressed); push new commits, squash on merge.

---

## 5. Review Checklists

Use the short form in `.github/pull_request_template.md`; the detailed items below are the reference. Mark non-applicable items **N/A** with a reason — never leave them blank.

### 5.1 Correctness

- [ ] The change does what the PR claims, and only that (no drive-by changes).
- [ ] Edge cases handled: empty input, `None`/`null`, zero/negative values, Unicode/non-ASCII, very long input, duplicate calls, concurrent/re-entrant calls.
- [ ] Error paths: failures are surfaced, not swallowed (`let _ =`, bare `except`, ignored `Result`); partial failures leave state consistent.
- [ ] State machines clean up after themselves (pending flags, review panels, queued prompts, armed approvals, modal state) — *recurring bug class in this repo*.
- [ ] CLI and TUI behave consistently for shared rules (approval, budget, plan mode, tool queue) — *recurring bug class*.
- [ ] Resource cleanup on all paths (temp files, child processes, DB transactions, listeners, spawned tasks).
- [ ] Async/background results are guarded against staleness (generation IDs, cancellation, late results after session switch).
- [ ] Tests: new behaviour has tests; bug fixes have a regression test that fails before the fix; tests assert behaviour, not implementation details; no sleeps/time flakes.
- [ ] Persistence/migrations: schema changes are idempotent, backward-compatible with existing DBs, and covered by a test.

### 5.2 Readability

- [ ] Names describe intent (`is_sensitive_segment`, `prune_stale_grants`) — no abbreviations that need decoding, no misleading names (`estimated_chars` must count chars, not bytes).
- [ ] Functions do one thing and fit on a screen; deeply nested `match`/`if` chains are extracted.
- [ ] Comments explain **why** (security invariant, trade-off, workaround), not **what** the next line does.
- [ ] User-facing strings are clear, consistent in language (Indonesian for CLI/TUI messages, English for code identifiers and API errors where already established), and actionable.
- [ ] Dead code, commented-out blocks, and unused imports/parameters removed.
- [ ] PR description lets a reviewer understand the change without reading the diff first.

### 5.3 Maintainability

- [ ] No duplicated logic where a shared helper exists (e.g. `sanitize_terminal_text`, `validate_oauth_url`, `is_safe_bearer_url`, `ContextPolicy`); new copies need a reason.
- [ ] New logic lives in the right module (`context/`, `change/`, `tools/`, `session/`, `provider/`, `extensions/`, `ui/app/`, `usage/`), not bolted onto `main.rs` or `server.py` handlers.
- [ ] Public APIs and persisted formats remain backward-compatible, or the migration/compat path is included.
- [ ] Constants and limits are named and documented (size caps, timeouts, retry counts).
- [ ] Error types are structured (`thiserror` enums in Rust, JSON error objects in `server.py`); no panics/unwraps on user- or model-controlled data.
- [ ] Configuration is explicit (env vars documented in README/docs, defaults safe).
- [ ] Tests are deterministic and isolated (temp dirs, in-memory DB, wiremock — no live network calls except `#[ignore]`d live tests).

### 5.4 Security

- [ ] **Trust boundaries respected:** workspace root containment (`ContextPolicy::validate_candidate`, symlink checks, `validate_new_file_target`), path traversal (`..`, absolute paths, Windows drive/UNC, NTFS ADS `:`), sensitive-file policy (`is_sensitive_segment`) still applied to new paths.
- [ ] **Secrets:** no hardcoded credentials; secrets only in `~/.dalang/.env`, env overlay, or DPAPI/`0600` stores; never logged, never in error messages, never in URLs/process args; `Debug` impls redact tokens.
- [ ] **Auth & sessions (`server.py`):** parameterized SQL only; cookie flags (`HttpOnly`, `SameSite`, `Secure`); Origin check for cookie-authenticated writes; OTP single-use + lockout + constant-time compare; session invalidation on password change/reset; no user enumeration in responses or timing.
- [ ] **OAuth/MCP:** PKCE `S256`, state validation, HTTPS/loopback URL validation, token bound to curated endpoint origin (`is_curated_oauth_endpoint`), no token attached to arbitrary URLs, stdio env scrubbed of secrets, size/time caps on HTTP bodies and child output.
- [ ] **Shell/tool execution:** denylist/guard updates cover new command forms; `Warn` verdicts still require confirmation in YOLO mode; approval prompts cannot be auto-accepted by type-ahead; model-supplied text is sanitized before terminal output (`sanitize_terminal_text`).
- [ ] **Untrusted input:** model output, repo instructions, file contents, MCP responses, HTTP request bodies are validated and size-capped; no `eval`, no shell interpolation of untrusted strings, no dynamic HTML without escaping.
- [ ] **Web frontend:** all DOM interpolation escaped (`escapeHtml`), no inline scripts (CSP `script-src 'self'`), external links `rel="noopener noreferrer"`, no secrets in `localStorage`.
- [ ] **Tests for abuse cases:** negative tests exist for the new boundary (traversal, oversized input, wrong origin, replayed OTP, wrong state, non-HTTPS URL).
- [ ] If the change weakens or removes a control, `SECURITY.md`/audit docs are updated and the risk is explicitly accepted by the maintainer.

### 5.5 Performance

- [ ] No blocking I/O or CPU-heavy work on the async runtime / UI thread (`spawn_blocking` for file scans, git, search; `server.py` work is bounded).
- [ ] No unbounded growth: channels, buffers, caches, maps, histories, logs, rate-limit buckets have caps or eviction.
- [ ] Hot paths avoid needless allocations and clones (per-frame TUI rendering, per-line lowercasing, per-request full-history clones).
- [ ] Network calls have connect/read/total timeouts and bounded retries; response/body sizes are capped.
- [ ] Database: queries use indexes or bounded scans; no N+1 in loops; transactions scoped tightly (`BEGIN IMMEDIATE` where read-modify-write).
- [ ] Large-input behaviour considered (big repos, 512 KB files, long conversations, many sessions) and documented limits updated.
- [ ] Perf claims include evidence (benchmark, profiling, or a measurement note in the PR).

### 5.6 Tests, Docs & Compatibility (all PRs)

- [ ] CI matrix green on Linux, Windows, macOS (`fmt --check`, `clippy -D warnings`, `cargo test --locked --all-targets`, `cargo audit`, `test_server.py`, `node --check website/*.js`, `bash -n`).
- [ ] CodeQL (JS/TS, Python) has no new high-severity alerts.
- [ ] User-visible changes documented (README, `website/docs.html`, `SECURITY.md`, help overlay / `SLASH_COMMANDS`).
- [ ] Release notes / changelog impact stated in the PR description.

---

## 6. Feedback & Severity

### 6.1 Comment severity taxonomy

Prefix every review comment with one of these tags:

| Tag | Meaning | Must be resolved before merge? |
| :--- | :--- | :--- |
| `[blocker]` | Bug, security hole, data loss, broken build, incorrect behaviour | **Yes** — hard block |
| `[major]` | Design flaw, missing edge case, missing test for a critical path, performance regression | **Yes**, or explicitly deferred to a linked issue with maintainer agreement |
| `[minor]` | Improvement worth doing soon; not release-blocking | Author decides; reply required |
| `[nit]` | Style/preference; non-blocking | Optional; author may resolve without change |
| `[question]` | Reviewer needs clarification to finish the review | Answer required |
| `[praise]` | Call out something done well | No |
| `[teach]` | Non-blocking growth note: the *why*, the general pattern, and a reference (doc/test/sibling code). Required at least once on non-trivial PRs (see `docs/CAPABILITY_PLAN.md` §3.1) | No — never blocks merge |

Examples:
- `[blocker] src/ui/app/submit.rs:170 — /undo deletes the new file but leaves the read grant; next request fails in read_all_granted(). Revoke the grant for was_new_file entries.`
- `[major] website/backend/server.py:1670 — profile name update is executed before password validation and rolled back on error. Validate all fields first.`
- `[nit] src/ui/app/commands.rs:88 — consider `trim_matches(['-', '_'])` instead of the closure.`

### 6.2 Reviewer etiquette

- Batch comments into one review; do not post a new comment for each line over hours.
- Ask a question when intent is unclear (`[question]`) instead of assuming a bug.
- Explain the risk and suggest a direction; link to the exact file/line and, where possible, to a failing test or doc.
- Distinguish blocking from non-blocking clearly; do not block on personal style.
- Do not expand scope: unrelated improvements become `[nit]` or a follow-up issue, not a `[blocker]`.
- Re-review only the delta plus any unresolved threads; do not re-litigate resolved decisions.
- On non-trivial PRs add one `[teach]` comment and an end-of-review summary: **1 strength · 1 growth area · 1 systemic action** (test, lint, checklist item, or automation). Growth feedback not tied to a code line goes to the 1:1, not the public PR thread.
- Match the guidance mode to the author's level in the area (directive → guided → collaborative → delegated); see `docs/CAPABILITY_PLAN.md` §3.1. Security/data-loss `[blocker]` comments are always directive.

### 6.3 Author etiquette

- Reply to **every** comment: `Fixed in <commit>` / `Won't fix: <reason>` / `Good catch — added test`.
- Push fixes as new commits during review; squash on merge.
- If you disagree, state the trade-off and escalate early (Section 7) rather than letting the thread stall.
- Never resolve a thread without a reply; never mark your own PR approved.

---

## 7. Approval Criteria (Definition of Ready to Merge)

A PR may be merged only when **all** of the following hold:

1. **Approval:** at least one approval from a non-author reviewer (or the solo-maintainer fallback in 3.2 is documented with labels).
2. **Security sign-off:** for security-sensitive paths (Section 2.2), an explicit approval from the security reviewer with the Security checklist marked.
3. **CI green:** all required checks pass on the latest commit — `test-and-lint (ubuntu-latest)`, `test-and-lint (windows-latest)`, `test-and-lint (macos-latest)`, CodeQL `analyze`.
4. **No open blockers:** every `[blocker]` resolved; every `[major]` resolved or deferred with a linked issue and maintainer agreement; every `[question]` answered; all threads resolved.
5. **Tests:** new/changed behaviour covered; regression test present for bug fixes; no ignored tests added without a reason.
6. **Docs:** updated where user-visible behaviour, flags, env vars, endpoints, or security posture changed.
7. **Scope & size:** single-purpose; within size guidance or labelled `size:exception` with justification.
8. **PR hygiene:** description complete (what, why, risk, test evidence), conventional-commit PR title (`feat:`, `fix:`, `docs:`, `refactor:`, `build:`, `chore:`), no secrets/debug artifacts, no unrelated files.
9. **Merge method:** **Squash and merge** (or Rebase and merge); linear history preserved; branch deleted after merge.

**Special cases**

- **Dependabot:** CI green + `cargo audit` clean + CodeQL; minor/patch bumps may be approved after a quick diff of the changelog link; major bumps require reading breaking changes and running the full local test suite.
- **Hotfix:** maintainer approval + CI green; the focused checklist may be abbreviated in the PR body but must be completed in the post-merge review (Section 8.5).
- **Docs-only:** 1 approval + command/link accuracy check; CI still required.
- **Break-glass (ruleset bypass):** only the maintainer, only for active incidents, documented in the PR with reason + follow-up review deadline (≤ 1 business day). A ruleset bypass without a post-merge review is a process incident.

---

## 8. Escalation Procedures

### 8.1 Escalation ladder

| Level | Situation | Who decides | Mechanism |
| :--- | :--- | :--- | :--- |
| **L0** | Normal disagreement or unclear comment | Author ↔ reviewer | PR thread; aim to resolve within 1 business day |
| **L1** | No agreement after 1 business day; design/approach deadlock; reviewer unresponsive | Maintainer | Comment in PR + label `needs:decision`; maintainer decides and records rationale |
| **L2** | Security disagreement, suspected vulnerability, weakened control, secret exposure | Security reviewer / maintainer | Label `security:hold`; **do not merge**; move details to the private channel in `SECURITY.md` if not yet public |
| **L3** | Process violation, repeated SLA misses, conduct issue, disagreement with maintainer decision | Project owner | Direct message / private issue; outcome recorded in the monthly review |

### 8.2 Security escalation (do not merge)

If any participant suspects a vulnerability introduced or exposed by the PR:

1. Add label `security:hold` and stop the merge.
2. Do not paste exploit details, tokens, or secrets in the public PR; use GitHub Private Vulnerability Reporting per `SECURITY.md`.
3. Security reviewer assesses within 4 working hours; outcome is either a fix commit + re-review, or a documented risk acceptance in `SECURITY.md`.

### 8.3 Stale review / unresponsive reviewer

| Elapsed | Action |
| :--- | :--- |
| > 1 business day without first response | Author pings the reviewer in the PR and via direct channel |
| > 2 business days | Maintainer reassigns to another qualified reviewer; original reviewer is informed |
| Author unresponsive to `[blocker]`/`[question]` for 5 business days | Label `stale`; after 10 business days the PR may be closed (reopenable) |

### 8.4 Unresponsive author / abandoned PR

Maintainer comments once, waits 5 business days, labels `stale`, closes after 10 business days. The branch may be kept; a new PR can reference it.

### 8.5 Hotfix and incident review

1. Author opens a PR labelled `hotfix` with a minimal diff and the incident reference.
2. Maintainer reviews within 2 hours; CI must be green unless break-glass applies.
3. Merge, then deploy per runbook.
4. Within 2 business days: post-merge review (full checklist) recorded as a PR comment; any gap becomes a follow-up issue.
5. If a defect escaped because a review missed it, add a checklist item or automated check (Section 9.4).

### 8.6 Conflict of interest

A reviewer who authored or co-authored the change cannot be the sole approver. If the only available reviewer is the author, the solo-maintainer fallback (3.2) applies.

---

## 9. Tracking & Measuring Review Effectiveness

### 9.1 Data sources

- **GitHub PR data** (REST API / Insights): `created_at`, `merged_at`, `additions`, `deletions`, `changed_files`, `commits`, reviews (`state`, `submitted_at`, `user`), review comments, issue comments, labels, check runs.
- **Labels used for metrics:** `hotfix`, `security`, `size:exception`, `review:solo`, `security:cooling-off`, `needs:decision`, `security:hold`, `stale`, `fmt-only`, plus Dependabot author (`app/dependabot`).
- **CI & security tooling:** GitHub Actions results, CodeQL alerts, `cargo audit` advisories.
- **Post-merge defects:** issues labelled `bug` that reference a PR/commit; security findings from audits (`SECURITY_AUDIT.md`, `AUDIT_*.md`) and private reports.

A ready-to-run collector lives in `scripts/review_metrics.py` (stdlib only; uses `GITHUB_TOKEN` or falls back to unauthenticated reads for public repos). It prints a Markdown report and optional JSON.

```bash
# Monthly report for merged PRs since a date
GITHUB_TOKEN=<token> python3 scripts/review_metrics.py \
  --repo nuellpr/Dalang-Harness --since 2026-12-01 --format md
```

### 9.2 Metric definitions, targets, cadence

| Metric | Definition / formula | Target | Cadence |
| :--- | :--- | :--- | :--- |
| **Review coverage** | Human-authored merged PRs with ≥ 1 approval from a non-author, non-bot reviewer ÷ human-authored merged PRs | 100% (solo-mode PRs labelled `review:solo` reported separately) | Monthly |
| **First-response time** | Median hours from PR `created_at` to earliest non-author human review/comment (human-authored PRs) | ≤ 8 working hours | Monthly |
| **Review dwell time** | Median and p90 hours from `created_at` to `merged_at` (human-authored PRs) | Median ≤ 24 h, p90 ≤ 48 h | Monthly |
| **PR size** | Median changed lines (additions + deletions; Dependabot excluded); share of human PRs > 400 lines | Median ≤ 250; > 400 lines ≤ 15% | Monthly |
| **Review depth** | Median human review comments per 100 changed lines (human-authored PRs with > 0 lines) | ≥ 1.0 for non-trivial PRs (monitor trend; not a quota) | Monthly |
| **Rubber-stamp rate** | Approved human PRs with zero non-author human comments ÷ approved human PRs | ≤ 20% | Monthly |
| **Rework rate** | Reviewed human PRs receiving ≥ 1 `CHANGES_REQUESTED` review ÷ reviewed human PRs | Monitor; falling trend | Monthly |
| **CI first-pass rate** | PRs whose checks are all successful at merge ÷ merged PRs with check runs | ≥ 85% | Monthly |
| **Security review compliance** | Security-sensitive human PRs with security reviewer approval ÷ security-sensitive human PRs | 100% | Monthly |
| **Defect escape rate** | Post-merge `bug`/security issues attributable to PRs merged in the window ÷ human-authored PRs in that window (pass `--escaped-bugs N`) | Falling trend; **0** critical/security escapes | Monthly / quarterly |
| **Hotfix rate** | `hotfix` PRs ÷ merged PRs | ≤ 5% | Quarterly |
| **Escalation rate** | PRs reaching L1+ ÷ merged PRs | Monitor; investigate any upward trend | Quarterly |
| **Checklist compliance** | Sampled PRs with template fully filled (incl. N/A reasons) ÷ sampled PRs | ≥ 95% | Quarterly sample (≥ 10 PRs or all if fewer) |
| **Dependabot latency** | Median days from Dependabot PR open to merge | ≤ 3 business days | Monthly |

### 9.3 Reporting & cadence

- **Weekly (15 min):** triage open PRs — anything without a first response > 1 business day, any `security:hold` / `needs:decision`, Dependabot backlog.
- **Monthly (30 min):** run `review_metrics.py`, compare against targets and the previous month, record notable PRs (exemplary reviews and escapes). One action item per missed target, assigned to the maintainer.
- **Quarterly (60 min):** deep-dive sample of 10 merged PRs scored against Section 5 checklists; review defect escapes; update this standard, checklists, PR template, and automation. Increment the version table at the top.

### 9.4 Closing the loop (process improvement rule)

- **Automate the third repetition:** if the same comment appears in three reviews, add a lint, test, CI check, or checklist item so it is caught mechanically.
- **Every escaped defect** gets a root-cause note in the post-mortem: missing test? missing checklist item? missing automation? Update the corresponding artifact in the same PR as the fix.
- **Checklist pruning:** remove items that are fully automated or never catch anything; keep the checklist short enough to be completed honestly.

### 9.5 Anti-gaming guardrails

- Never optimize comment count alone — pair **review depth** with **defect escape rate** and **dwell time**.
- Never trade security review compliance for speed; hotfixes are the only bypass and are always followed by post-merge review.
- Metrics describe the process, not individuals; they are reviewed by the maintainer, not used to rank contributors.
- A green CI is necessary, not sufficient: the rubber-stamp and defect-escape metrics exist to detect "approve without reading".

---

## 10. Tooling & Automation Map

| Control | Where | Enforced? |
| :--- | :--- | :--- |
| PR required, linear history, required checks, no bypass | GitHub ruleset on `main` | Yes |
| Format, clippy `-D warnings`, tests, `cargo audit`, `test_server.py`, `node --check`, `bash -n`, CodeQL | `.github/workflows/ci.yml`, `codeql.yml` | Yes (required checks) |
| Dependency updates | `.github/dependabot.yml` | Automated PRs |
| Release builds (4 targets) + checksums | `.github/workflows/release.yml` | On tag |
| Path-based reviewer routing | `.github/CODEOWNERS` | Requested reviewers (ruleset currently requires 0 approvals → process requires ≥ 1 non-author approval) |
| PR checklist & self-review | `.github/pull_request_template.md` | Convention (audited via checklist compliance) |
| Review metrics | `scripts/review_metrics.py` | Monthly manual run |
| Secret scanning / vulnerability alerts | GitHub repository security settings | Recommended on |

**Human review focuses on what CI cannot see:** intent vs implementation, edge cases, state cleanup, CLI/TUI parity, threat modelling, error-path honesty, naming/design, and test quality (a passing test that asserts nothing is a `[blocker]`).

---

## 11. Appendices

### A. Reviewer quick card

1. Read the PR description and linked issue; does the diff match the stated intent?
2. Scan for **known failure patterns in this repo**:
   - state left behind after an action (grants, review panel, queued prompts, pending approvals);
   - rule implemented in CLI but forgotten in TUI (or vice versa);
   - sanitization/escaping applied on one output path but not its siblings;
   - denylist extended for one name but not its variants;
   - error swallowed (`let _ =`, `except Exception: pass`) or partial update committed/rolled back silently;
   - timing or response differences that leak account existence;
   - unbounded buffers/caches/loops.
3. Verify tests actually fail without the fix (ask for evidence if unclear).
4. Apply the security checklist for sensitive paths; stop with `security:hold` if in doubt.
5. Classify every comment with a severity tag; approve only when Section 6 is satisfied.

### B. Severity examples (from this repository's audits)

| Tag | Example |
| :--- | :--- |
| `[blocker]` | `/undo` deletes a newly created file but leaves its read grant → all subsequent requests fail. |
| `[blocker]` | OAuth bearer token can be attached to an arbitrary endpoint via synced plugin config. |
| `[major]` | TUI does not enforce the project budget while CLI does. |
| `[major]` | Sensitive-file policy misses `*.pem` / `id_rsa`, and read-only tools run without approval. |
| `[minor]` | `estimated_chars()` counts bytes instead of Unicode characters, triggering compaction early. |
| `[nit]` | Prefer `trim_matches(['-', '_'])` over a closure. |
| `[question]` | Is the `pending_session_delete` state cleared when leaving the Sessions view? |

### C. Metrics collector (baseline)

Run the collector after each month and paste/attach the output to the monthly review note. The first baseline is stored in `docs/review-metrics-baseline.md` (generated 2026-12-20, merged PRs since 2026-12-01: 14 total — 4 human, 10 Dependabot).

Baseline highlights and what they imply:

| Signal | Baseline | Implication |
| :--- | :---: | :--- |
| Review coverage (human PRs) | 0% | No PR had a non-author approval before merge → adopt the approval rule + `CODEOWNERS` routing. |
| Review depth (comments / 100 lines) | 0.0 | Zero human review comments recorded → checklists and severity tags are needed to make reviews substantive. |
| Security review compliance | 0% (2 sensitive PRs) | Security-sensitive changes merged without recorded sign-off → enforce `security:hold` and the Security checklist. |
| PR size (median / share > 400 lines) | 1509 lines / 66.7% | PRs are too large for effective review → split work; use `size:exception` only when justified. |
| CI green at merge | 100% | Automation baseline is solid; human review can focus on semantics. |
| Dependabot latency | 0.0 days | Dependency PRs are merged promptly; keep it ≤ 3 business days. |

Re-run monthly with `--escaped-bugs <count>` once post-merge defect labels are in use to populate defect escape rate. Do not treat the first months as performance judgements — they are the starting point the targets are measured against.

### D. Standard change log

| Version | Date | Change |
| :--- | :--- | :--- |
| 1.0 | 2026-12-20 | Initial standard, PR template, CODEOWNERS, metrics collector. |
| 1.1 | 2026-12-20 | Added `[teach]` severity tag, mentoring review summary, progressive guidance modes; linked `docs/CAPABILITY_PLAN.md` and `scripts/quality_gate.sh`. |
