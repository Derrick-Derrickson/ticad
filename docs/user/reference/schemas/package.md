# Packages and repositories

A package adds one thing to ticad: a plugin, a library, a project template, a colour theme or a
shortcut preset. A repository offers packages. This page describes both formats, version 1.

## The package archive

A package is a ZIP archive with `package.toml` at its root (not inside a top-level folder) and
the files that `package.toml` lists, at the listed paths.

```toml
format = 1
id = "example.via-tools"
name = "Via tools"
version = "1.2.0"
kind = "plugin"
ticad = ">=0.3, <0.5"
licence = "GPL-3.0-or-later"
files = ["plugin.py", "icons/via.svg"]
```

All keys are required, and no other key is allowed.

| Key | Meaning |
|---|---|
| `format` | The format of this file: `1`. |
| `id` | The identifier of the package. It must not change between versions. |
| `name` | The name shown to the user, one line. |
| `version` | The version of the package, as [Semantic Versioning](https://semver.org) `major.minor.patch`, with an optional `-pre-release` and `+build`. |
| `kind` | `plugin`, `library`, `template`, `colour-theme` or `shortcut-preset`. |
| `ticad` | The ticad versions the package works with (see below). |
| `licence` | The licence of the content, preferably an SPDX expression. |
| `files` | Every file of the package except `package.toml` itself. At least one. |

### Identifiers

An identifier is at most 64 characters from `a`-`z`, `0`-`9`, `.`, `-` and `_`. It starts and
ends with a letter or digit, does not contain `..`, and is not a reserved device name (`con`,
`nul`, `com1` and so on, with or without an extension). Upper case is refused, so two packages can
never differ by case alone. Start the identifier with a name of your own, such as `example.`, so
that it does not collide with another author's package.

### File paths

Each entry of `files` is a relative path with `/` between its parts, at most 240 characters long:

- printable ASCII characters only, and none of `\ : * ? " < > |`;
- no leading or trailing `/`, and no empty part;
- no part that ends with a dot or a space (which also excludes `.` and `..`);
- no part that is a reserved device name;
- no two paths that differ only in case, in files or folders, and no file that is also a folder;
- no file or folder at the root named `package.toml`, in any case.

The archive holds `package.toml`, each listed file once, and optionally entries for their
folders. An archive with anything else, or with a link or a special file, is refused. Nothing in
a package can therefore be written outside its own install directory.

### Version ranges

`ticad` is one or more comparisons separated by commas, all of which must hold: `>=0.3`,
`<0.5`, `=0.3.0`. `*` means every version. A version without an operator means "compatible
with": `1.2` is `>=1.2.0, <2.0.0`, and `0.3` is `>=0.3.0, <0.4.0`. `^` and `~` have their usual
meanings. A pre-release build of ticad counts as the release it leads to: `0.4.0-rc.1` is
treated as `0.4.0`.

## The repository index

A repository is any address that serves an index: a web server or a local directory. The index
is the file `index.json` at that address. Use `https` for a web repository: the digests do not protect an index fetched
over plain `http`.

```json
{
  "format": 1,
  "packages": [
    {
      "id": "example.via-tools",
      "name": "Via tools",
      "kind": "plugin",
      "description": "Adds stitching vias.",
      "versions": [
        {
          "version": "1.2.0",
          "ticad": ">=0.3, <0.5",
          "url": "archives/via-tools-1.2.0.zip",
          "sha256": "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
        }
      ]
    }
  ]
}
```

| Key | Meaning |
|---|---|
| `format` | The format of the index: `1`. |
| `packages` | The packages, each identifier once. |
| `id`, `name`, `kind` | As in `package.toml`. |
| `description` | Optional. No control characters other than line breaks. |
| `versions` | At least one. Two versions may not differ only in `+build`. |
| `version`, `ticad` | As in `package.toml`. |
| `url` | The address of the archive: an absolute `http://` or `https://` address, or a path relative to the repository that follows the rules for file paths above. It names a file, so ticad percent-encodes it when it resolves it against a web address. |
| `sha256` | The SHA-256 digest of the archive, 64 hexadecimal digits. |

Other keys are ignored. An index with an invalid entry is refused as a whole. That includes an
unknown `kind`, so a new kind of package needs format 2.

The newest version of a package for a given ticad is the highest one whose range includes that
ticad; pre-release package versions are not counted.

A local repository is a folder such as this, and needs no server:

```text
my-repository/
  index.json
  archives/via-tools-1.2.0.zip
```
