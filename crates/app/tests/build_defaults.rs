//! D183: the application's default build is the GUI application, not a headless stub.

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
