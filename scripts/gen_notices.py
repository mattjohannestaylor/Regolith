#!/usr/bin/env python3
"""Generate the third-party notices section of LICENSE.md from the dependency graph (DOD-8, section 11.1, REQ-GIT-10, R7; D115, D117; D373).

Run through the logging wrapper, from the repository root, with an internet connection:

    cargo xtask logged python3 scripts/gen_notices.py

The fixed licence text at the top of `LICENSE.md` (AGPL-3.0-or-later, PDFium and CommitMono) is
preserved byte for byte. Everything from the `NOTICES_MARKER` line onward is replaced with the
generated third-party notices and the `Cargo.lock sha256:` stamp. The script refuses to overwrite
`LICENSE.md` when the marker is missing.

For every crate that is not part of this workspace the script finds the license text in this order:

1. The license files the crate ships.
2. The license files in the crate's source repository (GitHub), taken at the exact commit the crate was published from
   (`.cargo_vcs_info.json`), looking in the crate's folder and then in each folder above it. The newest commit is the
   second choice.
3. The standard text of each license the crate declares, from the SPDX license list, with a note that the crate's own
   copyright line is not available.

It exits non-zero, and writes nothing, when a crate has no text from any of the three, when a server cannot be
reached, or when `LICENSE.md` has no marker, so the notices can never silently lack a license or overwrite the fixed
licence text.

Crates are grouped under the license expression they declare; a group's shared license texts are linked once, and a
crate links its own texts only when they differ and links its own notices. Standard MIT and Apache-2.0 license bodies
are canonicalised once in the `# Third-party license texts` appendix and referenced by number; every file's
copyright, attribution and unmatched/custom text stays verbatim in `# Third-party license notices` and is linked
from its crate line. All other identical license texts are written once in the appendix and referenced by number.

It prints a line for every crate it has to look up, as it finishes. Everything fetched is kept in `target/notices-cache/`
(a file that is not there is kept too), so Ctrl-C and a second run carry on from where the first stopped, and crates from
the same repository share their lookups. If GitHub answers "too many requests", set `GITHUB_TOKEN` to a personal access
token (no scopes needed) before running. Written, not run by the authoring session (D54), except the lookup logic, which
was run on the 82 crates that stopped 0.3.39.
"""

import concurrent.futures
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request

