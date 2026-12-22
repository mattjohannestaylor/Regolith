"""Tests of check_test_list.py."""
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import check_test_list


class TestList(unittest.TestCase):
    def found_in(self, source, name="acceptance"):
        with tempfile.TemporaryDirectory() as root:
            folder = pathlib.Path(root) / "crates" / "a" / "tests"
            folder.mkdir(parents=True)
            (folder / (name + ".rs")).write_text(source, encoding="utf-8")
            return check_test_list.tests_in(pathlib.Path(root))

    def test_tests_are_found_and_helpers_are_not(self):
        source = "fn help() {}\n\n#[test]\n#[cfg(unix)]\nfn req_a_1_x() {}\n\n    #[gpui::test]\n    async fn y() {}\n"
        self.assertEqual(self.found_in(source), {"a/acceptance req_a_1_x", "a/acceptance y"})

    def test_an_ignored_test_and_a_stub_are_marked(self):
        source = "#[test]\n#[ignore = \"slow\"]\nfn x() {}\n"
        found = self.found_in(source)
        self.assertEqual(found, {"a/acceptance x ignored"})
        self.assertEqual(len(check_test_list.differences(found, found)), 1)
        self.assertEqual(self.found_in("#[test]\nfn x() {}\n", "acceptance_pending"), {"a/acceptance_pending x stub"})

    def test_a_deleted_a_new_and_a_stubbed_test_are_reported(self):
        self.assertEqual(check_test_list.differences({"a/t x"}, {"a/t x"}), [])
        self.assertEqual(len(check_test_list.differences({"a/t x"}, set())), 1)
        self.assertEqual(len(check_test_list.differences(set(), {"a/t x"})), 1)
        self.assertEqual(len(check_test_list.differences({"a/t x"}, {"a/t x stub"})), 2)


if __name__ == "__main__":
    unittest.main()
