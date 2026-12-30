use std::path::PathBuf;

/// `brusso [collection-folder]`, or `brusso run` and `brusso docs generate`
/// on the command line.
fn main() {
    let command = std::env::args_os().nth(1);
    let rest = || {
        std::env::args_os()
            .skip(2)
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };
    match command.as_ref().and_then(|c| c.to_str()) {
        Some("run") => std::process::exit(brusso_run::cli::run(rest())),
        Some("docs") => std::process::exit(brusso_run::cli::docs(rest())),
        _ => {}
    }
    brusso_ui::ui::run(std::env::args_os().nth(1).map(PathBuf::from));
}
