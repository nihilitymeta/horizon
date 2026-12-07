//! A dev reload of declared UI screens and themes (docs/event-horizon/design-ui-screens.md): the mods read from
//! a folder keep their path and manifest from startup, and `reload` reads their screens and themes again and
//! swaps the registries. Only screens and themes are re-read: their sprites and lang (published at start) and
//! every other kind of content wait for a restart. A reload that fails for any mod changes nothing.

use horizon_client::declared_screen;
use horizon_mod_package::{
    Content, Manifest,
    content::{Screen, ThemeDef},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// A mod whose package is a folder: where to read it again.
struct Source {
    id: String,
    path: PathBuf,
    manifest: Manifest,
}

static SOURCES: Mutex<Vec<Source>> = Mutex::new(Vec::new());

/// Remembers the folder of a loaded mod so a reload can read it again. A package that is not a folder (an
/// archive) is not remembered; a mod seen twice keeps its latest path.
pub(in crate::game) fn remember_source(id: &str, path: &Path, manifest: &Manifest) {
    // A script mod's pack in the cache is a copy; its source folder is read through the republisher.
    if !path.is_dir() || path.components().any(|c| c.as_os_str() == ".horizon-cache") {
        return;
    }
    let mut sources = SOURCES.lock().unwrap_or_else(|e| e.into_inner());
    sources.retain(|s| s.id != id);
    sources.push(Source {
        id: id.to_owned(),
        path: path.to_path_buf(),
        manifest: manifest.clone(),
    });
}

/// What a reload read.
pub(in crate::game) struct Report {
    pub mods: Vec<String>,
    pub screens: usize,
    pub themes: usize,
}

/// `old` without the entries whose id lies in one of `namespaces`, then `new`, by id. A screen or theme id
/// is `<namespace>:<name>`; a reload replaces everything of the reread mods' namespaces and nothing else.
fn merge<T: Clone>(
    old: Vec<Arc<T>>,
    new: Vec<T>,
    namespaces: &[String],
    id: impl Fn(&T) -> &str,
) -> Vec<T> {
    let owned = |t: &T| {
        id(t)
            .split_once(':')
            .is_some_and(|(ns, _)| namespaces.iter().any(|n| n == ns))
    };
    let mut merged: Vec<T> = old
        .into_iter()
        .map(|t| (*t).clone())
        .filter(|t| !owned(t))
        .chain(new)
        .collect();
    merged.sort_by(|a, b| id(a).cmp(id(b)));
    merged
}

/// Reads the screens and themes of the remembered mods (only the mod `only` when given) again and replaces
/// theirs in the registries. Errors name the mod and the file; nothing changes when any mod fails.
pub(in crate::game) fn reload(only: Option<&str>) -> Result<Report, String> {
    let sources = SOURCES.lock().unwrap_or_else(|e| e.into_inner());
    let mut mods: Vec<String> = Vec::new();
    let mut namespaces: Vec<String> = Vec::new();
    let mut screens: Vec<Screen> = Vec::new();
    let mut themes: Vec<ThemeDef> = Vec::new();
    let mut take = |id: &str, manifest: &Manifest, content: Content| {
        mods.push(id.to_owned());
        horizon_client::mod_content::register_screen_fonts(&content);
        namespaces.extend(manifest.owned_namespaces().map(str::to_owned));
        screens.extend(content.screens);
        themes.extend(content.themes);
    };
    // The mods whose package is a folder.
    for source in sources.iter().filter(|s| only.is_none_or(|id| s.id == id)) {
        let content = Content::read(&source.path, &source.manifest)
            .map_err(|e| format!("{}: {e}", source.id))?;
        take(&source.id, &source.manifest, content);
    }
    // The dev script mods, whose content is published again from their folder first.
    for published in
        declared_screen::republish_dev_content(only.map(|id| id.strip_prefix("lua_").unwrap_or(id)))
    {
        let dir = published?;
        let text = std::fs::read_to_string(dir.join("horizon-mod.toml"))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let manifest = Manifest::parse(&text).map_err(|e| format!("{}: {e}", dir.display()))?;
        let id = manifest.id.clone();
        if only.is_some_and(|want| want != id && id.strip_prefix("lua_") != Some(want)) {
            continue;
        }
        let content = Content::read(&dir, &manifest).map_err(|e| format!("{id}: {e}"))?;
        take(&id, &manifest, content);
    }
    if mods.is_empty() {
        return Err(match only {
            Some(id) => format!("no mod {id} read from a folder (or run with --dev-mod) to reload"),
            None => "no mod read from a folder (or run with --dev-mod) to reload".to_owned(),
        });
    }
    let report = Report {
        screens: screens.len(),
        themes: themes.len(),
        mods,
    };
    declared_screen::set_screens(merge(
        declared_screen::registered_screens(),
        screens,
        &namespaces,
        |s| s.id.as_str(),
    ));
    declared_screen::set_themes(merge(
        declared_screen::registered_themes(),
        themes,
        &namespaces,
        |t| t.id.as_str(),
    ));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::merge;
    use std::sync::Arc;

    fn arcs(ids: &[&str]) -> Vec<Arc<String>> {
        ids.iter().map(|s| Arc::new((*s).to_owned())).collect()
    }

    #[test]
    fn a_reload_replaces_the_reread_mods_entries_and_keeps_the_others() {
        let old = arcs(&["ruby:a", "ruby:b", "jade:c"]);
        let merged = merge(
            old,
            vec!["ruby:b".to_owned(), "ruby:z".to_owned()],
            &["ruby".to_owned()],
            |s| s.as_str(),
        );
        assert_eq!(
            merged,
            ["jade:c", "ruby:b", "ruby:z"],
            "ruby:a is gone, jade is kept"
        );
    }

    #[test]
    fn a_reload_that_finds_nothing_drops_the_mods_entries() {
        let merged = merge(
            arcs(&["ruby:a", "jade:c"]),
            Vec::new(),
            &["ruby".to_owned()],
            |s| s.as_str(),
        );
        assert_eq!(merged, ["jade:c"]);
    }
}
