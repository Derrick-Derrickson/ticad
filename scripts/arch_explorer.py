#!/usr/bin/env python3
"""Generate the interactive architecture explorer (docs/architecture/extra/explorer.html).

One self-contained HTML file: the layer map of every architecture item (click an item to see its
requirements and the items it depends on), and data-flow diagrams laid out by Graphviz whose boxes
link to the items behind them. Requirement and item links go to the Sphinx pages.

Usage: arch_explorer.py OUT.html   (run from anywhere; needs `dot` on PATH)
"""
import html
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ARCH = ROOT / "docs/architecture"
REQS = ROOT / "docs/requirements/source"
REQ_HTML = "../../../requirements/_build/html/areas"  # relative to docs/architecture/_build/html

AREA_NAMES = {"UI": "Core UI and navigation", "BRD": "Board setup and placement", "RTE": "Routing and copper",
              "RUL": "Rules, verification and analysis", "LIB": "Libraries, 3D and data exchange",
              "OUT": "Outputs, documentation and release"}

# Layer map rows, top to bottom (dependencies point downwards), each a list of item pages.
LAYERS = [
    ("Front-ends and programmatic interfaces", ["ui", "api"]),
    ("Editing operations", ["edit"]),
    ("Session, concurrency and co-editing", ["core", "concurrency", "collab"]),
    ("Engines", ["copper", "rules", "render", "out", "lib", "io"]),
    ("Foundation", ["model"]),
]


def requirements():
    reqs = {}
    for f in sorted(REQS.glob("*.md")):
        title = None
        for line in f.read_text().splitlines():
            if line.startswith("### "):
                title = line[4:].strip()
            m = re.match(r"^- ID: (REQ_([A-Z]+)_\d+)$", line)
            if m:
                rid, area = m.group(1), m.group(2)
                reqs[rid] = {"t": title, "a": area}
            m = re.match(r"^- Statement: (.*)$", line)
            if m and title:
                reqs[rid]["s"] = m.group(1)
    return reqs


def items():
    out = {}
    pages = {}
    for f in sorted((ARCH / "items").glob("*.rst")):
        text = f.read_text()
        pages[f.stem] = text.splitlines()[0].strip()
        for blk in re.split(r"\n\.\. arch:: ", text)[1:]:
            title = blk.split("\n", 1)[0].strip()
            iid = re.search(r":id: (\S+)", blk).group(1)
            status = re.search(r":status: (\S+)", blk).group(1)
            crates = re.search(r":crates: (.*)", blk).group(1).strip()
            sat = re.search(r":satisfies:((?:.*\n)(?:      .*\n)*)", blk)
            reqs = re.findall(r"REQ_[A-Z]+_\d+", sat.group(1)) if sat else []
            m = re.search(r"\*\*Responsibility\.\*\*\s+(.*?)(?:\n\s*\n)", blk, re.S)
            resp = re.sub(r"\s+", " ", m.group(1)) if m else ""
            resp = re.sub(r":need:`([^`]+)`", r"\1", resp).replace("``", "")
            refs = sorted(set(re.findall(r":need:`(ARCH_[A-Z0-9]+_\d+)`", blk)) - {iid})
            out[iid] = {"t": title, "st": status, "cr": crates, "r": reqs, "page": f.stem,
                        "resp": resp, "refs": refs}
    return out, pages


