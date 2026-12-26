//! The providers for the window tests: one server that signs in as Google and
//! knows a key as the others, and hears the test tones as words and anything
//! else as silence. It ends with its standard input.
//!
//!   standin FOLDER
//!
//! It writes its address and a login for it into FOLDER.

use std::{io::Read as _, path::Path};

use carbon_core::standin::Standin;

fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    let s = Standin::start();
    Standin::login(Path::new(&folder));
    std::fs::write(Path::new(&folder).join("key"), carbon_core::standin::KEY).expect("a file");
    std::fs::write(Path::new(&folder).join("address"), s.url()).expect("a file");
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}
