//! Makes Spotify's code ready for Spicetify, in the way `spicetify apply` does it to the desktop app.
//! The patterns are those of `src/preprocess/preprocess.go` and `src/apply/apply.go` of
//! https://github.com/spicetify/cli, so this file is under its license, the LGPL 2.1
//! (`spicetify/LICENSE`), too.
use regex::{Captures, Regex};
use std::{collections::HashMap, sync::OnceLock};

/// Which patches found their place, for the log.
pub type Report = Vec<(&'static str, usize)>;

fn css_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| serde_json::from_str(include_str!("../spicetify/css-map.json")).expect("the map of class names is JSON"))
}
macro_rules! re {
    ($pattern:expr) => {{
        static R: OnceLock<Regex> = OnceLock::new();
        R.get_or_init(|| Regex::new($pattern).expect("a valid pattern"))
    }};
}

/// Replaces up to `limit` matches (0 for all) and notes how many there were.
fn replace(code: &mut String, report: &mut Report, name: &'static str, limit: usize, re: &Regex, with: impl Fn(&Captures) -> String) {
    let mut count = 0;
    let new = re.replacen(code, limit, |c: &Captures| {
        count += 1;
        with(c)
    });
    if count > 0 {
        *code = new.into_owned();
    }
    report.push((name, count));
}
/// The end of the block that opens first at or after `from`. Strings are not looked at, like in Spicetify.
fn block_end(code: &str, from: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0;
    for (i, b) in code.bytes().enumerate().skip(from) {
        if b == open {
            depth += 1
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// Spotify names its classes at random. Spicetify gives them the names that themes use.
fn class_names(code: &str, js: bool) -> String {
    re!(r"[A-Za-z0-9_-]{16,21}:?")
        .replace_all(code, |c: &Captures| {
            let found = &c[0];
            let key = found.trim_end_matches(':');
            match css_map().get(key) {
                None => found.to_owned(),
                // A bare key of an object has to become a string: the new names have dashes.
                Some(name) if js && key.len() < found.len() && !quoted(code, c.get(0).unwrap().start()) => format!("\"{name}\":"),
                Some(name) => format!("{name}{}", &found[key.len()..]),
            }
        })
        .into_owned()
}
fn quoted(code: &str, at: usize) -> bool {
    matches!(code.as_bytes().get(at.wrapping_sub(1)), Some(b'"' | b'\'' | b'`' | b' ' | b'.'))
}

const COLORS: [(&str, &str); 25] = [
    ("181818", "player"), ("212121", "player"), ("282828", "card"), ("242424", "main-elevated"), ("1f1f1f", "main-elevated"),
    ("121212", "main"), ("1a1a1a", "highlight"), ("2a2a2a", "highlight-elevated"), ("000", "sidebar"), ("000000", "sidebar"),
    ("b3b3b3", "subtext"), ("a7a7a7", "subtext"), ("1db954", "button"), ("1877f2", "button"), ("1ed760", "button-active"),
    ("1fdf64", "button-active"), ("169c46", "button-active"), ("535353", "button-disabled"), ("333", "tab-active"),
    ("333333", "tab-active"), ("7f7f7f", "misc"), ("4687d6", "notification"), ("2e77d0", "notification"),
    ("e22134", "notification-error"), ("cd1a2b", "notification-error"),
];
pub fn css(code: &str) -> String {
    let mut s = class_names(code, false);
    let r = &mut Vec::new();
    let hex = |c: &Captures| match COLORS.iter().find(|(hex, _)| *hex == &c[1]) {
        Some((_, name)) => format!("var(--spice-{name})"),
        None => c[0].to_owned(),
    };
    let see_through = |max: f64| move |c: &Captures| format!("rgba(var(--spice-rgb-text),{:.3})", u8::from_str_radix(&c[1], 16).unwrap_or(255) as f64 / max);
    replace(&mut s, r, "colors", 0, re!(r"#([0-9a-f]{6}|[0-9a-f]{3})\b"), hex);
    replace(&mut s, r, "text with alpha", 0, re!(r"(?i)#ffffff([0-9a-f]{2})\b"), see_through(255.0));
    replace(&mut s, r, "text with short alpha", 0, re!(r"(?i)#fff([0-9a-f])\b"), see_through(15.0));
    replace(&mut s, r, "text", 0, re!(r"#(fff|ffffff|f8f8f8)\b"), |_| "var(--spice-text)".into());
    replace(&mut s, r, "rgba text", 0, re!(r"(?i)rgba\(\s*255\s*,\s*255\s*,\s*255\s*,"), |_| "rgba(var(--spice-rgb-text),".into());
    replace(&mut s, r, "rgba main", 0, re!(r"rgba\(18,18,18,([\d.]+)\)"), |c| format!("rgba(var(--spice-rgb-main),{})", &c[1]));
    replace(&mut s, r, "rgba card", 0, re!(r"rgba\(40,40,40,([\d.]+)\)"), |c| format!("rgba(var(--spice-rgb-card),{})", &c[1]));
    replace(&mut s, r, "rgba shadow", 0, re!(r"rgba\(0,0,0,([\d.]+)\)"), |c| format!("rgba(var(--spice-rgb-shadow),{})", &c[1]));
    replace(&mut s, r, "hsla row", 0, re!(r"hsla\(0,0%,100%,([\d.]+)\)"), |c| format!("rgba(var(--spice-rgb-selected-row),{})", &c[1]));
    s
}

/// Lets what the add-ons put into menus show up there.
fn menu(code: &mut String) -> usize {
    let mut place = None;
    for c in re!(r"function\(\{((?:[^{}]|\{[^{}]*\})*)\},[\w$]+\)\{").captures_iter(code) {
        let props = &c[1];
        if !props.contains("onClose:") || !props.contains("getInitialFocusElement:") || !props.contains("disableV2LeadingSlot:") {
            continue;
        }
        let Some(children) = re!(r"(?:^|,)\s*children\s*:\s*([\w$]+)").captures(props) else { continue };
        let this = (c.get(0).unwrap().end(), children[1].to_owned());
        // The desktop app has a second, older menu. Should there be more of the new one, none is safe.
        if props.contains("withDefaultClassNames:") {
            place.get_or_insert(this);
        } else {
            place = Some(this)
        }
    }
    let Some((at, children)) = place else { return 0 };
    code.insert_str(at, &format!("{children}=[Spicetify.ContextMenuV2.renderItems(),{children}].flat();"));
    1
}
/// Tells the menu what it was opened for.
fn menu_context(code: &mut String) -> usize {
    let Some(at) = re!(r#"value:"contextmenu"|"[^"]*":"context-menu""#).find(code).map(|m| m.start()) else { return 0 };
    let mut from = at.saturating_sub(6000);
    while !code.is_char_boundary(from) {
        from += 1
    }
    let before = &code[from..at];
    let last = |re: &Regex| re.captures_iter(before).last().map(|c| c.iter().flatten().skip(1).map(|m| m.as_str().to_owned()).collect::<Vec<_>>());
    let Some(react) = last(re!(r"([a-zA-Z_$][\w$]*)\.useRef")) else { return 0 };
    let names = last(re!(r"\(\{[^}]*menu:([a-zA-Z_$][\w$]*),[^}]*trigger:([a-zA-Z_$][\w$]*)[^}]*,[^}]*triggerRef:([a-zA-Z_$][\w$]*)"))
        .or_else(|| last(re!(r"([a-zA-Z_$][\w$]*)=[\w$]+\.menu[^}]*,([a-zA-Z_$][\w$]*)=[\w$]+\.trigger[^}]*,([a-zA-Z_$][\w$]*)=[\w$]+\.triggerRef")))
        .unwrap_or_else(|| ["e.menu", "e.trigger", "e.triggerRef"].map(str::to_owned).into());
    let mut count = 0;
    let new = re!(r#"\(0,([\w$]+)\.jsx\)\((?:[\w$]+\.[\w$]+,\{value:"contextmenu"[^}]+\}\)\}\)|"[\w-]+",\{[^}]+:"context-menu"[^}]+\}\))"#)
        .replace_all(code, |c: &Captures| {
            count += 1;
            format!(
                "(0,{}.jsx)((Spicetify.ContextMenuV2._context||(Spicetify.ContextMenuV2._context={}.createContext(null))).Provider,{{value:{{props:{}?.props,trigger:{},target:{}}},children:{}}})",
                &c[1], react[0], names[0], names[1], names[2], &c[0]
            )
        })
        .into_owned();
    *code = new;
    count
}
fn uri(code: &mut String) -> usize {
    let Some(c) = re!(r"class ([\w$]+)\{constructor\([\w$.,={}]+\)\{[\w !?:=.,>&(){}\[\];]*?this\.hasBase62Id").captures(code) else { return 0 };
    let (start, name) = (c.get(0).unwrap().start(), c[1].to_owned());
    let Some(end) = block_end(code, start, b'{', b'}') else { return 0 };
    code.insert_str(end, &format!(";Spicetify.URI={name};"));
    1
}

/// Pages that Spicetify adds, by their path.
pub const APPS: [&str; 1] = ["marketplace"];

pub fn js(code: &str) -> (String, Report) {
    let mut s = code.to_owned();
    let mut r = Report::new();
    let n = menu_context(&mut s);
    r.push(("menu context", n));
    let n = menu(&mut s);
    r.push(("menu items", n));
    let n = uri(&mut s);
    r.push(("URI", n));
    replace(&mut s, &mut r, "GraphQL", 0, re!(r#"=new [\w$]+\.[\w$]+\("(\w+)","(?:query|mutation)","[\w\d]{64}",null\)"#), |c| {
        format!("=Spicetify.GraphQL.Definitions[\"{}\"]{}", &c[1], &c[0])
    });
    replace(&mut s, &mut r, "Tippy", 1, re!(r"([\w$]+)\.setDefaultProps="), |c| format!("Spicetify.Tippy={};{}", &c[1], &c[0]));
    replace(&mut s, &mut r, "Snackbar", 1, re!(r"\w+\s*=\s*\w\.call\(this,[^)]+\)\s*\|\|\s*this\)\.enqueueSnackbar"), |c| format!("Spicetify.Snackbar={}", &c[0]));
    replace(&mut s, &mut r, "styled classes", 0, re!(r"(\w+ [\w$]+)=[\w$]+\([\w$]+>>>0\)"), |c| format!("{}=Spicetify._getStyledClassName(arguments,this)", &c[1]));
    replace(&mut s, &mut r, "custom apps", 1, re!(r#"(\([\w$.,]+\))\(([\w.$]+),\{path:"/settings(?:/[\w*]+)?",element"#), |c| {
        let apps = APPS.map(|a| format!("{0}({1},{{path:\"/{a}/*\",element:{0}(Spicetify._mystifyApp(\"{a}\"),{{}})}}),", &c[1], &c[2]));
        format!("{}{}", apps.concat(), &c[0])
    });
    let apps = APPS.map(|a| format!("\"{a}\"")).join(",");
    // The web player shows the buttons for back and forth, next to which Spicetify puts them, not to
    // everyone. The one for home is always there.
    replace(
        &mut s, &mut r, "links to apps", 1,
        re!(r#"(?s)("data-testid":"global-nav-bar".{0,3000}?\(0,[\w$]+\.jsx\)\([\w$]+,\{className:"[^"]+"\}\),)(\(0,[\w$]+\.jsx\)\([\w$.]+,\{value:"search")"#),
        |c| format!("{}Spicetify._renderNavLinks([{apps}],true),{}", &c[1], &c[2]),
    );
    // Without a browser around it the page needs its own, and Spicetify puts buttons next to them.
    replace(
        &mut s, &mut r, "back and forth", 1,
        re!(r#"(?s)("data-testid":"global-nav-bar".{0,1500}?)[\w$]+&&(\(0,[\w$]+\.jsx\)\([\w$]+,\{className:[\w$]+\}\))"#),
        |c| format!("{}{}", &c[1], &c[2]),
    );
    replace(&mut s, &mut r, "button color", 0, re!(r##""#1db954""##), |_| r#" getComputedStyle(document.body).getPropertyValue("--spice-button").trim()"#.into());
    replace(&mut s, &mut r, "subtext color", 0, re!(r##""#b3b3b3""##), |_| r#" getComputedStyle(document.body).getPropertyValue("--spice-subtext").trim()"#.into());
    (class_names(&s, true), r)
}

/// Spicetify's own code. It looks through everything that Spotify's modules hold, and one of them holds
/// the window. On the web that has frames of other sites, such as Google's check for robots, and touching
/// one of those is an error that would end Spicetify's start.
pub fn spicetify(code: &str) -> String {
    code.replace("try{return Object.values(e)}catch", "try{return Object.values(e).filter(x=>{try{return x?.$$typeof,!0}catch{return!1}})}catch")
}
