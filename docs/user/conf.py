# ticad user documentation (Sphinx), a sibling of docs/requirements and docs/architecture.
# Needs .venv-docs with sphinx, furo and myst-parser. Build with ./build.sh. Tested with Sphinx 9.1.0
# and 9.2.0 (9.2.0 needs Python 3.13), furo 2025.12.19 and myst-parser 5.2.1.
#
# The HTML is installed with ticad and opened offline by help.open, so it loads nothing from the
# network: no web fonts, remote scripts or remote images (scripts/test_docs_user.py).

import posixpath

from docutils.statemachine import StringList
from sphinx.directives.other import TocTree

project = "ticad"
author = "Tom"
copyright = "2026, Tom"
extensions = ["myst_parser"]  # the schema and import pages are Markdown
language = "en_GB"
exclude_patterns = ["_build"]

html_theme = "furo"
html_title = "ticad user documentation"
html_copy_source = False
html_show_sphinx = False


class PlannedTocTree(TocTree):
    """A toctree that lists the planned pages in order and shows those that exist, so a new page
    joins the contents without an edit to its index. When a listed folder has its own index, that
    index stands for the folder's other entries."""

    def run(self):
        here = posixpath.dirname(self.env.docname)

        def found(entry):
            return posixpath.normpath(posixpath.join(here, entry)) in self.env.found_docs

        def covered(entry):
            index = posixpath.join(posixpath.dirname(entry), "index")
            return entry != index and index in self.content and found(index)

        self.content = StringList([e for e in self.content if found(e) and not covered(e)])
        return super().run()


def setup(app):
    app.add_directive("planned-toctree", PlannedTocTree)
