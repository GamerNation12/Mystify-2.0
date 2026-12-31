//! Turns the colors of a theme for Spicetify (`color.ini`) into a theme of this app. What its
//! `user.css` does to the page of Spotify has no counterpart here.
use super::*;

/// What is used for colors that a theme leaves out, as Spicetify does.
const USUAL: [(&str, u32); 15] = [
    ("text", 0xffffff), ("subtext", 0xb3b3b3), ("main", 0x121212), ("main-elevated", 0x242424), ("highlight", 0x1a1a1a),
    ("highlight-elevated", 0x2a2a2a), ("sidebar", 0x000000), ("player", 0x181818), ("card", 0x282828), ("shadow", 0x000000),
    ("selected-row", 0xffffff), ("button", 0x1db954), ("button-active", 0x1ed760), ("button-disabled", 0x535353), ("tab-active", 0x333333),
];
/// Names from the first versions.
const OLD: [(&str, &str); 6] = [
    ("main-fg", "text"), ("secondary-fg", "subtext"), ("main-bg", "main"), ("sidebar-and-player-bg", "sidebar"), ("cover-overlay-and-shadow", "shadow"),
    ("indicator-fg-and-button-bg", "button"),
];
const MOST_SCHEMES: usize = 60;

type Colors = HashMap<String, u32>;

/// `#abc`, `aabbcc`, `aabbccdd`, `1,2,3` or `${xrdb:color:aabbcc}`.
fn color(value: &str) -> Option<u32> {
    let value = value.split([';', '#']).find(|v| !v.trim().is_empty())?.trim().trim_matches(['"', '\'']);
    let value = match value.strip_prefix("${") {
        // The colors of a Linux desktop are not read, only what stands there for others.
        Some(v) => v.trim_end_matches('}').rsplit(':').next().filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_hexdigit()))?,
        None => value.trim_start_matches("0x"),
    };
    if value.contains(',') {
        let mut parts = value.trim_start_matches("rgba(").trim_start_matches("rgb(").trim_end_matches(')').split(',').map(|p| p.trim().parse::<u8>().ok());
        let mut next = || parts.next().flatten().map(u32::from);
        return Some(next()? << 16 | next()? << 8 | next()?);
    }
    let hex: String = value.chars().take_while(char::is_ascii_hexdigit).collect();
    match hex.len() {
        3 | 4 => u32::from_str_radix(&hex.chars().take(3).flat_map(|c| [c, c]).collect::<String>(), 16).ok(),
        6 | 8 => u32::from_str_radix(&hex[..6], 16).ok(),
        _ => None,
    }
}
fn named(raw: &str) -> String {
    let name = raw.trim().to_ascii_lowercase().replace('_', "-");
    OLD.iter().find(|(old, _)| *old == name).map_or(name, |(_, new)| (*new).to_owned())
}
/// The color schemes of a `color.ini`, in their order.
fn read(ini: &str) -> Vec<(String, Colors)> {
    let mut all: Vec<(String, Colors)> = Vec::new();
    for line in ini.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.split(']').next()) {
            all.push((name.trim().to_owned(), Colors::new()));
        } else if let Some((name, value)) = line.split_once(['=', ':']).filter(|_| !line.starts_with([';', '#', '/'])) {
            if all.is_empty() {
                all.push(("Default".into(), Colors::new()));
            }
            if let (Some(c), Some((_, colors))) = (color(value), all.last_mut()) {
                colors.insert(named(name), c);
            }
        }
    }
    all.retain(|(_, c)| c.contains_key("main") || c.contains_key("text") && c.len() > 3);
    all.truncate(MOST_SCHEMES);
    all
}
/// Themes without a `color.ini` can have their colors in the CSS: `--spice-main: #…`.
fn read_css(css: &str) -> Vec<(String, Colors)> {
    let mut colors = Colors::new();
    for (at, _) in css.match_indices("--spice-") {
        let rest = &css[at + 8..];
        let Some((name, value)) = rest.split_once(':').filter(|(n, _)| n.len() < 40 && n.trim().chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) else { continue };
        let value = value.split([';', '}']).next().unwrap_or_default().replace("!important", "");
        if let Some(c) = color(&value).filter(|_| value.trim().starts_with('#')) {
            colors.entry(named(name)).or_insert(c);
        }
    }
    if colors.contains_key("main") { vec![("Default".into(), colors)] } else { Vec::new() }
}

