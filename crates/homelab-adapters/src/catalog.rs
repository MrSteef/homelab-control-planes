//! Desktop packages that users can install.

use async_trait::async_trait;
use homelab_state_core::model::PackageName;
use serde::Serialize;

use crate::AdapterError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Internet,
    Office,
    Media,
    Graphics,
    Communication,
    Games,
    Education,
    Development,
    Utilities,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogPackage {
    /// Nixpkgs attribute name, as stored in `apps.json`.
    pub attr: PackageName,
    pub name: String,
    pub description: String,
    pub category: Category,
    /// Freedesktop icon name.
    pub icon: String,
    pub curated: bool,
}

#[async_trait]
pub trait PackageCatalogAdapter: Send + Sync {
    /// The hand-picked shelf, grouped by category and then sorted by name.
    async fn curated(&self) -> Result<Vec<CatalogPackage>, AdapterError>;

    /// Searches all desktop packages, curated ones included. The best matches
    /// come first; an empty query lists everything by name.
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<CatalogPackage>, AdapterError>;

    async fn get(&self, attr: &PackageName) -> Result<Option<CatalogPackage>, AdapterError>;
}

struct Entry {
    attr: &'static str,
    name: &'static str,
    description: &'static str,
    category: Category,
    icon: &'static str,
    shelf: Shelf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shelf {
    Curated,
    /// Desktop application found by search only.
    Desktop,
    /// Not a desktop application. The nixpkgs catalog has to filter these out,
    /// so the sample contains a few as well.
    Hidden,
}

/// A fixed sample of nixpkgs.
#[derive(Debug, Clone, Copy, Default)]
pub struct StaticPackageCatalog;

impl StaticPackageCatalog {
    fn desktop_packages() -> impl Iterator<Item = CatalogPackage> {
        SAMPLE
            .iter()
            .filter(|entry| entry.shelf != Shelf::Hidden)
            .filter_map(|entry| {
                Some(CatalogPackage {
                    // The unit tests check that no entry is dropped here.
                    attr: PackageName::new(entry.attr).ok()?,
                    name: entry.name.to_owned(),
                    description: entry.description.to_owned(),
                    category: entry.category,
                    icon: entry.icon.to_owned(),
                    curated: entry.shelf == Shelf::Curated,
                })
            })
    }
}

/// Lower is better; `None` is no match.
fn rank(package: &CatalogPackage, query: &str) -> Option<u8> {
    let name = package.name.to_lowercase();
    let attr = package.attr.as_str().to_lowercase();
    if name == query || attr == query {
        Some(0)
    } else if name.starts_with(query) || attr.starts_with(query) {
        Some(1)
    } else if name.contains(query) || attr.contains(query) {
        Some(2)
    } else if package.description.to_lowercase().contains(query) {
        Some(3)
    } else {
        None
    }
}

#[async_trait]
impl PackageCatalogAdapter for StaticPackageCatalog {
    async fn curated(&self) -> Result<Vec<CatalogPackage>, AdapterError> {
        let mut packages: Vec<_> = Self::desktop_packages().filter(|p| p.curated).collect();
        packages.sort_by_cached_key(|p| (p.category, p.name.to_lowercase()));
        Ok(packages)
    }

    async fn search(&self, query: &str, limit: usize) -> Result<Vec<CatalogPackage>, AdapterError> {
        let query = query.trim().to_lowercase();
        let mut matches: Vec<_> = Self::desktop_packages()
            .filter_map(|package| {
                let rank = if query.is_empty() {
                    0
                } else {
                    rank(&package, &query)?
                };
                Some((rank, package))
            })
            .collect();
        matches.sort_by_cached_key(|(rank, package)| (*rank, package.name.to_lowercase()));
        Ok(matches
            .into_iter()
            .map(|(_, package)| package)
            .take(limit)
            .collect())
    }

