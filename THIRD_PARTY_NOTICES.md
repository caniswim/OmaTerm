# Third-party notices

The terminal model, VT parser changes, keyboard encoder, procedural glyphs and motion code originate in [Metalterm](https://github.com/pioner92/metalterm/tree/6a4306a33ab287d359da516ded21c34d30b21791). Metalterm is by Alex Shumihin (pioner92). The original MIT copyright notice is in [LICENSE](LICENSE).

## vte

`upstream/vendor/vte` is a patched copy of [vte](https://github.com/alacritty/vte), dual-licensed
under Apache-2.0 or MIT. The original license files are kept beside it in
`upstream/vendor/vte/LICENSE-APACHE` and `upstream/vendor/vte/LICENSE-MIT`, and the changes are described
in `upstream/vendor/vte/README.metalterm.md`.

## Rust crates

Dependencies fetched from crates.io are listed in `Cargo.lock`, and each crate carries its
own license.

## foot and fcft

The optional foot profile follows the metrics, glyph positioning and native transparency of [foot](https://codeberg.org/dnkl/foot), by Daniel Eklöf. Its [MIT copyright and permission notice](licenses/foot-MIT.txt) accompanies the port. This profile links the system's [fcft](https://codeberg.org/dnkl/fcft) and Pixman libraries.

## Unicode data

The generated grapheme and width tables in `upstream/crates/mt-core` derive from the Unicode Character Database. Source versions and hashes are recorded in [the Unicode manifest](upstream/tools/unicode/sources.json). The [Unicode License v3](licenses/Unicode-3.0.txt) is included.