# Data-flow diagrams. Node attributes: label, and `arch` = the items it stands for.
DIAGRAMS = [
    ("threads", "Threads and data flow",
     "How an input becomes a frame, and how work spreads over cores and GPUs. Nothing mutable is "
     "shared: threads exchange messages and read immutable board snapshots.",
     """
digraph G {
  rankdir=TB; nodesep=0.35; ranksep=0.45;
  node [shape=box style="rounded,filled" fontname="Noto Sans,Helvetica" fontsize=11 fillcolor="#eef3f8" color="#7f8c8d"];
  edge [fontname="Noto Sans,Helvetica" fontsize=9 color="#566573" fontcolor="#566573"];
  input [label="Input\\n(keyboard, pointer, touchpad)" arch="ARCH_UI_004,ARCH_UI_001" shape=oval fillcolor="#fdf2e9"];
  peers [label="Co-editing peers\\n(QUIC)" arch="ARCH_NET_001,ARCH_NET_003,ARCH_NET_004" shape=oval fillcolor="#fdf2e9"];
  agents [label="Agents and scripts\\n(MCP, tl, Python)" arch="ARCH_API_002,ARCH_API_003,ARCH_API_005,ARCH_API_006" shape=oval fillcolor="#fdf2e9"];
  subgraph cluster_ui { label="UI thread (1)"; style="rounded"; color="#3daee9"; fontname="Noto Sans,Helvetica"; fontsize=11;
    keymap [label="Key map and tools" arch="ARCH_UI_004,ARCH_UI_006"];
    editor [label="Editor state\\nselection, view, previews" arch="ARCH_UI_008,ARCH_UI_005,ARCH_UI_002"];
    draw [label="Draw frame\\ncached layers + overlays + chrome" arch="ARCH_UI_001,ARCH_REND_002,ARCH_REND_004"];
  }
  subgraph cluster_commit { label="Commit thread (1 per board)"; style="rounded"; color="#da4453"; fontname="Noto Sans,Helvetica"; fontsize=11;
    registry [label="Command registry\\ninvoke(id, params)" arch="ARCH_UI_003,ARCH_API_001"];
    session [label="Session::apply\\nthe only writer; undo" arch="ARCH_CORE_001"];
    publish [label="Publish snapshot\\n+ change set" arch="ARCH_CORE_008,ARCH_CORE_003"];
  }
  subgraph cluster_workers { label="Worker pool (N = thread limit, work-stealing)"; style="rounded"; color="#27ae60"; fontname="Noto Sans,Helvetica"; fontsize=11;
    sched [label="Job scheduler\\npriorities, supersession" arch="ARCH_CORE_004,ARCH_CORE_005"];
    conn [label="Connectivity" arch="ARCH_CONN_001"];
    drc [label="DRC" arch="ARCH_DRC_001"];
    zone [label="Zone fill" arch="ARCH_ZONE_001"];
    route [label="Route search" arch="ARCH_ROUTE_003,ARCH_ROUTE_002"];
    prep [label="Render prep" arch="ARCH_REND_002"];
    outs [label="Outputs" arch="ARCH_OUT_001"];
  }
  subgraph cluster_gpu { label="GPUs"; style="rounded"; color="#8e44ad"; fontname="Noto Sans,Helvetica"; fontsize=11;
    rgpu [label="Render GPU\\nframes first" arch="ARCH_REND_001,ARCH_REND_006"];
    cgpu [label="Compute GPUs\\ncandidates, rasters, grids" arch="ARCH_REND_006"];
  }
  present [label="Frame presented\\n(within 5 ms of input)" shape=oval fillcolor="#fdf2e9" arch="ARCH_CORE_010,ARCH_UI_001"];
  input -> keymap -> editor -> draw -> rgpu -> present;
  editor -> registry [label="command"];
  agents -> registry [label="command"];
  peers -> session [label="sequenced commits"];
  session -> peers [label="accepted"];
  registry -> session -> publish;
  publish -> editor [label="latest snapshot" style=dashed];
  publish -> sched [label="spawn jobs"];
  sched -> conn; sched -> drc; sched -> zone; sched -> route; sched -> prep; sched -> outs;
  drc -> cgpu [style=dotted]; zone -> cgpu [style=dotted]; conn -> cgpu [style=dotted]; route -> cgpu [style=dotted];
  conn -> session [label="results" style=dashed constraint=false];
}
"""),
    ("collab", "Co-editing",
     "Peer-to-peer with an authoritative host. Own edits apply at once (prediction); the host orders "
     "everyone's commits; presence travels on an unreliable channel.",
     """
digraph G {
  rankdir=LR; nodesep=0.4; ranksep=0.7;
  node [shape=box style="rounded,filled" fontname="Noto Sans,Helvetica" fontsize=11 fillcolor="#eef3f8" color="#7f8c8d"];
  edge [fontname="Noto Sans,Helvetica" fontsize=9 color="#566573" fontcolor="#566573"];
  subgraph cluster_a { label="Peer A"; style=rounded; color="#3daee9"; fontname="Noto Sans,Helvetica";
    aedit [label="Local edit\\napplied at once" arch="ARCH_NET_002"];
    apend [label="Pending commits\\n(prediction)" arch="ARCH_NET_002"];
    aundo [label="Own undo stack" arch="ARCH_CORE_001"];
    aderive [label="Derived data recomputed\\nlocally (DRC, fills)" arch="ARCH_CORE_003,ARCH_CORE_009"];
  }
  subgraph cluster_h { label="Host"; style=rounded; color="#da4453"; fontname="Noto Sans,Helvetica";
    seq [label="Sequencer\\nvalidate, number, apply" arch="ARCH_NET_001"];
    admit [label="Admission\\ninvitation, keys" arch="ARCH_NET_003"];
    snap [label="Snapshot + deltas\\nfor joins and rejoins" arch="ARCH_NET_005"];
    merge [label="Three-way merge\\noffline edits" arch="ARCH_IO_010"];
  }
  subgraph cluster_b { label="Peer B"; style=rounded; color="#27ae60"; fontname="Noto Sans,Helvetica";
    bapply [label="Apply accepted\\nin sequence order" arch="ARCH_NET_001"];
    bpres [label="Show A's pointer,\\nselection, route" arch="ARCH_NET_004"];
  }
  aedit -> apend;
  apend -> seq [label="Commit (reliable, ordered)"];
  seq -> apend [label="Accepted / Rejected\\n(reconcile)"];
  seq -> bapply [label="Accepted"];
  aedit -> bpres [label="presence (datagrams)" style=dashed];
  admit -> seq [style=dotted];
  snap -> bapply [label="join" style=dotted];
  merge -> seq [style=dotted label="rejoin"];
  apend -> aundo [style=dotted];
  bapply -> aderive [style=invis];
}
"""),
    ("gpu", "GPU compute and multiple GPUs",
     "The GPU proposes, the CPU confirms: results are identical whether a stage ran on a GPU, the "
     "CPU or lavapipe. The display GPU renders; the others compute.",
     """
digraph G {
  rankdir=TB; nodesep=0.45; ranksep=0.5;
  node [shape=box style="rounded,filled" fontname="Noto Sans,Helvetica" fontsize=11 fillcolor="#eef3f8" color="#7f8c8d"];
  edge [fontname="Noto Sans,Helvetica" fontsize=9 color="#566573" fontcolor="#566573"];
  snapshot [label="Board snapshot\\n+ dirty tiles" arch="ARCH_CORE_008,ARCH_GEOM_002"];
  dispatch [label="Calibrated dispatch\\nCPU or GPU per stage" arch="ARCH_REND_006,ARCH_CORE_004"];
  subgraph cluster_gpu { label="Compute GPUs (tiles split across devices)"; style=rounded; color="#8e44ad"; fontname="Noto Sans,Helvetica";
    broad [label="Broad phase\\npair candidates" arch="ARCH_REND_006,ARCH_DRC_001"];
    raster [label="Rasterise\\nfills, plots" arch="ARCH_REND_006,ARCH_ZONE_001,ARCH_OUT_005"];
    grids [label="Cost and distance grids\\nrouting, placement" arch="ARCH_REND_006,ARCH_ROUTE_003,ARCH_PLACE_002"];
  }
  subgraph cluster_cpu { label="CPU worker pool"; style=rounded; color="#27ae60"; fontname="Noto Sans,Helvetica";
    exact [label="Exact confirmation\\ninteger geometry" arch="ARCH_GEOM_001,ARCH_CORE_009"];
    bool [label="Polygon booleans\\nzone fill" arch="ARCH_ZONE_001"];
    merge [label="Merge in tile order\\n(deterministic)" arch="ARCH_CORE_009"];
  }
  result [label="Violations, fills,\\nconnectivity, routes" arch="ARCH_DRC_008,ARCH_CONN_001"];
  rgpu [label="Render GPU\\n(display; frames have priority)" arch="ARCH_REND_001,ARCH_REND_002"];
  bench [label="Bench: GPU on vs off,\\nidentity check in CI" arch="ARCH_CORE_010"];
  snapshot -> dispatch;
  dispatch -> broad; dispatch -> raster; dispatch -> grids;
  dispatch -> exact [label="small boards" style=dashed];
  broad -> exact [label="candidates"]; raster -> bool; grids -> exact;
  exact -> merge; bool -> merge; merge -> result;
  result -> rgpu [label="overlays"];
  bench -> dispatch [style=dotted];
}
"""),
]


