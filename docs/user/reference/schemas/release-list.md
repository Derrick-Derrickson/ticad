# Release list

To tell you about a newer version, ticad reads the list of releases of its GitHub repository, in the form GitHub's "list releases" interface returns it (`GET /repos/{owner}/{repo}/releases`). ticad only reads this list. It downloads and installs nothing.

## Format

The reply is a JSON array with one object per release, in any order. An empty array is valid.

| Field | Type | Meaning | What ticad does with it |
|---|---|---|---|
| `tag_name` | string | The release's tag | The version. See *Versions* below. |
| `draft` | boolean | The release is not published yet | Drafts are never reported. |
| `prerelease` | boolean | The release is marked as a pre-release | Reported only when pre-releases are asked for. |
| `published_at` | string or null | Publication date (RFC 3339); null or absent for a draft | Kept with the release. It does not affect the order. |
| `html_url` | string | The release's web page | The page offered to you. It must start with `https://` and hold no spaces or control characters. |

Every other field (`name`, `body`, `assets`, `author` and so on) is ignored.

Example:

```json
[
  {
    "tag_name": "v1.2.0",
    "draft": false,
    "prerelease": false,
    "published_at": "2027-01-10T10:00:00Z",
    "html_url": "https://github.com/Derrick-Derrickson/ticad/releases/tag/v1.2.0"
  }
]
```

## Versions

A tag is a [semantic version](https://semver.org/), with or without a leading `v`: `v1.2.0` and `1.2.0` are the same version. Versions compare by semantic-version precedence, so `1.10.0` is newer than `1.2.0`, `1.3.0` is newer than `1.3.0-rc.1`, and build metadata (`+...`) is not compared.

A release whose tag has a pre-release part (`-rc.1`, `-beta`) counts as a pre-release even if it is not marked as one.

## What is rejected

A reply that is not a JSON array, that has an element which is not an object or is without `tag_name`, `draft`, `prerelease` or `html_url`, that has a field of the wrong type, or that is larger than 16 MiB is rejected as a whole. An element whose tag is not a semantic version, or whose `html_url` is not such an `https://` address, is left out and the rest of the list is read.
