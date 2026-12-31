// The page of an extension that needs one. It has the parts of Spotify's own that extensions look
// for, and hands what they make to the app: buttons in the bars become native ones, everything
// larger opens the window of the extension. `api.js` stays in charge of what goes in and out.
(function (createApi, boot, post) {
    "use strict";
    const React = window.React;
    const ReactDOM = window.ReactDOM;
    const $ = (s) => document.querySelector(s);
    const own = (node) => node.nodeType !== 1 || node.hasAttribute("data-m");
    const unavailable = (what) => new Error(`${what} is a part of Spotify's own app that Mystify does not have`);

    // ---- What it keeps -------------------------------------------------------------------------
    // The app writes it down. Reading has to work at once, so the page has a copy.
    const kept = new Map(Object.entries(boot.storage));
    const LIMIT = 8 << 20;
    let size = [...kept].reduce((n, [k, v]) => n + k.length + v.length, 0);
    const host = {
        send: (json) => post(json),
        log: (text) => post(JSON.stringify({ op: "log", text: text.slice(0, 4000) })),
        load: (key) => kept.get(key),
        keys: () => [...kept.keys()].sort(),
        store: (key, value) => {
            const more = value.length + key.length - (kept.has(key) ? key.length + kept.get(key).length : 0);
            if (size + more > LIMIT) throw new DOMException("The storage of this extension is full", "QuotaExceededError");
            size += more;
            kept.set(key, value);
            post(JSON.stringify({ op: "store", key, value }));
        },
        remove: (key) => {
            if (!kept.has(key)) return;
            size -= key.length + kept.get(key).length;
            kept.delete(key);
            post(JSON.stringify({ op: "store", key, value: null }));
        },
    };
    const panel = (what) => post(JSON.stringify({ op: "panel", ...what }));

    // ---- Icons ---------------------------------------------------------------------------------
    // The app draws icons by their names. In the page they are plain shapes that remember theirs.
    const SHAPES = {
        play: "M3 1.7v12.6l11-6.3z", pause: "M3 2h3.5v12H3zM9.5 2H13v12H9.5z", x: "M3 1.6 8 6.6l5-5L14.4 3l-5 5 5 5-1.4 1.4-5-5-5 5L1.6 13l5-5-5-5z",
        check: "M13.6 3.2 15 4.6 6.2 13.4 1 8.2l1.4-1.4 3.8 3.8z", "plus-alt": "M7 1h2v6h6v2H9v6H7V9H1V7h6z",
        heart: "M8 14.5 2 8.4a3.9 3.9 0 0 1 5.5-5.5l.5.5.5-.5A3.9 3.9 0 0 1 14 8.4zm0-2L12.7 7.6A2.4 2.4 0 0 0 9.3 4.200L8 5.500 6.700 4.200a2.400 2.400 0 0 0-3.400 3.400z",
        search: "M7 1a6 6 0 1 0 3.700 10.700l3 3 1.400-1.400-3-3A6 6 0 0 0 7 1zm0 2a4 4 0 1 1 0 8 4 4 0 0 1 0-8z",
        "chevron-right": "M5 1.500 11.500 8 5 14.500l-1.400-1.400L8.700 8 3.600 2.900z", "chevron-left": "M11 1.500 4.500 8l6.500 6.500 1.400-1.400L7.300 8l5.100-5.100z",
        "chevron-down": "M1.500 5 8 11.500 14.500 5l-1.400-1.400L8 8.700 2.900 3.600z", "chevron-up": "M1.500 11 8 4.500l6.500 6.500-1.400 1.400L8 7.300l-5.100 5.100z",
        more: "M2 6.500h3v3H2zM6.500 6.500h3v3h-3zM11 6.500h3v3h-3z", menu: "M1 3h14v2H1zM1 7h14v2H1zM1 11h14v2H1z",
    };
    SHAPES["heart-active"] = SHAPES.heart;
    SHAPES.plus2px = SHAPES["plus-alt"];
    const OTHER = "M8 1a7 7 0 1 0 0 14A7 7 0 0 0 8 1zm0 2a5 5 0 1 1 0 10A5 5 0 0 1 8 3z";
    const icons = new Proxy({}, {
        get: (_, name) => (typeof name === "string" ? `<path data-icon="${name.replace(/[^\w-]/g, "")}" d="${SHAPES[name] ?? OTHER}"></path>` : undefined),
        has: () => true,
        ownKeys: () => Object.keys(SHAPES),
        getOwnPropertyDescriptor: () => ({ enumerable: true, configurable: true }),
    });
    const iconOf = (html) => /data-icon="([\w-]+)"/.exec(html)?.[1] ?? "";

    // ---- The network ---------------------------------------------------------------------------
    const nativeFetch = window.fetch.bind(window);
    const SPOTIFY = "https://api.spotify.com/v1/";
    const inPage = (url) => /^(data|blob):/i.test(url) || url.startsWith(location.origin);
    const wrap = (fetchByApp, spotifyGet) => async (input, options = {}) => {
        const from = input instanceof Request ? input : null;
        const url = new URL(from ? from.url : String(input), location.href).href;
        const method = String(options.method ?? from?.method ?? "GET").toUpperCase();
        if (inPage(url)) return nativeFetch(input, options);
        if (method === "GET" && url.startsWith(SPOTIFY) && !/^me\b/.test(url.slice(SPOTIFY.length))) return Response.json(await spotifyGet(url));
        const headers = new Headers(options.headers ?? from?.headers ?? {});
        let body = options.body ?? (from && method !== "GET" && method !== "HEAD" ? await from.text() : null);
        if (body instanceof URLSearchParams) {
            body = body.toString();
            if (!headers.has("content-type")) headers.set("content-type", "application/x-www-form-urlencoded;charset=UTF-8");
        }
        // Files and forms go out the way the browser does it.
        if (body != null && typeof body !== "string") return nativeFetch(input, options);
        return fetchByApp(url, { method, headers: [...headers], body, signal: options.signal ?? from?.signal });
    };
    const response = (r) => {
        const bytes = r.base64 ? Uint8Array.from(atob(r.base64), (c) => c.charCodeAt(0)) : r.body;
        const headers = new Headers();
        for (const [k, v] of r.headers) if (!/^(content-encoding|content-length|set-cookie)$/i.test(k)) headers.append(k, v);
        const out = new Response([204, 205, 304].includes(r.status) ? null : bytes, { status: r.status, headers });
        Object.defineProperty(out, "url", { value: r.url });
        return out;
    };

    // ---- Buttons -------------------------------------------------------------------------------
    /** The element extensions style. What they click or change on it reaches the native button. */
    const elements = new WeakMap();
    const buttonElement = (control) => {
        const b = document.createElement("button");
        b.className = "main-topBar-button main-genericButton-button";
        b.setAttribute("data-m", "");
        b.addEventListener("click", (e) => control.onClick?.(control, e));
        elements.set(b, control);
        return b;
    };

    let core;
    const web = { icons, response, fetch: wrap, buttonElement, complete: (c) => complete((core = c)) };
    const complete = ({ api, Control, act, run, notify, pathOf, pages, URI, request, state }) => {
        const Player = api.Player;

        // ---- The window ------------------------------------------------------------------------
        const modal = $("#mystify-modal");
        const modalTitle = modal.querySelector("h1");
        const modalBody = modal.querySelector(".main-trackCreditsModal-originalCredits");
        let modalRoot = null;
        const emptyModal = () => {
            modalRoot?.unmount();
            modalRoot = null;
            modalBody.replaceChildren();
        };
        const native = api.PopupModal;
        const PopupModal = {
            display: ({ title = boot.info.name, content = "", isLarge = false, ...rest } = {}) => {
                if (rest.sections || rest.buttons || rest.progress != null) return native.display({ title, content, ...rest });
                emptyModal();
                modalTitle.textContent = String(title);
                if (content instanceof Node) modalBody.append(content);
                else if (React.isValidElement(content)) (modalRoot = ReactDOM.createRoot(modalBody)).render(content);
                else modalBody.innerHTML = String(content ?? "");
                modal.hidden = false;
                panel({ show: true, title: String(title).slice(0, 80), large: !!isLarge });
            },
            hide: () => {
                native.hide();
                if (modal.hidden) return;
                modal.hidden = true;
                emptyModal();
                look();
            },
        };
        modal.querySelector(".main-trackCreditsModal-closeBtn").addEventListener("click", () => PopupModal.hide());
        customElements.define("generic-modal", class extends HTMLElement {});

        /** What an extension put on the page that is large enough to be meant for the eye. */
        const visible = (node) => {
            const box = node.getBoundingClientRect();
            if (box.width < 160 || box.height < 90 || box.right <= 0 || box.bottom <= 0 || box.left >= innerWidth || box.top >= innerHeight) return false;
            const style = getComputedStyle(node);
            return style.visibility === "visible" && Number(style.opacity) > 0.05 && (node.childElementCount > 0 || node.textContent.trim() !== "" || /^(canvas|video|img|iframe)$/i.test(node.tagName));
        };
        const foreign = () => [...document.querySelectorAll("[data-view] > :not([data-m]):not(style):not(script):not(link)")].filter(visible);
        /** What the listener has closed stays closed until it was gone. */
        let dismissed = new Set();
        let open = false;
        const look = () => {
            const all = foreign();
            dismissed = new Set([...dismissed].filter((n) => all.includes(n)));
            const wanted = !modal.hidden || all.some((n) => !dismissed.has(n));
            if (wanted !== open) {
                open = wanted;
                panel({ show: open });
            }
            $("#mystify-idle").hidden = all.length > 0;
        };
        $("#mystify-idle").textContent = boot.idle;
        Object.assign(core.messages, {
            panel_closed() {
                open = false;
                dismissed = new Set(foreign());
                PopupModal.hide();
                if (full) document.exitFullscreen();
            },
            panel_opened() {
                open = true;
            },
        });

        // Only the app can make its window as large as the screen.
        let full = null;
        const fullscreen = (node) => {
            full = node;
            panel({ show: node ? true : undefined, fullscreen: !!node });
            document.dispatchEvent(new Event("fullscreenchange", { bubbles: true }));
            return Promise.resolve();
        };
        Element.prototype.requestFullscreen = Element.prototype.webkitRequestFullscreen = function () {
            return fullscreen(this);
        };
        for (const name of ["fullscreenElement", "webkitFullscreenElement"]) Object.defineProperty(document, name, { get: () => full, configurable: true });
        Object.defineProperty(document, "fullscreenEnabled", { get: () => true, configurable: true });
        document.exitFullscreen = document.webkitExitFullscreen = () => fullscreen(null);
        addEventListener("keydown", (e) => {
            if (e.key !== "Escape" || e.defaultPrevented) return;
            if (full) document.exitFullscreen();
            else if (!modal.hidden) PopupModal.hide();
        });

        // ---- Shortcuts ---------------------------------------------------------------------------
        const { bind, unbind, trigger } = api.Mousetrap;
        // Some are sequences, which the app does not have. The rest of the extension goes on.
        const each = (fn) => (keys, ...more) => {
            for (const k of [keys].flat())
                try {
                    fn(k, ...more);
                } catch (e) {
                    console.warn(String(e));
                }
        };
        class Mousetrap {
            bind = each(bind);
            unbind = each(unbind);
            trigger = trigger;
            reset() {}
            stopCallback() {}
        }
        Object.assign(Mousetrap, new Mousetrap());
        api.Mousetrap = window.Mousetrap = Mousetrap;

        // ---- Buttons that extensions put into the bars themselves ------------------------------
        const mirrored = new Map();
        const nameOf = (b) => (b.getAttribute("aria-label") || b.title || b.textContent || boot.info.name).trim().slice(0, 80) || boot.info.name;
        const mirror = () => {
            const found = new Set();
            for (const b of document.querySelectorAll("[data-bar] button:not([data-m]), [data-bar] [role=button]:not([data-m])")) {
                if (found.size >= 16 || b.parentElement.closest("button")) continue;
                // One that is hidden on purpose is no button for now.
                if (b.closest("[hidden]") || b.style.display === "none") continue;
                found.add(b);
                const look = { label: nameOf(b), icon: iconOf(b.innerHTML), disabled: !!b.disabled, active: b.getAttribute("aria-pressed") === "true" || b.getAttribute("aria-checked") === "true" || b.classList.contains("active") };
                const control = mirrored.get(b);
                if (!control) {
                    const place = b.closest("[data-bar]").dataset.bar;
                    const made = new Control(place, look.label, look.icon, () => b.click(), look.disabled, look.active);
                    mirrored.set(b, made);
                    made.register();
                } else for (const key of Object.keys(look)) if (control[key] !== look[key]) control[key] = look[key];
            }
            for (const [b, control] of mirrored)
                if (!found.has(b)) {
                    control.deregister();
                    mirrored.delete(b);
                }
        };
        let soon = 0;
        const changed = () => {
            soon ||= setTimeout(() => {
                soon = 0;
                run(mirror);
                run(look);
            }, 120);
        };
        new MutationObserver(changed).observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "style", "hidden", "aria-label", "aria-pressed", "aria-checked", "disabled", "title"] });
        addEventListener("resize", changed);

        // ---- The song and the controls of Spotify's bar ----------------------------------------
        document.addEventListener("click", (e) => {
            const button = e.target.closest?.("[data-m][data-act]");
            if (button) act(button.dataset.act, {});
            const link = e.target.closest?.("a[href]");
            if (!link || e.defaultPrevented) return;
            const uri = URI.from(link.getAttribute("href")) ?? URI.from("https://open.spotify.com" + link.getAttribute("href"));
            if (uri) {
                e.preventDefault();
                act("open", { uri: uri.toURI() });
            }
        });
        const time = (ms) => Player.formatTime(ms);
        const part = (id) => $(`[data-testid="${id}"][data-m]`);
        const bar = () => {
            const s = state();
            const song = Player.data?.item;
            part("cover-art-image").src = song?.images[0]?.url || "data:,";
            const name = part("context-item-link");
            name.textContent = song?.name ?? "";
            name.setAttribute("href", song ? pathOf(song.album.uri) : "/");
            $(".main-trackInfo-artists[data-m]").replaceChildren(...(song?.artists ?? []).map((a) => {
                const link = document.createElement("a");
                link.setAttribute("data-m", "");
                link.setAttribute("href", pathOf(a.uri));
                link.textContent = a.name;
                return link;
            }));
            part("control-button-playpause").setAttribute("aria-label", s.playing ? "Pause" : "Play");
            part("control-button-shuffle").setAttribute("aria-checked", String(!!s.shuffle));
            part("control-button-repeat").setAttribute("aria-checked", ["false", "true", "mixed"][s.repeat] ?? "false");
            part("add-button").setAttribute("aria-checked", String(!!s.liked));
            part("playback-duration").textContent = time(s.duration);
            part("playback-position").textContent = time(Player.getProgress());
            document.title = song ? `${song.name} • ${song.artists.map((a) => a.name).join(", ")}` : "Spotify";
        };
        const setState = core.messages.state;
        core.messages.state = (m) => {
            setState(m);
            bar();
        };
        bar();
        setInterval(() => {
            if (state().playing) part("playback-position").textContent = time(Player.getProgress());
        }, 1000);

        // ---- Pages -----------------------------------------------------------------------------
        const History = api.Platform.History;
        const go = History.push;
        const KNOWN = /^\/(?:$|album|artist|playlist|track|show|episode|user|collection|search|preferences|genre|queue|lyrics)/;
        let local = null;
        const moved = () => {
            for (const fn of [...pages]) run(fn, api.Platform.History.location, "PUSH");
            changed();
        };
        const push = (to, given) => {
            const path = typeof to === "string" ? to : String(to?.pathname ?? "/");
            if (path.startsWith("spotify:") || KNOWN.test(path)) {
                local = null;
                return go(path);
            }
            const [pathname, search = ""] = path.split("?");
            local = { pathname, search: search && `?${search}`, hash: "", state: to?.state ?? given ?? {}, key: String(Date.now()) };
            moved();
        };
        const back = History.goBack;
        Object.defineProperty(api.Platform, "History", {
            value: {
                push,
                replace: push,
                goBack: () => (local ? ((local = null), moved()) : back()),
                goForward: History.goForward,
                listen: History.listen,
                block: () => () => {},
                createHref: (to) => (typeof to === "string" ? to : to.pathname),
                action: "PUSH",
                entries: [],
                get location() {
                    return local ?? { ...History.location, state: {}, key: "" };
                },
            },
        });
        const plain = core.messages.state;
        core.messages.state = (m) => {
            if (m.state.page !== state().page) local = null;
            plain(m);
        };

        // ---- React and the components of Spotify -----------------------------------------------
        const h = React.createElement;
        const pass = (tag, className) => React.forwardRef(({ children, className: more, dangerouslySetInnerHTML, style, onClick, id }, ref) =>
            h(tag, { ref, id, style, onClick, dangerouslySetInnerHTML, className: [className, more].filter(Boolean).join(" ") || undefined }, children));
        const button = (kind) => React.forwardRef(({ children, buttonSize, iconOnly, iconLeading, iconTrailing, semanticColor, className, ...props }, ref) =>
            h("button", { type: "button", ref, className: `m-btn ${kind} ${className ?? ""}`, ...props }, iconOnly?.() ?? children));
        const icon = ({ semanticColor, iconSize = 16, size: given, dangerouslySetInnerHTML, children, ...props }) =>
            h("svg", { width: iconSize, height: iconSize, viewBox: "0 0 16 16", fill: "currentColor", ...props, dangerouslySetInnerHTML }, dangerouslySetInnerHTML ? undefined : children);
        const only = ({ children }) => h(React.Fragment, null, children);
        const components = {
            Menu: ({ children, onClose, ...props }) => h("ul", { className: "main-contextMenu-menu m-menu", role: "menu", ...props }, children),
            MenuItem: ({ children, icon: before, leadingIcon, trailingIcon, divider, onClick, disabled, className }) =>
                h("li", { role: "presentation", className }, h("button", { type: "button", role: "menuitem", disabled, className: "main-contextMenu-menuItemButton", onClick }, before ?? leadingIcon, h("span", null, children), trailingIcon)),
            MenuSubMenuItem: ({ displayText, children }) => h("li", null, h("details", null, h("summary", null, displayText), h("ul", { className: "m-menu" }, children))),
            TooltipWrapper: ({ children, label }) => (React.isValidElement(children) && typeof label === "string" ? React.cloneElement(children, { title: children.props.title ?? label }) : h(only, null, children)),
            ContextMenu: ({ children, menu, trigger = "click" }) => {
                const [at, setAt] = React.useState(null);
                React.useEffect(() => {
                    if (!at) return;
                    const close = () => setAt(null);
                    addEventListener("click", close);
                    return () => removeEventListener("click", close);
                }, [at]);
                const show = (e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    setAt([e.clientX, e.clientY]);
                };
                return h(only, null, React.cloneElement(React.Children.only(children), trigger === "click" ? { onClick: show } : { onContextMenu: show }),
                    at && ReactDOM.createPortal(h("div", { id: "context-menu", style: { position: "fixed", left: at[0], top: at[1], zIndex: 9999, visibility: "visible" } }, menu), modal.hidden ? document.body : modal));
            },
            IconComponent: icon,
            TextComponent: ({ as = "span", children, variant, semanticColor, ...props }) => h(as, props, children),
            ConfirmDialog: ({ isOpen = true, titleText, descriptionText, confirmText = "OK", cancelText = "Cancel", onConfirm, onClose, onOutside }) =>
                isOpen ? h("dialog", { open: true, style: { position: "fixed", inset: 0, margin: "auto", zIndex: 9999, maxWidth: 420, padding: 24, border: 0, borderRadius: 8, visibility: "visible" } },
                    h("h2", null, titleText), h("p", null, descriptionText), h("button", { className: "m-btn", onClick: onClose ?? onOutside }, cancelText), " ", h("button", { className: "m-btn primary", onClick: onConfirm }, confirmText)) : null,
            Slider: ({ value = 0, max = 1, min = 0, step = 0.01, onDragMove, onDragEnd, onDragStart, labelText, isInteractive = true }) =>
                h("input", { type: "range", "aria-label": labelText, value, min, max, step, disabled: !isInteractive, onPointerDown: () => onDragStart?.(value), onChange: (e) => onDragMove?.(Number(e.target.value)), onPointerUp: (e) => onDragEnd?.(Number(e.target.value)) }),
            Toggle: ({ value, checked, onSelected, onChange, id, disabled }) => h("input", { type: "checkbox", role: "switch", id, disabled, checked: !!(value ?? checked), onChange: (e) => (onSelected ?? onChange)?.(e.target.checked, e) }),
            ButtonPrimary: button("primary"),
            ButtonSecondary: button(""),
            ButtonTertiary: button(""),
            Cards: {},
        };
        components.RightClickMenu = (props) => h(components.ContextMenu, { trigger: "right-click", ...props });
        for (const name of ["AlbumMenu", "PodcastShowMenu", "ArtistMenu", "PlaylistMenu", "TrackMenu"]) components[name] = components.Menu;
        const ReactComponent = new Proxy(components, { get: (all, name) => (typeof name === "string" ? (all[name] ??= pass("div")) : undefined) });
        const ReactHook = {
            DragHandler: () => () => {},
            useExtractedColor: () => ({ colorHex: state().item?.color ?? "#535353" }),
            usePanelState: () => ({ isActive: false }),
        };

        /** The small part of React Query that extensions use. */
        class QueryClient {
            #all = new Map();
            getQueryData(key) {
                return this.#all.get(JSON.stringify(key));
            }
            setQueryData(key, value) {
                const k = JSON.stringify(key);
                this.#all.set(k, typeof value === "function" ? value(this.#all.get(k)) : value);
            }
            async fetchQuery({ queryKey, queryFn }) {
                const data = await queryFn({ queryKey, signal: new AbortController().signal });
                this.setQueryData(queryKey, data);
                return data;
            }
            async invalidateQueries() {
                this.#all.clear();
            }
            clear() {
                this.#all.clear();
            }
        }
        const client = new QueryClient();
        const Client = React.createContext(client);
        const useQuery = (options, fn) => {
            const { queryKey, queryFn = fn, enabled = true } = Array.isArray(options) ? { queryKey: options } : options;
            const all = React.useContext(Client);
            const key = JSON.stringify(queryKey);
            const [now, set] = React.useState({ key: null });
            const load = React.useCallback(() => all.fetchQuery({ queryKey, queryFn }).then((data) => set({ key, data }), (error) => set({ key, error })), [key, all]);
            React.useEffect(() => {
                if (enabled && all.getQueryData(queryKey) === undefined) load();
            }, [key, enabled]);
            const data = now.key === key ? now.data : all.getQueryData(queryKey);
            const error = now.key === key ? now.error ?? null : null;
            const status = error ? "error" : data !== undefined ? "success" : "pending";
            return { data, error, status, isLoading: status === "pending" && enabled, isPending: status === "pending", isError: !!error, isSuccess: status === "success", isFetching: status === "pending" && enabled, refetch: load };
        };

        const jsx = (type, { children, ...props } = {}, key) => (key !== undefined && (props.key = key), Array.isArray(children) ? h(type, props, ...children) : children === undefined ? h(type, props) : h(type, props, children));
        const tippy = (target, options = {}) => {
            const all = target instanceof Element ? [target] : typeof target === "string" ? [...document.querySelectorAll(target)] : [...(target ?? [])];
            const make = (reference) => {
                let props = { ...options };
                const popper = document.createElement("div");
                popper.setAttribute("data-m", "");
                popper.innerHTML = '<div class="tippy-box"><div class="tippy-content"></div></div>';
                const say = () => {
                    const c = props.content instanceof Element ? props.content.textContent : String(props.content ?? "").replace(/<[^>]*>/g, "");
                    const control = elements.get(reference);
                    if (control && c) control.label = c;
                    else if (c && !props.interactive) reference.title = c;
                };
                const it = {
                    reference, popper, get props() { return props; }, state: { isVisible: false, isEnabled: true, isDestroyed: false },
                    setContent: (content) => it.setProps({ content }),
                    setProps: (more) => { props = { ...props, ...more }; say(); },
                    show() {}, hide() {}, enable() {}, disable() {}, destroy() {}, unmount() {}, clearDelayTimeouts() {},
                };
                reference._tippy = it;
                say();
                return it;
            };
            const made = all.map(make);
            return target instanceof Element ? made[0] : made;
        };

        const swatch = () => {
            const c = state().item?.color ?? "#535353";
            return Object.fromEntries(["DESATURATED", "LIGHT_VIBRANT", "PROMINENT", "VIBRANT", "VIBRANT_NON_ALARMING", "DARK_VIBRANT", "undefined"].map((k) => [k, c]));
        };
        const locale = boot.info.language;
        const refuse = (what) => () => Promise.reject(unavailable(what));
        const definitions = new Proxy({}, { get: (_, name) => (typeof name === "string" ? { name, kind: "Document" } : undefined), has: () => true });
        const platform = api.Platform;
        Player.dispatchEvent = (e) => core.emit(e.type, e.data ?? Player.data);
        const nothing = () => ({ addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {} });
        Object.assign(platform.PlayerAPI, {
            getState: () => ({ ...(Player.data ?? {}), isPaused: !state().playing, hasContext: !!state().context?.uri }),
            getEvents: () => ({ addListener: (type, fn) => type === "update" && ["songchange", "onplaypause"].forEach((t) => Player.addEventListener(t, (e) => fn({ data: platform.PlayerAPI.getState(), type }))), removeListener() {} }),
            play: async (what) => Player.playUri(what?.uri ?? what),
            seekForward: async (ms) => Player.skipForward(ms), seekBackward: async (ms) => Player.skipBack(ms),
            setShuffle: async (on) => Player.setShuffle(on), setRepeat: async (n) => Player.setRepeat(n), setVolume: async (v) => Player.setVolume(v),
            clearQueue: refuse("Clearing the queue"), removeFromQueue: refuse("Removing songs from the queue"),
            getQueue: async () => api.Queue,
        });
        Object.assign(platform, {
            version: "1.2.60.000", container: "browser", operatingSystem: "Windows",
            PlatformData: { app_platform: "Win32_x86_64", os_name: "windows", os_version: "10.0", client_version_triple: "1.2.60", event_sender_context_information: { client_version_string: "1.2.60.000", os_name: "windows", os_version: "10.0" } },
            Session: { accessToken: "", accessTokenExpirationTimestampMs: 0, isAnonymous: false, locale, market: "" },
            AuthorizationAPI: { getState: () => ({ isAuthorized: true, token: { accessToken: "" } }), getToken: refuse("The login") },
            UserAPI: { getUser: () => request("profile", {}), getEvents: nothing },
            PlaybackAPI: { getVolume: async () => Player.getVolume(), setVolume: async (v) => Player.setVolume(v), raiseVolume: async () => Player.increaseVolume(), lowerVolume: async () => Player.decreaseVolume(), getEvents: nothing },
            LocalStorageAPI: { getItem: (k) => { try { return JSON.parse(localStorage.getItem(k)); } catch { return null; } }, setItem: (k, v) => localStorage.setItem(k, JSON.stringify(v)), clearItem: (k) => localStorage.removeItem(k) },
            Translations: {}, SettingsAPI: {}, EventSender: {},
            ConnectAPI: { getState: () => ({ devices: [], activeDevice: null }), getEvents: nothing },
            ControlMessageAPI: nothing(), ShuffleAPI: {}, SocialConnectAPI: {}, LocalFilesAPI: { getTracks: async () => [], isEnabled: async () => false },
        });
        Object.defineProperties(platform.PlayerAPI, {
            _state: { get: () => platform.PlayerAPI.getState() },
            _events: { get: () => platform.PlayerAPI.getEvents() },
            _queue: { value: { getQueue: () => api.Queue, _events: nothing(), _queue: null, getEvents: nothing } },
            _contextPlayer: { value: { getState: () => platform.PlayerAPI.getState() } },
        });
        for (const name of ["ProductStateAPI", "OfflineAPI", "UpdateAPI", "ExclusiveModeAPI", "PrivateSessionAPI", "BuddyFeedAPI", "ConfigAPI", "EqualizerAPI", "ShowAPI", "LyricsAPI"])
            platform[name] ??= { getState: () => ({}), getEvents: nothing, subValues: () => ({ cancel() {} }), getValues: refuse(name), putValues: refuse(name) };
        platform.RootlistAPI.getEvents ??= nothing;
        platform.ClipboardAPI.paste = () => navigator.clipboard.readText();

        const origin = {
            get _state() { return platform.PlayerAPI.getState(); },
            get _volume() { return Player.getVolume(); },
            getState: platform.PlayerAPI.getState,
            seekTo: platform.PlayerAPI.seekTo, setVolume: (v) => Player.setVolume(v), resume: Player.play, pause: Player.pause, play: platform.PlayerAPI.play,
            skipToNext: Player.next, skipToPrevious: Player.back, setRepeat: Player.setRepeat, setShuffle: Player.setShuffle,
            _events: platform.PlayerAPI.getEvents(), getEvents: platform.PlayerAPI.getEvents,
        };
        Object.defineProperty(Player, "origin", { value: origin });
        Player.eventListeners = {};
        const URIs = { isTrackOrEpisode: (u) => URI.isTrack(u) || URI.isEpisode(u), isPlaylistOrAlbum: (u) => URI.isPlaylist(u) || URI.isAlbum(u), isSearch: (u) => URI.from(u)?.type === "search", isFolder: (u) => /:folder:/.test(String(u)), isAudiobook: () => false, isAd: () => false, isLocalTrack: URI.isLocal, isCollectionTrack: () => false, isRadio: () => false, isStation: () => false, isGenre: () => false, isConcert: () => false, isUser: URI.isProfile, trackURI: (id) => new URI("track", id), albumURI: (id) => new URI("album", id), artistURI: (id) => new URI("artist", id), playlistURI: (id) => new URI("playlist", id), playlistV2URI: (id) => new URI("playlist", id), profileURI: (id) => new URI("user", id) };
        for (const [k, v] of Object.entries(URIs)) URI[k] ??= v;
        URI.prototype.getBase62Id = function () {
            return this.id;
        };

        const Snackbar = {
            enqueueSnackbar: (message, { variant } = {}) => notify(textOf(message), variant === "error"),
            enqueueCustomSnackbar: (_, { children } = {}) => notify(textOf(children)),
            closeSnackbar() {}, enqueueImageSnackbar: ({ children } = {}) => notify(textOf(children)), Provider: only,
        };
        const textOf = (node) => (node == null || typeof node === "boolean" ? "" : typeof node !== "object" ? String(node) : Array.isArray(node) ? node.map(textOf).join("") : textOf(node.props?.children));
        const showNotification = (message, isError) => notify(typeof message === "string" ? message.replace(/<[^>]*>/g, "") : textOf(message), isError);

        Object.assign(api, {
            PopupModal, showNotification, Snackbar, React, ReactDOM, ReactComponent, ReactHook,
            ReactDOMServer: { renderToString: (e) => { const box = document.createElement("div"); const root = ReactDOM.createRoot(box); ReactDOM.flushSync(() => root.render(e)); const html = box.innerHTML; root.unmount(); return html; } },
            ReactJSX: { jsx, jsxs: jsx, Fragment: React.Fragment },
            ReactQuery: { QueryClient, QueryClientProvider: ({ client: c, children }) => h(Client.Provider, { value: c ?? client }, children), useQuery, useSuspenseQuery: useQuery, useQueryClient: () => React.useContext(Client), useMutation: ({ mutationFn }) => ({ mutate: mutationFn, mutateAsync: mutationFn, isPending: false }) },
            ReactFlipToolkit: { Flipper: pass("div"), Flipped: only, spring: ({ onUpdate, onComplete }) => (onUpdate?.(1), onComplete?.()) },
            Tippy: tippy, TippyProps: { delay: 200, animation: true },
            GraphQL: { Definitions: definitions, QueryDefinitions: definitions, MutationDefinitions: definitions, ResponseDefinitions: definitions, Request: refuse("Spotify's GraphQL"), Handler: () => refuse("Spotify's GraphQL"), Context: React.createContext(null) },
            Locale: { _locale: locale, _dictionary: {}, getLocale: () => locale, getDictionary: () => ({}), get: (key) => String(key), getDateTimeFormat: (o) => new Intl.DateTimeFormat(locale, o), formatDate: (d, o) => new Intl.DateTimeFormat(locale, o).format(new Date(d)), formatNumber: (n) => new Intl.NumberFormat(locale).format(n), formatNumberCompact: (n) => new Intl.NumberFormat(locale, { notation: "compact" }).format(n), formatRelativeTime: (d) => new Intl.RelativeTimeFormat(locale).format(Math.round((new Date(d) - Date.now()) / 864e5), "day"), getSmartlingLocale: () => locale, getUrlLocale: () => locale, toLocaleLowerCase: (s) => s.toLocaleLowerCase(locale), toLocaleUpperCase: (s) => s.toLocaleUpperCase(locale), getRelativeTimeFormat: () => new Intl.RelativeTimeFormat(locale) },
            classnames: (...all) => all.flat(9).flatMap((c) => (c && typeof c === "object" ? Object.keys(c).filter((k) => c[k]) : c || [])).join(" "),
            colorExtractor: async (uri) => (!uri || String(uri) === Player.data?.item?.uri ? swatch() : refuse("Colors of other songs")()),
            extractColorPreset: async () => [{ colorRaw: { hex: swatch().VIBRANT }, colorLight: { hex: swatch().VIBRANT }, colorDark: { hex: swatch().VIBRANT }, isFallback: false }],
            getAudioData: refuse("The audio analysis"),
            getFontStyle: () => ({}),
            removeFromQueue: refuse("Removing songs from the queue"),
            Config: { version: "2.40.0", current_theme: "", color_scheme: "", extensions: [boot.file], custom_apps: [] },
            AppTitle: { set: async () => ({ clear() {} }), get: async () => document.title, reset: async () => {}, sub: () => ({ clear() {} }) },
            Panel: { registerPanel: ({ children }) => { const at = document.createElement("div"); at.style.height = "100%"; ReactDOM.createRoot(at).render(children); return { id: 0, isActive: false, toggle: async () => (at.isConnected ? at.remove() : document.body.append(at)) }; }, getPanelState: async () => ({}), subPanelState: () => () => {}, setPanel: async () => {} },
        });
    };

    // ---- Start -----------------------------------------------------------------------------------
    const app = createApi(host, { ...boot.info, web });
    addEventListener("error", (e) => {
        // A picture or a script that did not load is not the fault of the code.
        if (e instanceof ErrorEvent && e.message && !/ResizeObserver loop/.test(e.message)) core.report(e.error ?? new Error(`${e.message} (${e.filename}:${e.lineno})`));
    });
    addEventListener("unhandledrejection", (e) => {
        e.preventDefault();
        core.report(e.reason ?? new Error("A promise failed"));
    });
    const script = document.createElement("script");
    script.setAttribute("data-m", "");
    // `import`, `export` and `await` at the top need a module, and everything else expects not to be one.
    try {
        new Function(boot.code);
    } catch {
        script.type = "module";
    }
    script.textContent = `${boot.code}\n//# sourceURL=${boot.file}`;
    document.head.append(script);
    return app.dispatch;
})