def render_dot(src):
    """Lay out with dot; return SVG plus {svg node id: [arch ids]}."""
    nodes = {}
    for m in re.finditer(r'^\s*(\w+)\s*\[([^\]]*)\]', src, re.M):
        a = re.search(r'arch="([^"]*)"', m.group(2))
        if a:
            nodes[m.group(1)] = a.group(1).split(",")
    clean = re.sub(r'\s*arch="[^"]*"', "", src)
    # Give each node an SVG id so the page can find it.
    clean = re.sub(r'^(\s*)(\w+)(\s*)\[', lambda m: f'{m.group(1)}{m.group(2)}{m.group(3)}[id="n_{m.group(2)}" '
                   if m.group(2) in nodes else m.group(0), clean, flags=re.M)
    svg = subprocess.run(["dot", "-Tsvg"], input=clean, capture_output=True, text=True, check=True).stdout
    svg = svg[svg.index("<svg"):]
    # Scale down to fit the pane, never up beyond the natural size.
    svg = re.sub(r'<svg width="([^"]*)" height="[^"]*"', lambda m: f'<svg class="flow" style="width:100%;max-width:{float(m.group(1)[:-2]) * 1.25:.0f}px"', svg, count=1)
    return svg, nodes


def main():
    out = Path(sys.argv[1])
    reqs = requirements()
    its, pages = items()
    diagrams = []
    for key, title, caption, src in DIAGRAMS:
        svg, nodes = render_dot(src)
        missing = [a for v in nodes.values() for a in v if a not in its]
        if missing:
            sys.exit(f"diagram {key}: unknown items {missing}")
        diagrams.append({"key": key, "title": title, "caption": caption, "svg": svg, "nodes": nodes})
    data = {"reqs": reqs, "items": its, "pages": pages, "layers": LAYERS, "areas": AREA_NAMES,
            "reqHtml": REQ_HTML, "diagrams": [{k: d[k] for k in ("key", "title", "caption", "nodes")} for d in diagrams]}
    svgs = "\n".join(f'<div class="view" id="v_{d["key"]}"><p class="cap">{html.escape(d["caption"])}</p>'
                     f'<div class="flowwrap">{d["svg"]}</div></div>' for d in diagrams)
    tabs = "".join(f'<button data-v="{d["key"]}">{html.escape(d["title"])}</button>' for d in diagrams)
    page = TEMPLATE.replace("/*DATA*/", json.dumps(data, separators=(",", ":"))) \
                   .replace("<!--SVGS-->", svgs).replace("<!--TABS-->", tabs)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(page)
    print(f"explorer: {len(its)} items, {len(reqs)} requirements, {len(diagrams)} flow diagrams -> {out}")


