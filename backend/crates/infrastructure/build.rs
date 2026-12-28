//! `sqlx::migrate!` notices a changed migration, but not a new one.
//!
//! Also refuses the development email adapter in every build that could be deployed.

fn main() {
    println!("cargo:rerun-if-changed=../../migrations");

    // Set by Cargo from the profile itself, so it stays "release" even if somebody switches
    // debug assertions on or makes a new profile from the release one.
    println!("cargo:rerun-if-env-changed=PROFILE");
    let has_dev_email = std::env::var_os("CARGO_FEATURE_DEV_EMAIL").is_some();
    let is_debug = std::env::var("PROFILE").is_ok_and(|profile| profile == "debug");
    if has_dev_email && !is_debug {
        println!("cargo::error=the feature `dev-email` is only for debug builds");
    }
}
