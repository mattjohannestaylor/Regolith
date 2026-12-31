#!/usr/bin/env python3
"""Show GitHub Actions run progress at job-step granularity.

GitHub Actions has no run-level percentage field. This helper reads the run and
its jobs from the REST API and reports completed/total steps per job, the active
step, and an overall completed-step count. `--watch` polls once per interval
until every job is completed, then prints the final status.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

DEFAULT_REPO = "mattjohannestaylor/Regolith"
API = "https://api.github.com"


def _token() -> str:
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if token:
        return token.strip()
    repo_root = Path(__file__).resolve().parents[4]
    token_file = repo_root / ".git" / "regolith_actions_token"
    if not token_file.is_file():
        raise SystemExit(f"missing token: set GITHUB_TOKEN or create {token_file}")
    return token_file.read_text(encoding="utf-8").strip()


def _get_json(url: str, token: str) -> dict:
    request = urllib.request.Request(
        url,
        headers={
            "Authorization": f"Bearer {token}",
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "regolith-ci-progress",
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        body = error.read().decode("utf-8", errors="replace")
        raise SystemExit(f"GitHub API {error.code} for {url}: {body}") from error
    except urllib.error.URLError as error:
        raise SystemExit(f"GitHub API request failed for {url}: {error}") from error


def _fetch(repo: str, run_id: int, token: str) -> tuple[dict, list[dict]]:
    run = _get_json(f"{API}/repos/{repo}/actions/runs/{run_id}", token)
    jobs: list[dict] = []
    page = 1
    while True:
        payload = _get_json(
            f"{API}/repos/{repo}/actions/runs/{run_id}/jobs?per_page=100&page={page}",
            token,
        )
        batch = payload.get("jobs", [])
        jobs.extend(batch)
        if len(batch) < 100:
            break
        page += 1
    return run, jobs


def _step_counts(job: dict) -> tuple[int, int]:
    steps = job.get("steps", [])
    done = sum(1 for step in steps if step.get("status") == "completed")
    return done, len(steps)


def _failed_steps(job: dict) -> list[str]:
    return [
        step.get("name", "?")
        for step in job.get("steps", [])
        if step.get("status") == "completed"
        and step.get("conclusion") not in (None, "success", "skipped")
    ]


def _summary(run: dict, jobs: list[dict]) -> str:
    done_jobs = sum(1 for job in jobs if job.get("status") == "completed")
    done_steps = sum(_step_counts(job)[0] for job in jobs)
    total_steps = sum(_step_counts(job)[1] for job in jobs)
    percent = (100.0 * done_steps / total_steps) if total_steps else 0.0
    sha = (run.get("head_sha") or "")[:8] or "?"
    conclusion = run.get("conclusion")
    state = "completed" if conclusion else run.get("status", "?")
    if conclusion:
        state = f"{state}/{conclusion}"
    return (
        f"run {run.get('id', '?')} | {state} | {sha} | "
        f"jobs {done_jobs}/{len(jobs)} | steps {done_steps}/{total_steps} "
        f"({percent:.0f}%)"
    )


def _render(run: dict, jobs: list[dict]) -> str:
    lines = [_summary(run, jobs)]
    active_steps: list[str] = []
    for job in jobs:
        done, total = _step_counts(job)
        status = job.get("status", "?")
        conclusion = job.get("conclusion")
        if status == "completed":
            marker = "DONE" if conclusion == "success" else "FAIL"
        elif status == "in_progress":
            marker = "RUN "
        else:
            marker = "WAIT"
        line = (
            f"  {marker} {job.get('name', '?')}: "
            f"{done}/{total} steps [{status}"
        )
        if conclusion:
            line += f"/{conclusion}"
        line += "]"
        active = [
            step.get("name", "?")
            for step in job.get("steps", [])
            if step.get("status") == "in_progress"
        ]
        if active:
            line += f" active={active[0]}"
            active_steps.extend(f"{job.get('name', '?')}: {name}" for name in active)
        failed = _failed_steps(job)
        if failed:
            line += f" failed={failed[0]}"
        lines.append(line)
    if active_steps:
        lines.append(f"active: {len(active_steps)} step(s) in progress")
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id", type=int, help="GitHub Actions workflow run ID")
    parser.add_argument("--repo", default=DEFAULT_REPO, help="owner/repo")
    parser.add_argument("--watch", action="store_true", help="poll until the run completes")
    parser.add_argument(
        "--interval",
        type=float,
        default=60.0,
        help="seconds between polls in --watch mode (minimum 60)",
    )
    args = parser.parse_args()

    if args.interval < 60:
        parser.error("--interval cannot be less than 60 seconds")

    token = _token()
    while True:
        run, jobs = _fetch(args.repo, args.run_id, token)
        timestamp = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        print(f"[{timestamp}]", flush=True)
        print(_render(run, jobs), flush=True)
        completed = run.get("status") == "completed" and bool(jobs) and all(
            job.get("status") == "completed" for job in jobs
        )
        if not args.watch or completed:
            if completed and run.get("conclusion") != "success":
                return 1
            return 0
        time.sleep(args.interval)


if __name__ == "__main__":
    raise SystemExit(main())
