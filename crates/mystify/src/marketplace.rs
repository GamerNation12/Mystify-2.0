//! What people have made for Spicetify, found the way its Marketplace does it: repositories on GitHub
//! with a certain topic and a `manifest.json`. Everything is loaded from GitHub when the page opens.
use super::*;
use extensions::fetch_remote_text;
use serde_json::Value;

/// The address of the page inside of [`Route::Extensions`]. No file can have a name like this.
pub const EXTENSIONS: &str = ":marketplace";
pub const THEMES: &str = ":marketplace-themes";
const BLOCKED: &str = "https://raw.githubusercontent.com/spicetify/marketplace/main/resources/blacklist.json";
const REPOSITORIES: usize = 100;
/// GitHub does not give more results than this.
const MOST_PAGES: usize = 10;
/// Cards that are added at a time.
const STEP: usize = 24;
const LARGEST: usize = 2 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Extensions,
    Themes,
}
/// How well something from Spicetify gets along here.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit {
    Native,
    Browser,
    /// Parts of it need what only Spotify's own app has.
    Partly,
    /// It only changes Spotify's own screens.
    Hardly,
    Colors,
}
impl Fit {
    fn of(code: &str) -> Self {
        let has = |all: &[&str]| all.iter().any(|n| code.contains(n));
        if !extensions::needs_page(code) {
            return Self::Native;
        }
        const SPOTIFY: [&str; 10] =
            [".GraphQL", "getAudioData", "audio-analysis", "spclient", "wg://", "sp://", "ProductStateAPI", "accessToken", "removeFromQueue", "clearQueue"];
        const DOES: [&str; 23] = [
            "Button(", "PopupModal", "Menu.Item", "Mousetrap", "keydown", "Player.next", ".Player.play", ".Player.set", ".Player.seek", ".Player.back",
            ".Player.pause", "addToQueue", "PlayerAPI", "PlaylistAPI", "LibraryAPI", "requestFullscreen", "showNotification", "createRoot", "ReactDOM.render",
            "body.append", "import(", "WebSocket", "PlaybackAPI",
        ];
        if !has(&DOES) {
            Self::Hardly
        } else if has(&SPOTIFY) {
            Self::Partly
        } else {
            Self::Browser
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Native => tr("Runs in Mystify"),
            Self::Browser if cfg!(windows) => tr("Uses the browser"),
            Self::Partly if cfg!(windows) => tr("Some parts won’t work"),
            Self::Browser | Self::Partly => tr("Only on Windows"),
            Self::Hardly => tr("Likely won’t work"),
            Self::Colors => tr("Colors only"),
        }
    }
}

/// What gets installed: the file as it will be in the folder.
#[derive(Clone, Default)]
pub enum Content {
    #[default]
    Unknown,
    Loading,
    Ready(Arc<str>, Fit),
    Failed,
}
#[derive(Clone)]
pub struct Offer {
    pub name: String,
    about: String,
    author: String,
    stars: u64,
    picture: Option<ImageSet>,
    homepage: String,
    /// Addresses of the script, or of the colors and the style.
    main: String,
    css: String,
    pub file: String,
    content: Content,
}
pub struct Found {
    offers: Vec<Offer>,
    /// Whether there are more after this page.
    more: bool,
}
#[derive(Default)]
struct Shelf {
    offers: Vec<Offer>,
    /// Pages that are here already.
    pages: usize,
    more: bool,
    loading: bool,
    error: Option<String>,
    shown: usize,
    query: String,
}
#[derive(Default)]
pub struct Market {
    extensions: Shelf,
    themes: Shelf,
}
impl Market {
    fn shelf(&mut self, kind: Kind) -> &mut Shelf {
        match kind {
            Kind::Extensions => &mut self.extensions,
            Kind::Themes => &mut self.themes,
        }
    }
    pub fn found(&mut self, kind: Kind, page: usize, result: Result<Found, String>) {
        let shelf = self.shelf(kind);
        shelf.loading = false;
        match result {
            Ok(found) if page == shelf.pages + 1 => {
                shelf.pages = page;
                shelf.more = found.more;
                shelf.error = None;
                for offer in found.offers {
                    if shelf.offers.iter().all(|o| o.file != offer.file) {
                        shelf.offers.push(offer)
                    }
                }
            }
            Ok(_) => {}
            Err(e) => shelf.error = Some(e),
        }
    }
    /// How many cards know what they install.
    #[cfg(all(test, feature = "lab"))]
    pub fn ready(&self) -> usize {
        let ready = |s: &Shelf| s.offers.iter().filter(|o| matches!(o.content, Content::Ready(..) | Content::Failed)).count();
        if self.themes.pages > 0 { ready(&self.themes) } else { ready(&self.extensions) }
    }
    pub fn loaded(&mut self, kind: Kind, contents: Vec<(String, Content)>) {
        for (file, content) in contents {
            if let Some(offer) = self.shelf(kind).offers.iter_mut().find(|o| o.file == file) {
                offer.content = content
            }
        }
    }
}

