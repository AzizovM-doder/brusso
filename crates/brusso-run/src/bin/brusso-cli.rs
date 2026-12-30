//! `brusso run` and `brusso docs` without the desktop application, for CI.

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let code = if args.first().is_some_and(|a| a == "docs") {
        brusso_run::cli::docs(args.split_off(1))
    } else {
        if args.first().is_some_and(|a| a == "run") {
            args.remove(0);
        }
        brusso_run::cli::run(args)
    };
    std::process::exit(code);
}
