"""Tests for check_duplicates.py (P2). Run: python3 scripts/test_check_duplicates.py"""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_duplicates as cd  # noqa: E402


class CheckDuplicates(unittest.TestCase):
    def scan(self, source: str):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "sample.rs"
            path.write_text(source, encoding="utf-8")
            return cd.scan(str(path))

    def test_anonymous_const_assertions_are_not_duplicates(self):
        # `const _: () = assert!(...)` deliberately has no name; several are legal and common in this tree.
        source = """
pub(crate) const ATTEMPTS: u32 = 5;
const _: () = assert!(ATTEMPTS >= 5);
pub(crate) const DELAY: u64 = 5;
const _: () = assert!(DELAY >= 5);
"""
        self.assertEqual(self.scan(source), [])

    def test_the_same_constant_twice_in_a_module_is_a_duplicate(self):
        problems = self.scan("const LIMIT: usize = 1;\nconst LIMIT: usize = 2;\n")
        self.assertEqual(len(problems), 1)
        self.assertIn("duplicate const `LIMIT`", problems[0])

    def test_the_same_method_twice_in_one_impl_is_a_duplicate(self):
        source = """
impl Thing {
    fn run(&self) {}
    fn run(&self) {}
}
"""
        problems = self.scan(source)
        self.assertEqual(len(problems), 1)
        self.assertIn("duplicate fn `run`", problems[0])

    def test_cfg_alternatives_are_allowed(self):
        source = """
#[cfg(target_os = "windows")]
fn path() {}
#[cfg(not(target_os = "windows"))]
fn path() {}
"""
        self.assertEqual(self.scan(source), [])


if __name__ == "__main__":
    unittest.main()
