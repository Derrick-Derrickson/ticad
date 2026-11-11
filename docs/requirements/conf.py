# ticad feature requirements (Sphinx + sphinx-needs).
# Build: .venv-docs/bin/sphinx-build -b html docs/requirements docs/requirements/_build/html

project = "ticad requirements"
author = "Tom"
copyright = "2026, Tom"
extensions = ["sphinx_needs"]
html_theme = "furo"
exclude_patterns = ["_build"]

needs_types = [
    {"directive": "req", "title": "Requirement", "prefix": "REQ_", "color": "#BFD8D2", "style": "node"},
]

# Who has the feature today, and how important it is for a full-featured PCB editor.
needs_extra_options = ["priority", "area", "subarea", "kicad", "altium", "orcad", "allegro", "sources", "ticad"]
needs_id_required = True
needs_id_regex = r"^REQ_[A-Z]+_[0-9]{3,4}$"
needs_statuses = [
    {"name": "proposed", "description": "Collected from the survey, not yet reviewed"},
    {"name": "accepted", "description": "Reviewed and accepted for ticad"},
    {"name": "rejected", "description": "Reviewed and out of scope"},
]