# Licenses whose text must be reproduced in the notices. A permissive crate must carry its text.
NEEDS_TEXT = ("MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "MPL-2.0", "GPL", "AGPL", "LGPL", "Unicode")
# Files that carry license or attribution text inside a crate's package directory.
LICENSE_NAMES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT")
# Names tried in a repository, after the ones built from the declared licenses. Chosen from the names that matched on the
# 72 crates the first version of this script fetched (LICENSE-MIT, LICENSE-APACHE, their .txt forms, LICENSE with and
# without an extension, COPYING). NOTICE stays because Apache-2.0 asks for it to be carried along.
BASE_NAMES = ("LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING", "NOTICE")
RAW = "https://raw.githubusercontent.com"
SPDX_TEXT = RAW + "/spdx/license-list-data/main/text/{}.txt"
# Standard bodies that are canonicalised once; the per-file copyright/attribution text stays beside the entry.
TEMPLATE_IDS = ("MIT", "Apache-2.0")
# The line in LICENSE.md that separates the fixed licence text from the generated notices.
NOTICES_MARKER = "<!-- BEGIN GENERATED THIRD-PARTY NOTICES (scripts/gen_notices.py) -->"
# Things that ship with the app and are not crates: (name, license, where it comes from, license file in the repository).
BUNDLED = (
    (
        "CommitMonoV143 (the font embedded in the app, crates/app-ui/assets/fonts)",
        "SIL Open Font License 1.1",
        "https://github.com/eigilnikolajsen/commit-mono",
        "crates/app-ui/assets/fonts/LICENSE-CommitMono.txt",
    ),
    (
        "Excalifont (embedded for Excalidraw drawings)",
        "SIL Open Font License 1.1",
        "https://github.com/excalidraw/excalidraw",
        "third_party/gpui-excalidraw-0.1.9-regolith/assets/fonts/LICENSE-Excalifont.txt",
    ),
    (
        "Virgil (embedded for Excalidraw drawings)",
        "SIL Open Font License 1.1",
        "https://github.com/excalidraw/virgil",
        "third_party/gpui-excalidraw-0.1.9-regolith/assets/fonts/LICENSE-Virgil.txt",
    ),
    (
        "KaTeX fonts (embedded for formulas, from the crate ratex-katex-fonts)",
        "SIL Open Font License 1.1",
        "https://github.com/KaTeX/katex-fonts",
        "crates/render-diagrams/licenses/LICENSE-KaTeX-fonts.txt",
    ),
)
EXPRESSION_WORDS = {"OR", "AND", "WITH"}
WORKERS = 12  # crates looked up at the same time
RETRY_CODES = {429, 500, 502, 503, 504}
MAX_WAIT = 30  # the longest pause between two tries of one file, in seconds


class FetchError(Exception):
    """A server could not be reached or answered with something other than a file or a 404."""


def wait_seconds(retry_after, attempt: int) -> int:
    """How long to pause before trying a file again: the server's `Retry-After` when it gave one, else 2, 4, 6 seconds."""
    try:
        wanted = int(retry_after)
    except (TypeError, ValueError):
        wanted = 2 * attempt
    return max(1, min(wanted, MAX_WAIT))


def fetch_url(url: str, timeout: int = 20, attempts: int = 3):
    """The bytes at `url`, or None when the server says the file is not there. A busy or failing server is tried again
    after a pause; anything that still fails raises FetchError. `GITHUB_TOKEN`, when set, is sent to GitHub's file host,
    which raises the number of requests it allows."""
    headers = {"User-Agent": "regolith-gen-notices"}
    token = os.environ.get("GITHUB_TOKEN")
    if token and url.startswith(RAW + "/"):
        headers["Authorization"] = f"token {token}"
    request = urllib.request.Request(url, headers=headers)
    for attempt in range(1, attempts + 1):
        try:
            with urllib.request.urlopen(request, timeout=timeout) as response:
                return response.read()
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
            if e.code in RETRY_CODES and attempt < attempts:
                time.sleep(wait_seconds(e.headers.get("Retry-After"), attempt))
                continue
            hint = " (too many requests: set GITHUB_TOKEN and run again; what was fetched is kept)" if e.code == 429 else ""
            raise FetchError(f"{url}: HTTP {e.code}{hint}") from e
        except OSError as e:  # URLError, timeouts and resets
            if attempt < attempts:
                time.sleep(wait_seconds(None, attempt))
                continue
            raise FetchError(f"{url}: {e}") from e


class Fetcher:
    """A fetch function that remembers what it has been asked, in memory and in a folder.

    The answer to a URL is the bytes, or None for a file that is not there; both are kept. An error is never kept, so a
    second run tries again. Crates from the same repository ask for the same files, so they share the answers.
    """

    def __init__(self, cache_dir=None, network=fetch_url):
        self.cache_dir = pathlib.Path(cache_dir) if cache_dir else None
        self.network = network
        self.memory: dict = {}
        self.lock = threading.Lock()
        self.requests = 0
        self.hits = 0
        if self.cache_dir:
            self.cache_dir.mkdir(parents=True, exist_ok=True)

    def _path(self, url: str) -> pathlib.Path:
        return self.cache_dir / hashlib.sha256(url.encode("utf-8")).hexdigest()

    def _remember(self, url: str, data) -> None:
        with self.lock:
            self.memory[url] = data
        if not self.cache_dir:
            return
        path = self._path(url)
        if data is None:
            path.with_suffix(".404").write_bytes(b"")
            return
        # Crates from the same repository share a URL, and `resolve` runs in a thread pool, so two
        # threads can save the same answer at once. A shared `<hash>.tmp` let the second
        # `os.replace` lose the file the first had already moved (seen 2026-12-03).
        fd, tmp_name = tempfile.mkstemp(
            prefix=path.name + ".", suffix=".tmp", dir=self.cache_dir
        )
        try:
            with os.fdopen(fd, "wb") as tmp:
                tmp.write(data)
            os.replace(tmp_name, path)
        finally:
            pathlib.Path(tmp_name).unlink(missing_ok=True)

    def __call__(self, url: str):
        with self.lock:
            if url in self.memory:
                self.hits += 1
                return self.memory[url]
        if self.cache_dir:
            path = self._path(url)
            if path.with_suffix(".404").exists():
                with self.lock:
                    self.memory[url] = None
                    self.hits += 1
                return None
            if path.exists():
                data = path.read_bytes()
                with self.lock:
                    self.memory[url] = data
                    self.hits += 1
                return data
        with self.lock:
            self.requests += 1
        data = self.network(url)
        self._remember(url, data)
        return data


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
        names += [f"LICENSE-{stem}", f"LICENSE-{stem}.txt"]
    names += BASE_NAMES
    if any(lid.lower().startswith("unlicense") for lid in ids):
        names.append("UNLICENSE")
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


def needs_lookup(pkg: dict) -> bool:
    """True for a crate that ships no license file and declares a license that needs its text, so it has to be looked up."""
    package_dir = pathlib.Path(pkg["manifest_path"]).parent
    return needs_text(pkg.get("license")) and not license_files(package_dir)


def describe(entry: dict) -> str:
    """One short phrase for the progress line of a crate that was looked up."""
    if entry["problem"]:
        return "PROBLEM: " + entry["problem"]
    if entry["note"]:
        return "standard text (" + str(len(entry["files"])) + " license" + ("s" if len(entry["files"]) != 1 else "") + ")"
    return "fetched from the repository (" + str(len(entry["files"])) + " file" + ("s" if len(entry["files"]) != 1 else "") + ")"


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
            "This crate ships no license file and " + reason + ". The standard text of the license is used, "
            "so the crate's own copyright line is not included."
        )
        return {"files": files, "note": note, "problem": None}
    except FetchError as e:
        return {"files": [], "note": None, "problem": f"could not be looked up: {e}"}


