//! Takes over what somebody has installed with the Spicetify command line tool. Its folders are only read.
use super::*;
use std::path::Path;

const LARGEST: u64 = 2 << 20;

/// Where Spicetify keeps things: the settings with what the listener added, then what came with it.
fn folders() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = || var("HOME").or_else(|| var("USERPROFILE"));
    let config = if cfg!(windows) { var("APPDATA") } else { var("XDG_CONFIG_HOME").or_else(|| Some(home()?.join(".config"))) };
    [
        var("SPICETIFY_CONFIG"),
        config.map(|c| c.join("spicetify")),
        var("LOCALAPPDATA").map(|c| c.join("spicetify")),
        home().map(|h| h.join(".spicetify")),
    ]
    .into_iter()
    .flatten()
    .filter(|f| f.is_dir())
    .collect()
}
fn read(path: &Path) -> Option<String> {
    let known = std::fs::metadata(path).ok().filter(|m| m.is_file() && m.len() <= LARGEST);
    known.and_then(|_| std::fs::read(path).ok()).map(|b| String::from_utf8_lossy(&b).into_owned())
}
/// A value of `config-xpui.ini`.
fn setting<'a>(config: &'a str, name: &str) -> &'a str {
    let found = config.lines().filter_map(|l| l.split_once('=')).find(|(n, _)| n.trim() == name);
    found.map_or("", |(_, v)| v.trim())
}

#[derive(Default, Debug, PartialEq)]
pub struct Taken {
    /// Files of the extensions that were added.
    pub extensions: Vec<String>,
    pub themes: usize,
    /// The file of the theme that was in use.
    pub theme: Option<String>,
}
/// Makes a theme of a folder with a `color.ini` in it.
pub fn theme_folder(from: &Path, to: &Path, scheme: &str) -> Option<String> {
    let name = from.file_name()?.to_str()?;
    let part = |file: &str| read(&from.join(file)).unwrap_or_default();
    let source = themes::spicetify::convert(name, "", "", &part("color.ini"), &part("user.css"), scheme)?;
    let url = format!("spicetify-{name}.css");
    extensions::write_downloaded_file(&url, ".css", &source, to, None).ok().map(|(file, _)| file)
}
fn take_from(folders: &[PathBuf], extensions_to: &Path, themes_to: &Path) -> Taken {
    let mut taken = Taken::default();
    let config = folders.iter().find_map(|f| read(&f.join("config-xpui.ini"))).unwrap_or_default();
    // All that are there would be many that were never wanted, so it is those in use.
    for name in setting(&config, "extensions").split('|').map(str::trim) {
        if !name.ends_with(".js") || name.contains(['/', '\\', ':']) || taken.extensions.iter().any(|e| e == name) {
            continue;
        }
        let from = folders.iter().map(|f| f.join("Extensions").join(name)).find(|p| p.is_file());
        if let Some(file) = from.and_then(|from| extensions::install(&from, extensions_to).ok()) {
            taken.extensions.push(file)
        }
    }
    let mut seen = HashSet::new();
    for dir in folders.iter().filter_map(|f| std::fs::read_dir(f.join("Themes")).ok()).flatten().flatten() {
        let name = dir.file_name().to_string_lossy().into_owned();
        let used = name == setting(&config, "current_theme");
        if taken.themes >= 60 || !dir.path().is_dir() || !seen.insert(name) {
            continue;
        }
        if let Some(file) = theme_folder(&dir.path(), themes_to, if used { setting(&config, "color_scheme") } else { "" }) {
            taken.themes += 1;
            if used {
                taken.theme = Some(file)
            }
        }
    }
    taken
}

impl Desk {
    /// Brings extensions and themes over from Spicetify. Extensions stay off until the listener turns them on.
    pub fn import_spicetify(&mut self, ctx: &mut Context) {
        let taken = take_from(&folders(), &extensions::folder(), &themes::files::folder());
        if taken == Taken::default() {
            return ctx.toast(Some(Icon::Info), tr("Found nothing from Spicetify on this computer"));
        }
        for file in &taken.extensions {
            self.enable_extension(file, false);
        }
        self.extensions.scan_soon();
        self.themes.scan(&themes::files::folder());
        ctx.toast(
            Some(Icon::Check),
            tf("Brought over from Spicetify: {extensions} extensions and {themes} themes. Extensions are off until you turn them on.", &[
                ("extensions", &taken.extensions.len().to_string()),
                ("themes", &taken.themes.to_string()),
            ]),
        );
    }
    /// Adds the theme in a folder, or in the folder of a dropped `color.ini`. Returns whether there is one.
    pub fn add_spicetify_theme(&mut self, ctx: &mut Context, folder: &Path) -> bool {
        let to = themes::files::folder();
        let Some(file) = folder.join("color.ini").is_file().then(|| theme_folder(folder, &to, "")).flatten() else { return false };
        self.themes.scan(&to);
        self.set_theme(ctx, &themes::files::id_of(&file));
        ctx.toast(Some(Icon::Check), tr("Theme added"));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_use_comes_along() {
        let at = std::env::temp_dir().join(format!("mystify-spicetify-{}", std::process::id()));
        let from = at.join("from");
        let write = |file: &str, text: &str| {
            let file = from.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        write("config-xpui.ini", "[Setting]\ncurrent_theme = Night Sky\ncolor_scheme = Blue\n[AdditionalOptions]\nextensions = a.js|gone.js|../b.js|a.js\n");
        write("Extensions/a.js", "alert('a')");
        write("Extensions/unused.js", "alert('b')");
        write("b.js", "alert('c')");
        write("Themes/Night Sky/color.ini", "[Red]\ntext=ffffff\nmain=200000\n[Blue]\ntext=ffffff\nmain=000020\n");
        write("Themes/Empty/user.css", "a { color: red }");
        let taken = take_from(&[from.clone()], &at.join("e"), &at.join("t"));
        assert_eq!(taken, Taken { extensions: vec!["a.js".into()], themes: 1, theme: Some("spicetify-NightSky.css".into()) });
        let source = std::fs::read_to_string(at.join("t/spicetify-NightSky.css")).unwrap();
        assert_eq!(themes::files::Theme::parse("", source).colors.panel.unwrap().to_hex(), 0x000020, "the scheme in use comes first");
        assert_eq!(std::fs::read_dir(at.join("e")).unwrap().count(), 1);
        assert_eq!(take_from(&[], &at.join("e"), &at.join("t")), Taken::default());
        let _ = std::fs::remove_dir_all(at);
    }
}