    async fn get(&self, attr: &PackageName) -> Result<Option<CatalogPackage>, AdapterError> {
        Ok(Self::desktop_packages().find(|p| p.attr == *attr))
    }
}

const fn entry(
    shelf: Shelf,
    category: Category,
    attr: &'static str,
    name: &'static str,
    icon: &'static str,
    description: &'static str,
) -> Entry {
    Entry {
        attr,
        name,
        description,
        category,
        icon,
        shelf,
    }
}

#[rustfmt::skip]
const SAMPLE: &[Entry] = {
    use Category::{Internet, Office, Media, Graphics, Communication, Games, Education, Development, Utilities};
    use Shelf::{Curated, Desktop, Hidden};
    &[
        entry(Curated, Internet, "firefox", "Firefox", "firefox", "Fast, private web browser"),
        entry(Curated, Internet, "chromium", "Chromium", "chromium", "Open-source browser behind Google Chrome"),
        entry(Curated, Internet, "brave", "Brave", "brave-browser", "Web browser with built-in ad blocking"),
        entry(Curated, Internet, "thunderbird", "Thunderbird", "thunderbird", "Email, calendar and contacts"),
        entry(Curated, Office, "libreoffice", "LibreOffice", "libreoffice-startcenter", "Documents, spreadsheets and presentations"),
        entry(Curated, Office, "onlyoffice-desktopeditors", "ONLYOFFICE", "onlyoffice-desktopeditors", "Office suite with good Microsoft Office compatibility"),
        entry(Curated, Office, "obsidian", "Obsidian", "obsidian", "Notes that link to each other"),
        entry(Curated, Media, "vlc", "VLC", "vlc", "Plays practically any video or audio file"),
        entry(Curated, Media, "spotify", "Spotify", "spotify-client", "Music and podcast streaming"),
        entry(Curated, Media, "kdePackages.kdenlive", "Kdenlive", "kdenlive", "Video editor"),
        entry(Curated, Media, "audacity", "Audacity", "audacity", "Record and edit sound"),
        entry(Curated, Graphics, "gimp", "GIMP", "gimp", "Photo and image editor"),
        entry(Curated, Graphics, "inkscape", "Inkscape", "org.inkscape.Inkscape", "Vector drawings and logos"),
        entry(Curated, Graphics, "krita", "Krita", "krita", "Digital painting"),
        entry(Curated, Communication, "signal-desktop", "Signal", "signal-desktop", "Private messages and calls"),
        entry(Curated, Communication, "discord", "Discord", "discord", "Voice, video and text chat for groups"),
        entry(Curated, Games, "steam", "Steam", "steam", "Game store and library"),
        entry(Curated, Games, "prismlauncher", "Prism Launcher", "org.prismlauncher.PrismLauncher", "Launcher for Minecraft"),
        entry(Curated, Education, "gcompris", "GCompris", "gcompris-qt", "Educational games for young children"),
        entry(Curated, Development, "vscode", "Visual Studio Code", "vscode", "Code editor"),
        entry(Curated, Utilities, "bitwarden-desktop", "Bitwarden", "bitwarden", "Password manager that works with Vaultwarden"),
        entry(Curated, Utilities, "localsend", "LocalSend", "localsend", "Send files to devices nearby"),

        entry(Desktop, Internet, "qbittorrent", "qBittorrent", "qbittorrent", "BitTorrent client"),
        entry(Desktop, Internet, "filezilla", "FileZilla", "filezilla", "FTP and SFTP client"),
        entry(Desktop, Internet, "vivaldi", "Vivaldi", "vivaldi", "Highly customizable web browser"),
        entry(Desktop, Office, "xournalpp", "Xournal++", "com.github.xournalpp.xournalpp", "Handwritten notes and PDF annotation"),
        entry(Desktop, Office, "zotero", "Zotero", "zotero", "Collect and cite research sources"),
        entry(Desktop, Office, "calibre", "calibre", "calibre-gui", "E-book library and converter"),
        entry(Desktop, Office, "gnucash", "GnuCash", "gnucash-icon", "Personal and small-business accounting"),
        entry(Desktop, Media, "mpv", "mpv", "mpv", "Minimal media player"),
        entry(Desktop, Media, "obs-studio", "OBS Studio", "com.obsproject.Studio", "Screen recording and live streaming"),
        entry(Desktop, Media, "handbrake", "HandBrake", "fr.handbrake.ghb", "Convert video files"),
        entry(Desktop, Media, "strawberry", "Strawberry", "strawberry", "Music player for local collections"),
        entry(Desktop, Graphics, "blender", "Blender", "blender", "3D modelling, animation and rendering"),
        entry(Desktop, Graphics, "darktable", "darktable", "darktable", "Organize and develop raw photos"),
        entry(Desktop, Graphics, "digikam", "digiKam", "digikam", "Photo library manager"),
        entry(Desktop, Graphics, "freecad", "FreeCAD", "org.freecad.FreeCAD", "Parametric 3D CAD"),
        entry(Desktop, Communication, "telegram-desktop", "Telegram", "org.telegram.desktop", "Cloud-based messenger"),
        entry(Desktop, Communication, "element-desktop", "Element", "element", "Chat client for Matrix"),
        entry(Desktop, Communication, "zoom-us", "Zoom", "Zoom", "Video meetings"),
        entry(Desktop, Games, "lutris", "Lutris", "net.lutris.Lutris", "Launcher for games from many sources"),
        entry(Desktop, Games, "heroic", "Heroic Games Launcher", "com.heroicgameslauncher.hgl", "Epic, GOG and Amazon games"),
        entry(Desktop, Games, "supertuxkart", "SuperTuxKart", "supertuxkart", "3D kart racing"),
        entry(Desktop, Games, "superTux", "SuperTux", "supertux2", "Side-scrolling platform game"),
        entry(Desktop, Education, "stellarium", "Stellarium", "stellarium", "Planetarium for your desktop"),
        entry(Desktop, Education, "anki", "Anki", "anki", "Flashcards that help you remember"),
        entry(Desktop, Education, "geogebra", "GeoGebra", "geogebra", "Geometry, algebra and graphs"),
        entry(Desktop, Development, "alacritty", "Alacritty", "Alacritty", "Fast terminal emulator"),
        entry(Desktop, Development, "zed-editor", "Zed", "zed", "Collaborative code editor"),
        entry(Desktop, Development, "dbeaver-bin", "DBeaver", "dbeaver", "Browse and query databases"),
        entry(Desktop, Development, "godot", "Godot", "godot", "2D and 3D game engine"),
        entry(Desktop, Utilities, "keepassxc", "KeePassXC", "keepassxc", "Offline password manager"),
        entry(Desktop, Utilities, "flameshot", "Flameshot", "org.flameshot.Flameshot", "Screenshots with annotations"),
        entry(Desktop, Utilities, "gparted", "GParted", "gparted", "Resize and manage disk partitions"),
        entry(Desktop, Utilities, "remmina", "Remmina", "org.remmina.Remmina", "Remote desktop client"),

        entry(Hidden, Development, "git", "Git", "git", "Version control from the command line"),
        entry(Hidden, Development, "rustc", "rustc", "rust", "Rust compiler"),
        entry(Hidden, Utilities, "htop", "htop", "htop", "Process viewer for the terminal"),
        entry(Hidden, Utilities, "openssl", "OpenSSL", "openssl", "Cryptography library"),
    ]
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn attrs(packages: &[CatalogPackage]) -> Vec<&str> {
        packages.iter().map(|p| p.attr.as_str()).collect()
    }

    #[test]
    fn sample_attributes_are_valid_and_unique() {
        let unique: BTreeSet<_> = SAMPLE
            .iter()
            .map(|entry| PackageName::new(entry.attr).unwrap())
            .collect();
        assert_eq!(unique.len(), SAMPLE.len());
    }

    #[tokio::test]
    async fn curated_shelf_is_grouped_by_category() {
        let shelf = StaticPackageCatalog.curated().await.unwrap();
        assert!(shelf.len() >= 20 && shelf.iter().all(|p| p.curated));
        assert!(shelf.is_sorted_by_key(|p| p.category));
    }

    #[tokio::test]
    async fn search_ranks_filters_and_limits() {
        let search = async |query, limit| StaticPackageCatalog.search(query, limit).await.unwrap();
        assert_eq!(attrs(&search(" FireFox ", 10).await), ["firefox"]);
        // name prefix before description match
        let results = search("photo", 10).await;
        assert!(attrs(&results).contains(&"digikam"));
        let results = search("vi", 50).await;
        assert_eq!(attrs(&results)[..2], ["vscode", "vivaldi"]);
        // not desktop applications
        assert_eq!(search("htop", 10).await, Vec::new());
        assert_eq!(search("compiler", 10).await, Vec::new());
        assert_eq!(search("no such app", 10).await, Vec::new());

        let shelf = StaticPackageCatalog.curated().await.unwrap();
        assert!(search("", usize::MAX).await.len() > shelf.len());
        assert_eq!(search("", 5).await.len(), 5);
    }

    #[tokio::test]
    async fn get_finds_desktop_packages_only() {
        let get = async |attr| {
            let attr = PackageName::new(attr).unwrap();
            StaticPackageCatalog.get(&attr).await.unwrap()
        };
        assert_eq!(get("kdePackages.kdenlive").await.unwrap().name, "Kdenlive");
        assert!(get("git").await.is_none());
    }
}