/// Does `work` for each, some at the same time. They come back in their order.
fn each<T: Sync, R: Send>(all: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(Vec::with_capacity(all.len()));
    std::thread::scope(|s| {
        for _ in 0..8.min(all.len()) {
            s.spawn(|| {
                while let Some((n, item)) = Some(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)).and_then(|n| Some((n, all.get(n)?))) {
                    let result = work(item);
                    done.lock().unwrap().push((n, result));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(n, _)| *n);
    done.into_iter().map(|(_, r)| r).collect()
}
/// Whether the Marketplace of Spicetify has taken this repository off its list. `*` stands for anyone or anything.
fn blocked(list: &[String], repository: &str) -> bool {
    let wanted = repository.to_ascii_lowercase();
    let Some((owner, name)) = wanted.split_once('/') else { return true };
    list.iter().any(|b| {
        let b = b.trim().trim_end_matches('/').to_ascii_lowercase();
        let Some((o, n)) = b.strip_prefix("https://github.com/").and_then(|b| b.split_once('/')) else { return false };
        (o == "*" || o == owner) && (n == "*" || n == name)
    })
}
/// The full address of something a manifest names. Relative ones stay inside of the repository.
fn address(base: &reqwest::Url, path: &str) -> Option<String> {
    if path.starts_with("https://") {
        return reqwest::Url::parse(path).ok().map(|u| u.to_string());
    }
    let path = path.trim_start_matches("./").trim_start_matches('/');
    let url = base.join(&format!("./{path}")).ok()?;
    (!path.is_empty() && url.as_str().starts_with(base.as_str()) && url != *base).then(|| url.to_string())
}
/// The things in the manifest of one repository.
fn offers(kind: Kind, repository: &str, branch: &str, stars: u64, manifest: &str) -> Vec<Offer> {
    let Ok(manifest) = serde_json::from_str::<Value>(manifest.trim_start_matches('\u{feff}')) else { return Vec::new() };
    let all = match manifest {
        Value::Array(all) => all,
        one => vec![one],
    };
    let owner = repository.split('/').next().unwrap_or_default();
    all.iter()
        .take(60)
        .filter_map(|m| {
            let text = |key: &str| m[key].as_str().unwrap_or_default().trim();
            let branch = Some(text("branch")).filter(|b| !b.is_empty()).unwrap_or(branch);
            let base = reqwest::Url::parse(&format!("https://raw.githubusercontent.com/{repository}/{branch}/")).ok()?;
            let name = themes::spicetify::line(text("name"), 60);
            let link = |key: &str| address(&base, text(key)).unwrap_or_default();
            let (main, css) = match kind {
                Kind::Extensions => (link("main"), String::new()),
                Kind::Themes => (link("schemes"), link("usercss")),
            };
            // A theme can be an extension as well, which has another list.
            if name.is_empty() || (main.is_empty() && css.is_empty()) || (kind == Kind::Themes && css.is_empty()) {
                return None;
            }
            let authors: Vec<&str> = m["authors"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
            let author = if authors.is_empty() { owner.to_owned() } else { authors.join(", ") };
            let slug: String = format!("{repository}-{name}").chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
            // Names in other scripts have no letters left, so what they are is in the number as well.
            let id = extensions::short_hash(&format!("{repository}/{}/{name}", text(if kind == Kind::Themes { "usercss" } else { "main" })));
            let slug: String = slug.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-").chars().take(60).collect();
            Some(Offer {
                about: themes::spicetify::line(text("description"), 200),
                author: themes::spicetify::line(&author, 60),
                stars,
                picture: address(&base, text("preview")).and_then(|p| extensions::extension_image_set(&p)),
                homepage: format!("https://github.com/{repository}"),
                file: format!("spicetify-{slug}-{id}.{}", if kind == Kind::Themes { "css" } else { "js" }),
                name,
                main,
                css,
                content: Content::Unknown,
            })
        })
        .collect()
}
/// One page of repositories, those with the most stars first.
fn search(kind: Kind, page: usize) -> Result<Found, String> {
    // Without the list of what was taken down there is no telling what is safe.
    let list: Value = serde_json::from_str(&fetch_remote_text(BLOCKED, 1 << 20)?).map_err(|e| e.to_string())?;
    let list: Vec<String> = list["repos"].as_array().ok_or("No list of blocked repositories")?.iter().filter_map(|b| b.as_str()).map(str::to_owned).collect();
    let topic = match kind {
        Kind::Extensions => "spicetify-extensions",
        Kind::Themes => "spicetify-themes",
    };
    let url = format!("https://api.github.com/search/repositories?q=topic:{topic}+archived:false&sort=stars&per_page={REPOSITORIES}&page={page}");
    let answer: Value = serde_json::from_str(&fetch_remote_text(&url, 8 << 20)?).map_err(|e| e.to_string())?;
    let items = answer["items"].as_array().ok_or("GitHub sent no results")?;
    let more = items.len() == REPOSITORIES && page < MOST_PAGES && page * REPOSITORIES < answer["total_count"].as_u64().unwrap_or(0) as usize;
    let repositories: Vec<(&str, &str, u64)> = items
        .iter()
        .filter_map(|r| Some((r["full_name"].as_str()?, r["default_branch"].as_str()?, r["stargazers_count"].as_u64().unwrap_or(0))))
        .filter(|(name, ..)| !blocked(&list, name))
        .collect();
    let offers = each(&repositories, |(name, branch, stars)| {
        let manifest = fetch_remote_text(&format!("https://raw.githubusercontent.com/{name}/{branch}/manifest.json"), 256 << 10);
        manifest.map(|m| offers(kind, name, branch, *stars, &m)).unwrap_or_default()
    });
    Ok(Found { offers: offers.into_iter().flatten().collect(), more })
}
/// The file to install, with who made it at its top.
fn content(kind: Kind, offer: &Offer) -> Content {
    let get = |url: &str| if url.is_empty() { Ok(String::new()) } else { fetch_remote_text(url, LARGEST - 1024) };
    let made = match kind {
        Kind::Extensions => get(&offer.main).ok().map(|code| (signed(offer, &code), Fit::of(&code))),
        Kind::Themes => {
            let ini = get(&offer.main).unwrap_or_default();
            // The style is only of use when it has the colors.
            let convert = |css: &str| themes::spicetify::convert(&offer.name, &offer.author, &offer.about, &ini, css, "");
            convert("").or_else(|| convert(&get(&offer.css).ok()?)).map(|css| (css, Fit::Colors))
        }
    };
    made.map_or(Content::Failed, |(text, fit)| Content::Ready(text.into(), fit))
}
fn signed(offer: &Offer, code: &str) -> String {
    let picture = offer.picture.as_ref().and_then(|p| p.sources.first()).map(|p| format!("// @image {}\n", p.url)).unwrap_or_default();
    format!(
        "// @name {}\n// @description {}\n// @author {}\n// @homepage {}\n{picture}{}",
        offer.name, offer.about, offer.author, offer.homepage, code.trim_start_matches('\u{feff}')
    )
}

impl worker::Jobs {
    fn search_market(&self, kind: Kind, page: usize) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || j.send(worker::Event::MarketFound(kind, page, search(kind, page))));
    }
    fn load_market(&self, kind: Kind, offers: Vec<Offer>) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || {
            // In small parts, so that the first cards do not wait for the last.
            for part in offers.chunks(8) {
                let contents = each(part, |o| (o.file.clone(), content(kind, o)));
                j.send(worker::Event::MarketLoaded(kind, contents))
            }
        });
    }
}

/// What the button on a card does.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Wait,
    Install,
    Update,
    Open,
    Failed,
}