def normalise_for_match(text: str) -> str:
    """Whitespace and quote normalisation used only to compare standard license bodies, never to print text."""
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    for curly, straight in (("\u201c", '"'), ("\u201d", '"'), ("\u2018", "'"), ("\u2019", "'")):
        text = text.replace(curly, straight)
    return re.sub(r"\s+", " ", text).strip()


def template_body(license_id: str, text: str):
    """The reusable body of one fetched SPDX license text, or None when it has no recognisable body."""
    if license_id == "MIT":
        match = re.search(r"Permission\s+is\s+hereby\s+granted", text, re.IGNORECASE)
        return text[match.start():].rstrip() if match else None
    if license_id == "Apache-2.0":
        match = re.search(r"(?m)^[ \t]*Apache License[ \t]*$", text)
        if not match:
            return None
        end = text.find("END OF TERMS AND CONDITIONS", match.start())
        if end == -1:
            return None
        return text[match.start():end + len("END OF TERMS AND CONDITIONS")]
    return None


def load_templates(fetch) -> dict[str, str]:
    """Fetch the canonical SPDX bodies used for conservative deduplication; unavailable templates stay verbatim."""
    templates = {}
    for license_id in TEMPLATE_IDS:
        try:
            data = fetch(SPDX_TEXT.format(license_id))
        except FetchError as error:
            print(f"license template {license_id} unavailable ({error}); its texts stay verbatim", file=sys.stderr)
            continue
        if data is None:
            print(f"license template {license_id} not found; its texts stay verbatim", file=sys.stderr)
            continue
        body = template_body(license_id, data.decode("utf-8", errors="replace").rstrip())
        if body is None:
            print(f"license template {license_id} has no recognisable body; its texts stay verbatim", file=sys.stderr)
            continue
        templates[license_id] = body
    return templates


APACHE_URLS = (
    "https://www.apache.org/licenses/LICENSE-2.0.html",
    "https://www.apache.org/licenses/LICENSE-2.0",
    "https://www.apache.org/licenses/",
    "http://www.apache.org/licenses/LICENSE-2.0.html",
    "http://www.apache.org/licenses/LICENSE-2.0",
)


def apache_key(text: str) -> str:
    key = normalise_for_match(text)
    for url in APACHE_URLS:
        key = key.replace(url, "http://www.apache.org/licenses/")
    return key.replace("{}", "[]")


def mit_key(text: str) -> str:
    return normalise_for_match(text).rstrip(".")


MIT_START = re.compile(r"Permission\s+is\s+hereby\s+granted,\s*free\s+of\s+charge", re.IGNORECASE)
MIT_END = re.compile(r"OTHER\s+DEALINGS\s+IN\s+THE\s+SOFTWARE\.?", re.IGNORECASE)


def verbatim_notices(prefix: str, suffix: str) -> str:
    """Non-template text from before and after a matched standard body, preserved as written."""
    parts = []
    for part in (prefix, suffix):
        part = part.strip("\r\n")
        if part.strip():
            parts.append(part)
    return "\n\n".join(parts)


def split_apache(text: str, template: str):
    match = re.search(r"(?m)^[ \t]*Apache License[ \t]*$", text)
    if not match:
        return None
    end = text.find("END OF TERMS AND CONDITIONS", match.start())
    if end == -1:
        return None
    end += len("END OF TERMS AND CONDITIONS")
    if apache_key(text[match.start():end]) != apache_key(template):
        return None
    return template, verbatim_notices(text[:match.start()], text[end:])


