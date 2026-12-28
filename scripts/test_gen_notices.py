"""Tests for gen_notices.py. Run with `python3 -m unittest scripts/test_gen_notices.py` (no cargo and no network needed)."""

import concurrent.futures
import contextlib
import io
import json
import pathlib
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gen_notices as g  # noqa: E402


def make_crate(root: pathlib.Path, files: dict, vcs=None) -> dict:
    """A crate directory with the given files, and the package entry `cargo metadata` would give for it."""
    for name, text in files.items():
        (root / name).write_text(text)
    if vcs is not None:
        (root / ".cargo_vcs_info.json").write_text(json.dumps(vcs))
    (root / "Cargo.toml").write_text("[package]\n")
    return {"manifest_path": str(root / "Cargo.toml")}


def never(url):
    raise AssertionError(f"the network must not be used: {url}")


class Fake:
    """A fetch function that serves a dict of URL to text, 404 for the rest, and counts calls."""

    def __init__(self, served):
        self.served = served
        self.calls = []

    def __call__(self, url):
        self.calls.append(url)
        text = self.served.get(url)
        return None if text is None else text.encode()


class GenNoticesTests(unittest.TestCase):
    def test_workspace_members_are_left_out_and_order_is_by_name(self):
        meta = {
            "workspace_members": ["ws 0.1.0 (path+file:///x)"],
            "packages": [
                {"id": "ws 0.1.0 (path+file:///x)", "name": "ws", "version": "0.1.0", "license": "AGPL-3.0-or-later"},
                {"id": "z 1.0.0 (registry+x)", "name": "zed", "version": "1.0.0", "license": "MIT"},
                {"id": "a 2.0.0 (registry+x)", "name": "alpha", "version": "2.0.0", "license": "MIT"},
            ],
        }
        self.assertEqual([p["name"] for p in g.third_party(meta)], ["alpha", "zed"])

    def test_license_identifiers_are_read_from_an_expression(self):
        self.assertEqual(g.license_ids("MIT OR Apache-2.0"), ["MIT", "Apache-2.0"])
        self.assertEqual(g.license_ids("(MIT OR Apache-2.0) AND Unicode-3.0"), ["MIT", "Apache-2.0", "Unicode-3.0"])
        self.assertEqual(g.license_ids("Apache-2.0 WITH LLVM-exception OR MIT"), ["Apache-2.0", "MIT"])
        self.assertEqual(g.license_ids("MIT/Apache-2.0"), ["MIT", "Apache-2.0"])
        self.assertEqual(g.license_ids("MIT OR MIT"), ["MIT"])
        self.assertEqual(g.license_ids(None), [])

    def test_a_github_repository_is_found_in_the_usual_url_forms(self):
        for url in (
            "https://github.com/AccessKit/accesskit",
            "http://github.com/AccessKit/accesskit.git",
            "https://www.github.com/AccessKit/accesskit/",
            "git@github.com:AccessKit/accesskit.git",
            "https://github.com/AccessKit/accesskit/tree/main/consumer",
        ):
            self.assertEqual(g.github_repo(url), ("AccessKit", "accesskit"), url)
        self.assertIsNone(g.github_repo("https://gitlab.redox-os.org/redox-os/seahash"))
        self.assertIsNone(g.github_repo(None))

    def test_folders_are_tried_deepest_first_and_names_follow_the_declared_licenses(self):
        self.assertEqual(g.ancestors("crates/foo"), ["crates/foo", "crates", ""])
        self.assertEqual(g.ancestors(""), [""])
        names = g.candidate_names(["MIT", "Apache-2.0"])
        self.assertLess(names.index("LICENSE-MIT"), names.index("LICENSE"))
        self.assertIn("LICENSE-APACHE", names)
        self.assertIn("NOTICE", names, "Apache-2.0 asks for its NOTICE file to be carried along")
        self.assertNotIn("LICENSE_MIT", names)
        self.assertNotIn("UNLICENSE", names)
        self.assertIn("UNLICENSE", g.candidate_names(["Unlicense", "MIT"]))
        self.assertEqual(len(names), len(set(names)), "no name is tried twice")

    def test_a_license_the_crate_ships_is_used_and_nothing_is_fetched(self):
        with tempfile.TemporaryDirectory() as d:
            pkg = make_crate(pathlib.Path(d), {"LICENSE-MIT": "MIT text\n"})
            pkg.update({"name": "a", "version": "1", "license": "MIT"})
            r = g.resolve(pkg, never)
        self.assertIsNone(r["problem"])
        self.assertEqual([(n, s) for n, s, _ in r["files"]], [("LICENSE-MIT", "shipped with the crate")])

    def test_a_missing_license_is_taken_from_the_repository_at_the_published_commit(self):
        base = "https://raw.githubusercontent.com/o/r/abc123"
        fake = Fake({f"{base}/LICENSE-MIT": "MIT from repo", f"{base}/LICENSE-APACHE": "Apache from repo"})
        with tempfile.TemporaryDirectory() as d:
            pkg = make_crate(
                pathlib.Path(d), {}, vcs={"git": {"sha1": "abc123"}, "path_in_vcs": "crates/foo"}
            )
            pkg.update({"name": "foo", "version": "1", "license": "MIT OR Apache-2.0", "repository": "https://github.com/o/r"})
            r = g.resolve(pkg, fake)
        self.assertIsNone(r["problem"])
        self.assertIsNone(r["note"])
        self.assertEqual([n for n, _, _ in r["files"]], ["LICENSE-MIT", "LICENSE-APACHE"], "found two folders up")
        self.assertTrue(all("abc123" in s for _, s, _ in r["files"]), "taken at the published commit")

    def test_the_newest_commit_is_tried_when_the_published_one_has_nothing(self):
        fake = Fake({"https://raw.githubusercontent.com/o/r/HEAD/LICENSE": "from HEAD"})
        with tempfile.TemporaryDirectory() as d:
            pkg = make_crate(pathlib.Path(d), {}, vcs={"git": {"sha1": "gone"}, "path_in_vcs": ""})
            pkg.update({"name": "foo", "version": "1", "license": "MIT", "repository": "https://github.com/o/r"})
            r = g.resolve(pkg, fake)
        self.assertEqual([(n, t) for n, _, t in r["files"]], [("LICENSE", "from HEAD")])

    def test_the_standard_text_is_the_fallback_and_the_entry_says_so(self):
        fake = Fake({g.SPDX_TEXT.format("MIT"): "standard MIT\n", g.SPDX_TEXT.format("Apache-2.0"): "standard Apache\n"})
        with tempfile.TemporaryDirectory() as d:
            pkg = make_crate(pathlib.Path(d), {})
            pkg.update({"name": "foo", "version": "1", "license": "MIT OR Apache-2.0", "repository": None})
            r = g.resolve(pkg, fake)
        self.assertIsNone(r["problem"])
        self.assertIn("copyright line is not included", r["note"])
        self.assertEqual([n for n, _, _ in r["files"]], ["MIT (standard text)", "Apache-2.0 (standard text)"])

    def test_a_crate_with_no_text_anywhere_is_a_problem(self):
        with tempfile.TemporaryDirectory() as d:
            pkg = make_crate(pathlib.Path(d), {})
            pkg.update({"name": "foo", "version": "1", "license": "MIT-Made-Up", "repository": None})
            r = g.resolve(pkg, Fake({}))
        self.assertIn("MIT-Made-Up", r["problem"])
        self.assertEqual(r["files"], [])

    def test_a_server_that_cannot_be_reached_is_a_problem_not_a_silent_gap(self):
        def broken(url):
            raise g.FetchError(f"{url}: connection refused")

        with tempfile.TemporaryDirectory() as d:
            pkg = make_crate(pathlib.Path(d), {})
            pkg.update({"name": "foo", "version": "1", "license": "MIT", "repository": "https://github.com/o/r"})
            r = g.resolve(pkg, broken)
        self.assertIn("could not be looked up", r["problem"])

    def test_a_license_that_needs_no_text_and_ships_none_is_fine(self):
        with tempfile.TemporaryDirectory() as d:
            pkg = make_crate(pathlib.Path(d), {})
            pkg.update({"name": "tiny", "version": "0.1.0", "license": "CC0-1.0"})
            r = g.resolve(pkg, never)
        self.assertEqual(r, {"files": [], "note": None, "problem": None})

    def test_the_rendered_notices_carry_each_crate_its_source_and_any_note(self):
        pkgs = [
            {"name": "alpha", "version": "2.0.0", "license": "MIT", "repository": "https://example.org/a"},
            {"name": "beta", "version": "1.0.0", "license": "MIT", "repository": None},
        ]
        resolved = {
            "alpha 2.0.0": {"files": [("LICENSE", "shipped with the crate", "Permission is hereby granted")], "note": None, "problem": None},
            "beta 1.0.0": {"files": [("MIT (standard text)", "the SPDX license list", "standard")], "note": "No file.", "problem": None},
        }
        text = g.render(pkgs, resolved)
        for expected in ("## alpha 2.0.0", "License: MIT", "Source: https://example.org/a", "Permission is hereby granted",
                         "Taken from: shipped with the crate", "No file.", "### MIT (standard text)",
                         "Text: [License text 1](#license-text-1)", "Text: [License text 2](#license-text-2)",
                         "# Third-party license texts", "## License text 1", "## License text 2"):
            self.assertIn(expected, text)
        self.assertEqual(text.count("Permission is hereby granted"), 1)
        self.assertEqual(text.count("```text\nstandard\n```"), 1, "the standard text is reproduced once in the appendix")

    def test_identical_license_texts_are_written_once_and_linked_from_every_entry(self):
        pkgs = [
            {"name": "alpha", "version": "1.0.0", "license": "MIT", "repository": "https://example.org/a"},
            {"name": "beta", "version": "2.0.0", "license": "MIT OR Apache-2.0", "repository": None},
        ]
        shared = "Permission is hereby granted, free of charge"
        other = "Apache License, Version 2.0"
        resolved = {
            "alpha 1.0.0": {
                "files": [
                    ("LICENSE-MIT", "shipped with the crate", shared),
                    ("NOTICE", "shipped with the crate", shared),
                ],
                "note": None,
                "problem": None,
            },
            "beta 2.0.0": {
                "files": [
                    ("LICENSE-MIT", "https://github.com/o/r/abc/LICENSE-MIT", shared),
                    ("LICENSE-APACHE", "https://github.com/o/r/abc/LICENSE-APACHE", other),
                ],
                "note": "No file; taken from the repository.",
                "problem": None,
            },
        }
        text = g.render(pkgs, resolved)
        entries, appendix = text.split("\n# Third-party license texts\n", 1)
        for expected in ("## alpha 1.0.0", "## beta 2.0.0", "License: MIT OR Apache-2.0",
                         "Source: https://example.org/a", "### LICENSE-MIT", "### NOTICE", "### LICENSE-APACHE",
                         "Taken from: shipped with the crate",
                         "Taken from: https://github.com/o/r/abc/LICENSE-MIT",
                         "Taken from: https://github.com/o/r/abc/LICENSE-APACHE",
                         "No file; taken from the repository.",
                         "Text: [License text 1](#license-text-1)", "Text: [License text 2](#license-text-2)"):
            self.assertIn(expected, entries)
        self.assertEqual(entries.count("Text: [License text 1](#license-text-1)"), 3)
        self.assertEqual(entries.count("Text: [License text 2](#license-text-2)"), 1)
        self.assertEqual(entries.count("Taken from: shipped with the crate"), 2)
        self.assertNotIn(shared, entries, "the text lives only in the shared appendix")
        self.assertNotIn(other, entries)
        self.assertEqual(appendix.count(shared), 1)
        self.assertEqual(appendix.count(other), 1)
        self.assertLess(appendix.index(shared), appendix.index(other), "texts keep first-seen order")
        self.assertIn("## License text 1", appendix)
        self.assertIn("## License text 2", appendix)
        self.assertEqual(text, g.render(pkgs, resolved), "rendering is deterministic")

    def test_replace_notices_keeps_the_fixed_prefix_and_replaces_only_the_generated_section(self):
        fixed = "# Regolith licences\n\nGNU Affero General Public License\n\nCommitMono\n\n"
        existing = f"{fixed}{g.NOTICES_MARKER}\n\nold notices\n\n<!-- Cargo.lock sha256: old -->\n"
        rendered = "# Third-party notices\n\nnew notices\n"
        stamp = "\n<!-- Cargo.lock sha256: new -->\n"
        updated = g.replace_notices(existing, rendered, stamp)
        self.assertTrue(updated.startswith(fixed + g.NOTICES_MARKER + "\n\n"))
        self.assertIn("new notices", updated)
        self.assertNotIn("old notices", updated)
        self.assertNotIn("sha256: old", updated)
        self.assertTrue(updated.endswith("new notices\n" + stamp))
        self.assertEqual(g.replace_notices(updated, rendered, stamp), updated, "replacing twice is stable")

    def test_a_license_without_the_marker_is_not_overwritten(self):
        with self.assertRaises(ValueError):
            g.replace_notices(
                "# Regolith licences\n\nGNU Affero General Public License\n",
                "# Third-party notices\n",
                "\n<!-- Cargo.lock sha256: new -->\n",
            )

    def test_the_marker_must_be_on_a_line_of_its_own(self):
        with self.assertRaises(ValueError):
            g.replace_notices(f"fixed {g.NOTICES_MARKER}\n", "# Third-party notices\n", "\n<!-- stamp -->\n")

    def test_main_writes_license_md_and_keeps_the_stamp(self):
        with tempfile.TemporaryDirectory() as d:
            root = pathlib.Path(d)
            (root / "scripts").mkdir()
            license_path = root / "LICENSE.md"
            license_path.write_text(f"fixed\n\n{g.NOTICES_MARKER}\n\nold\n", encoding="utf-8")
            (root / "Cargo.lock").write_text("lock", encoding="utf-8")
            out = io.StringIO()
            with mock.patch.object(g, "__file__", str(root / "scripts" / "gen_notices.py")), \
                 mock.patch.object(g, "cargo_metadata", return_value={"workspace_members": [], "packages": []}), \
                 mock.patch.object(g, "bundled_texts", return_value=[]), \
                 contextlib.redirect_stdout(out):
                code = g.main()
            self.assertEqual(code, 0)
            self.assertIn("wrote LICENSE.md", out.getvalue())
            text = license_path.read_text(encoding="utf-8")
            self.assertTrue(text.startswith(f"fixed\n\n{g.NOTICES_MARKER}\n\n# Third-party notices"))
            self.assertIn("Cargo.lock sha256:", text)
            self.assertNotIn("\nold\n", text)

    def test_main_refuses_to_overwrite_a_license_without_the_marker(self):
        with tempfile.TemporaryDirectory() as d:
            root = pathlib.Path(d)
            license_path = root / "LICENSE.md"
            license_path.write_text("fixed only\n", encoding="utf-8")
            out = io.StringIO()
            with mock.patch.object(g, "__file__", str(root / "scripts" / "gen_notices.py")), \
                 mock.patch.object(g, "cargo_metadata", side_effect=AssertionError("cargo must not run")), \
                 contextlib.redirect_stdout(out):
                code = g.main()
            self.assertEqual(code, 1)
            self.assertIn("NOTICES NOT WRITTEN", out.getvalue())
            self.assertEqual(license_path.read_text(encoding="utf-8"), "fixed only\n")

    def test_a_standard_mit_body_and_repeated_notices_are_shared(self):
        mit = (
            "Permission is hereby granted, free of charge, to any person obtaining a copy of this software and "
            "associated documentation files (the \"Software\"), to deal in the Software without restriction, "
            "including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, "
            "and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, "
            "subject to the following conditions:\n\nThe above copyright notice and this permission notice shall be "
            "included in all copies or substantial portions of the Software.\n\nTHE SOFTWARE IS PROVIDED \"AS IS\", "
            "WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF "
            "MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR "
            "COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF "
            "CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR "
            "OTHER DEALINGS IN THE SOFTWARE."
        )
        raw = "MIT License\n\nCopyright (c) <year> <copyright holders>\n\n" + mit
        templates = g.load_templates(Fake({g.SPDX_TEXT.format("MIT"): raw}))
        self.assertEqual(set(templates), {"MIT"})
        pkgs = [
            {"name": "alpha", "version": "1.0.0", "license": "MIT", "repository": None},
            {"name": "beta", "version": "2.0.0", "license": "MIT", "repository": None},
            {"name": "gamma", "version": "3.0.0", "license": "MIT", "repository": None},
        ]
        resolved = {
            "alpha 1.0.0": {
                "files": [("LICENSE-MIT", "shipped with the crate",
                           "Copyright (c) 2020 Alice\n\n" + mit.replace('"', "\u201c"))],
                "note": None, "problem": None,
            },
            "beta 2.0.0": {
                "files": [("LICENSE-MIT", "shipped with the crate",
                           "MIT License\n\nCopyright (c) 2021 Bob\n\n" + mit + "\n\nExtra notice kept.")],
                "note": None, "problem": None,
            },
            "gamma 3.0.0": {
                "files": [("LICENSE-MIT", "shipped with the crate", "Copyright (c) 2020 Alice\n\n" + mit)],
                "note": None, "problem": None,
            },
        }
        text = g.render(pkgs, resolved, templates=templates)
        entries, rest = text.split("\n# Third-party license texts\n", 1)
        license_texts, notices_section = rest.split("\n# Third-party license notices\n", 1)
        self.assertEqual(entries.count("Text: [License text 1](#license-text-1)"), 3)
        self.assertEqual(entries.count("Notices: [License notices 1](#license-notices-1)"), 2)
        self.assertEqual(entries.count("Notices: [License notices 2](#license-notices-2)"), 1)
        self.assertNotIn("Copyright (c) 2020 Alice", entries)
        self.assertNotIn("Copyright (c) 2021 Bob", entries)
        self.assertEqual(notices_section.count("Copyright (c) 2020 Alice"), 1,
                         "an identical notice is stored once and linked from every file")
        self.assertEqual(notices_section.count("Copyright (c) 2021 Bob"), 1)
        self.assertIn("Extra notice kept.", notices_section)
        self.assertEqual(license_texts.count("Permission is hereby granted"), 1,
                         "the standard MIT body is reproduced once")
        self.assertEqual(license_texts.count("Copyright (c) 2020 Alice"), 0)
        self.assertIn("## License text 1", license_texts)
        self.assertIn("## License notices 1", notices_section)
        self.assertIn("## License notices 2", notices_section)
        self.assertEqual(text, g.render(pkgs, resolved, templates=templates))

    def test_apache_body_variants_share_one_body_and_keep_prefix_and_appendix_verbatim(self):
        apache = (
            "Apache License\nVersion 2.0, January 2004\nhttp://www.apache.org/licenses/\n\n"
            "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION\n\n"
            "END OF TERMS AND CONDITIONS"
        )
        raw = apache + "\n\nAPPENDIX: standard appendix"
        templates = g.load_templates(Fake({g.SPDX_TEXT.format("Apache-2.0"): raw}))
        self.assertEqual(set(templates), {"Apache-2.0"})
        variant = (
            "Copyright 2024 Example Corp\n\n"
            + apache.replace("http://www.apache.org/licenses/", "https://www.apache.org/licenses/LICENSE-2.0")
            + "\n\nAPPENDIX: this crate's appendix\n"
        )
        resolved = {
            "alpha 1.0.0": {
                "files": [("LICENSE-APACHE", "shipped with the crate", variant)],
                "note": None, "problem": None,
            }
        }
        text = g.render([{"name": "alpha", "version": "1.0.0", "license": "Apache-2.0", "repository": None}],
                        resolved, templates=templates)
        entries, rest = text.split("\n# Third-party license texts\n", 1)
        license_texts, notices_section = rest.split("\n# Third-party license notices\n", 1)
        self.assertEqual(entries.count("Text: [License text 1](#license-text-1)"), 1)
        self.assertEqual(entries.count("Notices: [License notices 1](#license-notices-1)"), 1)
        self.assertNotIn("Copyright 2024 Example Corp", entries)
        self.assertNotIn("this crate's appendix", entries)
        self.assertIn("Copyright 2024 Example Corp", notices_section)
        self.assertIn("this crate's appendix", notices_section)
        self.assertEqual(license_texts.count("TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION"), 1)
        self.assertNotIn("this crate's appendix", license_texts)
        self.assertIn("## License notices 1", notices_section)

    def test_modified_standard_text_and_unavailable_templates_stay_verbatim(self):
        mit = (
            "Permission is hereby granted, free of charge, to any person obtaining a copy of this software and "
            "associated documentation files (the \"Software\"), to deal in the Software without restriction, "
            "including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, "
            "and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, "
            "subject to the following conditions:\n\nThe above copyright notice and this permission notice shall be "
            "included in all copies or substantial portions of the Software.\n\nTHE SOFTWARE IS PROVIDED \"AS IS\", "
            "WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF "
            "MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR "
            "COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF "
            "CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR "
            "OTHER DEALINGS IN THE SOFTWARE."
        )
        raw = "MIT License\n\nCopyright (c) <year> <copyright holders>\n\n" + mit
        templates = g.load_templates(Fake({g.SPDX_TEXT.format("MIT"): raw}))
        modified = mit.replace("THE SOFTWARE IS PROVIDED", "ADDITIONAL CLAUSE.\n\nTHE SOFTWARE IS PROVIDED")
        resolved = {"alpha 1.0.0": {
            "files": [("LICENSE-MIT", "shipped with the crate", modified)],
            "note": None, "problem": None,
        }}
        text = g.render([{"name": "alpha", "version": "1.0.0", "license": "MIT", "repository": None}],
                        resolved, templates=templates)
        entries, appendix = text.split("\n# Third-party license texts\n", 1)
        self.assertIn("ADDITIONAL CLAUSE.", appendix)
        self.assertNotIn("Notices:", entries)
        self.assertNotIn("\n# Third-party license notices\n", text)
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            self.assertEqual(g.load_templates(Fake({})), {})
        self.assertIn("stay verbatim", err.getvalue())


