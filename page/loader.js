// Joins Spicetify and Spotify's page. Runs right after Spicetify's own code and before Spotify's.
{
  // The first errors, for `--check`.
  const errors = (Spicetify._mystifyErrors = []);
  const note = (e) => errors.length < 20 && errors.push(String(e?.stack ?? e).slice(0, 600));
  addEventListener("error", (e) => note(e.error ?? e.message));
  addEventListener("unhandledrejection", (e) => note(e.reason));

  const later = (find, then) => {
    const found = find();
    if (found) then(found);
    else setTimeout(later, 50, find, then);
  };
  const add = (tag, attributes) => document.head.append(Object.assign(document.createElement(tag), attributes));
  const base = "https://open.spotify.com/mystify/";
  for (const file of ["colors", "user"]) add("link", { rel: "stylesheet", className: "userCSS", href: `${base}${file}.css` });
  add("link", { rel: "stylesheet", href: `${base}app.css` });

  // Spotify's service worker would hand out its own copy of the code from the second start on.
  if (navigator.serviceWorker) {
    navigator.serviceWorker.register = async () => {
      throw new Error("Mystify runs without a service worker");
    };
    navigator.serviceWorker.getRegistrations().then((all) => all.forEach((r) => r.unregister()));
  }

  // The desktop app is patched to hand out its platform. Here it is taken from the page once it stands.
  later(
    () => {
      const main = document.getElementById("main");
      const key = main && Object.keys(main).find((k) => k.startsWith("__reactContainer"));
      const open = key ? [main[key]] : [];
      for (let n = 0; open.length && n < 50000; n++) {
        const at = open.pop();
        if (!at) continue;
        const platform = at.memoizedProps?.platform;
        if (platform?.getRegistry && platform.version) return platform;
        open.push(at.sibling, at.child);
      }
    },
    (platform) => {
      // The web player has no Cosmos. Spicetify asks the web addresses itself and needs it for the rest,
      // which only the desktop app can answer.
      const registry = platform.getRegistry();
      const resolve = registry.resolve;
      const none = async (url) => {
        throw new Error(`Only the desktop app of Spotify has ${url}`);
      };
      const cosmos = { get: none, post: none, put: none, del: none, patch: none, sub: none, head: none };
      registry.resolve = function (token) {
        return token === Symbol.for("Cosmos") ? cosmos : resolve.apply(this, arguments);
      };
      // What the desktop app says about itself and add-ons ask for. 1.2.34 is 123400000.
      const [major, minor, patch] = platform.version.split(".");
      const about = {
        os_name: "windows",
        client_version_triple: `${major}.${minor}.${patch}`,
        event_sender_context_information: { platform_type: "windows", client_version_int: Number(`${major}${minor}${patch.padStart(2, "0")}00000`) },
      };
      Spicetify._platform = { ...platform, getPlatformData: () => ({ ...about, ...platform.getPlatformData() }) };
    },
  );

  // Spotify's server does not know the pages of Spicetify, so the window opens the start page in place
  // of them, for instance when the Marketplace loads again after an installation. This leads back.
  addEventListener("pagehide", () => {
    if (Spicetify.Config.custom_apps.includes(location.pathname.split("/")[1])) sessionStorage.setItem("mystify-back", location.pathname);
  });

  // Pages of Spicetify. React shows its own waiting state until what they need is there.
  Spicetify._mystifyApps = {};
  const pages = {};
  Spicetify._mystifyApp = (name) =>
    (pages[name] ??= () => {
      const page = Spicetify._mystifyApps[name];
      if (!page) throw loaded;
      return page();
    });
  const loaded = new Promise((done) =>
    Spicetify.Events.webpackLoaded.on(() => {
      // What add-ons draw stands outside of Spotify's page, where its parts would miss their settings,
      // and one that misses something stops the add-on. So they get those around the page's own.
      const { React, ReactDOM } = Spicetify;
      const settled = (element) => {
        const inside = document.getElementById("global-nav-bar");
        const key = inside && Object.keys(inside).find((k) => k.startsWith("__reactFiber"));
        const provider = Symbol.for("react.provider");
        for (let at = key && inside[key]; at; at = at.return) {
          if (at.type?.$$typeof === provider) element = React.createElement(at.type, { value: at.memoizedProps.value }, element);
        }
        return element;
      };
      Spicetify.ReactDOM = { ...ReactDOM, render: (element, ...rest) => ReactDOM.render(settled(element), ...rest) };
      if (ReactDOM.createRoot) {
        Spicetify.ReactDOM.createRoot = (...how) => {
          const root = ReactDOM.createRoot(...how);
          return { render: (element) => root.render(settled(element)), unmount: () => root.unmount() };
        };
      }
      // These would sit in the page's way while it starts, and they need Spicetify complete.
      const files = [...Spicetify.Config.custom_apps.map((a) => `app/${a}`), "marketplace/extension"];
      const back = sessionStorage.getItem("mystify-back");
      sessionStorage.removeItem("mystify-back");
      if (back) Spicetify.Platform.History.push(back);
      Promise.all(files.map((f) => new Promise((ok) => add("script", { src: `${base}${f}.js`, async: false, onload: ok, onerror: ok })))).then(done);
    }),
  );
}
{
  // Names that many add-ons use for parts which Spotify no longer gives a class of their own.
  const names = {
    '[data-testid="control-button-playpause"]': "main-playPauseButton-button",
    '[data-testid="control-button-skip-back"]': "main-skipBackButton-button",
    '[data-testid="control-button-skip-forward"]': "main-skipForwardButton-button",
    '[data-testid="control-button-repeat"]': "main-repeatButton-button",
    '[data-testid="control-button-shuffle"], .player-controls__left > button:first-child': "main-shuffleButton-button",
    '[data-testid="lyrics-button"]': "main-nowPlayingBar-lyricsButton",
    ".main-nowPlayingBar-extraControls button": "main-genericButton-button",
    // Where the desktop app has the button for friends, which is where add-ons put theirs.
    ".main-globalNav-contentRight:not(:has(> .main-actionButtons)) > div": "main-actionButtons",
    ".main-actionButtons:not(:has(.main-actionButtons-button)) button, .main-actionButtons:not(:has(.main-actionButtons-button)):not(:has(button)) a": "main-actionButtons-button",
    '[data-testid="more-button"]': "main-moreButton-button",
    '[data-testid="user-widget-avatar"]': "main-avatar-avatar",
    '[data-testid="component-shelf"]': "main-shelf-shelf",
    '[data-testid^="carousel-"][data-testid$="-button"]': "search-searchCategory-carouselButton",
  };
  let waits = false;
  const name = () => {
    waits = false;
    for (const [where, called] of Object.entries(names)) {
      for (const e of document.querySelectorAll(where)) if (!e.classList.contains(called)) e.classList.add(called);
    }
  };
  // React drops them again whenever it sets the classes of an element.
  new MutationObserver(() => {
    if (!waits) requestAnimationFrame(name);
    waits = true;
  }).observe(document.documentElement, { childList: true, subtree: true, attributeFilter: ["class"] });
}
