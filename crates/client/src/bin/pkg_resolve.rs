//! Resolves the packages a game would load from a content root, with a user
//! state dir's saved Add-On choices (`add-on-choices.json`) on top - exactly
//! as the client does: `PackageSet::load_root`, then the choices, then
//! `follow_companions`. Prints the result and whether named packages end up
//! loaded. Nothing is written.
//!
//! Usage: pkg_resolve <content-root> [state-dir] [package-id ...]

use anyhow::{Context, Result};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        !args.is_empty(),
        "Usage: pkg_resolve <content-root> [state-dir] [package-id ...]"
    );
    let root = std::path::PathBuf::from(&args[0]);
    let state = args.get(1).map(std::path::PathBuf::from);
    let wanted: Vec<String> = args.iter().skip(2).cloned().collect();

    let mut set = bri_package::packages::PackageSet::load_root(&root)
        .with_context(|| format!("loading the package list from {root:?}"))?;
    println!("listed in packages.json: {}", set.packages.len());

    if let Some(state) = &state {
        let path = state.join("add-on-choices.json");
        if !path.exists() {
            eprintln!("No {}: the release's default Add-Ons", path.display());
        } else {
            let choices: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path)?).context("reading the choices")?;
            let library = bri_package::library::Library::scan(&root)?;
            for (id, want) in choices["packages"]
                .as_object()
                .context("Add-On choices without packages")?
            {
                let want = want.as_bool().unwrap_or(false);
                let present = set.packages.iter().any(|p| &p.id == id);
                if want && !present {
                    match library.entries.iter().find(|e| e.id() == id) {
                        Some(e) => set.packages.push(e.package.clone()),
                        None => println!("  choice {id} is not installed here"),
                    }
                } else if !want && present {
                    set.packages.retain(|p| &p.id != id);
                }
            }
        }
    }

    let followed = bri_package::library::follow_companions(&root, &mut set);
    if !followed.is_empty() {
        println!("companions followed on: {}", followed.join(", "));
    }

    for p in &set.packages {
        if wanted
            .iter()
            .any(|w| p.id == *w || p.id.starts_with(&format!("{w}-")))
        {
            println!("loaded {:?} side={:?} dir={}", p.id, p.side, p.dir);
        }
    }
    for w in &wanted {
        let on = set.packages.iter().any(|p| &p.id == w);
        println!("{w}: {}", if on { "LOADED" } else { "NOT LOADED" });
    }
    Ok(())
}
