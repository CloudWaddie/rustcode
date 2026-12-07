#!/usr/bin/env python3
"""Capture synchronized VS Code/rust-code comparison screenshots.

Requires an X11 desktop, xdotool, ImageMagick import, and both applications
open on the same workspace. This script intentionally drives the real UIs rather
than mocking states; output images are inputs for update_gallery.py.
"""
import os, re, subprocess, sys, time
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "docs" / "gallery"
RAW = OUT / "raw"
DISPLAY = os.environ.get("DISPLAY", ":0")
REF_WINDOW = os.environ.get("VSCODE_REFERENCE_WINDOW")
CLONE_WINDOW = os.environ.get("RUST_CODE_WINDOW")

FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
FONT_BOLD = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"


def sh(args, check=True):
    return subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, check=check)


def wmctrl_windows():
    out = sh(["wmctrl", "-l", "-p"], check=False).stdout
    rows = []
    for line in out.splitlines():
        parts = line.split(None, 4)
        if len(parts) >= 5 and "Visual Studio Code" in parts[4]:
            rows.append((parts[0], parts[2], parts[4]))
    return rows


def cmdline(pid):
    try:
        return Path(f"/proc/{pid}/cmdline").read_bytes().replace(b"\0", b" ").decode(errors="ignore")
    except Exception:
        return ""


def detect_windows():
    ref = clone = None
    for wid, pid, _title in wmctrl_windows():
        cmd = cmdline(pid)
        if "vscode-reference-bin/VSCode-linux-x64" in cmd and ref is None:
            ref = wid
        if "rust-code" in cmd and clone is None:
            clone = wid
    return REF_WINDOW or ref, CLONE_WINDOW or clone


def geometry(wid):
    out = sh(["xdotool", "getwindowgeometry", "--shell", wid]).stdout
    values = dict(line.split("=", 1) for line in out.splitlines() if "=" in line)
    return int(values.get("X", 0)), int(values.get("Y", 0)), int(values.get("WIDTH", 1440)), int(values.get("HEIGHT", 900))


def activate(wid):
    subprocess.run(["xdotool", "windowactivate", wid], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.12)


