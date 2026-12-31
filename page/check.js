// What `--check` looks at, once a second. It is done when the add-ons of the test work.
(() => {
  const at = (window.__check ??= { errors: [] });
  const s = window.Spicetify;
  if (!at.started) {
    at.started = true;
    addEventListener("error", (e) => at.errors.push(String(e.message)));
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
  at.button = document.querySelectorAll(".spicetify-topbar-button").length;
  at.done = at.path === "/marketplace" && at.cards > 3 && at.outside === "loaded" && !!at.playback;
  return at;
})();
