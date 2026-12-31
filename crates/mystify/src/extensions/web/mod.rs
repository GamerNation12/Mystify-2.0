//! Extensions that need a web page, as most of those for Spicetify do. Each gets a page of its own
//! in the browser engine of Windows (WebView2), on a thread of its own. `page.js` makes it look like
//! Spotify's to the extension; all it can do goes through the same calls as in [`super::engine`].
//! Nothing of this is started before such an extension is turned on.
use super::engine::{Call, Log, Out, Start, Storage, API, MESSAGE};
use serde::Deserialize;
use std::sync::{atomic::AtomicBool, mpsc::Receiver, Arc};

#[cfg(windows)]
mod window;

const PAGE: &str = include_str!("page.html");
const SCRIPT: &str = include_str!("page.js");
const REACT: &str = include_str!("react.js");
const REACT_DOM: &str = include_str!("react-dom.js");
/// Pages live at `https://<extension>.extension.invalid/`, a name that never leads anywhere.
const HOST: &str = ".extension.invalid";

/// Whether code uses what only a web page has.
pub fn needed(code: &str) -> bool {
    const ONLY_THERE: [&str; 22] = [
        "document.", "document?.", "MutationObserver", "HTMLElement", "customElements", "requestAnimationFrame", "getComputedStyle", "XMLHttpRequest",
        "WebSocket", "AudioContext", "sessionStorage", "indexedDB", "import(", ".React", ".Tippy", ".Snackbar", ".Locale", ".GraphQL", ".element.",
        "innerHTML", "colorExtractor", ".Panel",
    ];
    // What a comment mentions is not used.
    let mut rest = code;
    while !rest.is_empty() {
        let (part, after) = match rest.find("/*").and_then(|at| Some((at, at + rest[at..].find("*/")? + 2))) {
            Some((from, to)) => (&rest[..from], &rest[to..]),
            None => (rest, ""),
        };
        let lines = part.lines().filter(|l| !l.trim_start().starts_with("//"));
        if lines.into_iter().any(|l| ONLY_THERE.iter().any(|n| uses(l, n))) {
            return true;
        }
        rest = after;
    }
    false
}
/// Whether `name` is there and not the end of a longer one.
fn uses(line: &str, name: &str) -> bool {
    let inside = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    line.match_indices(name).any(|(at, _)| !name.starts_with(inside) || !line[..at].ends_with(inside))
}

/// What the page tells besides the calls of `api.js`.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Aside {
    /// It listens from now on.
    Ready,
    Log { text: String },
    Store { key: String, value: Option<String> },
    Panel {
        show: Option<bool>,
        title: Option<String>,
        #[serde(default)]
        large: bool,
        fullscreen: Option<bool>,
    },
}

/// JSON that can stand inside of a script in a page.
fn embedded(value: &serde_json::Value) -> String {
    value.to_string().replace('<', "\\u003c").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029")
}
/// The page of an extension, complete.
fn page(start: &Start, storage: &Storage) -> String {
    let boot = serde_json::json!({
        "file": start.file, "code": &*start.code, "storage": storage.all, "info": start.info,
        "idle": crate::i18n::tr("This extension has nothing to show here right now."),
    });
    let scripts = format!(
        "<script data-m>{REACT}</script>\n<script data-m>{REACT_DOM}</script>\n<script data-m>{{\n\
         const app = window.chrome.webview;\n\
         const dispatch = ({})({}, {}, (text) => app.postMessage(text));\n\
         app.addEventListener(\"message\", (e) => dispatch(e.data));\n\
         app.postMessage('{{\"op\":\"ready\"}}');\n}}</script>\n",
        SCRIPT.trim(), API.trim(), embedded(&boot),
    );
    let at = PAGE.rfind("</body>").unwrap_or(PAGE.len());
    format!("{}{scripts}{}", &PAGE[..at], &PAGE[at..])
}
/// What the page may load. Without the permission for the internet that is nothing from outside.
fn policy(network: bool) -> &'static str {
    if network {
        "default-src https: wss: data: blob: 'unsafe-inline' 'unsafe-eval'; object-src 'none'; base-uri 'self'"
    } else {
        // Covers come from Spotify, and the song that plays is no secret there.
        "default-src data: blob: 'unsafe-inline' 'unsafe-eval'; img-src data: blob: https://*.scdn.co https://*.spotifycdn.com; object-src 'none'; form-action 'none'; base-uri 'self'"
    }
}
/// The name of the page. Every extension has another, so none can read what others keep.
fn origin(file: &str) -> String {
    format!("https://x{}{HOST}/", short_hash(file))
}
pub fn short_hash(text: &str) -> String {
    let id = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
    id.as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The app's side of the page.
struct Desk<'a> {
    out: &'a Out,
    storage: Storage,
    log: Log,
}
impl Desk<'_> {
    /// Takes what the page has sent. Returns what is about the window.
    fn take(&mut self, json: &str) -> Option<Aside> {
        if json.len() > MESSAGE + (8 << 20) {
            return None;
        }
        match serde_json::from_str(json) {
            Ok(Aside::Log { text }) => self.log.line(&text),
            Ok(Aside::Store { key, value }) => {
                self.storage.set(key, value);
            }
            Ok(panel) => return Some(panel),
            Err(_) if json.len() > MESSAGE => self.complain("That is too much at once".into()),
            Err(_) => match serde_json::from_str::<Call>(json) {
                Ok(call) => {
                    if !self.out.send(call) {
                        self.log.line("warn Too many calls in a short time, so one was left out");
                    }
                }
                Err(e) => self.complain(format!("Mystify does not understand this: {e}")),
            },
        }
        None
    }
    fn complain(&mut self, message: String) {
        self.log.line(&format!("error {message}"));
        self.out.send(Call::Error { message });
    }
}

/// Runs until the app lets go of it (`None`) or it cannot go on (the reason).
pub(super) fn run(start: &Start, events: Receiver<String>, out: &Out, stop: &Arc<AtomicBool>) -> Option<String> {
    let mut desk = Desk { out, storage: Storage::load(&start.storage), log: Log::create(&start.log) };
    #[cfg(windows)]
    let end = window::run(start, events, &mut desk, stop);
    #[cfg(not(windows))]
    let end = {
        let _ = (events, stop, page(start, &desk.storage), policy(start.network), origin(&start.file));
        Some("This extension needs a web page, which Mystify only has on Windows".to_owned())
    };
    desk.storage.write();
    if let Some(end) = &end {
        desk.log.line(&format!("error {end}"))
    }
    end
}
