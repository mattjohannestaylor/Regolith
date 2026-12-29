#!/usr/bin/env python3
"""Tests of the OCR model fetcher's path and checksum logic. No network: the opener is a fake.

    python3 scripts/test_fetch_ocr_models.py
"""

import hashlib
import io
import pathlib
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import fetch_ocr_models as fetch  # noqa: E402

SCRATCH = pathlib.Path(__file__).resolve().parents[2] / "tmp"


class FakeResponse(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
        return False


class ModelsDirTests(unittest.TestCase):
    def test_data_dir_wins(self):
        self.assertEqual(
            fetch.models_dir({"REGOLITH_DATA_DIR": "/app/Data", "XDG_STATE_HOME": "/state"}),
            pathlib.Path("/app/Data/Models"),
        )

    def test_xdg_state_home_wins(self):
        self.assertEqual(
            fetch.models_dir({"XDG_STATE_HOME": "/state", "HOME": "/home/a"}),
            pathlib.Path("/state/regolith/Models"),
        )

    def test_home_is_the_fallback(self):
        self.assertEqual(
            fetch.models_dir({"HOME": "/home/a"}),
            pathlib.Path("/home/a/.local/state/regolith/Models"),
        )

    def test_no_folder_is_reported(self):
        self.assertIsNone(fetch.models_dir({}))


class InstallTests(unittest.TestCase):
    def setUp(self):
        SCRATCH.mkdir(parents=True, exist_ok=True)
        self._tmp = tempfile.TemporaryDirectory(dir=SCRATCH)
        self.dest = pathlib.Path(self._tmp.name)
        self.urls = []

    def tearDown(self):
        self._tmp.cleanup()

    def opener(self, body: bytes):
        def open_url(url):
            self.urls.append(url)
            return FakeResponse(body)

        return open_url

    def test_a_matching_file_is_not_downloaded_again(self):
        body = b"one model"
        digest = hashlib.sha256(body).hexdigest()
        (self.dest / "text-detection.onnx").write_bytes(body)
        # The other file's hash is left at zero, so it fails rather than downloading here.
        with mock.patch.dict(
            fetch.MODELS,
            {"text-detection.onnx": digest, "text-recognition.onnx": "0" * 64},
            clear=True,
        ):
            status = fetch.install(self.dest, check_only=True, force=False, opener=self.opener(b"x"))
        self.assertEqual(status, 1, "the second file is missing and --check refuses to fetch")
        self.assertEqual(self.urls, [], "a file whose hash matches is not fetched")

    def test_a_download_is_checked_and_installed(self):
        body = b"model bytes"
        digest = hashlib.sha256(body).hexdigest()
        with mock.patch.dict(
            fetch.MODELS,
            {"text-detection.onnx": digest, "text-recognition.onnx": digest},
            clear=True,
        ):
            status = fetch.install(
                self.dest, check_only=False, force=False, opener=self.opener(body)
            )
        self.assertEqual(status, 0)
        self.assertEqual((self.dest / "text-detection.onnx").read_bytes(), body)
        self.assertEqual(len(self.urls), 2)

    def test_a_wrong_hash_is_refused_and_removed(self):
        with mock.patch.dict(fetch.MODELS, {"text-detection.onnx": "0" * 64}, clear=True):
            status = fetch.install(
                self.dest, check_only=False, force=False, opener=self.opener(b"wrong")
            )
        self.assertEqual(status, 1)
        self.assertFalse((self.dest / "text-detection.onnx").exists())

    def test_an_existing_wrong_file_needs_force(self):
        (self.dest / "text-detection.onnx").write_bytes(b"stale")
        with mock.patch.dict(fetch.MODELS, {"text-detection.onnx": "0" * 64}, clear=True):
            refused = fetch.install(
                self.dest, check_only=False, force=False, opener=self.opener(b"wrong")
            )
            self.assertEqual(refused, 1)
            self.assertEqual(self.urls, [], "without --force a wrong file is not replaced")
            forced = fetch.install(
                self.dest, check_only=False, force=True, opener=self.opener(b"wrong")
            )
        self.assertEqual(forced, 1, "the new download is wrong too, so it is removed")
        self.assertFalse((self.dest / "text-detection.onnx").exists())

    def test_check_only_never_downloads(self):
        with mock.patch.dict(fetch.MODELS, {"text-detection.onnx": "0" * 64}, clear=True):
            status = fetch.install(
                self.dest, check_only=True, force=False, opener=self.opener(b"wrong")
            )
        self.assertEqual(status, 1)
        self.assertEqual(self.urls, [])


if __name__ == "__main__":
    SCRATCH.mkdir(parents=True, exist_ok=True)
    unittest.main()
