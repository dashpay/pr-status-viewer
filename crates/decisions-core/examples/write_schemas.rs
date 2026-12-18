//! Writes the files of `schemas/` at the top of the repository (the
//! decision, grading, filing, expectation, new expectation, question, new
//! question, epic, new epic, grouping, feed, meeting and drafting schemas)
//! from the types in this crate. Run it after
//! changing a type or a doc comment that the schemas show:
//!
//! ```text
//! cargo run -p decisions-core --example write_schemas
//! ```

use std::error::Error;
use std::fs;
use std::path::Path;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    fs::create_dir_all(&folder)?;
    for (name, contents) in decisions_core::schema::files() {
        let path = folder.join(name);
        let unchanged = fs::read_to_string(&path).is_ok_and(|current| current == contents);
        if unchanged {
            println!("schemas/{name} is up to date");
        } else {
            fs::write(&path, contents)?;
            println!("schemas/{name} written");
        }
    }
    Ok(())
}
