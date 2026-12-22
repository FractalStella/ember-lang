// Compiles Kiln's own language server client, unchanged, from a Kiln checkout: KILN_SRC=<checkout>/src
fn main() {
    let kiln = std::env::var("KILN_SRC").expect("set KILN_SRC to the src folder of a Kiln checkout");
    let out = std::env::var("OUT_DIR").unwrap();
    std::fs::copy(format!("{kiln}/services/csharp/server.rs"), format!("{out}/server.rs")).unwrap();
    std::fs::copy(format!("{kiln}/ui/code/text.rs"), format!("{out}/text.rs")).unwrap();
    std::fs::write(
        format!("{out}/kiln.rs"),
        format!("pub mod csharp {{ pub use super::Setup; #[path = \"{out}/server.rs\"] pub mod server; }}\n#[path = \"{out}/text.rs\"] pub mod text;"),
    )
    .unwrap();
    println!("cargo:rerun-if-env-changed=KILN_SRC");
}
