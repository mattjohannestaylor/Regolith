//! Audit D4: the launcher rejects an unknown `--` flag and a valueless `--log-dir`
//! with an error instead of launching silently differently; the known legacy
//! flags keep working.

use std::path::PathBuf;

use regolith_markdown_app::{LaunchArgs, parse_launch_args};

fn parse(args: &[&str]) -> Result<LaunchArgs, String> {
    parse_launch_args(&args.iter().map(|a| a.to_string()).collect::<Vec<String>>())
}

#[test]
fn req_launch_1_an_unknown_flag_is_an_error_not_a_silent_launch() {
    for unknown in ["--logdir", "--dark=true", "--bogus", "--"] {
        let error = parse(&[unknown]).expect_err(unknown);
        assert_eq!(error, format!("unknown option {unknown}"), "{unknown}");
    }
    // The error fires wherever the flag sits, not only first.
    assert!(parse(&["some-vault", "--bogus"]).is_err());
}

#[test]
fn req_launch_2_a_valueless_log_dir_is_an_error() {
    assert_eq!(
        parse(&["--log-dir"]).expect_err("no path follows"),
        "--log-dir needs a path"
    );
    assert_eq!(
        parse(&["--dark", "--log-dir"]).expect_err("no path follows"),
        "--log-dir needs a path"
    );
}

#[test]
fn req_launch_3_known_legacy_flags_and_positionals_still_parse() {
    let parsed = parse(&[
        "vault",
        "--dark",
        "note.md",
        "--log-dir",
        "logs",
        "--new-window",
    ])
    .expect("the known flags parse");
    assert_eq!(
        parsed,
        LaunchArgs {
            positionals: vec![PathBuf::from("vault"), PathBuf::from("note.md")],
            dark: true,
            new_window: true,
            log_dir: Some(PathBuf::from("logs")),
            test_vault: false,
        }
    );
    assert_eq!(parse(&[]), Ok(LaunchArgs::default()));
    // A single dash is a positional path, as before: only `--` flags are policed.
    assert_eq!(
        parse(&["-"]).expect("a lone dash is a path").positionals,
        vec![PathBuf::from("-")]
    );
}

#[test]
fn req_launch_4_the_hidden_test_vault_flag_parses_and_refuses_a_positional() {
    // D357: `--test-vault` is the hidden developer option for the fixture vault — accepted by
    // the parser, absent from the usage line `main` prints, and never combined with a path.
    let parsed = parse(&["--test-vault"]).expect("the hidden flag parses");
    assert!(parsed.test_vault);
    assert!(parsed.positionals.is_empty());
    assert!(!parse(&[]).expect("bare launch").test_vault);

    for args in [
        &["--test-vault", "vault"][..],
        &["vault", "--test-vault"][..],
    ] {
        assert_eq!(
            parse(args).expect_err("flag plus positional"),
            "--test-vault cannot be combined with a folder or file argument"
        );
    }
}
