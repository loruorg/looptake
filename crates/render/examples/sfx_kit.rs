//! Write the sound-effect kit to a directory: the files `crates/render/sfx` holds.
//!
//! ```sh
//! cargo run -p looptake-render --example sfx_kit -- crates/render/sfx
//! ```
//!
//! The synth is deterministic, so this rewrites the committed files with the same bytes unless
//! [`looptake_render::sfx::synth`] changed. A test fails while the two differ.

use std::path::PathBuf;
use std::process::ExitCode;

use looptake_render::sfx::{Sound, synth};

fn main() -> ExitCode {
    let Some(dir) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: sfx_kit DIR");
        return ExitCode::FAILURE;
    };
    for sound in Sound::ALL {
        let path = dir.join(format!("{}.wav", sound.name()));
        let bytes = synth::wav(sound);
        if let Err(error) = std::fs::write(&path, &bytes) {
            eprintln!("{}: {error}", path.display());
            return ExitCode::FAILURE;
        }
        println!("{}: {} bytes", path.display(), bytes.len());
    }
    ExitCode::SUCCESS
}
