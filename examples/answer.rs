//! Prints what the page would get for an address: `cargo run --example answer <folder> <url>`.
use std::io::Write;
fn main() {
    let mut a = std::env::args().skip(1);
    let source = mystify::serve::Source::new(a.next().expect("a folder").into());
    match source.get(&a.next().expect("an address")) {
        Some(answer) => std::io::stdout().write_all(&answer.body).unwrap(),
        None => std::process::exit(3),
    }
}