def split_mit(text: str, template: str):
    start = MIT_START.search(text)
    if not start:
        return None
    end = MIT_END.search(text, start.start())
    if not end:
        return None
    if mit_key(text[start.start():end.end()]) != mit_key(template):
        return None
    return template, verbatim_notices(text[:start.start()], text[end.end():])


def split_license_text(text: str, templates=None) -> tuple[str, str]:
    """(appendix body, verbatim per-file notices) for one license file.

    A standard MIT or Apache-2.0 body is replaced by its one canonical copy. Anything that does not match a
    template exactly is left whole, so custom clauses and composite texts are never dropped."""
    templates = templates or {}
    if "Apache-2.0" in templates:
        result = split_apache(text, templates["Apache-2.0"])
        if result is not None:
            return result
    if "MIT" in templates:
        result = split_mit(text, templates["MIT"])
        if result is not None:
            return result
    return text, ""


def fence_for(text: str) -> str:
    longest = max((len(match.group(0)) for match in re.finditer(r"`+", text)), default=0)
    return "`" * max(3, longest + 1)


def render(packages: list[dict], resolved: dict, bundled=(), templates=None) -> str:
    """The notices document. Crates are grouped under their declared license expression; each crate line carries
    only the license texts that differ from its group's common set, its notice references and any resolution note.
    Each distinct license body appears once in the `# Third-party license texts` section at the end; matched
    standard bodies keep their per-file copyright/attribution notices verbatim in `# Third-party license notices`,
    linked from the crate line. `bundled` is a list of (name, license, source, text) for what ships with the app
    and is not a crate."""
    templates = templates or {}
    texts: list[str] = []
    text_numbers: dict[str, int] = {}
    notices: list[str] = []
    notice_numbers: dict[str, int] = {}

    def text_number(text: str) -> int:
        if text not in text_numbers:
            text_numbers[text] = len(texts) + 1
            texts.append(text)
        return text_numbers[text]

    def notice_number(text: str) -> int:
        if text not in notice_numbers:
            notice_numbers[text] = len(notices) + 1
            notices.append(text)
        return notice_numbers[text]

    def links(numbers, kind: str) -> str:
        return ", ".join(f"[{number}](#license-{kind}-{number})" for number in numbers)

    prepared = []
    for p in packages:
        entry = resolved[f"{p['name']} {p['version']}"]
        crate_texts, crate_notices = [], []
        for _name, _source, text in entry["files"]:
            body, kept = split_license_text(text, templates)
            number = text_number(body)
            if number not in crate_texts:
                crate_texts.append(number)
            if kept:
                notice = notice_number(kept)
                if notice not in crate_notices:
                    crate_notices.append(notice)
        crate_texts.sort()
        crate_notices.sort()
        prepared.append((p, crate_texts, crate_notices, entry["note"]))

    groups: dict[str, list] = {}
    for item in prepared:
        groups.setdefault(item[0].get("license") or "see the license files below", []).append(item)

    lines = [
        "# Third-party notices",
        "",
        "This section is generated by `scripts/gen_notices.py`. Do not edit it by hand.",
        "",
        f"It lists {len(packages)} crates that Regolith uses but does not own, grouped by the license expression each",
        "declares. A group's shared license texts are linked once; a crate links its own texts only when they differ",
        "and links the exact copyright and attribution notices kept verbatim in `# Third-party license notices`.",
        "Each distinct license text is reproduced once in `# Third-party license texts` below.",
        "",
    ]
    for license_name, items in sorted(groups.items(), key=lambda pair: (-len(pair[1]), pair[0])):
        lines += [f"## {license_name}", ""]
        counts: dict[tuple, int] = {}
        for _p, crate_texts, _crate_notices, _note in items:
            key = tuple(crate_texts)
            counts[key] = counts.get(key, 0) + 1
        common = max(counts.items(), key=lambda pair: pair[1])[0]
        if common:
            lines += [f"Texts: {links(common, 'text')}", ""]
        for p, crate_texts, crate_notices, note in items:
            line = f"- {p['name']} {p['version']}"
            extras = []
            if tuple(crate_texts) != common:
                extras.append(f"texts {links(crate_texts, 'text')}" if crate_texts else "no license text required")
            if crate_notices:
                extras.append(f"notices {links(crate_notices, 'notices')}")
            if note:
                extras.append(note)
            if extras:
                line += " — " + "; ".join(extras)
            lines.append(line)
        lines.append("")
    if bundled:
        lines += ["# Bundled with the app", ""]
        for name, license_name, source, text in bundled:
            lines += [f"## {name}", "", f"License: {license_name}", f"Source: {source}", "", "```text", text.rstrip(), "```", ""]
    if texts:
        lines += [
            "# Third-party license texts",
            "",
            "Each distinct license text is reproduced once here; the crate entries above link to it by number. Standard MIT and Apache-2.0 bodies appear once, with each file's copyright and attribution notices kept verbatim under `# Third-party license notices`.",
            "",
        ]
        for number, text in enumerate(texts, 1):
            lines += [f"## License text {number}", "", "```text", text, "```", ""]
    if notices:
        lines += [
            "# Third-party license notices",
            "",
            "Each distinct set of non-template notices is kept verbatim here; the crate entries above link to it by number.",
            "",
        ]
        for number, text in enumerate(notices, 1):
            fence = fence_for(text)
            lines += [f"## License notices {number}", "", f"{fence}text", text, fence, ""]
    return "\n".join(lines).rstrip() + "\n"


