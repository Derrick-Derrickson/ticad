"""Tests for the user documentation build, docs/user (T5.020).

They need sphinx, furo and myst-parser in .venv-docs (or SPHINXBUILD). Without them the build
tests are skipped, or fail when TICAD_DOCS_REQUIRED is set.
"""
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from html.parser import HTMLParser
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
USER_DOCS = ROOT / "docs/user"
SPHINX = Path(os.environ.get("SPHINXBUILD") or ROOT / ".venv-docs/bin/sphinx-build")

REMOTE = re.compile(r"^\s*([a-z][a-z0-9+.-]*:)?//", re.IGNORECASE)
CSS_REFERENCE = re.compile(r"""(?:url\(\s*|@import\s+(?!url\())["']?([^"')\s;]+)""", re.IGNORECASE)


def css_remote(text):
    return [ref for ref in CSS_REFERENCE.findall(text) if REMOTE.match(ref)]


class Resources(HTMLParser):
    """Collects the remote addresses a page loads by itself. A link to follow (<a href>) loads
    nothing, so it is allowed."""

    def __init__(self):
        super().__init__()
        self.remote = []
        self.in_style = False

    def handle_starttag(self, tag, attrs):
        self.in_style = tag == "style"
        for name, value in attrs:
            value = value or ""
            if name in ("src", "poster", "data", "background") or (
                name in ("href", "xlink:href") and tag in ("link", "image", "use")
            ):
                # <link rel="canonical"> and the like name a page and fetch nothing.
                rel = set((dict(attrs).get("rel") or "").split())
                if not rel & {"canonical", "next", "prev"} and REMOTE.match(value):
                    self.remote.append(value)
            elif name == "srcset":
                self.remote += [p for p in value.split(",") if REMOTE.match(p)]
            elif name == "style":
                self.remote += css_remote(value)

    def handle_endtag(self, tag):
        self.in_style = False

    def handle_data(self, data):
        if self.in_style:
            self.remote += css_remote(data)


def remote_references(folder):
    # HTML, CSS and SVG only: addresses that a theme's script builds at run time are not scanned.
    found = []
    for path in sorted(folder.rglob("*")):
        if path.suffix == ".html":
            parser = Resources()
            parser.feed(path.read_text(encoding="utf-8"))
            parser.close()
            refs = parser.remote
        elif path.suffix in (".css", ".svg"):
            refs = css_remote(path.read_text(encoding="utf-8"))
        else:
            continue
        found += [f"{path.relative_to(folder)}: {ref}" for ref in refs]
    return found


class UserDocs(unittest.TestCase):
    def build(self, source, out):
        if not SPHINX.exists():
            message = f"no sphinx-build at {SPHINX}"
            if os.environ.get("TICAD_DOCS_REQUIRED"):
                self.fail(message)
            self.skipTest(message)
        return subprocess.run(
            [str(source / "build.sh"), str(out)],
            env={**os.environ, "SPHINXBUILD": str(SPHINX.absolute())},
            capture_output=True, text=True, timeout=600,
        )

    def assert_clean(self, proc):
        self.assertEqual((proc.returncode, proc.stderr), (0, ""), proc.stdout)

    def test_docs_user_build_has_no_warnings(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "html"
            self.assert_clean(self.build(USER_DOCS, out))
            # The output folder is installed, so the build leaves nothing beside it.
            self.assertEqual(os.listdir(tmp), ["html"])
            for page in ("index", "guide/index", "reference/index", "scripting/index", "style"):
                self.assertTrue((out / f"{page}.html").is_file(), page)
            self.assertIn("land pattern", (out / "style.html").read_text(encoding="utf-8"))

    def test_docs_user_html_has_no_remote_references(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "html"
            self.assert_clean(self.build(USER_DOCS, out))
            self.assertEqual(remote_references(out), [])

    def test_docs_user_remote_scan_selftest(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            (out / "bad.html").write_text(
                '<link rel="stylesheet" href="https://a.example/s.css">'
                '<script src="//b.example/s.js"></script><img src="http://c.example/i.png">'
                '<style>@import "https://d.example/f.css";</style>'
                '<style>@import url("https://f.example/f.css");</style>'
                '<link rel="prev noopener" href="https://allowed.example/p.html">'
                '<a href="https://allowed.example/">a link</a><img src="data:image/png;base64,">',
                encoding="utf-8",
            )
            (out / "bad.css").write_text(
                "@import url(//g.example/g.css);@font-face{src:url(https://e.example/f.woff)}")
            hosts = sorted(re.search(r"//(\w)\.", r).group(1) for r in remote_references(out))
            self.assertEqual(hosts, ["a", "b", "c", "d", "e", "f", "g"])

    def test_docs_user_new_pages_join_the_contents(self):
        with tempfile.TemporaryDirectory() as tmp:
            # style.rst includes the glossary from docs/requirements.
            source = Path(tmp) / "docs/user"
            shutil.copytree(USER_DOCS, source, ignore=shutil.ignore_patterns("_build"))
            (Path(tmp) / "docs/requirements").mkdir()
            shutil.copy(ROOT / "docs/requirements/guide.rst", Path(tmp) / "docs/requirements")
            pages = ["guide/routing", "reference/schemas/crash-report", "scripting/python",
                     "release_notes"]
            for page in pages:
                # A planned page that has landed would clash with the one written here.
                self.assertFalse(any(source.glob(f"{page}.*")), page)
                path = source / f"{page}.rst"
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("A new page\n==========\n", encoding="utf-8")
            out = Path(tmp) / "html"
            self.assert_clean(self.build(source, out))
            # A folder's own index takes over its pages.
            (source / "reference/schemas/index.rst").write_text(
                "Schemas\n=======\n\n.. toctree::\n   :glob:\n\n   *\n", encoding="utf-8")
            self.assert_clean(self.build(source, out))
            contents = (out / "reference/index.html").read_text(encoding="utf-8")
            self.assertIn('href="schemas/index.html"', contents)
            home = (out / "index.html").read_text(encoding="utf-8")
            self.assertIn('href="release_notes.html"', home)


if __name__ == "__main__":
    unittest.main()
