# Third-party licences

Notices for libraries that a build of ticad can link and that Cargo does not describe. Add one
here when a feature brings in another.

| Library | Used by | Linked | Licence |
| --- | --- | --- | --- |
| [Open CASCADE Technology](https://dev.opencascade.org) | `ticad-3d`, only with the `occt` feature | dynamically, from the system | LGPL 2.1 with the [Open CASCADE exception](https://dev.opencascade.org/resources/licensing) (`LGPL-2.1-only WITH OCCT-exception-1.0`) |

A default build does not link Open CASCADE. A package built with `occt` must carry this notice and
the licence text, and must let the user replace the Open CASCADE libraries.