def bundled_texts(root: pathlib.Path) -> list[tuple[str, str, str, str]]:
    """The bundled components with their license text read from the repository."""
    return [(name, lic, source, (root / path).read_text(encoding="utf-8")) for name, lic, source, path in BUNDLED]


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


def replace_notices(text: str, rendered: str, stamp: str) -> str:
    """`LICENSE.md` with its generated section replaced.

    The fixed licence text before `NOTICES_MARKER` is kept byte for byte. Everything from the marker
    on is replaced by the marker, the rendered notices and the Cargo.lock stamp. Raises ValueError
    when the marker is missing or not on a line of its own, so a file without the marker is never
    overwritten.
    """
    index = text.find(NOTICES_MARKER)
    if index == -1:
        raise ValueError(f"the notices marker {NOTICES_MARKER!r} is missing")
    line_start = text.rfind("\n", 0, index) + 1
    if text[line_start:index].strip():
        raise ValueError(f"the notices marker {NOTICES_MARKER!r} must be on its own line")
    prefix = text[:line_start]
    body = rendered.rstrip("\n") + "\n"
    return prefix + NOTICES_MARKER + "\n\n" + body + stamp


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
    started = time.monotonic()
    root = pathlib.Path(__file__).resolve().parent.parent
    out = root / "LICENSE.md"
    existing = out.read_text(encoding="utf-8")
    if NOTICES_MARKER not in existing:
        print(f"NOTICES NOT WRITTEN: {out.name} has no notices marker ({NOTICES_MARKER})")
        return 1
    packages = third_party(cargo_metadata(root))
    fetcher = Fetcher(root / "target" / "notices-cache")
    lookups = [p for p in packages if needs_lookup(p)]
    print(f"{len(packages)} third-party crates; {len(lookups)} ship no license file and are looked up ({WORKERS} at a time).", flush=True)
    print(f"What is fetched is kept in {fetcher.cache_dir}, so Ctrl-C and running again carries on.", flush=True)
    resolved: dict = {}
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=WORKERS)
    try:
        futures = {pool.submit(resolve, p, fetcher): p for p in packages}
        done = 0
        for future in concurrent.futures.as_completed(futures):
            p = futures[future]
            entry = future.result()
            resolved[f"{p['name']} {p['version']}"] = entry
            if needs_lookup(p):
                done += 1
                print(f"[{done}/{len(lookups)}] {p['name']} {p['version']}: {describe(entry)}", flush=True)
    except KeyboardInterrupt:
        pool.shutdown(wait=False, cancel_futures=True)
        print("\nInterrupted. Nothing was written. What was fetched is kept: run the script again to carry on.", flush=True)
        return 130
    pool.shutdown()
    problems = [f"  {key}: {r['problem']}" for key, r in resolved.items() if r["problem"]]
    if problems:
        print("NOTICES NOT WRITTEN: these crates have no license text from any source:")
        print("\n".join(problems))
        return 1
    templates = load_templates(fetcher) if any(r["files"] for r in resolved.values()) else {}
    print(f"{fetcher.requests} requests to the web, {fetcher.hits} answered from the cache, {time.monotonic() - started:.0f} s.", flush=True)
    # The packaging scripts compare this line, so a package cannot carry the notices of another set of crates.
    stamp = f"\n<!-- Cargo.lock sha256: {hashlib.sha256((root / 'Cargo.lock').read_bytes()).hexdigest()} -->\n"
    try:
        updated = replace_notices(existing, render(packages, resolved, bundled_texts(root), templates), stamp)
    except ValueError as e:
        print(f"NOTICES NOT WRITTEN: {e}")
        return 1
    out.write_text(updated, encoding="utf-8")
    print(f"wrote {out.name}: {summary(packages, resolved)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