fn theme(colors: &Colors) -> CustomTheme {
    let usual = |name: &str| USUAL.iter().find(|(n, _)| *n == name).map_or(0, |(_, c)| *c);
    let get = |name: &str| Color::hex(colors.get(name).copied().unwrap_or_else(|| usual(name)));
    let first = |names: [&str; 2]| names.iter().find_map(|n| colors.get(*n)).map(|c| Color::hex(*c));
    let (text, panel, base) = (get("text"), get("main"), get("sidebar"));
    // Text is on all of these, so one that swallows it is replaced by a shade of the panel.
    let under = |c: Option<Color>, t: f32| c.filter(|c| editor::contrast_ratio(*c, text) >= 3.).unwrap_or_else(|| panel.lerp(text, t));
    let raised = under(first(["main-elevated", "card"]), 0.08);
    let hover = under(first(["highlight-elevated", "tab-active"]), 0.16);
    let muted = Some(get("subtext")).filter(|c| editor::contrast_ratio(*c, panel) >= 2.5).unwrap_or_else(|| text.lerp(panel, 0.25));
    let base = if editor::contrast_ratio(base, text) >= 3. { base } else { panel.lerp(Color::BLACK, if panel.luma() > 0.5 { 0.06 } else { 0.35 }) };
    let accent = get("button");
    let ink = if editor::contrast_ratio(accent, Color::BLACK) >= editor::contrast_ratio(accent, Color::WHITE) { Color::BLACK } else { Color::WHITE };
    CustomTheme {
        bg_top: Some(base), bg_bottom: Some(base), panel: Some(panel), raised: Some(raised), hover: Some(hover), popup: Some(raised),
        text: Some(text), muted: Some(muted), faint: Some(muted.lerp(panel, 0.25)), accent: Some(accent), ink: Some(ink),
        ..Default::default()
    }
}
/// One line that cannot end the comment it stands in.
pub fn line(text: &str, most: usize) -> String {
    let text: String = text.replace("*/", " ").chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    ellipsize(&text.split_whitespace().collect::<Vec<_>>().join(" "), most)
}

/// A theme file, or nothing when there are no colors. `first` is the color scheme to start with.
pub fn convert(name: &str, author: &str, about: &str, ini: &str, css: &str, first: &str) -> Option<String> {
    let mut schemes = read(ini);
    if schemes.is_empty() {
        schemes = read_css(css);
    }
    if let Some(at) = schemes.iter().position(|(n, _)| n.eq_ignore_ascii_case(first)) {
        schemes[..=at].rotate_right(1);
    }
    let written = |c: &Colors| format!(":root {{\n{}}}\n", editor::written(&theme(c)));
    let mut out = format!("/*\n * @name {}\n * @author {}\n * @about {}\n * @layout spotify\n */\n\n", line(name, 60), line(author, 60), line(about, 160));
    out += &written(&schemes.first()?.1);
    if schemes.len() > 1 {
        for (name, colors) in &schemes {
            out += &format!("\n/* @scheme {} */\n{}", line(name, 40), written(colors));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_read_in_all_their_forms() {
        for (said, meant) in [("1db954", 0x1db954), ("#1DB954 ; green", 0x1db954), ("#fa0", 0xffaa00), ("1db954cc", 0x1db954), ("29, 185,84", 0x1db954), ("${xrdb:color1:1db954}", 0x1db954)] {
            assert_eq!(color(said), Some(meant), "{said}");
        }
        for bad in ["", "red", "${xrdb:color1}", "300,1,1", "12"] {
            assert_eq!(color(bad), None, "{bad}");
        }
    }
    #[test]
    fn a_theme_keeps_its_colors_and_schemes() {
        let ini = "; mine\n[Dark]\ntext = ffffff\nmain_bg = 101020\nsidebar = 000010\nbutton = ff0088\n\n[Light]\ntext = 111111\nmain = fafafa\nsidebar = eeeeee\nsubtext=444444\nbutton = 0066ff\ncard = 101010\n";
        let source = convert("Night */ x\n@layout glass", "me", "Two\nlines", ini, "", "light").unwrap();
        let made = files::Theme::parse("a.css", source);
        assert_eq!((made.name.as_str(), made.about.as_str(), made.layout), ("Night x @layout glass", "Two lines", Some(Skin::Spotify)));
        assert_eq!(made.schemes.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["Light", "Dark"]);
        let light = made.resolved_colors(None, None);
        assert_eq!(light.panel.unwrap().to_hex(), 0xfafafa);
        assert_ne!(light.raised.unwrap().to_hex(), 0x101010, "dark text needs a light surface");
        let dark = made.resolved_colors(Some("Dark"), None);
        assert_eq!((dark.panel.unwrap().to_hex(), dark.accent.unwrap().to_hex()), (0x101020, 0xff0088));
    }
    #[test]
    fn css_is_the_second_choice() {
        assert!(convert("a", "", "", "", ".x { color: red }", "").is_none());
        let source = convert("a", "", "", "", ":root { --spice-main: #202020 !important; --spice-button: #abcdef; }", "").unwrap();
        assert_eq!(files::Theme::parse("a.css", source).colors.panel.unwrap().to_hex(), 0x202020);
    }
}
