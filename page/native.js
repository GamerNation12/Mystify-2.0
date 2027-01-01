// Runs at the start of every page in the window and makes it look like an app: the window has no title
// bar of its own, so its buttons are drawn here, and the bar at the top of the page moves it.
if (window === top && location.protocol === "https:") {
  const tell = (what) => window.chrome?.webview?.postMessage(what);
  const spotify = location.host === "open.spotify.com";

  const style = new CSSStyleSheet();
  style.replaceSync(
    spotify
      ? `
    #global-nav-bar { app-region: drag; padding-inline-end: 142px !important }
    #global-nav-bar :is(a, button, input, form, [role="button"], [role="list"], .spicetify-topbar-button),
    [data-tippy-root], dialog, [role="dialog"], [role="menu"], .GenericModal__overlay, .ReactModal__Overlay { app-region: no-drag }
    /* What only makes sense in a browser. */
    .main-actionButtons > a[href="/download"],
    .main-actionButtons:has([data-testid="login-button"]) > :is(button, div:empty) { display: none !important }
    :root:not(:fullscreen) body { user-select: none }
    :is(input, textarea, [contenteditable="true"]) { user-select: text }
    img { -webkit-user-drag: none } a img, [draggable="true"] img { -webkit-user-drag: auto }`
      : `:root { margin-top: 32px !important }`,
  );
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, style];

  const frame = document.createElement("mystify-frame");
  // Out of reach for the styles of pages and themes, except for the colors.
  const inside = frame.attachShadow({ mode: "open" });
  const icon = (path) => `<svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor"><path d="${path}"/></svg>`;
  inside.innerHTML = `
    <style>
      :host { position: fixed; inset: 0 0 auto 0; height: 0; z-index: 2147483647; color: var(--spice-text, #fff); app-region: no-drag }
      :host([hidden]) { display: none }
      div { position: fixed; top: 0; right: 0; display: flex }
      button { all: unset; display: grid; place-items: center; width: 46px; height: 32px; app-region: no-drag; opacity: .8 }
      button:hover { background: rgba(128, 128, 128, .3); opacity: 1 }
      .close:hover { background: #c42b1c; color: #fff }
      .edge { position: fixed; inset: 0 138px auto 0; height: 4px; cursor: ns-resize; app-region: no-drag }
      .full .edge { display: none }
      .bar { left: 0; height: 32px; background: #000; color: #fff; app-region: drag }
      .back { margin-inline-end: auto }
    </style>
    <section>
      <div class="${spotify ? "" : "bar"}">
        ${spotify ? "" : `<button class="back" aria-label="Back">${icon("M9 5H1M4.5 1.5 1 5l3.5 3.5")}</button>`}
        <button class="minimize" tabindex="-1" aria-label="Minimize">${icon("M0 5.5h10")}</button>
        <button class="maximize" tabindex="-1" aria-label="Maximize"></button>
        <button class="close" tabindex="-1" aria-label="Close">${icon("M0 0l10 10M10 0L0 10")}</button>
      </div>
      <span class="edge"></span>
    </section>`;
  const find = (what) => inside.querySelector(what);
  const maximized = (yes) => {
    find("section").classList.toggle("full", yes);
    find(".maximize").innerHTML = icon(yes ? "M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2" : "M.5.5h9v9h-9z");
  };
  maximized(false);
  for (const what of ["minimize", "maximize", "close"]) find(`.${what}`).onclick = () => tell(what);
  find(".back")?.addEventListener("click", () => history.back());
  find(".edge").onpointerdown = (e) => e.button === 0 && tell("edge");
  window.chrome?.webview?.addEventListener("message", (e) => {
    if (e.data === "maximized" || e.data === "restored") maximized(e.data === "maximized");
  });
  document.addEventListener("fullscreenchange", () => (frame.hidden = !!document.fullscreenElement));

  const start = () => {
    document.documentElement.append(frame);
    tell("hello");
    // The window shows its own picture until the page is worth looking at.
    const since = performance.now();
    const themed = () => !localStorage.getItem("marketplace:theme-installed") || document.querySelector("style.marketplaceUserCSS");
    const wait = () => {
      const ready = !spotify || (window.Spicetify?._mystifyReady && document.getElementById("global-nav-bar") && themed());
      if (ready || performance.now() - since > 18000) requestAnimationFrame(() => requestAnimationFrame(() => tell("ready")));
      else setTimeout(wait, 50);
    };
    wait();
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();
}