class RepositoryLicenseTests(unittest.TestCase):
    def test_license_md_is_the_single_root_licence_with_the_notices_marker(self):
        root = pathlib.Path(__file__).resolve().parent.parent
        text = (root / "LICENSE.md").read_text(encoding="utf-8")
        for expected in (
            "GNU AFFERO GENERAL PUBLIC LICENSE",
            "PDFium",
            "CommitMono",
            "## Contents",
            g.NOTICES_MARKER,
            "# Third-party notices",
            "# Third-party license texts",
            "# Third-party license notices",
            "Cargo.lock sha256:",
        ):
            self.assertIn(expected, text)
        self.assertFalse((root / "LICENSE-AGPL-3.0-or-later").exists())
        self.assertFalse((root / "THIRD_PARTY_NOTICES.md").exists())


class BundledTests(unittest.TestCase):
    def test_what_ships_with_the_app_is_in_the_notices_with_its_license_text(self):
        text = g.render([], {}, [("Inter 4.1", "SIL Open Font License 1.1", "https://example.org/inter", "OFL text")])
        for expected in ("# Bundled with the app", "## Inter 4.1", "License: SIL Open Font License 1.1",
                         "Source: https://example.org/inter", "OFL text"):
            self.assertIn(expected, text)
        self.assertNotIn("\n# Third-party license texts\n", text, "bundled texts stay in the bundled section")
        empty = g.render([], {})
        self.assertNotIn("# Bundled with the app", empty, "nothing bundled, no section")
        self.assertNotIn("\n# Third-party license texts\n", empty, "no crate license texts, no appendix")

    def test_the_license_file_of_every_bundled_component_is_in_the_repository(self):
        root = pathlib.Path(__file__).resolve().parent.parent
        for name, license_name, source, path in g.BUNDLED:
            self.assertTrue((root / path).is_file(), f"{name}: {path} is missing")
            self.assertIn("SIL OPEN FONT LICENSE", (root / path).read_text(encoding="utf-8").upper())


