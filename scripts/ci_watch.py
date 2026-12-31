#!/usr/bin/env python3
"""Dispatch or watch a GitHub Actions workflow with step-level progress logging.

Examples:
  python3 scripts/ci_watch.py dispatch ci.yml
  python3 scripts/ci_watch.py dispatch release.yml --input platforms=tarball --input publish_release=false
  python3 scripts/ci_watch.py watch 52883767205
  python3 scripts/ci_watch.py watch 52883767205 --once

Progress snapshots and the downloaded job logs are written to
`Logs/github-actions-<run-id>.log`. The GitHub token is read from
`.git/regolith_actions_token` (or GITHUB_TOKEN/GH_TOKEN) and never printed.
"""

from __future__ import annotations

import argparse
import io
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from datetime import datetime, timezone
from pathlib import Path

API = "https://api.github.com"
API_VERSION = "2026-03-10"
DEFAULT_REPO = "mattjohannestaylor/Regolith"
REPO_ROOT = Path(__file__).resolve().parents[1]


def _timestamp() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def _token() -> str:
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if token:
        return token.strip()
    token_file = REPO_ROOT / ".git" / "regolith_actions_token"
    if not token_file.is_file():
        raise SystemExit(f"missing token: set GITHUB_TOKEN or create {token_file}")
    return token_file.read_text(encoding="utf-8").strip()


def _headers(token: str) -> dict[str, str]:
    return {
        "Authorization": f"Bearer {token}",
        "Accept": "application/vnd.github+json",
        "X-GitHub-Api-Version": API_VERSION,
        "User-Agent": "regolith-ci-watch",
    }


