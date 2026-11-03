# Fuzz targets

`cargo install cargo-fuzz`, then from this folder:

    cargo fuzz run parse_yaml
    cargo fuzz run sanitize_html
    cargo fuzz run sanitize_svg
    cargo fuzz run parse_query

Each target asserts an invariant: no panic; the sanitizers' output passes their own verifier; the YAML and
query errors carry a position. A crash becomes a regression test in `crates/*/tests/` named after its
requirement, and the input goes into the hostile corpus (AC-BLK-2).

Status: written, not run (D54). The owner runs them on the owner's machine.
