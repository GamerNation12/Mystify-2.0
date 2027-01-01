//! Answers for what Spotify's page loads: its own code with the patches in, and the files of Spicetify.
//! Everything else goes to the internet as in any browser.
use crate::patch;
use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::Duration,
};

pub const HOME: &str = "https://open.spotify.com/";
const CODE: &str = "https://open.spotifycdn.com/cdn/build/web-player/";
/// Files of ours live here. Spotify has nothing at this path.
const OURS: &str = "https://open.spotify.com/mystify/";

pub struct Answer {
    pub mime: &'static str,
    pub body: Vec<u8>,
}
fn answer(mime: &'static str, body: impl Into<Vec<u8>>) -> Option<Answer> {
    Some(Answer { mime, body: body.into() })
}
const JS: &str = "text/javascript; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";

/// The colors Spotify has without a theme, by Spicetify's names.
const COLORS: [(&str, u32); 18] = [
    ("text", 0xffffff), ("subtext", 0xb3b3b3), ("main", 0x121212), ("main-elevated", 0x242424), ("highlight", 0x1a1a1a),
    ("highlight-elevated", 0x2a2a2a), ("sidebar", 0x000000), ("player", 0x181818), ("card", 0x282828), ("shadow", 0x000000),
    ("selected-row", 0xffffff), ("button", 0x1db954), ("button-active", 0x1ed760), ("button-disabled", 0x535353),
    ("tab-active", 0x333333), ("notification", 0x4687d6), ("notification-error", 0xe22134), ("misc", 0x7f7f7f),
];
fn colors() -> String {
    let all = COLORS.map(|(name, c)| format!("--spice-{name}:#{c:06x};--spice-rgb-{name}:{},{},{};", c >> 16, c >> 8 & 255, c & 255));
    format!(":root{{{}}}", all.concat())
}

/// What an app of Spicetify is made of: its page and what it runs from the start.
fn app(name: &str) -> Option<String> {
    (name == "marketplace").then(|| {
        // Every app calls its page `render`, so each gets a scope of its own.
        format!("Spicetify._mystifyApps[\"marketplace\"]=(()=>{{{}\nreturn render}})();", include_str!("../marketplace/index.js"))
    })
}
fn ours(file: &str) -> Option<Answer> {
    match file {
        "colors.css" => answer(CSS, colors()),
        "user.css" => answer(CSS, ""),
        "app.css" => answer(CSS, concat!(include_str!("../spicetify/extra.css"), "\n", include_str!("../marketplace/style.css"))),
        "marketplace/extension.js" => answer(JS, include_str!("../marketplace/extension.js")),
        _ => answer(JS, app(file.strip_prefix("app/")?.strip_suffix(".js")?)?),
    }
}

/// Whether [`Source::get`] has something for this address. Quick, unlike that one.
pub fn wants(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.starts_with(OURS) || manifest(path).is_some() || (path.starts_with(CODE) && (path.ends_with(".js") || path.ends_with(".css")))
}
fn manifest(path: &str) -> Option<&str> {
    // Spicetify asks for it next to the page that is open.
    path.strip_prefix(HOME)?.rsplit('/').next()?.strip_prefix("spicetify-routes-")?.strip_suffix(".json")
}
/// Whether this is a page of Spicetify, which Spotify's server does not know.
pub fn is_app(url: &str) -> bool {
    url.strip_prefix(HOME).is_some_and(|p| patch::APPS.contains(&p.split(['/', '?', '#']).next().unwrap_or_default()))
}
fn is_main(file: &str) -> bool {
    file.starts_with("web-player.") && file.ends_with(".js")
}

