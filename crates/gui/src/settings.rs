//! The builder's remembered settings: a small `key=value` file in the per-user folder the
//! game programs use for their controls (SDL's pref folder for AnyGenesis).

use std::{
    env, fs,
    path::{Path, PathBuf},
};

const FILE_NAME: &str = "builder.txt";
const GAMES_FOLDER: &str = "AnyGenesis Games";
const PATCHES_FOLDER: &str = "AnyGenesis Patches";

/// Light, dark, or whatever the system uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    const fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    pub theme: ThemeChoice,
    /// Reduce motion as chosen in Settings, or the system's choice when unset.
    pub reduce_motion: Option<bool>,
    /// Where games go, or the default folder when unset.
    pub games: Option<PathBuf>,
}

impl Settings {
    /// The settings in `text`, skipping lines it does not know.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            match key.trim() {
                "theme" => {
                    if let Some(theme) = ThemeChoice::ALL.into_iter().find(|t| t.key() == value) {
                        settings.theme = theme;
                    }
                }
                "reduce_motion" => settings.reduce_motion = value.parse().ok(),
                "games" if !value.is_empty() => settings.games = Some(PathBuf::from(value)),
                _ => {}
            }
        }
        settings
    }

    pub fn to_text(&self) -> String {
        let mut text = format!("theme={}\n", self.theme.key());
        if let Some(reduce) = self.reduce_motion {
            text.push_str(&format!("reduce_motion={reduce}\n"));
        }
        if let Some(games) = &self.games {
            text.push_str(&format!("games={}\n", games.display()));
        }
        text
    }

    /// The settings saved last time, or the defaults.
    pub fn load() -> Self {
        file()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    /// Saves the settings; a folder that cannot be written only loses them.
    pub fn save(&self) {
        if let Some(path) = file() {
            if let Some(folder) = path.parent() {
                let _ = fs::create_dir_all(folder);
            }
            let _ = fs::write(path, self.to_text());
        }
    }

    /// Where games go.
    pub fn games_folder(&self) -> PathBuf {
        self.games.clone().unwrap_or_else(default_games_folder)
    }

    /// The games folder as the design shows it: "Documents › AnyGenesis Games" for the
    /// default, else the path.
    pub fn games_label(&self) -> String {
        match &self.games {
            Some(games) if *games != default_games_folder() => games.display().to_string(),
            _ => format!("Documents \u{203a} {GAMES_FOLDER}"),
        }
    }
}

/// The settings file in [`data_folder`].
fn file() -> Option<PathBuf> {
    data_folder().map(|folder| folder.join(FILE_NAME))
}

/// Where the Marketplace installs packs, one folder per game and patch.
pub fn market_folder() -> Option<PathBuf> {
    data_folder().map(|folder| folder.join("patches"))
}

/// Where the user's own patch packs go: `patches/` next to the app, except on macOS, where
/// the app is a signed bundle that must not change, so Documents/AnyGenesis Patches.
pub fn local_patches_folder() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(documents_folder().join(PATCHES_FOLDER));
    }
    Some(env::current_exe().ok()?.parent()?.join("patches"))
}

/// Says where `local_patches_folder` is, for the text that tells users to drop packs there.
pub const LOCAL_PATCHES_WHERE: &str = if cfg!(target_os = "macos") {
    "the AnyGenesis Patches folder in Documents"
} else {
    "the patches folder next to the app"
};

/// The app's per-user folder, where SDL places the controls file: `%APPDATA%\AnyGenesis\
/// AnyGenesis` on Windows, `~/Library/Application Support/AnyGenesis/AnyGenesis` on macOS,
/// `$XDG_DATA_HOME/AnyGenesis` (or `~/.local/share/AnyGenesis`) elsewhere.
fn data_folder() -> Option<PathBuf> {
    data_folder_in(
        env::var_os("APPDATA").map(PathBuf::from),
        env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        home(),
    )
}

