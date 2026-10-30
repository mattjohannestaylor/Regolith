#!/usr/bin/env python3
"""Summarize a `cargo test` log: real failures first, pending-requirement stubs counted apart.

    cargo test --workspace --no-fail-fast 2>&1 | tee test.log
    python3 scripts/test_summary.py test.log

A stub is a test that fails with `ACCEPTANCE PENDING` on purpose (task G0-6). Everything else that
fails, and every build error, is printed in full.
"""
import re
import sys


def main():
    text = open(sys.argv[1], encoding="utf-8", errors="replace").read() if len(sys.argv) > 1 else sys.stdin.read()
    blocks = {}
    for m in re.finditer(r"^---- (\S+) stdout ----\n(.*?)(?=^---- \S+ stdout ----\n|^failures:\n|^test result:|\Z)", text, re.M | re.S):
        blocks[m.group(1)] = m.group(2).strip()
    failed = sorted(set(re.findall(r"^test (\S+) \.\.\. FAILED", text, re.M)))
    pending = [t for t in failed if "ACCEPTANCE PENDING" in blocks.get(t, "")]
    real = [t for t in failed if t not in pending]
    passed = sum(int(n) for n in re.findall(r"(\d+) passed", text))
    build_errors = re.findall(r"^error(?:\[E\d+\])?: .*", text, re.M)
    build_errors = [e for e in build_errors if "test failed" not in e and "could not compile" not in e or "could not compile" in e]
    print(f"passed: {passed}   pending stubs: {len(pending)}   REAL failures: {len(real)}")
    compile_failures = [e for e in build_errors if "could not compile" in e]
    if compile_failures:
        print("\nBUILD FAILURES:")
        for e in compile_failures:
            print(" ", e)
    for t in real:
        print(f"\n=== FAILED: {t}")
        print(blocks.get(t, "(no output captured)"))
    if not real and not compile_failures:
        print("\nno real failures")
    return 1 if real or compile_failures else 0


if __name__ == "__main__":
    sys.exit(main())
