//! Choices that survive closing Your Library. Search and the folder navigation stack are temporary.
use gravify_model::{LibraryFilter as Filter, LibrarySortOrder as Order, Uri};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// Cloning and hashing the query must not walk every expanded folder on every frame.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(from = "Vec<Uri>", into = "Vec<Uri>")]
pub struct Expanded {
    folders: Arc<Vec<Uri>>,
    hash: u64,
}

impl From<Vec<Uri>> for Expanded {
    fn from(mut folders: Vec<Uri>) -> Self {
        folders.sort_unstable();
        folders.dedup();
        let mut h = DefaultHasher::new();
        folders.hash(&mut h);
        Self { folders: Arc::new(folders), hash: h.finish() }
    }
}

impl From<Expanded> for Vec<Uri> {
    fn from(value: Expanded) -> Self {
        Arc::unwrap_or_clone(value.folders)
    }
}

impl Default for Expanded {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl std::ops::Deref for Expanded {
    type Target = [Uri];
    fn deref(&self) -> &[Uri] {
        &self.folders
    }
}

impl PartialEq for Expanded {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.folders, &other.folders) || (self.hash == other.hash && self.folders == other.folders)
    }
}
impl Eq for Expanded {}
impl Hash for Expanded {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u64(self.hash);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    Compact,
    #[default]
    List,
    SmallGrid,
    LargeGrid,
}

impl Layout {
    pub fn grid(self) -> bool {
        matches!(self, Self::SmallGrid | Self::LargeGrid)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedLibrary {
    pub layout: Layout,
    pub pin_order: Arc<[Uri]>,
    pub expanded: Expanded,
    #[serde(deserialize_with = "known")]
    root: Vec<Filter>,
    #[serde(deserialize_with = "known_below")]
    folders: BTreeMap<Uri, Vec<Filter>>,
    // JSON object keys cannot represent the unfiltered case.
    sorts: Vec<(Option<Filter>, Order, bool)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Layout(Layout),
    Expand(Uri),
    Filter(Option<Uri>, Vec<Filter>),
    Sort(Option<Filter>, Order),
}

/// A version before 0.9.0 could keep the filter for downloads. It would hide the whole library now.
fn known<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Filter>, D::Error> {
    let mut filters = Vec::<Filter>::deserialize(d)?;
    filters.retain(|f| *f != Filter::Downloaded);
    Ok(filters)
}

fn known_below<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<Uri, Vec<Filter>>, D::Error> {
    let mut folders = BTreeMap::<Uri, Vec<Filter>>::deserialize(d)?;
    folders.values_mut().for_each(|filters| filters.retain(|f| *f != Filter::Downloaded));
    Ok(folders)
}

impl SavedLibrary {
    pub fn has_folder(&self, uri: &Uri) -> bool {
        self.folders.contains_key(uri)
    }

    pub fn filters(&self, folder: Option<&Uri>) -> &[Filter] {
        folder.and_then(|f| self.folders.get(f)).unwrap_or(&self.root)
    }

    pub fn sort(&self, filter: Option<Filter>) -> (Order, bool) {
        self.sorts.iter().find(|s| s.0 == filter).map(|s| (s.1, s.2)).unwrap_or_default()
    }

    pub fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::Layout(layout) => self.layout = layout,
            Choice::Expand(uri) => {
                let mut folders = self.expanded.to_vec();
                match folders.binary_search(&uri) {
                    Ok(i) => {
                        folders.remove(i);
                    }
                    Err(i) => folders.insert(i, uri),
                }
                self.expanded = folders.into();
            }
            Choice::Filter(folder, mut filters) => {
                filters.truncate(2);
                if let Some(folder) = folder {
                    self.folders.insert(folder, filters);
                } else {
                    self.root = filters;
                }
            }
            Choice::Sort(filter, order) => {
                let (before, reversed) = self.sort(filter);
                self.sorts.retain(|s| s.0 != filter);
                self.sorts.push((filter, order, order != Order::Custom && order == before && !reversed));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, App, Effect, SavedPanels};

    #[test]
    fn saved_with_panels_and_scoped_to_folders_and_categories() {
        let mut app = App::new(1440, &serde_json::from_str("{}").unwrap());
        let folder = Uri::folder("lab", "a");
        let playlists = Some(Filter::Playlists);
        for choice in [
            Choice::Layout(Layout::SmallGrid),
            Choice::Filter(None, vec![Filter::Playlists]),
            Choice::Filter(Some(folder.clone()), vec![Filter::Playlists, Filter::ByYou]),
            Choice::Expand(folder.clone()),
            Choice::Sort(playlists, Order::Alphabetical),
            Choice::Sort(playlists, Order::Alphabetical),
            Choice::Sort(None, Order::Custom),
        ] {
            assert_eq!(app.act(Action::Library(choice), 0.0), [Effect::SavePanels]);
        }
        let json = serde_json::to_string(&app.panels.save()).unwrap();
        let saved: SavedPanels = serde_json::from_str(&json).unwrap();
        let mut other = App::new(1440, &saved);
        let lib = &other.panels.library;
        assert_eq!(lib.layout, Layout::SmallGrid);
        assert_eq!(lib.filters(None), [Filter::Playlists]);
        assert_eq!(lib.filters(Some(&folder)), [Filter::Playlists, Filter::ByYou]);
        assert_eq!(&*lib.expanded, &[folder]);
        assert_eq!(lib.sort(playlists), (Order::Alphabetical, true));
        assert_eq!(lib.sort(None), (Order::Custom, false));
        other.act(Action::LibraryFullscreen(true), 0.);
        assert_eq!((other.panels.left_width(), other.panels.main_width()), (1384, 0));
        assert_eq!(other.panels.save(), saved);
        other.act(Action::LibraryFullscreen(false), 0.);
        assert_eq!(other.panels.left_width(), app.panels.left_width());
    }

    #[test]
    fn a_kept_filter_for_downloads_does_not_hide_the_library() {
        let kept = vec![Filter::Playlists, Filter::Downloaded];
        let folder = Uri::parse("spotify:folder:f").unwrap();
        let folders = [(folder.clone(), kept.clone())].into();
        let lib = SavedLibrary { root: kept, folders, ..Default::default() };
        let mut json = serde_json::to_value(&lib).unwrap();
        // This field is gone. An old file still has it.
        json["auto_downloaded"] = true.into();
        let lib = serde_json::from_value::<SavedLibrary>(json).unwrap();
        assert_eq!([lib.filters(None), lib.filters(Some(&folder))], [[Filter::Playlists]; 2]);
    }
}
