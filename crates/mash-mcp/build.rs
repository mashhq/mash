fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MASH_REQUIRE_DASHBOARD");
    // Resolve the checkout at run time, because Cargo can reuse build scripts
    // compiled in another worktree.
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let asset =
        std::path::Path::new(&manifest).join("../../dashboard/dist-mcp-app/insights-activity.html");
    println!("cargo:rerun-if-changed={}", asset.display());
    let required =
        std::env::var_os("MASH_REQUIRE_DASHBOARD").is_some_and(|value| !value.is_empty());
    let html = match std::fs::read(&asset) {
        Ok(html) => html,
        Err(error) if !required && error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!(
            "read {}: {error}; run pnpm build in dashboard/",
            asset.display()
        ),
    };
    assert!(html.len() <= 1024 * 1024, "MCP App HTML exceeds 1 MiB");
    assert!(!required || !html.is_empty(), "MCP App HTML is empty");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out.join("insights-activity.html"), html).expect("embed MCP App HTML");
}
