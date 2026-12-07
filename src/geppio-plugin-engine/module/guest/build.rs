//! The module's link settings: its own stack in linear memory is 256 KiB (the engine's stack
//! limit stays well inside it, so deep recursion is the engine's error, not a trap).

fn main() {
    println!("cargo::rustc-link-arg-cdylib=-zstack-size=262144");
}
