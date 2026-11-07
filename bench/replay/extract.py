import json, re, sys
src, dst = sys.argv[1], sys.argv[2]
calls = []
for line in open(src):
    try: d = json.loads(line)
    except Exception: continue
    m = d.get("message", {}); c = m.get("content")
    if m.get("role") != "assistant" or not isinstance(c, list): continue
    for b in c:
        if b.get("type") != "tool_use": continue
        cmd = b.get("input", {}).get("command", "")
        if "ticad send" not in cmd: continue
        h = re.search(r"<<'?(\w+)'?\n(.*?)\n\1\s*$", cmd, re.S)
        if h:
            calls.append(h.group(2)); continue
        p = re.search(r"printf\s+'((?:[^'\\]|\\.)*)'\s*\|", cmd)
        if p:
            calls.append(p.group(1).encode().decode("unicode_escape")); continue
        print("UNPARSED:", cmd[:120], file=sys.stderr)
with open(dst, "w") as f:
    for t in calls:
        f.write("#@@CALL\n" + t.rstrip("\n") + "\n")
print(len(calls), "calls")
