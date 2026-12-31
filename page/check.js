// What `--check` looks at, once a second. It is done when the add-ons of the test work.
(() => {
  const at = (window.__check ??= { errors: [] });
  const s = window.Spicetify;
  if (!at.started) {
    at.started = true;
    addEventListener("error", (e) => at.errors.push(String(e.message)));
    addEventListener("unhandledrejection", (e) => at.errors.push(String(e.reason?.stack ?? e.reason).slice(0, 300)));
    const config = [{ initDataTypes: ["cenc"], audioCapabilities: [{ contentType: 'audio/mp4; codecs="mp4a.40.2"' }] }];
    navigator.requestMediaKeySystemAccess("com.widevine.alpha", config).then(
      () => (at.playback = "Widevine is there"),
      (e) => (at.playback = String(e)),
    );
  }
  if (s?.Events?.webpackLoaded && !s.Events.webpackLoaded.callbacks && document.querySelector(".custom-navlink")) {
    at.spicetify = Object.values(s.ReactComponent).filter(Boolean).length;
    at.services = Object.keys(s.Platform).length;
    if (!at.opened) {
      at.opened = true;
      document.querySelector(".custom-navlink").click();
    }
  }
  at.cards = document.querySelectorAll(".marketplace-content .main-card-card, .main-card-card").length;
  at.path = location.pathname;
  // Code from elsewhere only runs when Spotify's rules for scripts are off.
  if (at.opened && !at.outside) {
    at.outside = "asked";
    document.head.append(Object.assign(document.createElement("script"), { src: "https://cdn.jsdelivr.net/gh/spicetify/cli@main/Extensions/bookmark.js", onload: () => (at.outside = "loaded"), onerror: () => (at.outside = "failed") }));
  }
  // Where it stands, for when it does not get further.
  at.state = {
    code: !!s,
    platform: !!s?._platform,
    platformLoaded: !!s?.Events && !s.Events.platformLoaded.callbacks,
    webpackLoaded: !!s?.Events && !s.Events.webpackLoaded.callbacks,
    chunks: window.rspackChunk?.length,
    missing: Object.entries(s?.ReactComponent ?? {}).filter(([, part]) => !part).map(([name]) => name),
    bar: !!document.getElementById("global-nav-bar"),
    links: document.querySelectorAll(".custom-navlink").length,
    worker: !!navigator.serviceWorker?.controller,
    shown: document.visibilityState,
    size: `${innerWidth}x${innerHeight}`,
    browser: navigator.userAgent,
    title: document.title,
    text: document.body?.innerText.slice(0, 300),
  };
  at.button = document.querySelectorAll(".spicetify-topbar-button").length;
  at.done = at.path === "/marketplace" && at.cards > 3 && at.outside === "loaded" && !!at.playback;
  return at;
})();
