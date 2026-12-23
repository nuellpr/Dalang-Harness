#!/usr/bin/env python3
"""Review effectiveness metrics for a GitHub repository (stdlib only).

Collects merged pull requests and their reviews/comments via the GitHub REST API and
prints a Markdown (or JSON) report aligned with CODE_REVIEW.md §9.

Usage:
    GITHUB_TOKEN=<token> python3 scripts/review_metrics.py \
        --repo nuellpr/Dalang-Harness --since 2026-12-01

Notes:
- Works unauthenticated for public repositories (lower rate limit); set GITHUB_TOKEN
  (classic `repo` or fine-grained `Pull requests: read`, `Checks: read`) for reliable runs.
- Bot accounts (Dependabot, GitHub Actions, Codecov, ...) are excluded from human review
  metrics; Dependabot PRs are also excluded from PR-size statistics.
- "First response" uses the PR creation time as the start; drafts should be marked ready
  promptly so the metric reflects reviewer latency, not author idle time.
"""

from __future__ import annotations

import argparse
import json
import os
import statistics
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from typing import Any

API = "https://api.github.com"

TARGETS: dict[str, str] = {
    "review_coverage_pct": "100% (PR human; solo-mode terdokumentasi)",
    "first_response_hours_median": "<= 8 jam kerja",
    "dwell_hours_median": "<= 24 jam",
    "dwell_hours_p90": "<= 48 jam",
    "size_lines_median": "<= 250",
    "size_over_400_pct": "<= 15%",
    "comments_per_100_lines_median": ">= 1,0 (pantau)",
    "rubber_stamp_pct": "<= 20%",
    "rework_pct": "pantau (tren menurun)",
    "ci_green_pct": ">= 85%",
    "security_review_compliance_pct": "100%",
    "hotfix_pct": "<= 5%",
    "dependabot_merge_days_median": "<= 3 hari kerja",
    "defect_escape_pct": "tren menurun; 0 escaped critical/security",
}

# Paths that require a security reviewer (CODE_REVIEW.md §2.2).
SENSITIVE_PREFIXES = (
    "src/context/",
    "src/change/",
    "src/tools/",
    "src/provider/",
    "src/session/restore.rs",
    "src/extensions/oauth.rs",
    "src/extensions/mcp.rs",
    "src/extensions/mod.rs",
    "src/main.rs",
    "src/ui/app/",
    "website/backend/",
    "install.sh",
    "install.ps1",
    "website/deploy-vps.sh",
    ".github/",
)


def parse_ts(value: str) -> datetime:
    return datetime.strptime(value, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)


def is_bot(user: dict[str, Any] | None) -> bool:
    if not user:
        return True
    login = str(user.get("login", ""))
    return user.get("type") == "Bot" or login.endswith("[bot]") or login == "app/dependabot"


