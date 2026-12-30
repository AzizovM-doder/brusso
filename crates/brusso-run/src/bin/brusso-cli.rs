//! `brusso run` without the desktop application, for CI.

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().is_some_and(|a| a == "run") {
        args.next();
    }
    std::process::exit(brusso_run::cli::run(args.collect()));
}
