//! Composition root: the only crate that may name concrete adapters.

// Approved dependencies (ARCHITECTURE §16), linked now so the graph is compiled and checked.
// Replace each line with real imports when the crate gains code.
use api as _;
use application as _;
use domain as _;
use infrastructure as _;
use simulator as _;

fn main() {
    println!("Bullion server: project foundations only, nothing to serve yet.");
}