impl Desk {
    pub fn market_page(&mut self, ui: &mut Ui, kind: Kind) {
        ui.spacing = 10.;
        let w = ui.available_width();
        let head = row(ui, 44.);
        text(ui, sub(head, 0., 0., (w - 340.).max(140.), 38.), tr("Marketplace"), if css::spotify() { 27. } else { 30. }, Weight::Bold, WHITE);
        let tabs = [(Kind::Extensions, Icon::Layers, tr("Extensions"), EXTENSIONS), (Kind::Themes, Icon::Palette, tr("Themes"), THEMES)];
        let mut x = w;
        for (k, icon, label, route) in tabs.into_iter().rev() {
            let tw = button_width(ui, label, 13.5, 52., 112.);
            x -= tw;
            if pill(ui, ("market-tab", label), sub(head, x, 4., tw, 36.), label, Some(icon), k == kind) && k != kind {
                self.go(Route::extension(route));
            }
            x -= 8.;
        }
        settings::setting_hint(ui, match kind {
            Kind::Extensions => tr("Made for Spicetify by its community and loaded from GitHub. Mystify does not check them, so only install what you trust. They stay off until you turn them on."),
            Kind::Themes => tr("Made for Spicetify by its community and loaded from GitHub. Mystify takes over their colors, not their layout."),
        });

        let bar = row(ui, 38.);
        let import = tr("Import from Spicetify");
        let import_w = button_width(ui, import, 13.5, 52., 160.);
        let search_w = (w - import_w - 12.).clamp(120., 420.);
        let mut query = std::mem::take(&mut self.v.marketplace.shelf(kind).query);
        let r = ui.in_rect(("market-search", kind == Kind::Themes), sub(bar, 0., 1., search_w, 36.), |ui| {
            ui.add(TextEdit::new(&mut query).search().hint(tr("Search the marketplace…")).width(search_w))
        });
        self.v.editing |= r.focused;
        if pill(ui, "market-import", sub(bar, w - import_w, 1., import_w, 36.), import, Some(Icon::Download), false) {
            self.import_spicetify(ui.ctx);
        }
        ui.space(4.);

        let shelf = self.v.marketplace.shelf(kind);
        if r.changed() {
            shelf.shown = 0
        }
        shelf.query = query;
        shelf.shown = shelf.shown.max(STEP);
        let q = shelf.query.trim().to_lowercase();
        let hits: Vec<usize> = (0..shelf.offers.len())
            .filter(|n| {
                let o = &shelf.offers[*n];
                q.is_empty() || [&o.name, &o.about, &o.author].iter().any(|t| t.to_lowercase().contains(&q))
            })
            .collect();
        // A search looks through everything, so the rest has to come.
        let wants = shelf.pages == 0 || shelf.more && (!q.is_empty() || hits.len() < shelf.shown);
        let mut load_page = (wants && !shelf.loading && shelf.error.is_none()).then_some(shelf.pages + 1);
        let shown: Vec<usize> = hits.iter().copied().take(shelf.shown).collect();
        let missing: Vec<usize> = shown.iter().copied().filter(|n| matches!(shelf.offers[*n].content, Content::Unknown)).collect();
        if !missing.is_empty() {
            let batch: Vec<Offer> = missing.iter().map(|n| shelf.offers[*n].clone()).collect();
            for n in missing {
                shelf.offers[n].content = Content::Loading
            }
            self.jobs.load_market(kind, batch);
        }
        let shelf = self.v.marketplace.shelf(kind);
        let (loading, error) = (shelf.loading || load_page.is_some(), shelf.error.clone());
        let more = shelf.more || hits.len() > shown.len();
        let cards: Vec<Offer> = shown.iter().map(|n| shelf.offers[*n].clone()).collect();

        let gap = 14.;
        let cols = ((w + gap) / 280.).floor().clamp(1., 4.) as usize;
        let card_w = (w - gap * (cols as f32 - 1.)) / cols as f32;
        for chunk in cards.chunks(cols) {
            let strip = row(ui, 262.);
            for (i, offer) in chunk.iter().enumerate() {
                self.market_card(ui, sub(strip, i as f32 * (card_w + gap), 0., card_w, 262.), kind, offer);
            }
            ui.space(4.);
        }
        if let Some(error) = error {
            if state(ui, Icon::Warning, tr("The marketplace did not load"), &ellipsize(&error, 160), Some((tr("Try again"), Icon::Repeat))) {
                self.v.marketplace.shelf(kind).error = None;
                load_page = Some(self.v.marketplace.shelf(kind).pages + 1);
            }
        } else if loading {
            state(ui, Icon::Clock, tr("Loading the marketplace…"), "", None);
        } else if cards.is_empty() {
            state(ui, Icon::Search, tr("Nothing found"), tr("Try a different search term."), None);
        } else if more && action(ui, tr("Show more"), Icon::Plus, false) {
            self.v.marketplace.shelf(kind).shown += STEP;
        }
        ui.space(16.);
        if let Some(page) = load_page {
            self.v.marketplace.shelf(kind).loading = true;
            self.jobs.search_market(kind, page);
        }
    }
    fn market_step(&self, kind: Kind, offer: &Offer) -> Step {
        let Content::Ready(text, _) = &offer.content else {
            return if matches!(offer.content, Content::Failed) { Step::Failed } else { Step::Wait };
        };
        let here = match kind {
            Kind::Extensions => self.extensions.code_of(&offer.file),
            Kind::Themes => self.themes.own(&themes::files::id_of(&offer.file)).map(|t| t.source.as_str()),
        };
        match here {
            None => Step::Install,
            Some(code) if code == &**text => Step::Open,
            Some(_) => Step::Update,
        }
    }
    fn market_card(&mut self, ui: &mut Ui, card: Rect, kind: Kind, offer: &Offer) {
        let (r, h) = hit(ui, ("market", &offer.file), card, &offer.name);
        {
            let base = if css::spotify() { crate::spotify::raised_color().lerp(crate::spotify::hover_color(), h) } else { tone(0.042 + 0.045 * h) };
            let mut p = ui.painter();
            p.fill(card, 16., base);
            p.stroke(card, 16., 1., tone(0.08 + 0.1 * h));
        }
        let banner = sub(card, 8., 8., card.width() - 16., 104.);
        let symbol = if kind == Kind::Themes { Icon::Palette } else { Icon::Layers };
        match &offer.picture {
            Some(art) => self.cover(ui, banner, art, false, symbol),
            None => {
                let mut p = ui.painter();
                p.fill(banner, 11., tone(0.055));
                p.icon(banner.center(), 28., symbol, muted_color());
            }
        }
        let w = card.width() - 28.;
        text(ui, sub(card, 14., 119., w, 24.), &offer.name, 16., Weight::Bold, WHITE);
        text(ui, sub(card, 14., 141., w, 18.), &format!("{} • ★ {}", offer.author, offer.stars), 12., Weight::Medium, faint_color());
        let about = clamp(ui, &offer.about, 13., Weight::Regular, w, 2);
        ui.painter().text(vec2(card.left() + 14., card.top() + 163.), &about, muted_color());

        let step = self.market_step(kind, offer);
        let label = match step {
            Step::Install => tr("Install"),
            Step::Update => tr("Update"),
            Step::Open if kind == Kind::Themes => tr("Use"),
            Step::Open => tr("Open"),
            Step::Wait | Step::Failed => "",
        };
        let button_w = if label.is_empty() { 0. } else { button_width(ui, label, 13., 28., 74.) };
        let fit = match (&offer.content, step) {
            (Content::Ready(_, fit), _) => fit.label(),
            (_, Step::Failed) if kind == Kind::Themes => tr("No colors found"),
            (_, Step::Failed) => tr("Not available"),
            _ => tr("Checking…"),
        };
        let bad = matches!(offer.content, Content::Failed | Content::Ready(_, Fit::Hardly | Fit::Partly));
        text(ui, sub(card, 14., card.height() - 42., (w - button_w - 8.).max(20.), 30.), fit, 12., Weight::Semibold, if bad { PINK } else { muted_color() });
        let at = sub(card, card.width() - button_w - 12., card.height() - 42., button_w, 30.);
        let on_button = r.pointer.is_some_and(|p| at.expand(3.).contains(p));
        if !label.is_empty() && pill(ui, ("market-go", &offer.file), at, label, None, step != Step::Open) {
            self.market_go(ui.ctx, kind, offer, step);
        } else if r.clicked() && !on_button {
            ui.ctx.host_commands.push(rust_glass::context::HostCommand::OpenUrl(offer.homepage.clone()));
        }
    }
    fn market_go(&mut self, ctx: &mut Context, kind: Kind, offer: &Offer, step: Step) {
        let Content::Ready(text, _) = &offer.content else { return };
        let id = themes::files::id_of(&offer.file);
        match (kind, step) {
            (Kind::Extensions, Step::Open) => return self.go(Route::extension(&offer.file)),
            (Kind::Themes, Step::Open) => return self.set_theme(ctx, &id),
            _ => {}
        }
        let dir = if kind == Kind::Themes { themes::files::folder() } else { extensions::folder() };
        if extensions::write_downloaded_file("", "", text, &dir, Some(&offer.file)).is_err() {
            return ctx.toast(Some(Icon::Warning), tr("Couldn’t install this"));
        }
        if kind == Kind::Themes {
            self.themes.scan(&dir);
            self.set_theme(ctx, &id);
            ctx.toast(Some(Icon::Check), tr("Theme added"));
        } else {
            // A new version is new code, which somebody should want again.
            self.enable_extension(&offer.file, false);
            self.extensions.scan_soon();
            self.go(Route::extension(&offer.file));
            ctx.toast(Some(Icon::Check), tr("Extension added. Review and enable it here."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_becomes_offers() {
        let manifest = r#"[{"name":"One\n// @permission playlists","description":"Does it","main":"dist/a b.js","preview":"p.png","authors":[{"name":"Ann"},{"name":"Bo"}]},
            {"name":"Out","main":"../../../evil/repo/main/a.js"},{"name":"Else","main":"https://x.y/a.js"},{"name":"Http","main":"http://x.y/a.js"},{"main":"a.js"},{"name":"T","usercss":"u.css","schemes":"color.ini"}]"#;
        let all = offers(Kind::Extensions, "me/it", "main", 5, manifest);
        assert_eq!(all.iter().map(|o| o.main.as_str()).collect::<Vec<_>>(), [
            "https://raw.githubusercontent.com/me/it/main/dist/a%20b.js",
            "https://x.y/a.js",
            "https://raw.githubusercontent.com/me/it/main/http://x.y/a.js",
        ]);
        assert_eq!((all[0].author.as_str(), all[0].about.as_str()), ("Ann, Bo", "Does it"));
        assert!(all[0].file.starts_with("spicetify-me-it-one-permission-playlists-") && all[0].file.ends_with(".js"));
        let code = signed(&all[0], "alert(1)");
        assert_eq!(code.lines().count(), 6, "a name cannot add lines: {code}");
        let themes = offers(Kind::Themes, "me/it", "main", 5, manifest);
        assert_eq!((themes.len(), themes[0].css.as_str()), (1, "https://raw.githubusercontent.com/me/it/main/u.css"));
        assert!(offers(Kind::Themes, "me/it", "main", 5, "<html>").is_empty());
        assert_eq!(offers(Kind::Extensions, "me/it", "dev", 0, r#"{"name":"S","main":"a.js"}"#).len(), 1);
    }
    #[test]
    fn what_was_taken_down_stays_away() {
        let list = ["// note", "https://github.com/Bad/*", "https://github.com/*/evil", "https://github.com/a/One"].map(String::from);
        for (name, gone) in [("bad/x", true), ("Bad/y", true), ("z/Evil", true), ("a/one", true), ("a/two", false), ("z/evil2", false)] {
            assert_eq!(blocked(&list, name), gone, "{name}");
        }
    }
    #[test]
    fn it_says_what_to_expect() {
        assert_eq!(Fit::of("new Spicetify.Topbar.Button('a','b',()=>Spicetify.Player.next())"), Fit::Native);
        assert_eq!(Fit::of("document.body.append(x)"), Fit::Browser);
        assert_eq!(Fit::of("document.body.append(x); Spicetify.GraphQL.Request()"), Fit::Partly);
        assert_eq!(Fit::of("document.querySelector('.main-x').classList.add('y')"), Fit::Hardly);
    }
    #[test]
    fn work_comes_back_in_order() {
        assert_eq!(each(&(0..50).collect::<Vec<i32>>(), |n| n * 2), (0..50).map(|n| n * 2).collect::<Vec<_>>());
    }
}
