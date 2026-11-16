#!/usr/bin/env python3
"""Generate THIRD_PARTY_NOTICES.md from the dependency graph (DOD-8, section 11.1, REQ-GIT-10, R7; D115, D117).

Run through the logging wrapper, from the repository root, with an internet connection:

    cargo xtask logged python3 scripts/gen_notices.py

For every crate that is not part of this workspace the script finds the license text in this order:

1. The license files the crate ships.
2. The license files in the crate's source repository (GitHub), taken at the exact commit the crate was published from
   (`.cargo_vcs_info.json`), looking in the crate's folder and then in each folder above it. The newest commit is the
   second choice.
3. The standard text of each license the crate declares, from the SPDX license list, with a note that the crate's own
   copyright line is not available.

It exits non-zero, and writes nothing, when a crate has no text from any of the three, or when a server cannot be
reached, so the notices can never silently lack a license. Written, not run by the authoring session (D54).
"""

import concurrent.futures
import json
import pathlib
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request

# Licenses whose text must be reproduced in the notices. A permissive crate must carry its text.
NEEDS_TEXT = ("MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "MPL-2.0", "GPL", "LGPL", "Unicode")
# Files that carry license or attribution text inside a crate's package directory.
LICENSE_NAMES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT")
# Names tried in a repository, after the ones built from the declared licenses.
BASE_NAMES = ("LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING", "COPYING.md", "NOTICE", "UNLICENSE", "LICENCE")
RAW = "https://raw.githubusercontent.com"
SPDX_TEXT = RAW + "/spdx/license-list-data/main/text/{}.txt"
EXPRESSION_WORDS = {"OR", "AND", "WITH"}
RETRY_CODES = {429, 500, 502, 503, 504}


class FetchError(Exception):
    """A server could not be reached or answered with something other than a file or a 404."""


def fetch_url(url: str, timeout: int = 30, attempts: int = 3):
    """The bytes at `url`, or None when the server says the file is not there. A busy or failing server is tried again
    after a short wait; anything that still fails raises FetchError."""
    request = urllib.request.Request(url, headers={"User-Agent": "regolith-gen-notices"})
    for attempt in range(1, attempts + 1):
        try:
            with urllib.request.urlopen(request, timeout=timeout) as response:
                return response.read()
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
            if e.code in RETRY_CODES and attempt < attempts:
                time.sleep(2 * attempt)
                continue
            raise FetchError(f"{url}: HTTP {e.code}") from e
        except OSError as e:  # URLError, timeouts and resets
            if attempt < attempts:
                time.sleep(2 * attempt)
                continue
            raise FetchError(f"{url}: {e}") from e


def is_license_file(name: str) -> bool:
    upper = name.upper()
    return any(upper.startswith(prefix) for prefix in LICENSE_NAMES)


def license_files(package_dir: pathlib.Path) -> list[pathlib.Path]:
    """The license and notice files at the top of a crate's package directory, in name order."""
    if not package_dir.is_dir():
        return []
    return sorted(p for p in package_dir.iterdir() if p.is_file() and is_license_file(p.name))


def third_party(metadata: dict) -> list[dict]:
    """The packages that are not in this workspace, sorted by name then version."""
    members = set(metadata.get("workspace_members", []))
    out = [p for p in metadata.get("packages", []) if p.get("id") not in members]
    return sorted(out, key=lambda p: (p["name"], p["version"]))


def needs_text(license_expr) -> bool:
    if not license_expr:
        return True
    return any(term in license_expr for term in NEEDS_TEXT)


def license_ids(expr) -> list[str]:
    """The license identifiers in an SPDX expression, without exceptions, in order and without repeats."""
    if not expr:
        return []
    cleaned = re.sub(r"\bWITH\s+[A-Za-z0-9.\-]+", " ", expr)
    ids: list[str] = []
    for token in re.findall(r"[A-Za-z0-9.\-+]+", cleaned):
        if token.upper() in EXPRESSION_WORDS or token in ids:
            continue
        ids.append(token)
    return ids


def github_repo(url):
    """(owner, name) of a GitHub repository URL, or None when the URL is missing or not GitHub."""
    if not url:
        return None
    m = re.match(r"^(?:https?://|ssh://git@|git@)(?:www\.)?github\.com[/:]([^/\s]+)/([^/\s#?]+?)(?:\.git)?(?:/.*)?$", url.strip())
    return (m.group(1), m.group(2)) if m else None


def vcs_info(package_dir: pathlib.Path):
    """(commit, path inside the repository) from `.cargo_vcs_info.json`; (None, "") when the file is missing."""
    try:
        data = json.loads((package_dir / ".cargo_vcs_info.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None, ""
    sha = (data.get("git") or {}).get("sha1")
    return sha, (data.get("path_in_vcs") or "").strip("/")


def ancestors(path: str) -> list[str]:
    """`crates/foo` gives `crates/foo`, `crates` and the root (the empty string), deepest first."""
    parts = [p for p in path.split("/") if p]
    return ["/".join(parts[:i]) for i in range(len(parts), -1, -1)]


def candidate_names(ids: list[str]) -> list[str]:
    """File names to try in a repository: ones built from the declared licenses first, then the common ones."""
    names: list[str] = []
    for lid in ids:
        stem = lid.split("-")[0].upper()
        names += [f"LICENSE-{stem}", f"LICENSE-{stem}.md", f"LICENSE-{stem}.txt", f"LICENSE_{stem}"]
    names += BASE_NAMES
    return list(dict.fromkeys(names))


def files_in_directory(repo, ref: str, directory: str, names: list[str], fetch) -> list[tuple[str, str, str]]:
    """(name, url, text) for each candidate file that exists in one folder of the repository at `ref`."""
    found = []
    for name in names:
        path = f"{directory}/{name}" if directory else name
        url = f"{RAW}/{repo[0]}/{repo[1]}/{ref}/{path}"
        data = fetch(url)
        if data is not None:
            found.append((name, url, data.decode("utf-8", errors="replace").rstrip()))
    return found


def from_repository(pkg: dict, package_dir: pathlib.Path, fetch):
    """License files from the crate's repository: (files, None), or ([], the reason there are none). May raise FetchError."""
    repo = github_repo(pkg.get("repository"))
    if repo is None:
        return [], "its source repository is not on GitHub or is not named"
    sha, path = vcs_info(package_dir)
    names = candidate_names(license_ids(pkg.get("license")))
    for ref in ([sha] if sha else []) + ["HEAD"]:
        for directory in ancestors(path):
            found = files_in_directory(repo, ref, directory, names, fetch)
            if found:
                return found, None
    return [], "its repository has no license file"


def resolve(pkg: dict, fetch) -> dict:
    """Where a crate's license text comes from: {"files": [(name, source, text)], "note": str or None, "problem": str or None}."""
    package_dir = pathlib.Path(pkg["manifest_path"]).parent
    shipped = license_files(package_dir)
    if shipped:
        files = [(p.name, "shipped with the crate", p.read_text(encoding="utf-8", errors="replace").rstrip()) for p in shipped]
        return {"files": files, "note": None, "problem": None}
    if not needs_text(pkg.get("license")):
        return {"files": [], "note": None, "problem": None}
    try:
        found, reason = from_repository(pkg, package_dir, fetch)
        if found:
            return {"files": found, "note": None, "problem": None}
        ids = license_ids(pkg.get("license"))
        if not ids:
            return {"files": [], "note": None, "problem": "declares no license, ships none, and " + reason}
        files, missing = [], []
        for lid in ids:
            data = fetch(SPDX_TEXT.format(lid))
            if data is None:
                missing.append(lid)
            else:
                files.append((f"{lid} (standard text)", "the SPDX license list", data.decode("utf-8", errors="replace").rstrip()))
        if missing:
            return {"files": [], "note": None, "problem": f"ships no license file, {reason}, and the SPDX list has no text for {', '.join(missing)}"}
        note = (
            "This crate ships no license file and " + reason + ". The text below is the standard text of the license, "
            "so the crate's own copyright line is not included."
        )
        return {"files": files, "note": note, "problem": None}
    except FetchError as e:
        return {"files": [], "note": None, "problem": f"could not be looked up: {e}"}


def render(packages: list[dict], resolved: dict) -> str:
    """The notices document. Each crate gets its name, version, license expression, source link and license text."""
    lines = [
        "# Third-party notices",
        "",
        "This file is generated by `scripts/gen_notices.py`. Do not edit it by hand.",
        "",
        f"It lists {len(packages)} crates that Regolith uses but does not own. Each one is used under the license",
        "named beside it. The license text follows the entry: the crate's own file where it ships one, otherwise the file",
        "from its source repository, otherwise the standard text of the license (and the entry says so).",
        "",
    ]
    for p in packages:
        key = f"{p['name']} {p['version']}"
        entry = resolved[key]
        lines += [f"## {key}", ""]
        lines.append(f"License: {p.get('license') or 'see the license files below'}")
        if p.get("repository"):
            lines.append(f"Source: {p['repository']}")
        lines.append("")
        if entry["note"]:
            lines += [entry["note"], ""]
        for name, source, text in entry["files"]:
            lines += [f"### {name}", "", f"Taken from: {source}", "", "```text", text, "```", ""]
    return "\n".join(lines).rstrip() + "\n"


def cargo_metadata(root: pathlib.Path) -> dict:
    run = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if run.returncode != 0:
        sys.exit(f"cargo metadata failed; no notices written:\n{run.stderr}")
    return json.loads(run.stdout)


def summary(packages: list[dict], resolved: dict) -> str:
    shipped = fetched = standard = bare = 0
    for p in packages:
        entry = resolved[f"{p['name']} {p['version']}"]
        if not entry["files"]:
            bare += 1
        elif entry["note"]:
            standard += 1
        elif entry["files"][0][1] == "shipped with the crate":
            shipped += 1
        else:
            fetched += 1
    return f"{len(packages)} crates: {shipped} ship their license, {fetched} fetched from their repository, {standard} use the standard text, {bare} need none"


def main() -> int:
    root = pathlib.Path(__file__).resolve().parent.parent
    packages = third_party(cargo_metadata(root))
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        results = list(pool.map(lambda p: resolve(p, fetch_url), packages))
    resolved = {f"{p['name']} {p['version']}": r for p, r in zip(packages, results)}
    problems = [f"  {key}: {r['problem']}" for key, r in resolved.items() if r["problem"]]
    if problems:
        print("NOTICES NOT WRITTEN: these crates have no license text from any source:")
        print("\n".join(problems))
        return 1
    out = root / "THIRD_PARTY_NOTICES.md"
    out.write_text(render(packages, resolved), encoding="utf-8")
    print(f"wrote {out.name}: {summary(packages, resolved)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
