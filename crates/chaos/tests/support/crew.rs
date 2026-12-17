use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// A server Add-On with nothing to do with bots or teams.
pub fn addon() -> Arc<bri_package_runtime::Catalog> {
    use bri_package::packages::{PackageEntry, PackageSet, Side};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "bri-bot-team-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let dir = root.join("crew");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("package.json"), json!({"schema_version":1,"id":"crew","version":"1.0.0","api":1,"name":"Crew fixture","license":"CC0-1.0","capabilities":["minigame"],"provides":[{"kind":"behaviour","id":"crew:behaviour/main","file":"behaviour.json"},{"kind":"script","id":"crew:script/main","file":"main.rhai"}]}).to_string()).unwrap();
    std::fs::write(
        dir.join("behaviour.json"),
        json!({"schema_version":1,"script":"main.rhai","settings":[]}).to_string(),
    )
    .unwrap();
    std::fs::write(dir.join("main.rhai"), "fn unused() { }\n").unwrap();
    let catalog = bri_package_runtime::Catalog::load(
        &root,
        &PackageSet {
            schema_version: 1,
            packages: vec![PackageEntry {
                id: "crew".into(),
                version: "1.0.0".into(),
                side: Side::Server,
                dir: "crew".into(),
                role: None,
            }],
        },
        true,
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(&root);
    Arc::new(catalog)
}
