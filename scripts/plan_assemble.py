#!/usr/bin/env python3
"""Assemble docs/plan/PLAN.md from head.md, the stage parts and an allocation appendix.

Usage: plan_assemble.py [--html OUT.html]
With --html, also render the plan to HTML (needs the `markdown` package, as in .venv-docs).
"""
import collections
import csv
import re
import sys
from pathlib import Path

R = Path(__file__).resolve().parent.parent / "docs/plan"
PARTS = ["stage1", "stage2a", "stage2b", "stage3", "stage4", "stage5"]


def main():
    tasks_by_req = collections.defaultdict(list)
    for p in PARTS:
        cur = None
        for line in (R / "stages" / f"{p}.md").read_text().splitlines():
            m = re.match(r"^#### (T\d\.\d{3}) ", line)
            if m:
                cur = m.group(1)
            elif cur and line.startswith("- Requirements:"):
                for r in re.findall(r"REQ_[A-Z]+_\d{3}", line):
                    tasks_by_req[r].append(cur)
    rows = list(csv.DictReader(open(R / "stages.csv")))
    app = ["## Appendix: requirement allocation", "",
           "Every requirement, its stage and the tasks that deliver it. Statements are in",
           "`docs/requirements/source/`; the allocation is `docs/plan/stages.csv`.", ""]
    for st in range(1, 6):
        app += [f"### Stage {st} requirements", "", "| Requirement | Title | Tasks |", "|---|---|---|"]
        app += [f"| {r['requirement']} | {r['title']} | {', '.join(tasks_by_req[r['requirement']])} |"
                for r in rows if int(r["stage"]) == st]
        app.append("")
    body = [(R / "head.md").read_text().rstrip(), ""]
    body += [(R / "stages" / f"{p}.md").read_text().rstrip() + "\n" for p in PARTS]
    text = "\n".join(body + app) + "\n"
    (R / "PLAN.md").write_text(text)
    print(f"PLAN.md: {text.count(chr(10))} lines")
    if sys.argv[1:2] == ["--html"]:
        import markdown
        toc = [f'<li class="l{len(m.group(1))}"><a href="#h{i}">{m.group(2)}</a></li>'
               for i, m in enumerate(re.finditer(r"^(##|###) (.+)$", text, re.M))]
        n = iter(range(10**6))
        anchored = re.sub(r"^(##|###) (.+)$", lambda m: f'{m.group(0)} {{#h{next(n)}}}', text, flags=re.M)
        html = markdown.markdown(anchored, extensions=["tables", "fenced_code", "attr_list"])
        html = re.sub(r"(REQ_[A-Z]+_\d{3})",
                      lambda m: f'<a href="../requirements/_build/html/areas/{m.group(1).split("_")[1].lower()}.html#{m.group(1)}">{m.group(1)}</a>', html)
        html = re.sub(r"<h4>(T\d\.\d{3})", r'<h4 id="\1">\1', html)
        html = re.sub(r"(?<![\w#\">])(T\d\.\d{3})(?![\w<])", r'<a href="#\1">\1</a>', html)
        page = f"""<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>ticad project plan</title>
<style>body{{font:14px/1.5 "Noto Sans",system-ui,sans-serif;margin:0;display:grid;grid-template-columns:300px 1fr}}
nav{{height:100vh;overflow:auto;position:sticky;top:0;border-right:1px solid #ddd;padding:8px;font-size:12px}}
nav ul{{list-style:none;padding:0;margin:0}} nav .l3{{padding-left:12px}} main{{padding:0 24px;max-width:1100px}}
h4{{background:#eef3f8;padding:4px 8px;border-radius:4px;margin:18px 0 4px}} table{{border-collapse:collapse}}
td,th{{border:1px solid #ddd;padding:2px 6px;vertical-align:top}} pre{{background:#f6f6f6;padding:8px}}
a{{color:#1d6fa5;text-decoration:none}}</style></head>
<body><nav><ul>{''.join(toc)}</ul></nav><main>{html}</main></body></html>"""
        Path(sys.argv[2]).write_text(page)
        print(f"html: {sys.argv[2]}")


if __name__ == "__main__":
    main()
