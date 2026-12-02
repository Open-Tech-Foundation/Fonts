//! Decode WOFF or WOFF2 files to OpenType.
//!
//!     cargo run -p otf-fonts-woff --example decode -- IN OUT [IN OUT ...]
//!
//! Prints one line per pair: `ok IN`, or `error IN: why`. Exits non-zero
//! if any failed. scripts/check-woff.py runs this over the corpus.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || !args.len().is_multiple_of(2) {
        eprintln!("usage: decode IN OUT [IN OUT ...]");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for [input, output] in args.as_chunks::<2>().0 {
        let result = std::fs::read(input)
            .map_err(|e| e.to_string())
            .and_then(|data| otf_fonts_woff::decode(&data).map_err(|e| e.to_string()))
            .and_then(|font| std::fs::write(output, font).map_err(|e| e.to_string()));
        match result {
            Ok(()) => println!("ok {input}"),
            Err(e) => {
                println!("error {input}: {e}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
