//! Audit D4: the launcher rejects an unknown `--` flag and a valueless `--log-dir`
//! with an error instead of launching silently differently; the known legacy
//! flags keep working.

use std::path::PathBuf;

use regolith_markdown_app::{LaunchArgs, parse_launch_args};

fn parse(args: &[&str]) -> Result<LaunchArgs, String> {
    parse_launch_args(
        &args
            .iter()
            .map(|a| a.to_string())
            .collect::<Vec<String>>(),
    )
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
    let parsed = parse(&["vault", "--dark", "note.md", "--log-dir", "logs", "--new-window"])
        .expect("the known flags parse");
    assert_eq!(
        parsed,
        LaunchArgs {
            positionals: vec![PathBuf::from("vault"), PathBuf::from("note.md")],
            dark: true,
            new_window: true,
            log_dir: Some(PathBuf::from("logs")),
        }
    );
    assert_eq!(parse(&[]), Ok(LaunchArgs::default()));
    // A single dash is a positional path, as before: only `--` flags are policed.
    assert_eq!(
        parse(&["-"]).expect("a lone dash is a path").positionals,
        vec![PathBuf::from("-")]
    );
}
