use std::path::PathBuf;

/// `brusso [collection-folder]`, or `brusso run` for the command line runner.
fn main() {
    if std::env::args_os().nth(1).is_some_and(|a| a == "run") {
        let args = std::env::args_os()
            .skip(2)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        std::process::exit(brusso_run::cli::run(args));
    }
    brusso_ui::ui::run(std::env::args_os().nth(1).map(PathBuf::from));
}
