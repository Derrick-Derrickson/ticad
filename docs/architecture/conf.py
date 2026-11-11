# ticad software architecture (Sphinx + sphinx-needs), a sibling of docs/requirements.
# Build with ./build.sh: it exports the requirements as needs.json, which this project loads as
# external needs, so every REQ_* linked from an architecture item resolves to the requirements
# pages.

project = "ticad architecture"
author = "Tom"
copyright = "2026, Tom"
extensions = ["sphinx_needs"]
html_theme = "furo"
exclude_patterns = ["_build"]

needs_types = [
    {"directive": "arch", "title": "Architecture item", "prefix": "ARCH_", "color": "#D8CBBF", "style": "node"},
    # Declared so that the external requirement needs have a known type; never used as a directive here.
    {"directive": "req", "title": "Requirement", "prefix": "REQ_", "color": "#BFD8D2", "style": "node"},
]

# crates: where the item lives. The remaining fields belong to the imported requirements.
needs_fields = {
    name: {"nullable": True}
    for name in ["crates", "area", "subarea", "kicad", "altium", "orcad", "allegro", "sources", "ticad"]
}
needs_id_required = True
needs_id_regex = r"^(REQ_[A-Z]+_[0-9]{3,4}|ARCH_[A-Z0-9]+_[0-9]{3})$"

# An architecture item satisfies requirements. Item status is exists, partial or new
# (checked by scripts/arch_coverage.py).
needs_links = {
    "satisfies": {"incoming": "is satisfied by", "outgoing": "satisfies"},
}

# The requirements, exported by build.sh from docs/requirements (sphinx-build -b needs).
needs_external_needs = [
    {
        "base_url": "../../../requirements/_build/html",
        "json_path": "_build/requirements/needs.json",
    },
]
