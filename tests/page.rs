//! The patches against pieces of Spotify's code as it was at the end of 2026.
use mystify::{patch, serve};

fn count(report: &patch::Report, name: &str) -> usize {
    report.iter().find(|r| r.0 == name).map_or(0, |r| r.1)
}

#[test]
fn classes_get_the_names_that_themes_use() {
    let css = patch::css(".h4HgbO_Uu1JYg5UGANeQ:hover{color:#fff}.unknownunknownunknow{color:red}");
    assert_eq!(css, ".main-trackList-trackListRow:hover{color:var(--spice-text)}.unknownunknownunknow{color:red}");
    // As a string, as a bare key, and as a key that is a string already.
    let (js, _) = patch::js(r#"a("h4HgbO_Uu1JYg5UGANeQ x",{h4HgbO_Uu1JYg5UGANeQ:b,"h4HgbO_Uu1JYg5UGANeQ":c})"#);
    assert_eq!(js, r#"a("main-trackList-trackListRow x",{"main-trackList-trackListRow":b,"main-trackList-trackListRow":c})"#);
}

#[test]
fn colors_become_those_of_the_theme() {
    let css = patch::css("a{background:#121212;border-color:#000000;fill:#12121233;color:#ffffff80;box-shadow:0 0 1px rgba(0,0,0,.5)}b{color:rgba(255, 255, 255, .7);fill:#abcdef}");
    assert!(css.contains("background:var(--spice-main);border-color:var(--spice-sidebar);fill:#12121233;color:rgba(var(--spice-rgb-text),0.502)"), "{css}");
    assert!(css.contains("rgba(var(--spice-rgb-shadow),.5)") && css.contains("rgba(var(--spice-rgb-text), .7)") && css.contains("#abcdef"), "{css}");
}

#[test]
fn menus_ask_spicetify_for_items() {
    let code = r#"g=(0,n.forwardRef)(function({children:e,onClose:t,getInitialFocusElement:r,disableV2LeadingSlot:v=!1,withDefaultClassNames:b=!0,...I},A){let R=1}"#;
    let (js, report) = patch::js(code);
    assert_eq!(count(&report, "menu items"), 1);
    assert!(js.contains("...I},A){e=[Spicetify.ContextMenuV2.renderItems(),e].flat();let R=1}"), "{js}");
}

#[test]
fn spicetify_gets_what_it_builds_on() {
    let (js, report) = patch::js(
        r#"class eS{constructor(e,t={}){this.type=e,this.hasBase62Id=!!t.hasBase62Id}toURI(){return{}}}var q=new i.l("getAlbum","query","a2a17981f8439ca1798f56260277d9d7800ec0ca7040053b564e0f975d8aa344",null);U.setDefaultProps=f;"#,
    );
    for name in ["URI", "GraphQL", "Tippy"] {
        assert_eq!(count(&report, name), 1, "{name}: {js}");
    }
    assert!(js.contains("toURI(){return{}}};Spicetify.URI=eS;var q=Spicetify.GraphQL.Definitions[\"getAlbum\"]=new i.l("), "{js}");
}

#[test]
fn the_marketplace_gets_a_page_and_a_button() {
    let (js, report) = patch::js(
        r#"x("div",{id:"global-nav-bar","data-testid":"global-nav-bar",children:[u&&(0,A.jsx)(dK,{className:dM}),(0,A.jsx)(d$,{className:"home"}),(0,A.jsx)(aM.M,{value:"search"})]}),(0,A.jsx)(ek.qh,{path:"/settings",element:(0,A.jsx)(AC.$,{to:"/"})})"#,
    );
    for name in ["custom apps", "links to apps", "back and forth"] {
        assert_eq!(count(&report, name), 1, "{name}: {js}");
    }
    assert!(js.contains(r#"children:[(0,A.jsx)(dK,{className:dM}),(0,A.jsx)(d$,{className:"home"}),Spicetify._renderNavLinks(["marketplace"],true),(0,A.jsx)(aM.M"#), "{js}");
    assert!(js.contains(r#"(0,A.jsx)(ek.qh,{path:"/marketplace/*",element:(0,A.jsx)(Spicetify._mystifyApp("marketplace"),{})}),(0,A.jsx)(ek.qh,{path:"/settings""#), "{js}");
}

#[test]
fn code_without_a_place_for_a_patch_stays_as_it_is() {
    for code in ["", "é", "let a=1;", r#""context-menu""#, r#"é"data-testid":"context-menu"é"#] {
        assert_eq!(patch::js(code).0, code);
    }
}

#[test]
fn only_files_of_the_page_are_taken_over() {
    let code = "https://open.spotifycdn.com/cdn/build/web-player/";
    assert!(serve::wants(&format!("{code}web-player.8f01dab7.js")) && serve::wants(&format!("{code}1325.87dd080c.css?x")));
    assert!(serve::wants("https://open.spotify.com/playlist/spicetify-routes-marketplace.json"));
    assert!(!serve::wants(&format!("{code}image.png")) && !serve::wants(serve::HOME) && !serve::wants("https://open.spotifycdn.com/cdn/js/gtm.js"));
}

#[test]
fn links_open_where_they_belong() {
    use serve::Way::*;
    for (url, way) in [
        ("https://open.spotify.com/playlist/1", Here),
        ("https://accounts.spotify.com/login", Here),
        ("https://open.spotify.com/marketplace?x=1", App),
        ("https://open.spotify.com/marketplaces", Here),
        ("https://github.com/spicetify", Browser),
        ("https://spotify.com.example.org/", Browser),
        ("https://example.org/https://open.spotify.com/", Browser),
        ("file:///C:/Windows", Browser),
    ] {
        assert_eq!(serve::way(url), way, "{url}");
    }
}

#[test]
fn our_own_files_are_there() {
    let folder = std::env::temp_dir().join(format!("mystify-test-{}", std::process::id()));
    let source = serve::Source::new(folder.clone());
    for file in ["colors.css", "user.css", "app.css", "marketplace/extension.js", "app/marketplace.js"] {
        assert!(source.get(&format!("https://open.spotify.com/mystify/{file}")).is_some(), "{file}");
    }
    assert!(source.get("https://open.spotify.com/mystify/app/other.js").is_none());
    let colors = String::from_utf8(source.get("https://open.spotify.com/mystify/colors.css").unwrap().body).unwrap();
    assert!(colors.contains("--spice-button:#1db954;--spice-rgb-button:29,185,84;"), "{colors}");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn spicetify_steps_over_frames_of_other_sites() {
    let original = include_str!("../spicetify/spicetifyWrapper.js");
    // A newer Spicetify may write this differently, and then the patch has to follow.
    assert_eq!(patch::spicetify(original).matches("Object.values(e).filter(x=>").count(), 2);
    assert!(!patch::spicetify(original).contains("return Object.values(e)}"));
}

#[test]
fn only_reports_to_others_are_dropped() {
    for url in ["https://o22381.ingest.sentry.io/api/1", "https://www.googletagmanager.com/gtm.js?id=1", "https://open.spotifycdn.com/cdn/js/gtm.1.js"] {
        assert!(serve::unwanted(url), "{url}");
    }
    for url in ["https://gew4-spclient.spotify.com/gabo-receiver-service/v3/events", "https://open.spotify.com/?x=https://a.ingest.sentry.io/", "https://www.google.com/recaptcha/api.js"] {
        assert!(!serve::unwanted(url), "{url}");
    }
}
