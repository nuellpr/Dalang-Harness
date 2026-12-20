# Engineering Capability & Mentorship Plan — Dalang Harness

| Field | Value |
| :--- | :--- |
| Owner | Maintainer / Tech Lead (`@nuellpr`) |
| Version | 1.0 (2026-12-20) |
| Horizon | 90-day rollout, then quarterly review |
| Applies to | Everyone who writes or reviews code in `nuellpr/Dalang-Harness` (Rust CLI/TUI, Python Web API, static website, CI/CD) |
| Related documents | `CODE_REVIEW.md` (review standard), `SECURITY.md`, `AUDIT_2026-12-20.md`, `docs/review-metrics-baseline.md`, `docs/capability-scorecard.csv`, `scripts/review_metrics.py`, `scripts/quality_gate.sh` |

---

## 0. How to use this plan

This plan connects three things that usually run in isolation: **skills**, **senior review**, and **quality gates**. It is intentionally small and low-ceremony: every ritual produces an artifact (a review comment, a clinic note, a metric, a test, an automation) and every month has one focus theme.

**Assumptions to validate in Week 1 calibration** (adjust numbers, not the structure):

- Team size 2–5 engineers; today one maintainer is effectively the only senior reviewer (bus factor = 1).
- Mixed profiles: Rust core/TUI, Python Web API, frontend/JS, CI/ops — people may cover more than one.
- Time budget for mentorship: ~4–5 hours/week of senior time and ~1–2 hours/week per engineer, taken from normal PR work rather than added on top.
- The baseline data below comes from the 16–20 Dec 2026 audits and the first run of `scripts/review_metrics.py`; skill levels are **initial hypotheses** to be confirmed in the Week 1 calibration session.

---

## 1. Where we are today (baseline)

| Signal | Current baseline (2026-12-20) | What it tells us |
| :--- | :--- | :--- |
| Security/quality audit #1 (16 Dec) | 1 High, 5 Medium, many Low | Security boundaries were implemented well in places but not systematically verified |
| Audit #2 (20 Dec) | 5 Medium, 15 Low, 2 perf notes — all fixed with regression tests | Recurring bug classes: state cleanup, CLI⇄TUI parity, partial sanitization, denylist gaps, silent partial failures |
| CodeQL alerts | 4 found → 0 open (all `fixed`) | SAST is useful here; JS/Python covered, Rust only via clippy/tests/audit |
| Review coverage (human PRs) | **0%** | No PR had a non-author approval before merge |
| Review depth | **0.0** comments per 100 changed lines | Reviews were effectively absent — quality depended on the author alone |
| PR size | median **1,509** lines; **66.7%** of PRs > 400 lines | PRs too large to review well; encourages rubber-stamping |
| Security review compliance | **0%** (2 sensitive PRs) | Sensitive paths merged without recorded security sign-off |
| CI green at merge | **100%** | Automation baseline is solid — keep it that way |
| Tests | 164 Rust lib + 16 integration (1 ignored live) + Python self-check suite | Good breadth, but coverage is not measured and security negative tests were added late |
| Ruleset / CI | PR required, linear history, 5 required checks, Dependabot, `cargo audit` | Strong mechanical gate; the human/learning layer is what is missing |

**Conclusion:** the tooling layer is ahead of the people layer. The fastest lever is not more tools — it is **structured senior review that teaches**, **small PRs**, **regression-first testing**, and **two or three automations** that remove the most repeated mistakes.

---

## 2. Key skill gaps (prioritized)

Levels: **1 Aware · 2 Guided · 3 Independent · 4 Proficient (reviews others) · 5 Expert (coaches)**. Full rubric in Appendix A.

