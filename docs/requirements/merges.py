# Cross-area overlaps found in the survey (titles and statements compared across areas).
# DROP: duplicate id -> the id that keeps it. RELATED: separate requirements that should be
# read together (a tool and its rule, an action and its report).
DROP = {
    "LIB_126": "RTE_112",  # SPECCTRA DSN/SES exchange
    "LIB_101": "OUT_033",  # 3D PDF export
    "RTE_094": "RUL_080",  # starved thermal check
    "UI_099": "RUL_137",   # board statistics
    "LIB_124": "BRD_050",  # import settings from another board
    "BRD_122": "RUL_047",  # DFA spacing matrix
    "LIB_106": "BRD_008",  # outline import from 2D formats
    "LIB_115": "BRD_082",  # re-annotation
    "RTE_125": "UI_062",   # net inspector
    "RTE_124": "UI_063",   # unrouted-connection navigation
    "BRD_113": "LIB_022",  # remove unused pad layers
    "BRD_077": "LIB_117",  # cross-probing with a schematic tool
    "UI_141": "RUL_154",   # board compare
}
RELATED = [
    ("BRD_109", "LIB_061"),  # edit a footprint in place / in the library editor
    ("BRD_037", "RTE_073"),  # layer swapping
    ("RTE_054", "RUL_095"),  # delay tuning / delay constraints
    ("RTE_053", "RUL_094"),  # matched groups / length and skew rules
    ("BRD_027", "RUL_142"),  # stackup impedance profiles / field solver
    ("BRD_084", "RUL_137"),  # placement statistics / board statistics
    ("RUL_137", "OUT_053"),  # board statistics / statistics report
    ("RUL_079", "LIB_005"),  # zone connection rules / per-pad thermals
    ("RTE_093", "RUL_079"),  # thermal relief styles / connection rules
    ("RTE_101", "RUL_029"),  # pour cut-outs / keepout areas
    ("BRD_049", "OUT_094"),  # text variables / output path variables
]