/// Where Spotify's code comes from. What was patched once is kept: a file never changes under its name.
pub struct Source {
    cache: PathBuf,
    agent: ureq::Agent,
    log: Mutex<Option<fs::File>>,
}
impl Source {
    pub fn new(folder: PathBuf) -> Self {
        let cache = folder.join("cache").join(build());
        // What another version of the app has patched is of no use.
        for old in fs::read_dir(folder.join("cache")).into_iter().flatten().flatten().filter(|e| e.path() != cache) {
            let _ = fs::remove_dir_all(old.path());
        }
        let _ = fs::create_dir_all(&cache);
        // The certificates of the system: some scanners and companies put their own in between.
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
        let agent = ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(Duration::from_secs(40))).build().into();
        Self { cache, agent, log: Mutex::new(fs::File::create(folder.join("mystify.log")).ok()) }
    }
    pub fn say(&self, line: &str) {
        use std::io::Write;
        if let Some(f) = self.log.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = writeln!(f, "{line}");
        }
    }
    /// The answer, or `None` when the page should load the original.
    pub fn get(&self, url: &str) -> Option<Answer> {
        let path = url.split(['?', '#']).next().unwrap_or(url);
        if let Some(file) = path.strip_prefix(OURS) {
            return ours(file);
        }
        if manifest(path) == Some("marketplace") {
            return answer("application/json", include_str!("../marketplace/manifest.json"));
        }
        let file = path.strip_prefix(CODE)?;
        let mime = if file.ends_with(".css") { CSS } else { JS };
        let kept = self.cache.join(file.replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', "_"));
        if let Ok(body) = fs::read(&kept) {
            return answer(mime, body);
        }
        let code = match self.agent.get(url).call().and_then(|mut r| r.body_mut().with_config().limit(64 << 20).read_to_string()) {
            Ok(code) => code,
            Err(e) => {
                self.say(&format!("{file} could not be loaded: {e}"));
                return None;
            }
        };
        let body = self.patched(file, &code);
        // Written aside first: half a file would be used forever.
        let half = kept.with_extension(format!("{:?}.part", std::thread::current().id()).replace(['(', ')'], ""));
        if fs::write(&half, &body).and_then(|_| fs::rename(&half, &kept)).is_err() {
            let _ = fs::remove_file(half);
        }
        answer(mime, body)
    }
    fn patched(&self, file: &str, code: &str) -> String {
        if file.ends_with(".css") {
            return patch::css(code);
        }
        let (code, report) = patch::js(code);
        if !is_main(file) {
            return code;
        }
        for (name, count) in report {
            self.say(&format!("{file}: {name} {count}"))
        }
        // Spicetify has to be there before the first line of Spotify's code.
        let config = serde_json::json!({ "version": "Dev", "current_theme": "marketplace", "color_scheme": "", "extensions": [], "custom_apps": patch::APPS, "check_spicetify_update": false });
        format!("{}\nSpicetify.Config={config};\n{}\n{code}", patch::spicetify(include_str!("../spicetify/spicetifyWrapper.js")), include_str!("../page/loader.js"))
    }
}
/// Whether this only reports on the listener or on errors to others. Spotify's own count of what was
/// played is not among them: artists are paid by it.
pub fn unwanted(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.ends_with(".ingest.sentry.io") || ["www.googletagmanager.com", "www.google-analytics.com"].contains(&host) || rest.starts_with("open.spotifycdn.com/cdn/js/gtm")
}
pub const UNWANTED: [&str; 4] = ["https://*.ingest.sentry.io/*", "https://www.googletagmanager.com/*", "https://www.google-analytics.com/*", "https://open.spotifycdn.com/cdn/js/gtm*"];

/// Something that is different for every build with different patches.
fn build() -> &'static str {
    static BUILD: OnceLock<String> = OnceLock::new();
    BUILD.get_or_init(|| {
        let mut hash = 0xcbf29ce484222325u64;
        for part in [include_str!("patch.rs"), include_str!("serve.rs"), include_str!("../page/loader.js"), include_str!("../spicetify/spicetifyWrapper.js"), include_str!("../spicetify/css-map.json")] {
            hash = part.bytes().fold(hash, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
        }
        format!("{hash:016x}")
    })
}

/// Where a link of the main page leads.
#[derive(Debug, PartialEq)]
pub enum Way {
    /// It opens in the window.
    Here,
    /// A page of Spicetify: Spotify's start page, which goes on to it.
    App,
    /// It belongs into the browser of the listener.
    Browser,
}
pub fn way(url: &str) -> Way {
    if is_app(url) {
        return Way::App;
    }
    let Some(host) = url.strip_prefix("https://").and_then(|r| r.split(['/', '?', '#']).next()) else {
        return if url == "about:blank" { Way::Here } else { Way::Browser };
    };
    // Those besides Spotify are where one can sign in with another account.
    const SIGN_IN: [&str; 4] = ["accounts.google.com", "www.facebook.com", "m.facebook.com", "appleid.apple.com"];
    if host == "spotify.com" || host.ends_with(".spotify.com") || SIGN_IN.contains(&host) {
        Way::Here
    } else {
        Way::Browser
    }
}