/// `data_folder` from the environment's values.
fn data_folder_in(
    appdata: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    if cfg!(windows) {
        Some(appdata?.join("AnyGenesis").join("AnyGenesis"))
    } else if cfg!(target_os = "macos") {
        Some(
            home?
                .join("Library")
                .join("Application Support")
                .join("AnyGenesis")
                .join("AnyGenesis"),
        )
    } else {
        let base = xdg_data_home
            .filter(|path| path.is_absolute())
            .or_else(|| home.map(|home| home.join(".local").join("share")))?;
        Some(base.join("AnyGenesis"))
    }
}

fn home() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Documents/AnyGenesis Games.
fn default_games_folder() -> PathBuf {
    documents_folder().join(GAMES_FOLDER)
}

/// The documents folder: on Linux the one from `user-dirs.dirs` when set, else `~/Documents`.
fn documents_folder() -> PathBuf {
    let home = home().unwrap_or_default();
    let documents = if cfg!(any(windows, target_os = "macos")) {
        None
    } else {
        xdg_documents(&home)
    };
    documents.unwrap_or_else(|| home.join("Documents"))
}

/// `XDG_DOCUMENTS_DIR` from `~/.config/user-dirs.dirs`, `$HOME` expanded.
fn xdg_documents(home: &Path) -> Option<PathBuf> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let text = fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
    parse_documents(&text, home)
}

fn parse_documents(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_DOCUMENTS_DIR="))?
        .trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    (path != home && path.is_absolute()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_settings_round_trip_through_text() {
        let settings = Settings {
            theme: ThemeChoice::Dark,
            reduce_motion: Some(true),
            games: Some(PathBuf::from("/games/here")),
        };
        assert_eq!(Settings::parse(&settings.to_text()), settings);
        assert_eq!(
            Settings::parse(&Settings::default().to_text()),
            Settings::default()
        );
    }

    #[test]
    fn test_settings_parse_skips_unknown_and_bad_lines() {
        let settings = Settings::parse("theme=purple\nreduce_motion=maybe\nnoise\nwho=me\n");
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn test_default_games_label_names_documents() {
        let settings = Settings::default();
        assert_eq!(
            settings.games_label(),
            "Documents \u{203a} AnyGenesis Games"
        );
        assert!(settings.games_folder().ends_with(GAMES_FOLDER));
    }

    #[test]
    fn test_data_folder_is_the_app_folder_and_not_the_settings_file() {
        let appdata = PathBuf::from("/appdata");
        let home = PathBuf::from("/home/me");
        let folder = data_folder_in(Some(appdata), None, Some(home)).expect("a folder");
        assert!(folder.ends_with("AnyGenesis"));
        assert!(!folder.ends_with(FILE_NAME));
        assert_eq!(data_folder_in(None, None, None), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn test_data_folder_on_macos_is_under_application_support() {
        let folder = data_folder_in(None, None, Some(PathBuf::from("/Users/me")));
        assert_eq!(
            folder,
            Some(PathBuf::from(
                "/Users/me/Library/Application Support/AnyGenesis/AnyGenesis"
            ))
        );
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn test_data_folder_follows_an_absolute_xdg_data_home() {
        let home = Some(PathBuf::from("/home/me"));
        assert_eq!(
            data_folder_in(None, Some(PathBuf::from("/data")), home.clone()),
            Some(PathBuf::from("/data/AnyGenesis"))
        );
        assert_eq!(
            data_folder_in(None, Some(PathBuf::from("relative")), home),
            Some(PathBuf::from("/home/me/.local/share/AnyGenesis"))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn test_local_patches_folder_on_macos_is_in_documents() {
        let folder = local_patches_folder().expect("a folder");
        assert!(folder.ends_with("Documents/AnyGenesis Patches"));
    }

    #[cfg(unix)]
    #[test]
    fn test_xdg_documents_expands_home() {
        let home = Path::new("/home/me");
        let text = "# comment\nXDG_DOCUMENTS_DIR=\"$HOME/Dokumente\"\n";
        assert_eq!(
            parse_documents(text, home),
            Some(PathBuf::from("/home/me/Dokumente"))
        );
        assert_eq!(parse_documents("XDG_DOCUMENTS_DIR=\"$HOME/\"", home), None);
        assert_eq!(parse_documents("", home), None);
    }
}