TEMPLATE = r"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<title>ticad architecture explorer</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>
:root { --bg:#fcfcfc; --fg:#232629; --mut:#6e7175; --line:#d1d5d9; --acc:#3daee9; --sel:#ffd54f;
        --exists:#a5d6a7; --partial:#ffe082; --new:#e0e0e0; }
* { box-sizing:border-box; }
body { margin:0; font:13px/1.4 "Noto Sans",system-ui,sans-serif; color:var(--fg); background:var(--bg);
       display:grid; grid-template-rows:auto 1fr; grid-template-columns:1fr 380px; height:100vh; }
header { grid-column:1/3; display:flex; gap:12px; align-items:center; padding:6px 10px; border-bottom:1px solid var(--line);
         flex-wrap:wrap; }
header h1 { font-size:15px; margin:0 8px 0 0; }
header a { color:var(--acc); }
.tabs button { border:1px solid var(--line); background:#fff; padding:4px 10px; cursor:pointer; border-radius:3px; }
.tabs button.on { background:var(--acc); color:#fff; border-color:var(--acc); }
#q { width:300px; padding:4px 6px; border:1px solid var(--line); border-radius:3px; }
.legend span { display:inline-block; padding:1px 6px; margin-right:4px; border-radius:3px; border:1px solid #9aa; font-size:11px; }
main { overflow:auto; position:relative; }
aside { border-left:1px solid var(--line); overflow:auto; padding:10px 12px; }
aside h2 { font-size:15px; margin:0 0 4px; } aside h3 { font-size:12px; margin:12px 0 4px; color:var(--mut); text-transform:uppercase; }
aside .meta { color:var(--mut); margin-bottom:6px; } aside ul { padding-left:16px; margin:2px 0; }
aside li { margin:2px 0; } aside a { color:#1d6fa5; text-decoration:none; } aside a:hover { text-decoration:underline; }
.st { font-size:11px; padding:0 5px; border-radius:3px; } .st.exists{background:var(--exists)} .st.partial{background:var(--partial)} .st.new{background:var(--new)}
.view { display:none; padding:10px; } .view.on { display:block; }
.cap { color:var(--mut); margin:0 0 8px; max-width:900px; }
.layer { border:1px solid var(--line); border-radius:6px; margin:0 0 10px; padding:6px 8px 8px; background:#fff; }
.layer > .lt { font-weight:600; color:var(--mut); font-size:11px; text-transform:uppercase; margin-bottom:4px; }
.groups { display:flex; flex-wrap:wrap; gap:8px; }
.group { border:1px dashed #b8bec4; border-radius:5px; padding:4px 6px 6px; flex:1 1 220px; }
.group > .gt { font-size:11px; color:var(--mut); margin-bottom:4px; } .group > .gt a { color:inherit; }
.its { display:flex; flex-wrap:wrap; gap:4px; }
.it { border:1px solid #9aa3ab; border-radius:4px; padding:3px 6px; cursor:pointer; font-size:12px; max-width:230px; position:relative; }
.it.exists{background:var(--exists)} .it.partial{background:var(--partial)} .it.new{background:var(--new)}
.it .n { font-size:10px; color:#555; margin-left:4px; }
.it.sel { outline:3px solid #e67e22; } .it.out { outline:2px solid #1d6fa5; } .it.in { outline:2px dashed #8e44ad; }
.it.hit { box-shadow:0 0 0 3px var(--sel); } .dim .it:not(.hit):not(.sel) { opacity:.25; }
svg#wires { position:absolute; left:0; top:0; pointer-events:none; }
.flowwrap svg { height:auto; } .flow g.node { cursor:pointer; }
.flow g.node.sel > path, .flow g.node.sel > polygon, .flow g.node.sel > ellipse { stroke:#e67e22; stroke-width:3; }
.flow g.node.hit > path, .flow g.node.hit > polygon, .flow g.node.hit > ellipse { fill:#fff3c4; }
table.cov { border-collapse:collapse; } table.cov td, table.cov th { border:1px solid var(--line); padding:3px 8px; text-align:left; }
.bar { height:10px; background:var(--acc); display:inline-block; vertical-align:middle; }
.req { margin:3px 0; } .req .s { color:#444; display:block; font-size:12px; }
</style></head><body>
<header>
  <h1>ticad architecture</h1>
  <div class="tabs"><button data-v="layers" class="on">Layer map</button><!--TABS--><button data-v="cov">Coverage</button></div>
  <input id="q" placeholder="Search requirements or items (e.g. REQ_UI_281, zone, undo)">
  <span class="legend"><span style="background:var(--exists)">exists</span><span style="background:var(--partial)">partial</span><span style="background:var(--new)">new</span></span>
  <a href="index.html">documentation</a>
</header>
<main id="main">
  <div class="view on" id="v_layers"><p class="cap">Every architecture item, by layer; dependencies point downwards. The number on an item is how many requirements it satisfies. Click an item: its requirements appear on the right, solid blue outlines mark items it uses and dashed purple outlines items that use it. Search highlights the items that satisfy matching requirements.</p><div id="layers"></div></div>
  <!--SVGS-->
  <div class="view" id="v_cov"><p class="cap">Every requirement is satisfied by at least one item (checked in CI by scripts/arch_coverage.py). Click an area to list its requirements.</p><div id="cov"></div></div>
  <svg id="wires"></svg>
</main>
<aside id="side"><h2>Select an item</h2><p class="meta">Click a box in any view, or search.</p></aside>
<script>
const D = /*DATA*/;
const $ = (s, e=document) => e.querySelector(s), $$ = (s, e=document) => [...e.querySelectorAll(s)];
const esc = s => String(s).replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));
const reqLink = r => `${D.reqHtml}/${r.split('_')[1].toLowerCase()}.html#${r}`;
const itemLink = i => `items/${D.items[i].page}.html#${i}`;
const satisfiedBy = {}; for (const [i, it] of Object.entries(D.items)) for (const r of it.r) (satisfiedBy[r] ||= []).push(i);
const usedBy = {}; for (const [i, it] of Object.entries(D.items)) for (const t of it.refs) (usedBy[t] ||= []).push(i);

// Layer map
const L = $('#layers');
for (const [title, pages] of D.layers) {
  const lay = document.createElement('div'); lay.className = 'layer';
  lay.innerHTML = `<div class="lt">${esc(title)}</div><div class="groups"></div>`;
  for (const p of pages) {
    const g = document.createElement('div'); g.className = 'group';
    g.innerHTML = `<div class="gt"><a href="items/${p}.html">${esc(D.pages[p])}</a></div><div class="its"></div>`;
    for (const [i, it] of Object.entries(D.items)) if (it.page === p) {
      const b = document.createElement('div'); b.className = `it ${it.st}`; b.dataset.id = i; b.title = `${i}: ${it.resp}`;
      b.innerHTML = `${esc(it.t)}<span class="n">${it.r.length}</span>`;
      b.onclick = () => selectItem(i); $('.its', g).appendChild(b);
    }
    $('.groups', lay).appendChild(g);
  }
  L.appendChild(lay);
}

function itemHTML(i) {
  const it = D.items[i], by = {};
  for (const r of it.r) (by[D.reqs[r]?.a || '?'] ||= []).push(r);
  let h = `<h2>${esc(it.t)}</h2><div class="meta"><a href="${itemLink(i)}">${i}</a> · <span class="st ${it.st}">${it.st}</span> · ${esc(it.cr)}</div><p>${esc(it.resp)}</p>`;
  h += `<h3>Satisfies ${it.r.length} requirement${it.r.length == 1 ? '' : 's'}</h3>`;
  for (const [a, rs] of Object.entries(by)) {
    h += `<div><b>${esc(D.areas[a] || a)}</b><ul>` + rs.map(r => `<li class="req"><a href="${reqLink(r)}">${r}</a> ${esc(D.reqs[r]?.t || '')}<span class="s">${esc(D.reqs[r]?.s || '')}</span></li>`).join('') + '</ul></div>';
  }
  const lst = (ids) => '<ul>' + ids.map(x => `<li><a href="#" data-i="${x}">${x}</a> ${esc(D.items[x].t)}</li>`).join('') + '</ul>';
  if (it.refs.length) h += `<h3>Uses</h3>` + lst(it.refs);
  if ((usedBy[i] || []).length) h += `<h3>Used by</h3>` + lst(usedBy[i]);
  return h;
}
function bindSide() { $$('#side a[data-i]').forEach(a => a.onclick = e => { e.preventDefault(); selectItem(a.dataset.i); }); }

function selectItem(i) {
  $$('.it').forEach(b => b.classList.remove('sel', 'out', 'in'));
  const me = $(`.it[data-id="${i}"]`); if (me) me.classList.add('sel');
  for (const t of D.items[i].refs) $(`.it[data-id="${t}"]`)?.classList.add('out');
  for (const t of usedBy[i] || []) $(`.it[data-id="${t}"]`)?.classList.add('in');
  $('#side').innerHTML = itemHTML(i); bindSide(); drawWires(i);
}

// Lines from the selected item to the items it uses (solid) and that use it (dashed).
function drawWires(i) {
  const W = $('#wires'), M = $('#main'); W.innerHTML = '';
  if (!$('#v_layers').classList.contains('on') || !i) return;
  W.setAttribute('width', M.scrollWidth); W.setAttribute('height', M.scrollHeight);
  const mr = M.getBoundingClientRect(), c = id => { const b = $(`.it[data-id="${id}"]`); if (!b) return null; const r = b.getBoundingClientRect();
    return [r.left - mr.left + M.scrollLeft + r.width / 2, r.top - mr.top + M.scrollTop + r.height / 2]; };
  const a = c(i); if (!a) return;
  const line = (b, col, dash) => { if (!b) return; const p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    const my = (a[1] + b[1]) / 2; p.setAttribute('d', `M${a[0]},${a[1]} C${a[0]},${my} ${b[0]},${my} ${b[0]},${b[1]}`);
    p.setAttribute('stroke', col); p.setAttribute('fill', 'none'); p.setAttribute('stroke-width', '1.5'); p.setAttribute('opacity', '.7');
    if (dash) p.setAttribute('stroke-dasharray', '5,4'); W.appendChild(p); };
  for (const t of D.items[i].refs) line(c(t), '#1d6fa5');
  for (const t of usedBy[i] || []) line(c(t), '#8e44ad', true);
}
let current = null;
const _sel = selectItem; selectItem = i => { current = i; _sel(i); };
window.addEventListener('resize', () => drawWires(current));

// Flow diagrams: a node stands for one or more items.
for (const d of D.diagrams) for (const [n, ids] of Object.entries(d.nodes)) {
  const g = $(`#v_${d.key} g#n_${n}`); if (!g) continue;
  g.dataset.items = ids.join(',');
  g.onclick = () => {
    $$(`#v_${d.key} g.node`).forEach(x => x.classList.remove('sel')); g.classList.add('sel');
    const lbl = $$('text', g).map(t => t.textContent).join(' ');
    let h = `<h2>${esc(lbl)}</h2><p class="meta">${d.title}: stands for ${ids.length} item${ids.length > 1 ? 's' : ''}</p>`;
    for (const i of ids) h += `<div style="border-top:1px solid var(--line);margin-top:8px;padding-top:6px">${itemHTML(i)}</div>`;
    $('#side').innerHTML = h; bindSide();
  };
}

// Coverage
(function () {
  const per = {};
  for (const [r, q] of Object.entries(D.reqs)) { const p = per[q.a] ||= { n: 0, c: 0 }; p.n++; if (satisfiedBy[r]) p.c++; }
  let h = '<table class="cov"><tr><th>Area</th><th>Requirements</th><th>Covered</th><th></th></tr>';
  for (const [a, p] of Object.entries(per)) h += `<tr><td><a href="#" data-a="${a}">${esc(D.areas[a] || a)} (${a})</a></td><td>${p.n}</td><td>${p.c}</td><td><span class="bar" style="width:${p.n / 2}px"></span></td></tr>`;
  $('#cov').innerHTML = h + '</table><div id="covlist"></div>';
  $$('#cov a[data-a]').forEach(x => x.onclick = e => { e.preventDefault(); const a = x.dataset.a;
    $('#covlist').innerHTML = `<h3>${esc(D.areas[a])}</h3><ul>` + Object.entries(D.reqs).filter(([r, q]) => q.a === a).map(([r, q]) =>
      `<li class="req"><a href="${reqLink(r)}">${r}</a> ${esc(q.t)} → ` + (satisfiedBy[r] || []).map(i => `<a href="#" data-i="${i}">${esc(D.items[i].t)}</a>`).join(', ') + '</li>').join('') + '</ul>';
    $$('#covlist a[data-i]').forEach(y => y.onclick = ev => { ev.preventDefault(); show('layers'); selectItem(y.dataset.i); $(`.it[data-id="${y.dataset.i}"]`)?.scrollIntoView({ block: 'center' }); });
  });
})();

// Tabs
function show(v) { $$('.tabs button').forEach(b => b.classList.toggle('on', b.dataset.v === v)); $$('.view').forEach(x => x.classList.toggle('on', x.id === 'v_' + v)); drawWires(v === 'layers' ? current : null); }
$$('.tabs button').forEach(b => b.onclick = () => show(b.dataset.v));

// Search: highlight items that satisfy matching requirements, or whose title/ID matches.
$('#q').oninput = e => {
  const q = e.target.value.trim().toLowerCase(); const hit = new Set();
  if (q.length >= 2) {
    for (const [r, x] of Object.entries(D.reqs)) if (r.toLowerCase().includes(q) || (x.t || '').toLowerCase().includes(q) || (x.s || '').toLowerCase().includes(q)) (satisfiedBy[r] || []).forEach(i => hit.add(i));
    for (const [i, it] of Object.entries(D.items)) if (i.toLowerCase().includes(q) || it.t.toLowerCase().includes(q)) hit.add(i);
  }
  $$('.it').forEach(b => b.classList.toggle('hit', hit.has(b.dataset.id)));
  $('#layers').classList.toggle('dim', hit.size > 0);
  $$('g.node[data-items]').forEach(g => g.classList.toggle('hit', g.dataset.items.split(',').some(i => hit.has(i))));
  if (q.length >= 2 && /^req_[a-z]+_\d+$/.test(q) && D.reqs[q.toUpperCase()]) {
    const r = q.toUpperCase(), x = D.reqs[r];
    $('#side').innerHTML = `<h2>${esc(x.t)}</h2><div class="meta"><a href="${reqLink(r)}">${r}</a></div><p>${esc(x.s)}</p><h3>Satisfied by</h3><ul>` +
      (satisfiedBy[r] || []).map(i => `<li><a href="#" data-i="${i}">${i}</a> ${esc(D.items[i].t)}</li>`).join('') + '</ul>'; bindSide();
  }
};
const h = location.hash.slice(1); if (h === 'cov' || D.diagrams.some(d => d.key === h)) show(h); else if (D.items[h]) selectItem(h); else if (D.reqs[h]) { $('#q').value = h; $('#q').oninput({ target: $('#q') }); }
</script></body></html>
"""

if __name__ == "__main__":
    main()