def percentile(values: list[float], pct: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    if len(ordered) == 1:
        return ordered[0]
    idx = (len(ordered) - 1) * pct
    lo = int(idx)
    hi = min(lo + 1, len(ordered) - 1)
    frac = idx - lo
    return ordered[lo] + (ordered[hi] - ordered[lo]) * frac


class GitHub:
    def __init__(self, token: str | None) -> None:
        self.token = token

    def get(self, path: str, params: dict[str, Any] | None = None) -> Any:
        url = API + path
        if params:
            url += "?" + urllib.parse.urlencode(params)
        headers = {
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "harness-review-metrics/1.0",
        }
        if self.token:
            headers["Authorization"] = f"Bearer {self.token}"
        last_err: Exception | None = None
        for attempt in range(4):
            req = urllib.request.Request(url, headers=headers, method="GET")
            try:
                with urllib.request.urlopen(req, timeout=30) as resp:
                    raw = resp.read().decode("utf-8")
                    return json.loads(raw) if raw else None
            except urllib.error.HTTPError as err:
                last_err = err
                if err.code in (403, 429, 500, 502, 503, 504) and attempt < 3:
                    retry_after = err.headers.get("Retry-After")
                    delay = float(retry_after) if retry_after and retry_after.isdigit() else 2.0 * (attempt + 1)
                    time.sleep(min(delay, 15.0))
                    continue
                detail = err.read().decode("utf-8", errors="replace")[:200]
                raise RuntimeError(f"GitHub API {err.code} for {path}: {detail}") from err
            except urllib.error.URLError as err:
                last_err = err
                if attempt < 3:
                    time.sleep(2.0 * (attempt + 1))
                    continue
                raise RuntimeError(f"GitHub API unreachable for {path}: {err}") from err
        raise RuntimeError(f"GitHub API failed for {path}: {last_err}")

    def get_all(self, path: str, params: dict[str, Any] | None = None) -> list[Any]:
        items: list[Any] = []
        page = 1
        while True:
            query = dict(params or {})
            query.update({"per_page": 100, "page": page})
            batch = self.get(path, query)
            if not isinstance(batch, list) or not batch:
                break
            items.extend(batch)
            if len(batch) < 100:
                break
            page += 1
        return items


def collect(gh: GitHub, repo: str, since: datetime, with_ci: bool) -> dict[str, Any]:
    owner_repo = repo
    pulls = gh.get_all(f"/repos/{owner_repo}/pulls", {"state": "closed", "sort": "updated", "direction": "desc"})
    merged = [
        pr
        for pr in pulls
        if pr.get("merged_at") and parse_ts(pr["merged_at"]) >= since
    ]

    records: list[dict[str, Any]] = []
    for pr in merged:
        number = pr["number"]
        author = (pr.get("user") or {}).get("login", "")
        author_is_bot = is_bot(pr.get("user"))
        labels = [label["name"] for label in pr.get("labels", [])]
        created = parse_ts(pr["created_at"])
        merged_at = parse_ts(pr["merged_at"])

        reviews = gh.get_all(f"/repos/{owner_repo}/pulls/{number}/reviews")
        issue_comments = gh.get_all(f"/repos/{owner_repo}/issues/{number}/comments")
        review_comments = gh.get_all(f"/repos/{owner_repo}/pulls/{number}/comments")
        files = gh.get_all(f"/repos/{owner_repo}/pulls/{number}/files")
        detail = gh.get(f"/repos/{owner_repo}/pulls/{number}") or {}

        human_reviews = [
            r for r in reviews if not is_bot(r.get("user")) and (r.get("user") or {}).get("login") != author
        ]
        approvals = [r for r in human_reviews if r.get("state") == "APPROVED"]
        changes_requested = any(r.get("state") == "CHANGES_REQUESTED" for r in human_reviews)

        response_times: list[datetime] = []
        comment_count = 0
        for r in human_reviews:
            if r.get("submitted_at"):
                response_times.append(parse_ts(r["submitted_at"]))
            if (r.get("body") or "").strip():
                comment_count += 1
        for c in issue_comments:
            if is_bot(c.get("user")) or (c.get("user") or {}).get("login") == author:
                continue
            if c.get("created_at"):
                response_times.append(parse_ts(c["created_at"]))
            comment_count += 1
        for c in review_comments:
            if is_bot(c.get("user")) or (c.get("user") or {}).get("login") == author:
                continue
            if c.get("created_at"):
                response_times.append(parse_ts(c["created_at"]))
            comment_count += 1

        first_response_hours = None
        if response_times:
            delta = min(response_times) - created
            first_response_hours = max(0.0, delta.total_seconds() / 3600.0)

        lines = int(detail.get("additions") or pr.get("additions") or 0) + int(
            detail.get("deletions") or pr.get("deletions") or 0
        )
        changed_paths = [f.get("filename", "") for f in files]
        security_sensitive = (not author_is_bot) and any(
            path.startswith(prefix) for path in changed_paths for prefix in SENSITIVE_PREFIXES
        )

        ci_green = None
        if with_ci and pr.get("head", {}).get("sha"):
            payload = gh.get(
                f"/repos/{owner_repo}/commits/{pr['head']['sha']}/check-runs", {"per_page": 100}
            )
            check_runs = (payload or {}).get("check_runs", [])
            if check_runs:
                ci_green = all(
                    run.get("status") == "completed"
                    and run.get("conclusion") in ("success", "neutral", "skipped")
                    for run in check_runs
                )

        records.append(
            {
                "number": number,
                "title": pr.get("title", ""),
                "author": author,
                "author_is_bot": author_is_bot,
                "dependabot": author_is_bot and "dependabot" in author.lower(),
                "labels": labels,
                "created_at": pr["created_at"],
                "merged_at": pr["merged_at"],
                "dwell_hours": max(0.0, (merged_at - created).total_seconds() / 3600.0),
                "first_response_hours": first_response_hours,
                "approved_by_human": bool(approvals),
                "changes_requested": changes_requested,
                "human_comments": comment_count,
                "lines": lines,
                "changed_files": len(changed_paths),
                "security_sensitive": security_sensitive,
                "security_approved": security_sensitive and bool(approvals),
                "ci_green": ci_green,
                "hotfix": "hotfix" in labels,
                "solo": "review:solo" in labels,
            }
        )

    return {"repo": repo, "since": since.strftime("%Y-%m-%d"), "prs": records}


def summarize(data: dict[str, Any], escaped_bugs: int | None) -> dict[str, Any]:
    prs = data["prs"]
    human_prs = [p for p in prs if not p["author_is_bot"]]
    size_prs = [p for p in human_prs if p["lines"] > 0]
    approved_prs = [p for p in human_prs if p["approved_by_human"]]
    reviewed_prs = [p for p in human_prs if p["approved_by_human"] or p["changes_requested"]]
    sensitive_prs = [p for p in human_prs if p["security_sensitive"]]
    dependabot_prs = [p for p in prs if p["dependabot"]]

    first_response = [p["first_response_hours"] for p in human_prs if p["first_response_hours"] is not None]
    dwell = [p["dwell_hours"] for p in human_prs]
    lines = [float(p["lines"]) for p in size_prs]
    comments_per_100 = [
        (p["human_comments"] / max(p["lines"], 1)) * 100.0 for p in human_prs if p["lines"] > 0
    ]
    ci_known = [p for p in prs if p["ci_green"] is not None]
    dependabot_days = [p["dwell_hours"] / 24.0 for p in dependabot_prs]

    total = len(prs)
    summary: dict[str, Any] = {
        "merged_prs": total,
        "human_prs": len(human_prs),
        "dependabot_prs": len(dependabot_prs),
        "review_coverage_pct": (
            round(100.0 * len(approved_prs) / len(human_prs), 1) if human_prs else 0.0
        ),
        "solo_mode_prs": sum(1 for p in prs if p["solo"]),
        "first_response_hours_median": round(statistics.median(first_response), 1) if first_response else None,
        "dwell_hours_median": round(statistics.median(dwell), 1) if dwell else None,
        "dwell_hours_p90": round(percentile(dwell, 0.9), 1) if dwell else None,
        "size_lines_median": round(statistics.median(lines), 1) if lines else None,
        "size_over_400_pct": round(100.0 * sum(1 for v in lines if v > 400) / len(lines), 1) if lines else None,
        "comments_per_100_lines_median": round(statistics.median(comments_per_100), 2) if comments_per_100 else None,
        "rubber_stamp_pct": (
            round(100.0 * sum(1 for p in approved_prs if p["human_comments"] == 0) / len(approved_prs), 1)
            if approved_prs
            else None
        ),
        "rework_pct": (
            round(100.0 * sum(1 for p in reviewed_prs if p["changes_requested"]) / len(reviewed_prs), 1)
            if reviewed_prs
            else None
        ),
        "ci_green_pct": (
            round(100.0 * sum(1 for p in ci_known if p["ci_green"]) / len(ci_known), 1) if ci_known else None
        ),
        "security_sensitive_prs": len(sensitive_prs),
        "security_review_compliance_pct": (
            round(100.0 * sum(1 for p in sensitive_prs if p["security_approved"]) / len(sensitive_prs), 1)
            if sensitive_prs
            else None
        ),
        "hotfix_pct": round(100.0 * sum(1 for p in prs if p["hotfix"]) / total, 1) if total else 0.0,
        "dependabot_merge_days_median": (
            round(statistics.median(dependabot_days), 1) if dependabot_days else None
        ),
    }
    if escaped_bugs is not None and human_prs:
        summary["escaped_bugs"] = escaped_bugs
        summary["defect_escape_pct"] = round(100.0 * escaped_bugs / len(human_prs), 1)
    return summary


def render_markdown(data: dict[str, Any], summary: dict[str, Any]) -> str:
    lines = [
        f"# Metrik Efektivitas Review — {data['repo']}",
        "",
        f"PR yang di-merge sejak **{data['since']}**: {summary['merged_prs']} "
        f"({summary['human_prs']} human, {summary['dependabot_prs']} Dependabot)."
        + (f" Dibuat {data['generated_at']}." if data.get("generated_at") else ""),
        "",
        "| Metrik | Nilai | Target / catatan |",
        "| :--- | :---: | :--- |",
    ]
    labels = {
        "review_coverage_pct": ("Review coverage (%)", "%"),
        "solo_mode_prs": ("PR memakai fallback solo-mode", "jumlah"),
        "first_response_hours_median": ("First response, median (jam)", ""),
        "dwell_hours_median": ("Review dwell, median (jam)", ""),
        "dwell_hours_p90": ("Review dwell, p90 (jam)", ""),
        "size_lines_median": ("Ukuran PR, median baris berubah", ""),
        "size_over_400_pct": ("PR > 400 baris (%)", ""),
        "comments_per_100_lines_median": ("Review depth (komentar human / 100 baris)", ""),
        "rubber_stamp_pct": ("Rubber-stamp rate (%)", ""),
        "rework_pct": ("Rework rate (% PR dengan changes requested)", ""),
        "ci_green_pct": ("CI green saat merge (%)", ""),
        "security_sensitive_prs": ("PR sensitif keamanan", "jumlah"),
        "security_review_compliance_pct": ("Security review compliance (%)", ""),
        "hotfix_pct": ("Hotfix rate (%)", ""),
        "dependabot_merge_days_median": ("Latency merge Dependabot, median (hari)", ""),
        "defect_escape_pct": ("Defect escape rate (%)", ""),
    }
    for key, (label, _unit) in labels.items():
        if key not in summary:
            continue
        value = summary[key]
        shown = "n/a" if value is None else value
        lines.append(f"| {label} | {shown} | {TARGETS.get(key, '')} |")
    lines += [
        "",
        "## Detail PR",
        "",
        "| PR | Penulis | Baris | File | Komentar | First response (jam) | Dwell (jam) | Approved | Label |",
        "| :--- | :--- | ---: | ---: | ---: | ---: | ---: | :---: | :--- |",
    ]
    for p in sorted(data["prs"], key=lambda x: x["number"]):
        fr = "n/a" if p["first_response_hours"] is None else f"{p['first_response_hours']:.1f}"
        lines.append(
            f"| #{p['number']} | {p['author']} | {p['lines']} | {p['changed_files']} | "
            f"{p['human_comments']} | {fr} | {p['dwell_hours']:.1f} | "
            f"{'ya' if p['approved_by_human'] else 'tidak'} | {', '.join(p['labels']) or '-'} |"
        )
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description="Kumpulkan metrik efektivitas code review dari GitHub.")
    parser.add_argument("--repo", required=True, help="owner/name, mis. nuellpr/Dalang-Harness")
    parser.add_argument("--since", required=True, help="Tanggal ISO (YYYY-MM-DD) PR merged paling awal yang disertakan")
    parser.add_argument("--format", choices=["md", "json"], default="md")
    parser.add_argument("--output", help="tulis laporan ke file ini alih-alih stdout")
    parser.add_argument("--no-ci", action="store_true", help="lewati lookup check-run (hemat satu panggilan API per PR)")
    parser.add_argument(
        "--escaped-bugs",
        type=int,
        default=None,
        help="jumlah issue bug/keamanan post-merge yang terkait PR di jendela ini (hitung manual)",
    )
    args = parser.parse_args()

    since = datetime.strptime(args.since, "%Y-%m-%d").replace(tzinfo=timezone.utc)
    gh = GitHub(os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN"))
    data = collect(gh, args.repo, since, with_ci=not args.no_ci)
    data["generated_at"] = datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
    summary = summarize(data, args.escaped_bugs)
    report = (
        json.dumps({"summary": summary, "prs": data["prs"]}, indent=2, ensure_ascii=False)
        if args.format == "json"
        else render_markdown(data, summary)
    )
    if args.output:
        with open(args.output, "w", encoding="utf-8") as fh:
            fh.write(report)
        print(f"Laporan ditulis ke {args.output}", file=sys.stderr)
    else:
        print(report, end="")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
