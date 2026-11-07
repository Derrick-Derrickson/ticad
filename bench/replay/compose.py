import csv, os, subprocess, sys, textwrap
from PIL import Image, ImageChops, ImageDraw, ImageFont
F = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"; FM = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"
font_t, font, font_s = ImageFont.truetype(F, 30), ImageFont.truetype(FM, 22), ImageFont.truetype(F, 19)
def frames(name):
    rows = list(csv.DictReader(open(f"{name}/frames.tsv"), delimiter="\t"))
    return rows, int(rows[-1]["call"])
def highlight(img, base):
    # Dim everything unchanged since the start so new copper stands out.
    diff = ImageChops.difference(img, base).convert("L").point(lambda v: 255 if v > 24 else 0)
    dim = Image.blend(img, Image.new("RGB", img.size, (8, 10, 20)), 0.62)
    return Image.composite(img, dim, diff)
def panel(name, title, colour, i, rows, ncalls, base, W=1149, H_IMG=None):
    r = rows[i]; img = Image.open(f"{name}/{int(r['frame']):05d}.png").convert("RGB")
    img = highlight(img, base)
    cap = 150; out = Image.new("RGB", (img.width, img.height + cap), (14, 16, 26)); out.paste(img, (0, cap))
    d = ImageDraw.Draw(out)
    d.text((18, 12), title, font=font_t, fill=colour)
    rej = sum(1 for x in rows[:i + 1] if x["outcome"].startswith("REJECT"))
    d.text((18, 56), f"tool call {r['call']}/{ncalls}   lines run {i}/{len(rows)-1}   rejections {rej}", font=font_s, fill=(200, 205, 220))
    o = r["outcome"]; line = r["line"] or "(start)"
    col = (255, 110, 110) if o.startswith("REJECT") else (130, 220, 150) if o == "ok" else (150, 190, 255)
    tag = "REJECTED" if o.startswith("REJECT") else o
    d.text((18, 88), f"> {line}"[:70], font=font, fill=(235, 235, 240))
    d.text((18, 118), (tag + ("  " + o[7:] if o.startswith("REJECT") else ""))[:95], font=font_s, fill=col)
    return out
def write_video(paths, out, fps):
    lst = out + ".txt"
    with open(lst, "w") as f:
        for p, dur in paths: f.write(f"file '{p}'\nduration {dur}\n")
        f.write(f"file '{paths[-1][0]}'\n")
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", lst, "-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2,format=yuv420p", "-c:v", "libx264", "-r", str(fps), "-crf", "20", out], check=True)
os.makedirs("out", exist_ok=True)
spec = {"tl": ("tl: batched scripts (claude-opus-5-5)", (120, 200, 255)), "tools": ("tools: one action per call (claude-opus-5-5)", (255, 190, 110))}
data = {}
for name, (title, col) in spec.items():
    rows, n = frames(name); base = Image.open(f"{name}/00000.png").convert("RGB"); data[name] = (rows, n, base)
    os.makedirs(f"out/{name}", exist_ok=True); paths = []
    for i in range(len(rows)):
        p = os.path.abspath(f"out/{name}/{i:05d}.png"); panel(name, title, col, i, rows, n, base).save(p)
        paths.append((p, 1.2 if rows[i]["outcome"].startswith("REJECT") else 0.6))
    paths[-1] = (paths[-1][0], 3.0)
    write_video(paths, f"out/replay-{name}.mp4", 25)
# Side by side, advancing one tool call at a time: tl finishes after its 11th call.
os.makedirs("out/sbs", exist_ok=True); paths = []
last = lambda rows, k: max(i for i, r in enumerate(rows) if int(r["call"]) <= k)
ncalls = max(d[1] for d in data.values())
for k in range(ncalls + 1):
    ims = []
    for name, (title, col) in spec.items():
        rows, n, base = data[name]; ims.append(panel(name, title, col, last(rows, k), rows, n, base))
    W = sum(i.width for i in ims) + 12; H = max(i.height for i in ims)
    sbs = Image.new("RGB", (W, H), (0, 0, 0)); x = 0
    for im in ims: sbs.paste(im, (x, 0)); x += im.width + 12
    p = os.path.abspath(f"out/sbs/{k:05d}.png"); sbs.save(p); paths.append((p, 0.35))
paths[-1] = (paths[-1][0], 3.0)
write_video(paths, "out/replay-side-by-side.mp4", 25)
print("ok")
