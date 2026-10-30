//! The `regolith-cli` binary: collect the arguments, run, print, exit. All behavior lives in the
//! library part (`regolith_markdown_cli`).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let output = regolith_markdown_cli::run_args(&args);
    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    std::process::exit(output.exit);
}