| ID | Gap | Evidence in this repository | Target behaviour | Priority |
| :--- | :--- | :--- | :--- | :---: |
| **G1** | **State-lifecycle & error-path discipline** | `/undo` left a read grant behind → session bricked; review panel kept `review = Some` blocking the queue; overlay vs F-key desync; `/api/auth/profile` rolled back a name update silently; legacy MCP error stalled the turn; parallel tool batch could drop a `tool_result` | Every state transition has an explicit cleanup path and a test; no silent `let _ =` on user-visible failure paths; partial failures are surfaced | **P0** |
| **G2** | **Security mindset & threat modelling** | Sensitive-file denylist missed keys/credential stores; OAuth discovery could be pointed at loopback; sanitization applied to one output path but not siblings; timing/enumeration in auth; ReDoS + header splitting flagged by CodeQL | Each PR states the trust boundary and threat considered; negative tests for abuse cases; Security checklist used fluently, not mechanically | **P0** |
| **G3** | **Test design (regression-first, negative, deterministic)** | Many early fixes shipped without a failing-then-passing regression test; tests concentrated on happy paths; coverage never measured | Bug fix PRs start with a reproducing test; every security boundary has negative tests; no sleeps/live network in CI tests; diff coverage measured | **P1** |
| **G4** | **Review craft (giving and receiving)** | 0% coverage, 0 comments/100 lines, median PR 1,509 lines, 66.7% > 400 lines | Reviewers give specific, severity-tagged, teaching feedback; authors split PRs and provide test evidence; review depth ≥ 1.0/100 lines | **P0** |
| **G5** | **Async / performance reasoning & measurement** | Blocking scans on the async runtime, per-frame TUI rebuilds, unbounded buffers, per-line allocations; optimizations were found by reading, not by profiling | "Measure → bound → optimize → re-measure"; benchmarks/profiling notes in perf PRs; every buffer/cache has a cap | **P1** |
| **G6** | **Web/API robustness (Python stdlib)** | Backtracking email regex (ReDoS), header value not stripped at the sink, unhandled `IntegrityError`, per-email lock race, `print()`-only logging | Linear-time validators, validate-before-mutate, explicit transaction boundaries, structured logs, abuse tests in `test_server.py` | **P1** |
| **G7** | **Modular design & refactoring discipline** | `server.py` ~2k lines in one handler class; TUI state machine historically in one 4.5k-line file (split done); refactors mixed with behaviour changes | New logic lands in the right module; refactor PRs are behaviour-preserving with tests unchanged; design note for large/new modules | **P2** |
| **G8** | **CI/CD, supply chain & operability** | Dependabot PRs sometimes stale (#14/#17); no coverage or review-metrics automation; release binaries unsigned (checksum TOFU); no structured logging/health detail | Monthly metrics automation, coverage visible in CI, zero stale dependency PRs, release signing/SBOM evaluated, runbook for deploy/rollback | **P2** |

### 2.1 Skills matrix (hypothesis — confirm in Week 1)

Ratings are the **team minimum for the role**, not an individual performance score. `Cur → 90d target`.

| Skill | Core Rust engineer | Web/API engineer | Frontend / generalist | Maintainer / reviewer |
| :--- | :---: | :---: | :---: | :---: |
| Rust ownership, errors, async discipline (G1, G5) | 2 → 3 | 1 → 2 | 1 → 2 | 4 → 4 |
| Security & threat modelling (G2, G6) | 2 → 3 | 2 → 3 | 2 → 3 | 4 → 4 |
| Test design (G3) | 2 → 3 | 2 → 3 | 2 → 3 | 4 → 4 |
| Review craft (G4) | 2 → 3 | 2 → 3 | 2 → 3 | 4 → 4 |
| Performance reasoning (G5) | 2 → 3 | 2 → 2 | 2 → 2 | 4 → 4 |
| Modular design (G7) | 2 → 3 | 2 → 2 | 2 → 2 | 4 → 4 |
| Web backend / Python (G6) | 1 → 2 | 3 → 4 | 2 → 2 | 4 → 4 |
| CI/CD & supply chain (G8) | 2 → 2 | 2 → 2 | 2 → 2 | 3 → 4 |

**Rule of two:** every security-sensitive module in `.github/CODEOWNERS` must have **at least two people at level ≥ 3** by the end of Q1 — this removes the bus-factor of 1.

---

## 3. Senior developer review & mentorship structure

Three channels, each with a fixed slot and an artifact. If a session produces no artifact (comment, note, test, automation, decision), it is cancelled.

### 3.1 Channel 1 — PR review as daily mentorship (every PR)

Use the 3-pass review from `CODE_REVIEW.md` §5, plus a **teaching layer**:

1. **Pass 1 — intent & scope (≤ 5 min):** does the PR do what it says, nothing more, and is it small enough?
2. **Pass 2 — risk (correctness, security, edge cases):** run the Section 5 checklists; tag every comment with `[blocker]` / `[major]` / `[minor]` / `[nit]` / `[question]` / `[praise]`.
3. **Pass 3 — craft (readability, maintainability, performance, tests):** add **one `[teach]` comment** on non-trivial PRs: the *why* behind a comment, the general pattern, and a pointer (doc, RFC, snippet) — e.g. "state flags must be cleared in `reset_transient_session_state`; here is the sibling case in `keys.rs`". `[teach]` is always non-blocking.
4. **End-of-review summary** (required on non-trivial PRs): *1 strength · 1 growth area · 1 systemic action* (add a test, lint, checklist item, or automation). Systemic actions become issues labelled `quality` and are reviewed at the monthly metrics meeting.

**Comment template**

```
[severity] file:line — <observation>
Why: <risk or principle>
Suggestion: <concrete direction or question>
[teach] Pattern: <general rule> · Reference: <doc/test/sibling code>
```

**Progressive guidance (match the mode to the author's level in that area):**

| Author level | Mode | What the senior does | What the senior does **not** do |
| :---: | :--- | :--- | :--- |
| 1–2 | **Directive** | Pairs or provides the fix direction, walks through the code together, links the exact pattern | Leave the author to guess a security fix alone |
| 2–3 | **Guided** | Asks "what happens if the file is deleted here?", points to the checklist item | Hand over the patch before the author has tried |
| 3–4 | **Collaborative** | Discusses trade-offs, challenges assumptions, reviews the author's proposed fix | Rewrite the design |
| 4–5 | **Delegated** | Reviews outcome and risk only; asks the author to mentor someone else on the same pattern | Nitpick style |

**Hard rules:** security/data-loss `[blocker]` comments are always directive; growth feedback that is not tied to a code line goes to the 1:1, not the public PR thread.

### 3.2 Channel 2 — Weekly Code Clinic (45 min, standing slot)

| Segment | Time | Content |
| :--- | :---: | :--- |
| PR walkthrough | 15 min | One real PR (rotating author) — author explains decisions, senior asks 3 questions ("what breaks if…?"), group identifies one missing test |
| Pattern mini-lesson | 15 min | One theme from Section 2 (see workshop catalog, Appendix D), using code from this repository |
| Open floor | 15 min | Blockers, design questions, "should I refactor this?" — decisions recorded in the notes |

Artifact: 5-line note in the clinic log (decisions + one action item with owner). No slides required.

### 3.3 Channel 3 — Bi-weekly 1:1 & growth check-in (30 min)

Template in Appendix B. Standing agenda: wins since last time → blockers → one skill focus (from the matrix) → feedback both directions → one action item. The senior also asks for feedback on their own reviews ("was my comment clear? did I give away the answer too early?").

### 3.4 Monthly workshop & quarterly architecture review

- **Monthly workshop (60–90 min):** hands-on, one theme, real repository code; output is a merged improvement (test, refactor, doc, or automation), not just notes.
- **Quarterly architecture review (90 min):** walk one module end-to-end (e.g. OAuth/MCP flow, session store, TUI state machine), update the risk list, re-score the skills matrix, and refresh this plan.

### 3.5 Shadow-review & pairing program (how reviewers are made)

1. **Shadow review:** the mentee writes their review first (comments in a scratch doc), the senior reviews independently, then a 20-minute compare-and-debrief: what did each catch, what was missed, why. The mentee posts the merged review under their name.
2. After **3 successful shadow reviews** in an area, the mentee becomes a **backup reviewer** for that area and is added to `.github/CODEOWNERS` for it.
3. **Pairing rotation:** each engineer pairs with the senior on one security-sensitive or complex PR per month (driver/navigator swap halfway). The junior drives; the senior asks questions rather than taking the keyboard.

### 3.6 Roles, time budget & avoiding the mentor bottleneck

| Role | Responsibility | Time / week |
| :--- | :--- | :--- |
| Tech Lead / Maintainer | Owns this plan, runs clinic & 1:1s, final escalation, monthly metrics review | ~4–5 h |
| Reviewer of the week (rotates) | First responder on new PRs (≤ 4 working hours), applies Section 5 checklists, tags `[teach]` | ~2–3 h |
| Senior reviewer bench | Second reviewer on security-sensitive PRs; shadow-review debriefs | ~1–2 h |
| Author / mentee | Small PRs, self-review, regression tests, replies to every comment, brings one question to clinic | ~1–2 h |

Guardrails: max 2 reviews/day per senior (deep review beats volume); if the senior is unavailable > 1 business day, `CODE_REVIEW.md` §8.3 applies; once two people reach level ≥ 3 in an area, rotate the primary reviewer so knowledge spreads.

---

## 4. Code quality standards & workflows to adopt

`CODE_REVIEW.md` remains the **source of truth** for review scope, roles, checklists, severity, approval criteria, and escalation. This section adds the minimum coding standards and the day-to-day workflows that make those standards teachable.

### 4.1 Standards stack

| Layer | Artifact | Enforced by |
| :--- | :--- | :--- |
| Review process | `CODE_REVIEW.md`, `.github/pull_request_template.md`, `.github/CODEOWNERS` | Ruleset + human review |
| Security model | `SECURITY.md`, audit reports | Security checklist + `security:hold` |
| Rust | `cargo fmt`, `clippy -D warnings`, tests, `cargo audit` | CI (3 OS) |
| Python Web API | `website/backend/test_server.py`, CodeQL | CI |
| Frontend | `node --check`, CSP, escaping rules | CI + review |
| Local gate | `scripts/quality_gate.sh` | Author runs before requesting review |
| Metrics | `scripts/review_metrics.py`, `docs/review-metrics-baseline.md` | Monthly review |

### 4.2 Non-negotiable coding rules (the "always" list)

**Rust (`src/`)**
1. `cargo fmt --check`, `clippy --locked --all-targets -- -D warnings`, and all tests pass locally (`scripts/quality_gate.sh`).
2. Structured errors (`thiserror`); no `unwrap`/`expect`/panics on user-, model-, or file-controlled data.
3. No silent failure on state-changing operations (`let _ =` requires a comment explaining why ignoring is safe).
4. Every new state flag/queue/modal/approval is cleared in the reset path (`reset_transient_session_state` or its sibling) and covered by a test.
5. Shared rules (approval, budget, plan mode, tool queue) are implemented once or tested for CLI ⇄ TUI parity.
6. Blocking I/O or heavy CPU runs in `spawn_blocking` / a blocking thread, never on the async runtime or UI thread.
7. Every buffer, channel, cache, and history has an explicit bound; every network call has a timeout and a body cap.
8. Model- or file-derived text is sanitized (`sanitize_terminal_text`) before reaching the terminal.
9. Paths are validated through `ContextPolicy` (`validate_candidate`, `validate_new_file_target`, `is_sensitive_rel_path`) — never joined manually.
10. A bug fix ships with a regression test that fails before the fix.

**Python Web API (`website/backend/`)**
1. Parameterized SQL only; validate all fields **before** any `UPDATE`/`INSERT`; commit or roll back explicitly.
2. Input validation is linear-time — no backtracking regex on request data (`is_valid_email` is the pattern to copy).
3. Any value placed into an HTTP header is stripped of CR/LF at the sink (`_send_redirect`), even if the caller already sanitized it.
4. Authentication responses are uniform in body and timing; secrets never appear in logs, errors, or redirects.
5. Every new endpoint/branch has a test in `test_server.py` using the fake OTP sender / Google exchanger (no live network).
6. Prefer stdlib; no new runtime dependency without a maintainer decision recorded in the PR.

**JavaScript / HTML (`website/`)**
1. All dynamic DOM content goes through `escapeHtml` / `textContent`; no inline event handlers (CSP `script-src 'self'`).
2. External links get `rel="noopener noreferrer"`; user input is never concatenated into `innerHTML`.
3. `node --check` passes for every modified file (CI checks all five bundles).

**Tests & docs**
1. Deterministic tests only: temp dirs, in-memory SQLite, wiremock/fake servers; live-network tests are `#[ignore]`d.
2. Test names describe behaviour; a security boundary gets at least one negative test.
3. User-visible behaviour, flags, env vars, endpoints, or security posture → update README / `website/docs.html` / `SECURITY.md` in the same PR.

### 4.3 Quality gates (end-to-end)

```
Local:   scripts/quality_gate.sh  (fmt · clippy · tests · test_server · node --check · py_compile · bash -n)
   │
PR:      template filled · self-review · CI green (ubuntu/windows/macos) · CodeQL · 1 non-author approval
         · security sign-off for sensitive paths · no open [blocker]/[major]
   │
Merge:   squash/rebase only · linear history · branch deleted
   │
Post:    CodeQL on main · cargo audit (CI) · monthly review_metrics.py · quarterly capability review
   │
Release: tag v* → 4-target build + SHA256SUMS → release checklist (smoke test, notes, rollback plan)
```

### 4.4 Workflows

| Workflow | Trigger | Steps | Evidence of done |
| :--- | :--- | :--- | :--- |
| **Bug fix** | Defect or audit finding | Reproduce → write failing regression test → fix root cause → `quality_gate.sh` → PR referencing the finding → review → squash | Test fails before / passes after; PR links finding ID |
| **Security-sensitive change** | Sensitive path per `CODE_REVIEW.md` §2.2 | Write threat note (boundary, threat, why safe) → implement with negative tests → security reviewer sign-off → `security:hold` if any doubt | Threat note in PR + abuse tests + sign-off |
| **Refactor** | Code smell or design debt | Add/confirm tests first → behaviour-preserving commits → no unrelated fixes → PR states "no behaviour change" | Tests unchanged and green; diff is mechanical or well-scoped |
| **Design-first** | > 400 lines, new module/endpoint, schema change, new dependency | 1-page design note (Appendix E) in an issue → 15-min design review at clinic → implement in small PRs | Issue with decision + linked PRs |
| **Dependency bump** | Dependabot PR | CI green + read changelog for minor/major → merge within 3 business days; close obsolete PRs | No Dependabot PR older than 3 business days |
| **Incident / hotfix** | Production issue | Minimal fix PR labelled `hotfix` → maintainer review ≤ 2 h → merge/deploy → post-merge review within 2 business days → follow-up issue if a gap escaped | Post-merge review comment + follow-up issue |

---

## 5. Concrete next steps — 30 / 60 / 90 days

### Week 1 — Calibration (days 1–7)

| # | Action | Owner | Output |
| :---: | :--- | :--- | :--- |
| 1 | Run `scripts/quality_gate.sh` on `main`; fix any local drift so every engineer has a green baseline | Maintainer | Green local gate |
| 2 | Measure test coverage baseline (`cargo llvm-cov --workspace --summary-only` or `cargo tarpaulin`), record in scorecard | Maintainer | Coverage baseline number |
| 3 | Self-assessment + 20-min calibration conversation per engineer against Appendix A; agree 2 focus skills each | Maintainer + each engineer | Filled skills matrix + individual focus |
| 4 | Announce the two team themes for the quarter: **G1 state/error discipline** and **G2 security mindset** (G4 review craft runs continuously) | Maintainer | This plan updated with confirmed ratings |
| 5 | Book recurring slots: weekly clinic (45 min), bi-weekly 1:1s (30 min), monthly workshop (90 min); pick reviewer-of-the-week rotation | Maintainer | Calendar invites |
| 6 | Apply labels `quality`, `teach`, `design-note`, `mentor` in GitHub; enable private vulnerability reporting if not already on | Maintainer | Labels exist |

### Days 8–30 — Foundations

- Run the weekly clinic twice; each session produces one action item and one merged improvement.
- Every human PR gets a **3-pass review with at least one `[teach]` comment** and an end-of-review summary.
- Start **shadow reviews**: each engineer shadows one PR per two weeks.
- First **pairing session** on a security-sensitive PR (OAuth/MCP or Web API auth).
- Add two automations from repeated review comments (candidates: diff coverage check in CI; `quality_gate.sh` mention in PR template; a lint or test for a repeated pattern).
- **Milestone check (day 30):** review coverage ≥ 50%, median PR ≤ 600 lines, security review compliance 100%, first monthly metrics report published.

### Days 31–60 — Practice & reinforcement

- Monthly workshop #1: *State machines & cleanup paths* (Appendix D).
- Each engineer posts **at least one independent review** (after shadow debrief) and completes one shadow review.
- Second pairing rotation; clinic theme: *Threat modelling an endpoint / a tool boundary*.
- Add coverage reporting to CI (informational, non-blocking) and a diff-coverage target for changed lines.
- Clean up Dependabot backlog; keep latency ≤ 3 business days.
- **Milestone check (day 60):** review coverage ≥ 80%, median PR ≤ 400 lines, > 400-line share ≤ 20%, review depth ≥ 0.8/100 lines, rubber-stamp ≤ 20%, one engineer becomes backup reviewer in a second area.

### Days 61–90 — Independence & consolidation

- Monthly workshop #2: *Testing security boundaries & regression-first bug fixing* (Appendix D).
- Each engineer **independently reviews two PRs** with senior spot-check only; update `.github/CODEOWNERS` for areas that now have two qualified reviewers.
- Run the **quarterly architecture review**: re-score the skills matrix, review the scorecard, confirm next quarter's two themes.
- Publish Q1 goals: keep P0 targets, pick two new themes from remaining gaps (G3/G5/G6).
- **Milestone check (day 90):** review coverage 100% (excluding documented solo-mode PRs), median PR ≤ 250 lines, review depth ≥ 1.0, security review compliance 100%, zero open High/Medium audit findings older than 30 days, every sensitive module has ≥ 2 people at level ≥ 3.

### Ongoing cadence

| Cadence | Ritual | Duration | Artifact |
| :--- | :--- | :---: | :--- |
| Per PR | 3-pass review + `[teach]` + summary | 30–45 min | PR review |
| Weekly | Code Clinic + PR triage | 45 + 15 min | Clinic note + action item |
| Bi-weekly | 1:1 growth check-in | 30 min | Action item in 1:1 notes |
| Monthly | Metrics review + workshop | 30 + 60–90 min | Metrics report + merged improvement |
| Quarterly | Architecture review + retro + plan update | 90 min | Updated plan, skills matrix, scorecard |

---

## 6. Measurable goals & tracking

All metrics are team-level process indicators, never individual performance ratings. Collect monthly with the same method; record values in `docs/capability-scorecard.csv` and the monthly review note.

### 6.1 Code quality & review metrics (source: `scripts/review_metrics.py`)

| Metric | Baseline (20 Dec) | Day 30 | Day 60 | Day 90 | Day 180 |
| :--- | :---: | :---: | :---: | :---: | :---: |
| Review coverage (human PRs with non-author approval) | 0% | ≥ 50% | ≥ 80% | 100%* | 100%* |
| PR size — median changed lines | 1,509 | ≤ 600 | ≤ 400 | ≤ 250 | ≤ 250 |
| PRs > 400 lines | 66.7% | ≤ 40% | ≤ 20% | ≤ 15% | ≤ 10% |
| Review depth (human comments / 100 lines) | 0.0 | ≥ 0.5 | ≥ 0.8 | ≥ 1.0 | ≥ 1.0 |
| Security review compliance | 0% | 100% | 100% | 100% | 100% |
| Rubber-stamp rate | n/a | measured | ≤ 20% | ≤ 20% | ≤ 10% |
| First response (median) | n/a | ≤ 8 working h | ≤ 8 working h | ≤ 4 working h | ≤ 4 working h |
| Review dwell (median / p90) | 0.2 h / 0.3 h | ≤ 24 h / ≤ 48 h | ≤ 24 h / ≤ 48 h | ≤ 24 h / ≤ 48 h | ≤ 16 h / ≤ 32 h |
| CI green at merge | 100% | 100% | ≥ 85% | ≥ 85% | ≥ 90% |
| Dependabot merge latency (median) | 0.0 days | ≤ 3 days | ≤ 3 days | ≤ 3 days | ≤ 3 days |
| Checklist compliance (quarterly sample) | not measured | baseline | ≥ 90% | ≥ 95% | ≥ 95% |

\* PRs using the documented solo-maintainer fallback (`review:solo`) are reported separately and capped at 20% of human PRs from day 90.

### 6.2 Defect & security metrics

| Metric | Baseline | Day 30 | Day 60 | Day 90 | Source |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Open CodeQL alerts (High/Medium) | 0 | 0 | 0 | 0 | GitHub code scanning |
| `cargo audit` advisories | 0 | 0 | 0 | 0 | CI |
| Escaped defects (post-merge bugs per 10 human PRs) | establish baseline | baseline set | −25% vs baseline | −50% vs baseline | Issues labelled `bug` + `escaped` |
| Critical/security escapes | 0 | 0 | 0 | 0 | Issues / audits |
| Audit findings Medium+ open > 30 days | 0 | 0 | 0 | 0 | `AUDIT_*.md` / issues |
| Bug-fix PRs with a regression test | not measured | ≥ 80% | 100% | 100% | PR sample |
| Line coverage (workspace) | measured week 1 | +5 pts | +10 pts | +15 pts or ≥ 70% | `cargo llvm-cov` |
| Diff coverage on changed lines (Rust + Python) | not measured | informational | ≥ 60% | ≥ 70% | CI report |
| Stale Dependabot PRs (> 3 business days) | 2 | 0 | 0 | 0 | GitHub PR list |

### 6.3 Capability & mentorship metrics

| Metric | Baseline | Day 30 | Day 60 | Day 90 |
| :--- | :--- | :--- | :--- | :--- |
| Clinic attendance | n/a | ≥ 80% | ≥ 80% | ≥ 80% |
| 1:1 completion (bi-weekly) | n/a | 100% | ≥ 90% | ≥ 90% |
| Non-trivial PRs with ≥ 1 `[teach]` comment | 0% | ≥ 50% | ≥ 80% | ≥ 80% |
| Shadow reviews completed | 0 | 1 per engineer | 2 per engineer | 2 + 2 independent reviews each |
| Pairing sessions | 0 | 1 | 2 | 3 |
| Qualified backup reviewers per sensitive area | 0–1 | 1 | 1–2 | ≥ 2 |
| Skills matrix: focus skills at target level | 0 of 2 | — | 1 of 2 | 2 of 2 per engineer |
| Design notes for large changes (> 400 lines / new module) | 0% | ≥ 50% | 100% | 100% |
| Monthly metrics report published | 0 | 1 | 2 | 3 |

### 6.4 How to measure (repeatable procedure)

1. **Monthly (30 min, last Friday):** run
   ```bash
   GITHUB_TOKEN=<token> python3 scripts/review_metrics.py \
     --repo nuellpr/Dalang-Harness --since <first day of month> \
     --escaped-bugs <count of bug/security issues attributable to PRs merged this month> \
     --output docs/review-metrics-<YYYY-MM>.md
   ```
   Copy the values into `docs/capability-scorecard.csv`; compare with targets; write one action per missed target.
2. **Quarterly (sample):** score 10 merged PRs (or all if fewer) against `CODE_REVIEW.md` §5 checklists; compute checklist compliance; record examples of good reviews.
3. **Quarterly (skills):** re-score the skills matrix in the architecture review using evidence (PRs reviewed, shadow reviews completed, defects escaped) — not self-report alone.
4. **Guardrails:** never trade security sign-off for speed; if review depth rises but escaped defects do not fall, investigate review *quality* (are comments catching risk or style?); if dwell time rises while coverage stays flat, reduce WIP or split PRs; metrics are reviewed by the team, never used to rank individuals.

---

## 7. Risks & mitigations

| Risk | Early warning | Mitigation |
| :--- | :--- | :--- |
| **Mentor bottleneck** (single senior) | First-response time > 8 h; clinic skipped | Reviewer-of-the-week rotation, shadow-review ladder, cap 2 deep reviews/day, solo-maintainer fallback in `CODE_REVIEW.md` §3.2 |
| **Metrics theater** | Comments inflated with nits; rubber-stamp unchanged | Pair depth with escaped-defect rate; `[nit]`/`[teach]` counted separately; quarterly checklist sampling |
| **Review slows delivery** | Dwell time rising, PRs piling up | Small PRs (≤ 250 lines), design-first for big changes, auto-merge after approval, hotfix path |
| **Meetings crowd out work** | Clinic/workshop without artifacts | "No artifact → cancel"; 45/30/90-min hard stops; async notes |
| **Skills assessment bias** | Ratings cluster at 3 without evidence | Level rubric requires observable evidence; calibrate across reviewers; re-score quarterly |
| **Knowledge stays concentrated** | Same person reviews every sensitive PR | Rule of two; rotate primary reviewer; pair on every sensitive change |
| **Standards rot** | Checklist items repeated 3+ times, docs outdated | "Automate the third repetition"; plan and `CODE_REVIEW.md` versioned and updated quarterly |

---

## 8. Appendices

### A. Skills level rubric

| Level | Label | Observable evidence |
| :---: | :--- | :--- |
| 1 | Aware | Understands the concept; needs guidance to apply it; has not shipped a change using it |
| 2 | Guided | Applies it with a checklist or reviewer prompts; needs help on edge cases |
| 3 | Independent | Ships changes in the area unaided; writes tests for edge cases; explains decisions in a PR |
| 4 | Proficient | Reviews others' changes in the area; spots missing edge cases/abuse cases; mentors level 1–2; has resolved an incident or audit finding here |
| 5 | Expert | Sets the standard for the area; designs new patterns; coaches level 4; recognised reference for the team |

Evidence for each level comes from PRs, reviews, tests, design notes, and incidents — not years of experience.

### B. 1:1 / growth check-in template (30 min)

```
Date:            Engineer:            Senior:
1. Wins since last 1:1 (2–3 items):
2. Blockers / friction (what slows you down?):
3. Skill focus: <skill from matrix> — evidence since last time:
4. Feedback to the engineer (specific, behavioural, ≤ 2 items):
5. Feedback to the senior / team (what should we change?):
6. One action item (owner + due date):
Next 1:1:
```

### C. Teaching review comment — worked example

```
[major] src/ui/app/keys.rs:648 — Leaving the Review view with Esc clears `self.view` but keeps
`self.review = Some`, so `try_dequeue_next_prompt()` stays blocked forever.
Why: queued prompts are gated on `review.is_none()`; any state that gates a queue must be cleared
on every exit path (apply, reject, Esc, session switch).
Suggestion: clear `self.review` when leaving the view and add a regression test that queues a
prompt, opens a review, presses Esc, and asserts the prompt is dispatched.
[teach] Pattern: pair every "enter state" with its "exit state" in the same function or in
`reset_transient_session_state`. Reference: `src/ui/app/tests.rs` (closing_review_panel…).
```

### D. Workshop catalog (one per month, rotate)

| # | Theme | Gaps | Exercise on this repo | Output |
| :---: | :--- | :---: | :--- | :--- |
| 1 | State machines & cleanup paths | G1 | Map every flag in `AppState`; list where it is set/cleared; find one missing reset and add a test | State-transition table + test |
| 2 | Threat modelling an endpoint / tool boundary | G2 | Threat-model `/api/auth/forgot-password` or `read_file` using STRIDE; identify trust boundaries and abuse tests | Threat note + 2 negative tests |
| 3 | Testing security boundaries & regression-first fixes | G3 | Take a past audit finding, write the failing test first, then re-apply the fix | Regression tests |
| 4 | Rust error handling & async discipline | G1, G5 | Audit `let _ =` and blocking calls in `src/`; convert two to explicit handling / `spawn_blocking` | PR with cleanup |
| 5 | Measuring before optimizing | G5 | Profile TUI render and `search_files` on a large repo; propose a bound/caching change with before/after numbers | Benchmark note |
| 6 | Refactoring safely | G7 | Extract one cohesive module from `server.py` with tests unchanged; behaviour-preserving PR | Refactor PR |

### E. One-page design note template (for > 400-line or new-module changes)

```
Title:            Author:            Date:
Problem / context (3–5 lines):
Proposed approach (bullets, include alternatives considered and why rejected):
Trust boundaries & security considerations:
Data / schema / compatibility impact:
Test plan (unit, integration, negative, manual):
Rollout / rollback plan:
Estimated size (files, lines) and PR split:
Decision (recorded at clinic):            Date:
```

### F. Quality gate quick reference

```bash
# Run everything CI runs (local)
bash scripts/quality_gate.sh

# Individual checks
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
python3 website/backend/test_server.py
node --check website/app.js website/auth.js website/plugins.js website/site.js website/theme.js
python3 -m py_compile scripts/review_metrics.py website/backend/server.py website/backend/test_server.py
bash -n install.sh website/deploy-vps.sh
```

### G. Change log

| Version | Date | Change |
| :--- | :--- | :--- |
| 1.0 | 2026-12-20 | Initial capability & mentorship plan, scorecard, local quality gate, `[teach]` review tag. |
