# Packaging

`scripts/dist.sh DEST` makes a release build and stages the install tree into `DEST`, which must not exist or be empty. `--binary FILE` stages an executable that is already built, and `--strip` strips it. The script needs `bash` and Python 3.11 or later. Packages (tarball, `.deb`) are meant to be built from this tree.

`layout.toml` is the definition of the tree. To ship a new file, add an entry there.

| Path below the prefix | Contents |
|---|---|
| `bin/ticad` | the executable |
| `share/ticad/templates` | project templates |
| `share/ticad/samples` | sample designs |
| `share/ticad/presets` | presets; `keymaps/` holds the keymap presets |
| `share/doc/ticad/html` | user documentation, from `docs/user/_build/html`; `dist.sh` does not build it |
| `share/applications`, `share/icons`, `share/metainfo`, `share/mime` | desktop integration |
| `share/licenses/ticad` | licences |

An entry marked `optional` is left as an empty directory when its source is not in the checkout.

The optional entries are places held for later plan tasks, which have to deliver their files at the source paths in `layout.toml`: templates (T5.006, `share/templates`), samples (T5.007, `share/samples`), documentation (T5.020, `docs/user/_build/html`), and the desktop entry, icons, metadata and MIME file (T5.091, `packaging/desktop/`).

## How ticad finds its data

ticad looks for `share/ticad` beside the directory that holds the executable (`<prefix>/bin/ticad` reads `<prefix>/share/ticad`), so the same tree works under `/usr`, under `/opt` and unpacked from a tarball. Set `TICAD_DATA_DIR` to a directory laid out like `share/ticad` to use that instead. A binary run from a checkout (`cargo run`, `cargo test`) uses the files in the source tree.

Code that needs installed data asks `ticad_platform::bundled_data_dir()`; never build a path from `env!("CARGO_MANIFEST_DIR")`, which puts the build machine's folders into the binary.
