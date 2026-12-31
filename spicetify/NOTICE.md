# Spicetify

These files come from [spicetify/cli](https://github.com/spicetify/cli) at commit
`4bd44494d80b94b0d1613a9bf125c40bdbb0b5f8` and are under its license, the
[LGPL 2.1](LICENSE):

- `spicetifyWrapper.js`: made there with `node scripts/build-wrapper.mjs` out of
  `src/jsHelper/spicetifyWrapper`; only the line that names its source map is gone.
- `css-map.json`: unchanged.
- `extra.css`: the styles that `src/preprocess/preprocess.go` adds.

When the app hands out `spicetifyWrapper.js`, `patch::spicetify` in `src/patch.rs` changes one line so that
it steps over frames of other sites. The file here stays as it came.

`src/patch.rs` of this project follows the patterns of `src/preprocess/preprocess.go` and
`src/apply/apply.go`, so it is under the LGPL 2.1 too.

To use another version, replace the files here and build the app again.