def perform(wid, actions):
    x0, y0, _, _ = geometry(wid)
    for action in actions:
        activate(wid)
        kind, value = action[0], action[1]
        if kind == "key":
            subprocess.run(["xdotool", "key", value], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(0.14)
        elif kind == "keys":
            for key in value:
                subprocess.run(["xdotool", "key", key], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                time.sleep(0.13)
        elif kind == "type":
            subprocess.run(["xdotool", "type", "--delay", "18", value], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(0.18)
        elif kind == "click":
            rx, ry = value
            subprocess.run(["xdotool", "mousemove", str(x0 + rx), str(y0 + ry), "click", "1"], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(0.18)
        elif kind == "mousemove":
            rx, ry = value
            subprocess.run(["xdotool", "mousemove", str(x0 + rx), str(y0 + ry)], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(0.18)
        elif kind == "rightclick":
            rx, ry = value
            subprocess.run(["xdotool", "mousemove", str(x0 + rx), str(y0 + ry), "click", "3"], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(0.18)
        elif kind == "sleep":
            time.sleep(float(value))


def capture(wid, path):
    activate(wid)
    time.sleep(0.18)
    subprocess.run(["timeout", "6s", "import", "-display", DISPLAY, "-window", wid, str(path)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def panel_open(wid):
    probe = Path("/tmp/gallery-panel-probe.png")
    capture(wid, probe)
    if not probe.exists():
        return False
    im = Image.open(probe).convert("RGB")
    w, h = im.size
    samples = []
    for fx in (0.45, 0.55, 0.65):
        x, y = int(w * fx), int(h * 0.945)
        r, g, b = im.getpixel((x, y))
        samples.append((r + g + b) / 3)
    return sorted(samples)[1] > 21.5


def capture_active(path):
    wid = ""
    listing = subprocess.run(["wmctrl", "-l"], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.PIPE, text=True).stdout
    for line in reversed(listing.strip().splitlines()):
        parts = line.split(None, 3)
        if len(parts) == 4 and any(name in parts[3] for name in ("Open File", "Save File", "Select Folder")):
            wid = parts[0]
            break
    if not wid:
        out = subprocess.run(["xdotool", "getactivewindow"], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.PIPE, text=True)
        wid = out.stdout.strip()
    if wid:
        subprocess.run(["wmctrl", "-i", "-a", wid], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(0.4)
        subprocess.run(["wmctrl", "-i", "-r", wid, "-b", "remove,fullscreen,maximized_vert,maximized_horz"], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(0.4)
        subprocess.run(["wmctrl", "-i", "-r", wid, "-e", "0,560,510,1440,900"], env={**os.environ, "DISPLAY": DISPLAY}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1.2)
        subprocess.run(["timeout", "6s", "import", "-display", DISPLAY, "-window", wid, str(path)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


DIALOG_SLUGS = {"file-picker", "save-dialog"}


SAMPLE_REPO = Path(os.environ.get("GALLERY_SAMPLE_REPO", "/home/ubuntu/repos/vscode-clone-sample"))


def git(*args):
    return subprocess.run(["git", *args], cwd=SAMPLE_REPO, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)


def prepare_capture_state(slug):
    if not (slug.startswith("git-") or slug == "diff-editor"):
        return
    subprocess.run(["git", "checkout", "master"], cwd=SAMPLE_REPO, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["git", "reset", "--hard", "origin/master"], cwd=SAMPLE_REPO, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    target = SAMPLE_REPO / "sample.rs"
    original = subprocess.check_output(["git", "show", "HEAD:sample.rs"], cwd=SAMPLE_REPO, text=True)
    if slug in {"git-dirty", "git-staged", "git-ahead", "git-pull-available", "git-merge-conflict", "diff-editor"}:
        target.write_text(original + "\n// gallery change\n")
    if slug in {"git-staged", "git-ahead"}:
        git("add", "sample.rs")
    if slug == "git-ahead":
        env = {**os.environ, "GIT_AUTHOR_NAME": "Gallery", "GIT_AUTHOR_EMAIL": "gallery@example.com", "GIT_COMMITTER_NAME": "Gallery", "GIT_COMMITTER_EMAIL": "gallery@example.com"}
        subprocess.run(["git", "commit", "-m", "gallery ahead commit"], cwd=SAMPLE_REPO, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if slug in {"git-pull-available", "git-merge-conflict"}:
        remote_tmp = Path("/tmp/gallery-remote-work")
        subprocess.run(["rm", "-rf", str(remote_tmp)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["git", "clone", "/tmp/sample-remote.git", str(remote_tmp)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if (remote_tmp / "sample.rs").exists():
            with (remote_tmp / "sample.rs").open("a") as handle:
                handle.write("\n// remote gallery change\n")
            env = {**os.environ, "GIT_AUTHOR_NAME": "Gallery", "GIT_AUTHOR_EMAIL": "gallery@example.com", "GIT_COMMITTER_NAME": "Gallery", "GIT_COMMITTER_EMAIL": "gallery@example.com"}
            subprocess.run(["git", "commit", "-am", "remote gallery change"], cwd=remote_tmp, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            subprocess.run(["git", "push"], cwd=remote_tmp, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        git("fetch", "origin")
    if slug == "git-merge-conflict":
        env = {**os.environ, "GIT_AUTHOR_NAME": "Gallery", "GIT_AUTHOR_EMAIL": "gallery@example.com", "GIT_COMMITTER_NAME": "Gallery", "GIT_COMMITTER_EMAIL": "gallery@example.com"}
        subprocess.run(["git", "commit", "-am", "local conflicting change"], cwd=SAMPLE_REPO, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["git", "merge", "origin/master"], cwd=SAMPLE_REPO, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.8)


def cleanup_capture_state(slug):
    if not slug.startswith("git-"):
        return
    subprocess.run(["git", "merge", "--abort"], cwd=SAMPLE_REPO, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    # Restore the shared remote first so origin/master is back at its base commit.
    if slug in {"git-pull-available", "git-merge-conflict"}:
        remote_tmp = Path("/tmp/gallery-remote-work")
        subprocess.run(["git", "reset", "--hard", "HEAD~1"], cwd=remote_tmp, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["git", "push", "--force"], cwd=remote_tmp, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        git("fetch", "origin", "--prune")
        subprocess.run(["git", "reset", "--hard", "71f03e7"], cwd=remote_tmp, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["git", "reset", "--hard", "origin/master"], cwd=SAMPLE_REPO, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.5)


def font(size, bold=False):
    return ImageFont.truetype(FONT_BOLD if bold else FONT, size)


def compose(ref_img, clone_img, output, caption):
    scale_w, scale_h = 688, 430
    width, height = 1480, 542
    page = Image.new("RGB", (width, height), "#FFFFFF")
    draw = ImageDraw.Draw(page)
    label_font = font(14)
    title_font = font(20, True)
    draw.text((40, 24), caption, fill="#000000", font=title_font)
    x_positions = [40, 40 + scale_w + 24]
    for x, label, source in [(x_positions[0], "VS Code reference", ref_img), (x_positions[1], "rust-code", clone_img)]:
        y = 66
        draw.text((x, y), label, fill="#000000", font=label_font)
        y_img = y + 20 + 12
        img = Image.open(source).convert("RGB").resize((scale_w, scale_h), Image.Resampling.LANCZOS)
        page.paste(img, (x, y_img))
        draw.rectangle((x, y_img, x + scale_w - 1, y_img + scale_h - 1), outline=(0, 0, 0), width=1)
    page.save(output)


def open_file(name):
    return [("click", (700, 600)), ("key", "ctrl+p"), ("sleep", 0.6), ("type", name), ("sleep", 0.45), ("key", "Return"), ("sleep", 0.65)]

SCENARIOS = [
    ("welcome", "Welcome page and Copilot enrollment", [("key", "ctrl+shift+p"), ("type", "welcome"), ("key", "Return"), ("sleep", 1.0)]),
    ("markdown-editor", "Markdown typography and syntax", open_file("typography.md")),
    ("rust-editor", "Rust syntax and editor chrome", open_file("sample.rs")),
    ("python-editor", "Python syntax and editor chrome", open_file("test.py")),
    ("javascript-editor", "JavaScript syntax highlighting", open_file("sample.js")),
    ("json-editor", "JSON syntax highlighting", open_file("sample.json")),
    ("css-editor", "CSS syntax highlighting", open_file("sample.css")),
    ("quick-open", "Quick Open file picker", [("key", "ctrl+p"), ("sleep", 0.5)]),
    ("command-palette", "Command Palette commands", [("key", "ctrl+shift+p"), ("sleep", 0.5)]),
    ("find-widget", "Editor find widget", open_file("typography.md") + [("key", "ctrl+f"), ("sleep", 0.35)]),
    ("replace-widget", "Editor replace widget", open_file("typography.md") + [("key", "ctrl+h"), ("sleep", 0.35)]),
    ("settings-editor", "Settings editor", [("key", "ctrl+comma"), ("sleep", 0.8)]),
    ("keyboard-shortcuts", "Keyboard Shortcuts editor", [("keys", ("ctrl+k", "ctrl+s")), ("sleep", 0.8)]),
    ("explorer-sidebar", "Explorer sidebar", [("key", "ctrl+shift+e"), ("sleep", 0.5)]),
    ("search-sidebar", "Search sidebar", [("key", "ctrl+shift+f"), ("sleep", 0.5)]),
    ("source-control-sidebar", "Source Control sidebar", [("key", "ctrl+shift+g"), ("sleep", 0.5)]),
    ("git-clean", "Git clean source control state", [("key", "ctrl+shift+g"), ("sleep", 0.8)]),
    ("editor-context-menu", "Editor right-click context menu", open_file("sample.rs") + [("rightclick", (700, 300)), ("sleep", 0.7)]),
    ("diff-editor", "Side-by-side working tree diff", open_file("sample.rs") + [("key", "ctrl+shift+g"), ("sleep", 0.7), ("click", (150, 240)), ("sleep", 1.2)]),
    ("git-dirty", "Git dirty file state", [("key", "ctrl+shift+g"), ("sleep", 0.8)]),
    ("git-staged", "Git staged change state", [("key", "ctrl+shift+g"), ("sleep", 0.8)]),
    ("git-ahead", "Git ahead outgoing commit state", [("key", "ctrl+shift+g"), ("sleep", 0.8)]),
    ("git-pull-available", "Git pull available state", [("key", "ctrl+shift+g"), ("sleep", 0.8)]),
    ("git-merge-conflict", "Git merge conflict state", [("key", "ctrl+shift+g"), ("sleep", 0.8)]),
    ("extensions-sidebar", "Extensions sidebar", [("key", "ctrl+shift+x"), ("sleep", 0.5)]),
    ("terminal-panel", "Integrated terminal", [("key", "ctrl+shift+grave"), ("sleep", 0.9)]),
    ("problems-panel", "Problems panel", [("key", "ctrl+shift+m"), ("sleep", 0.6)]),
    ("output-panel", "Output panel", [("key", "ctrl+shift+u"), ("sleep", 0.6)]),
    ("debug-console", "Debug Console panel", [("key", "ctrl+shift+y"), ("sleep", 0.6)]),
    ("markdown-preview", "Markdown preview", open_file("typography.md") + [("key", "ctrl+shift+v"), ("sleep", 0.8)]),
    ("split-editor", "Split editor groups", open_file("sample.rs") + [("key", "ctrl+backslash"), ("sleep", 0.7)]),
    ("autocomplete", "IntelliSense completion popup", [("key", "ctrl+shift+e")] + open_file("sample.rs") + [("click", (470, 296)), ("key", "ctrl+space"), ("sleep", 0.8)]),
    ("file-menu", "File menu dropdown", [("click", (54, 18)), ("sleep", 0.4)]),
    ("edit-menu", "Edit menu dropdown", [("click", (95, 18)), ("sleep", 0.4)]),
    ("selection-menu", "Selection menu dropdown", [("click", (152, 18)), ("sleep", 0.4)]),
    ("view-menu", "View menu dropdown", [("click", (213, 18)), ("sleep", 0.4)]),
    ("go-menu", "Go menu dropdown", [("click", (253, 18)), ("sleep", 0.4)]),
    ("run-menu", "Run menu dropdown", [("click", (291, 18)), ("sleep", 0.4)]),
    ("editor-context-menu", "Editor context menu", open_file("sample.rs") + [("rightclick", (610, 210)), ("sleep", 0.45)]),
    ("language-menu", "Language mode selector", open_file("test.py") + [("click", (1320, 888)), ("sleep", 0.45)]),
    ("editor-selection", "Editor selection and line highlight", open_file("sample.rs") + [("click", (470, 296)), ("keys", ("shift+Down", "shift+Down")), ("sleep", 0.4)]),
    ("multi-cursor", "Multiple cursors and occurrence selection", open_file("sample.rs") + [("click", (470, 296)), ("keys", ("ctrl+d", "ctrl+d")), ("sleep", 0.4)]),
    ("hover-info", "Editor hover information", open_file("sample.rs") + [("mousemove", (500, 300)), ("sleep", 0.4), ("mousemove", (502, 300)), ("sleep", 0.4), ("mousemove", (500, 301)), ("sleep", 1.8)]),
    ("signature-help", "Signature help popup", open_file("sample.rs") + [("click", (470, 296)), ("key", "ctrl+shift+space"), ("sleep", 0.9)]),
    ("document-symbols", "Document symbol picker", open_file("sample.rs") + [("key", "ctrl+shift+o"), ("sleep", 0.55)]),
    ("workspace-symbols", "Workspace symbol picker", open_file("sample.rs") + [("key", "ctrl+t"), ("sleep", 0.55)]),
    ("rename-symbol", "Rename symbol input", open_file("sample.rs") + [("click", (470, 296)), ("key", "F2"), ("sleep", 0.55)]),
    ("references-peek", "References peek view", open_file("sample.rs") + [("click", (470, 296)), ("key", "shift+F12"), ("sleep", 1.0)]),
    ("definition-peek", "Definition peek view", open_file("sample.rs") + [("click", (470, 296)), ("key", "alt+F12"), ("sleep", 1.0)]),
    ("code-action", "Code action quick fix menu", open_file("sample.rs") + [("click", (470, 296)), ("key", "ctrl+period"), ("sleep", 0.75)]),
    ("tab-context-menu", "Editor tab context menu", open_file("sample.rs") + [("rightclick", (330, 52)), ("sleep", 0.45)]),
    ("explorer-context-menu", "Explorer file context menu", [("key", "ctrl+shift+e"), ("rightclick", (120, 216)), ("sleep", 0.45)]),
    ("command-center", "Command center open", [("click", (720, 18)), ("sleep", 0.5)]),
    ("notification-center", "Notification center", [("click", (1414, 885)), ("sleep", 0.5)]),
    ("indentation-menu", "Indentation status menu", open_file("sample.rs") + [("click", (1215, 885)), ("sleep", 0.45)]),
    ("encoding-menu", "Encoding status menu", open_file("sample.rs") + [("click", (1255, 885)), ("sleep", 0.45)]),
    ("eol-menu", "Line ending status menu", open_file("sample.rs") + [("click", (1290, 885)), ("sleep", 0.45)]),
    ("file-picker", "Native file open dialog", [("key", "ctrl+o"), ("sleep", 4.0)]),
    ("terminal-output", "Terminal command output", [("key", "ctrl+shift+grave"), ("click", (650, 820)), ("type", "printf 'hello terminal\\n'"), ("key", "Return"), ("sleep", 0.8)]),
    ("settings-control", "Settings control states", [("key", "ctrl+comma"), ("sleep", 0.7), ("click", (690, 160)), ("sleep", 0.45)]),
    ("color-theme-picker", "Color theme picker", [("key", "ctrl+shift+p"), ("type", "color theme"), ("key", "Return"), ("sleep", 0.8)]),
        ("zen-mode", "Zen mode", open_file("sample.rs") + [("key", "ctrl+shift+p"), ("type", "Toggle Zen Mode"), ("sleep", 0.5), ("key", "Return"), ("sleep", 0.9)]),
    ("about-dialog", "About modal dialog", [("key", "ctrl+shift+p"), ("type", "About"), ("sleep", 0.4), ("key", "Return"), ("sleep", 0.9)]),
    ("save-confirm-dialog", "Unsaved changes confirm dialog", open_file("sample.rs") + [("click", (470, 296)), ("type", "// edit"), ("sleep", 0.3), ("key", "ctrl+w"), ("sleep", 0.9)]),
    ("debug-python", "Python debug stopped state", open_file("test.py") + [("click", (450, 200)), ("key", "F9"), ("sleep", 0.3), ("key", "F5"), ("sleep", 4.0)]),
    ("debug-stepped", "Python debug stepped into frame", open_file("test.py") + [("click", (450, 200)), ("key", "F9"), ("sleep", 0.3), ("key", "F5"), ("sleep", 3.0), ("key", "F10"), ("sleep", 1.2)]),
    ("debug-variables", "Debug variables and watch", open_file("test.py") + [("click", (450, 200)), ("key", "F9"), ("sleep", 0.3), ("key", "ctrl+shift+d"), ("key", "F5"), ("sleep", 3.5)]),
    ("debug-call-stack", "Debug call stack and toolbar", open_file("test.py") + [("click", (450, 200)), ("key", "F9"), ("sleep", 0.3), ("key", "ctrl+shift+d"), ("key", "F5"), ("sleep", 3.5), ("key", "F11"), ("sleep", 1.0)]),
]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    RAW.mkdir(parents=True, exist_ok=True)
    ref, clone = detect_windows()
    if not ref or not clone:
        raise SystemExit(f"could not detect windows: reference={ref} clone={clone}; set VSCODE_REFERENCE_WINDOW/RUST_CODE_WINDOW")
    manifest_by_slug = {}
    if (OUT / "manifest.tsv").exists():
        for line in (OUT / "manifest.tsv").read_text().splitlines():
            parts = line.split("\t")
            if len(parts) == 3:
                manifest_by_slug[parts[0]] = (parts[0], parts[1], parts[2])
    manifest = []
    only = set(sys.argv[1:])
    for slug, caption, actions in SCENARIOS:
        if only and slug not in only:
            continue
        # Close transient overlays before constructing the next state.
        for wid in (ref, clone):
            perform(wid, [("key", "Escape"), ("key", "Escape"), ("key", "shift+F5"), ("keys", ("ctrl+k", "ctrl+w")), ("sleep", 0.4), ("click", (784, 494)), ("key", "ctrl+shift+e"), ("click", (96, 300))])
            if panel_open(wid):
                perform(wid, [("key", "ctrl+j")])
        ref_png = RAW / f"{slug}-reference.png"
        clone_png = RAW / f"{slug}-rust-code.png"
        output = OUT / f"{slug}.png"
        prepare_capture_state(slug)
        perform(ref, actions)
        if slug in DIALOG_SLUGS: capture_active(ref_png)
        else: capture(ref, ref_png)
        # dismiss any native dialog before driving the clone
        if slug in DIALOG_SLUGS:
            perform(ref, [("key", "Escape")])
        perform(clone, actions)
        if slug in DIALOG_SLUGS: capture_active(clone_png)
        else: capture(clone, clone_png)
        if slug in DIALOG_SLUGS:
            perform(clone, [("key", "Escape")])
        cleanup_capture_state(slug)
        if slug == "keyboard-shortcuts":
            for wid in (ref, clone):
                perform(wid, [("key", "ctrl+w")])
        if slug == "zen-mode":
            for wid in (ref, clone):
                perform(wid, [("key", "ctrl+shift+p"), ("type", "Toggle Zen Mode"), ("sleep", 0.4), ("key", "Return"), ("sleep", 0.5)])
        if ref_png.exists() and clone_png.exists():
            compose(ref_png, clone_png, output, caption)
            manifest_by_slug[slug] = (slug, caption, output.relative_to(ROOT).as_posix())
            print(f"captured {slug}")
        else:
            print(f"capture failed {slug}", file=sys.stderr)
    ordered = []
    for slug, _caption, _actions in SCENARIOS:
        if slug in manifest_by_slug:
            ordered.append(manifest_by_slug[slug])
    for slug, item in manifest_by_slug.items():
        if slug not in {entry[0] for entry in ordered}:
            ordered.append(item)
    (OUT / "manifest.tsv").write_text("".join(f"{slug}\t{caption}\t{path}\n" for slug, caption, path in ordered))
    print(f"wrote {len(ordered)} comparisons to {OUT}")

if __name__ == "__main__":
    main()
