# Mystify

A Windows client for Spotify that runs [Spicetify](https://github.com/spicetify/cli), written in Rust.

It shows Spotify's web player in a window of its own and puts the real Spicetify into it, together with
its [Marketplace](https://github.com/spicetify/marketplace). Extensions, themes and snippets are
installed there, with the cart button at the top. Spotify's desktop app is not needed.

## What to know

- It needs Windows 10 or 11 with the WebView2 Runtime, which Windows 11 brings along.
- You sign in on Spotify's own page. What your account can do there, it can do here.
- Add-ons are made for Spotify's desktop app. Those that need something only that app has, such as local
  files or parts of its interface with other names, work in part or not at all.
- Add-ons are written by others and can do in Spotify what you can do. Only install those you trust.
- Mystify is not made by Spotify or Spicetify.

Settings, the sign-in and the log `mystify.log` are in `%LOCALAPPDATA%\Mystify Client`.

Closing the window keeps the music going. The icon near the clock brings it back, and its menu has the
buttons of the player and **Quit**.

Reports about you to Google and about errors to Sentry are dropped. What Spotify counts itself, such as
plays, is not touched.

## How it works

| Where | What |
| --- | --- |
| `src/window.rs` | The window with WebView2 in it. It answers requests of the page with files from `serve.rs`. |
| `src/serve.rs` | Loads Spotify's code, patches it and keeps the result. |
| `src/patch.rs` | The patches, which are those of `spicetify apply`. |
| `page/loader.js` | Joins Spicetify and the page: finds Spotify's platform, adds the Marketplace, names parts. |
| `page/native.js` | Makes the page look like an app: the buttons of the window, moving it, when to show it. |
| `spicetify/`, `marketplace/` | The code of Spicetify and its Marketplace. |

When Spotify changes its page, a patch can lose its place. `mystify.log` lists how often each was used.

## Building

```sh
cargo test
cargo build --release
```

`Mystify.exe --check <folder>` starts the app, opens the Marketplace, loads an extension, and writes
`check.json` and a picture into the folder. `scripts/check-window.ps1` tries the window with the mouse.

## License

[MIT](LICENSE), except for `src/patch.rs` and `spicetify/`, which are under the
[LGPL 2.1](spicetify/LICENSE). See the `NOTICE.md` in `spicetify/` and `marketplace/`.
