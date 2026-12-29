use std::path::PathBuf;

/// `brusso [collection-folder]`
fn main() {
    brusso_ui::ui::run(std::env::args_os().nth(1).map(PathBuf::from));
}