def _request_json(
    method: str,
    url: str,
    token: str,
    body: dict | None = None,
    not_found_attempts: int = 1,
) -> tuple[int, dict]:
    data = None
    headers = _headers(token)
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        headers["Content-Type"] = "application/json"
    for attempt in range(not_found_attempts):
        request = urllib.request.Request(url, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                raw = response.read().decode("utf-8")
                return response.status, (json.loads(raw) if raw else {})
        except urllib.error.HTTPError as error:
            if error.code == 404 and attempt + 1 < not_found_attempts:
                error.close()
                time.sleep(2)
                continue
            detail = error.read().decode("utf-8", errors="replace")
            raise SystemExit(
                f"GitHub API {error.code} for {method} {url}: {detail}"
            ) from error
        except urllib.error.URLError as error:
            raise SystemExit(
                f"GitHub API request failed for {method} {url}: {error}"
            ) from error
    raise SystemExit(f"GitHub API request failed for {method} {url}: not found")


def _get_json(url: str, token: str) -> dict:
    _, payload = _request_json("GET", url, token, not_found_attempts=15)
    return payload


def _fetch_run(repo: str, run_id: int, token: str) -> tuple[dict, list[dict]]:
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


def _is_complete(run: dict, jobs: list[dict]) -> bool:
    return run.get("status") == "completed" and all(
        job.get("status") == "completed" for job in jobs
    )


def _append_log(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8") as handle:
        handle.write(text)
        if not text.endswith("\n"):
            handle.write("\n")


def _emit(path: Path, text: str) -> None:
    print(text, flush=True)
    _append_log(path, text + "\n")


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def _download_log_archive(repo: str, run_id: int, token: str) -> bytes:
    url = f"{API}/repos/{repo}/actions/runs/{run_id}/logs"
    opener = urllib.request.build_opener(_NoRedirect)
    request = urllib.request.Request(url, headers=_headers(token))
    try:
        with opener.open(request, timeout=30) as response:
            return response.read()
    except urllib.error.HTTPError as error:
        location = error.headers.get("Location") if error.headers else None
        if error.code in (301, 302, 303, 307, 308) and location:
            try:
                with urllib.request.urlopen(location, timeout=60) as response:
                    return response.read()
            except urllib.error.URLError as download_error:
                raise RuntimeError(str(download_error)) from download_error
        detail = error.read().decode("utf-8", errors="replace")
        raise RuntimeError(f"GitHub API {error.code}: {detail}") from error
    except urllib.error.URLError as error:
        raise RuntimeError(str(error)) from error


def _append_archive_logs(log_path: Path, archive: bytes) -> int:
    count = 0
    with zipfile.ZipFile(io.BytesIO(archive)) as bundle:
        for name in sorted(bundle.namelist()):
            if name.endswith("/"):
                continue
            data = bundle.read(name)
            _append_log(log_path, f"\n===== GitHub job log: {name} =====\n")
            _append_log(log_path, data.decode("utf-8", errors="replace"))
            count += 1
    return count


def _download_and_log_job_logs(
    repo: str, run_id: int, token: str, log_path: Path
) -> None:
    last_error = "unknown error"
    for attempt in range(6):
        try:
            archive = _download_log_archive(repo, run_id, token)
            count = _append_archive_logs(log_path, archive)
            _emit(log_path, f"[{_timestamp()}] downloaded and appended {count} job log file(s)")
            return
        except RuntimeError as error:
            last_error = str(error)
            if attempt < 5:
                time.sleep(10)
    _emit(
        log_path,
        f"[{_timestamp()}] warning: could not download job logs: {last_error}",
    )


def _parse_inputs(raw_inputs: list[str], inputs_json: str | None) -> dict:
    inputs: dict = {}
    if inputs_json:
        try:
            parsed = json.loads(inputs_json)
        except json.JSONDecodeError as error:
            raise SystemExit(f"invalid --inputs-json: {error}") from error
        if not isinstance(parsed, dict):
            raise SystemExit("--inputs-json must be a JSON object")
        inputs.update(parsed)
    for item in raw_inputs:
        if "=" not in item:
            raise SystemExit(f"Incorrect --input {item!r}; expected key=value")
        key, value = item.split("=", 1)
        if not key:
            raise SystemExit(f"Incorrect --input {item!r}; expected key=value")
        try:
            inputs[key] = json.loads(value)
        except json.JSONDecodeError:
            inputs[key] = value
    return inputs


def _dispatch(
    repo: str,
    workflow: str,
    ref: str,
    inputs: dict,
    token: str,
) -> int:
    workflow_path = urllib.parse.quote(workflow, safe="")
    runs_url = f"{API}/repos/{repo}/actions/workflows/{workflow_path}/runs?per_page=10"
    before = _get_json(runs_url, token).get("workflow_runs", [])
    before_ids = {run.get("id") for run in before}

    body: dict = {"ref": ref}
    if inputs:
        body["inputs"] = inputs
    dispatch_url = (
        f"{API}/repos/{repo}/actions/workflows/{workflow_path}/dispatches"
    )
    _, payload = _request_json("POST", dispatch_url, token, body=body)
    run_id = payload.get("workflow_run_id") if isinstance(payload, dict) else None

    if not run_id:
        for _ in range(30):
            runs = _get_json(runs_url, token).get("workflow_runs", [])
            fresh = [run for run in runs if run.get("id") not in before_ids]
            if fresh:
                run_id = max(fresh, key=lambda run: run.get("id", 0)).get("id")
                break
            time.sleep(2)
    if not run_id:
        raise SystemExit("workflow dispatched, but no new run ID could be found")
    run_id = int(run_id)
    if payload.get("html_url"):
        print(f"dispatched {workflow} ({ref}) -> {payload['html_url']}", flush=True)
    else:
        print(f"dispatched {workflow} ({ref}) -> run {run_id}", flush=True)
    return run_id


def _watch(
    repo: str,
    run_id: int,
    token: str,
    interval: float,
    once: bool,
    log_path: Path,
) -> int:
    _emit(
        log_path,
        f"===== github-actions watch started {_timestamp()} run {run_id} =====",
    )
    last_state: str | None = None
    while True:
        run, jobs = _fetch_run(repo, run_id, token)
        snapshot = f"[{_timestamp()}]\n{_render(run, jobs)}"
        _emit(log_path, snapshot)
        last_state = _summary(run, jobs)
        if once:
            return 0
        if _is_complete(run, jobs):
            _download_and_log_job_logs(repo, run_id, token, log_path)
            conclusion = run.get("conclusion")
            _emit(
                log_path,
                f"[{_timestamp()}] FINAL run {run_id}: {conclusion or run.get('status')} "
                f"({last_state})",
            )
            print(f"log: {log_path}", flush=True)
            return 0 if conclusion == "success" else 1
        time.sleep(interval)


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Dispatch/watch GitHub Actions with step progress logging."
    )
    parser.add_argument("command", choices=["dispatch", "watch"])
    parser.add_argument(
        "target",
        help="workflow file for dispatch (for example ci.yml) or run ID for watch",
    )
    parser.add_argument("--repo", default=DEFAULT_REPO, help="owner/repo")
    parser.add_argument("--ref", default="main", help="git ref for dispatch")
    parser.add_argument(
        "--input",
        action="append",
        default=[],
        metavar="KEY=VALUE",
        help="workflow input for dispatch; value is parsed as JSON when valid",
    )
    parser.add_argument(
        "--inputs-json",
        help="workflow inputs as a JSON object for dispatch",
    )
    parser.add_argument(
        "--interval",
        type=float,
        default=60.0,
        help="seconds between progress snapshots (minimum 60)",
    )
    parser.add_argument(
        "--once",
        action="store_true",
        help="print one snapshot and exit instead of waiting for completion",
    )
    parser.add_argument(
        "--log-dir",
        default=str(REPO_ROOT / "Logs"),
        help="directory for github-actions-<run-id>.log",
    )
    args = parser.parse_args()

    if args.interval < 60:
        parser.error("--interval cannot be less than 60 seconds")

    token = _token()
    log_dir = Path(args.log_dir)

    if args.command == "dispatch":
        if args.once:
            parser.error("--once is only valid with watch")
        inputs = _parse_inputs(args.input, args.inputs_json)
        run_id = _dispatch(args.repo, args.target, args.ref, inputs, token)
    else:
        try:
            run_id = int(args.target)
        except ValueError as error:
            raise SystemExit(f"watch target must be a numeric run ID: {args.target!r}") from error

    log_path = log_dir / f"github-actions-{run_id}.log"
    if args.command == "dispatch":
        _append_log(
            log_path,
            f"===== dispatched {args.target} ref={args.ref} inputs={json.dumps(_parse_inputs(args.input, args.inputs_json), sort_keys=True)} =====",
        )
    return _watch(args.repo, run_id, token, args.interval, args.once, log_path)


if __name__ == "__main__":
    raise SystemExit(main())
