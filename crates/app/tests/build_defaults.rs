//! D182/D183: development build pressure and the application's default GUI launch are contracts.

#[test]
fn req_build_182_development_builds_keep_line_tables_and_two_jobs() {
    let manifest = include_str!("../../../Cargo.toml");
    let profile = manifest
        .split("[profile.dev]")
        .nth(1)
        .expect("the workspace declares a development profile");
    assert!(
        profile
            .lines()
            .any(|line| line.trim() == "debug = \"line-tables-only\""),
        "development builds keep useful line tables without full debug information"
    );
    let config = include_str!("../../../.cargo/config.toml");
    assert!(
        config.lines().any(|line| line.trim() == "jobs = 2"),
        "Cargo keeps at most two compile jobs"
    );
}

#[test]
fn req_build_183_default_app_build_includes_the_gui() {
    let manifest = include_str!("../Cargo.toml");
    let features = manifest
        .split("[features]")
        .nth(1)
        .expect("the app declares features")
        .split("[dependencies]")
        .next()
        .expect("the feature table ends at dependencies");
    assert!(
        features
            .lines()
            .any(|line| line.trim() == "default = [\"window\"]"),
        "the default regolith build must include the window feature"
    );
}
