//! One person of the sample who talks for half a minute, for window tests.
//!
//!   speech OUT.opus

use std::path::{Path, PathBuf};

use carbon_core::sound::{Track, Writer};

fn main() {
    let out = PathBuf::from(std::env::args_os().nth(1).expect("speech OUT.opus"));
    // (It may run on another computer than the one that built it.)
    let whole = out.with_extension("sample");
    std::fs::write(&whole, include_bytes!("../src/sample.opus")).expect("the sample");
    let sample = Track::open(&whole).expect("the sample");
    std::fs::remove_file(&whole).expect("the sample");
    let mut w = Writer::create(Path::new(&out)).expect("a file");
    for _ in 0..4 {
        // (Who speaks there was measured with examples/voices.rs.)
        for (from, to) in [(400, 5_700), (18_600, 21_900)] {
            w.push(&sample.read(from, to).expect("its sound")).expect("the file");
        }
    }
    w.finish().expect("the file");
}
