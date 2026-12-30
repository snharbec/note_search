use crate::machines;
use crate::sources::Source;

/// Print this computer's name for daily notes, nothing if it has none.
pub fn handle_machine() {
    match machines::machine_name() {
        Ok(Some(name)) => println!("{name}"),
        Ok(None) => {}
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }
}

/// Print each conflict's copy and the file it is a copy of, as
/// `copy<TAB>original`, with absolute paths.
pub fn handle_conflicts(sources: &[Source]) {
    for conflict in machines::conflicts(sources) {
        println!("{}\t{}", conflict.copy_path.display(), conflict.original_path.display());
    }
}
