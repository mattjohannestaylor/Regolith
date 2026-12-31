---
name: GitHub Actions progress
description: Use whenever dispatching, waiting on, watching, or reporting progress for a GitHub Actions workflow run (Tests or Release) in this repository. Report per-job step progress and the active step instead of run-level in_progress polling.
---

# GitHub Actions progress

When starting or monitoring a GitHub Actions run in this repository, do not report only the run-level `in_progress` state and do not write ad-hoc status loops. Use the bundled helper so progress is shown as completed/total steps per job plus the active step and an overall step count.

- One snapshot: `python3 .opencode/skills/github-actions-progress/scripts/ci_status.py <run-id>`
- Watch until complete: `python3 .opencode/skills/github-actions-progress/scripts/ci_status.py <run-id> --watch --interval 60`

The helper reads `.git/regolith_actions_token` (never print the token) and GitHub REST `/actions/runs/<id>` and `/actions/runs/<id>/jobs`. For dispatch, use the existing GitHub API token flow (`POST /repos/<owner>/<repo>/actions/workflows/<workflow>/dispatches`), find the new run, and watch it with this helper.

Poll no more often than every 60 seconds. Keep the repository's background guards: launch long runs in the background with an explicit timeout, use the hard shell deadline and one-shot watchdog, and wait with the self-cancelling wait. Do not run local cargo or tests as validation; validation runs on GitHub Actions.
