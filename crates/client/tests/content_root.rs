//! The whole content root loads: `ClientContent::load` and the real
//! `App::load` accept the made-up root `support::content_root` writes, as
//! they accept the generated v20 one. Never creates a window or OS input.
use anyhow::{Result, ensure};
use bri_client::{app::App, content::ClientContent};

#[macro_use]
mod support;
use support::content_root::ContentRoot;

fn the_client_content_loads(f: &ContentRoot) -> Result<()> {
    let content = ClientContent::load(&f.root)?;
    // The made-up root names its bundle rooms by the v20 mission ids; the
    // generated one carries the vanilla maps in Add-On folders, whose ids
    // the catalog resolves those mission ids to. Either way, a vanilla map
    // asked for by its mission id must load.
    for map in support::content_root::V20_MAP_IDS {
        let canonical = content.paths.maps.canonical_id(map).unwrap_or(map);
        ensure!(
            content
                .maps
                .iter()
                .any(|m| m.id.eq_ignore_ascii_case(canonical)),
            "{map} is not loaded"
        );
    }
    Ok(())
}

fn the_app_loads(f: &ContentRoot) -> Result<()> {
    let state = support::files::scratch("content-root-state-")?;
    App::load(&f.root, state.path(), (960, 720))?;
    Ok(())
}

synthetic_and_content!(
    ContentRoot: the_client_content_loads,
    the_app_loads,
);