class FetcherTests(unittest.TestCase):
    def test_an_answer_is_asked_for_once_and_then_remembered_in_memory(self):
        fake = Fake({"https://x/a": "text"})
        f = g.Fetcher(None, network=fake)
        self.assertEqual(f("https://x/a"), b"text")
        self.assertEqual(f("https://x/a"), b"text")
        self.assertIsNone(f("https://x/missing"))
        self.assertIsNone(f("https://x/missing"))
        self.assertEqual((f.requests, f.hits), (2, 2))
        self.assertEqual(len(fake.calls), 2)

    def test_answers_and_missing_files_are_kept_in_a_folder_so_a_second_run_asks_nothing(self):
        with tempfile.TemporaryDirectory() as d:
            first = g.Fetcher(pathlib.Path(d) / "cache", network=Fake({"https://x/a": "text"}))
            self.assertEqual(first("https://x/a"), b"text")
            self.assertIsNone(first("https://x/missing"))
            second = g.Fetcher(pathlib.Path(d) / "cache", network=never)
            self.assertEqual(second("https://x/a"), b"text")
            self.assertIsNone(second("https://x/missing"))
            self.assertEqual((second.requests, second.hits), (0, 2))

    def test_concurrent_saves_of_one_url_use_distinct_temporary_files(self):
        """Crates from the same repository share a URL; the pool resolves them at once."""
        with tempfile.TemporaryDirectory() as d:
            f = g.Fetcher(pathlib.Path(d) / "cache", network=never)
            seen = []
            real_replace = g.os.replace

            def record(source, target):
                seen.append(source)
                return real_replace(source, target)

            with mock.patch.object(g.os, "replace", record):
                with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
                    list(pool.map(lambda _: f._remember("https://x/a", b"text"), range(16)))
            self.assertEqual(len(seen), 16)
            self.assertEqual(len(set(seen)), 16, "each writer needs its own temporary file")
            self.assertEqual(f("https://x/a"), b"text")

    def test_an_error_is_not_kept_so_the_next_run_tries_again(self):
        calls = []

        def flaky(url):
            calls.append(url)
            if len(calls) == 1:
                raise g.FetchError("busy")
            return b"ok"

        with tempfile.TemporaryDirectory() as d:
            f = g.Fetcher(pathlib.Path(d), network=flaky)
            with self.assertRaises(g.FetchError):
                f("https://x/a")
            self.assertEqual(f("https://x/a"), b"ok")
            self.assertEqual(len(calls), 2)

    def test_a_busy_server_is_waited_for_as_long_as_it_asks_but_never_too_long(self):
        self.assertEqual(g.wait_seconds("7", 1), 7)
        self.assertEqual(g.wait_seconds("9999", 1), g.MAX_WAIT)
        self.assertEqual(g.wait_seconds(None, 2), 4)
        self.assertEqual(g.wait_seconds("soon", 3), 6)
        self.assertEqual(g.wait_seconds("0", 1), 1, "never a busy loop")

    def test_only_a_crate_without_a_license_file_whose_license_needs_text_is_looked_up(self):
        with tempfile.TemporaryDirectory() as d:
            root = pathlib.Path(d)
            (root / "shipped").mkdir()
            (root / "bare").mkdir()
            (root / "tiny").mkdir()
            shipped = make_crate(root / "shipped", {"LICENSE": "text"})
            bare = make_crate(root / "bare", {})
            tiny = make_crate(root / "tiny", {})
            shipped["license"], bare["license"], tiny["license"] = "MIT", "MIT", "CC0-1.0"
            self.assertFalse(g.needs_lookup(shipped))
            self.assertTrue(g.needs_lookup(bare))
            self.assertFalse(g.needs_lookup(tiny))

    def test_the_progress_line_says_where_the_text_came_from(self):
        fetched = {"files": [("LICENSE", "u", "t")], "note": None, "problem": None}
        standard = {"files": [("MIT (standard text)", "s", "t"), ("Apache-2.0 (standard text)", "s", "t")], "note": "n", "problem": None}
        problem = {"files": [], "note": None, "problem": "could not be looked up"}
        self.assertEqual(g.describe(fetched), "fetched from the repository (1 file)")
        self.assertEqual(g.describe(standard), "standard text (2 licenses)")
        self.assertTrue(g.describe(problem).startswith("PROBLEM: "))


if __name__ == "__main__":
    unittest.main()
