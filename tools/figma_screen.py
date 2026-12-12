#!/usr/bin/env python3
"""Converts a Figma auto-layout frame into an Event Horizon declared screen (dev tool, EVE-72).

Figma's auto layout is flexbox, and so is a declared screen's layout (`units: "dp"`), so most of a
frame maps one to one: a horizontal frame is a `row`, a vertical one a `column`, its padding, gap and
alignment carry over, a child set to *fill* grows or stretches, and fills, strokes and corner radii
become `fill`, `border`, `border_width` and `radius`.

    python3 tools/figma_screen.py frame.json --namespace my_mod --lang-prefix my_mod.terminal \\
        --out data/my_mod/horizon/screen/terminal.json --lang assets/my_mod/lang/en_us.json \\
        --font "IBM Plex Mono/Regular=my_mod:plex_mono"

The input is Figma's REST answer for the frame (`GET /v1/files/<key>/nodes?ids=<frame>`), a file
of it, or a bare node; `--figma-file <key>` fetches it with the `FIGMA_TOKEN` environment variable.

What a screen can't say comes out as a warning on stderr, never silently:
- Text becomes a `label` whose text is a translation key written to `--lang`; text with several
  colours becomes a row of labels, one per run.
- A frame without fills or strokes that holds only vector shapes is an icon: an `image` whose sprite
  is `<namespace>:<icon dir>/<name>` (or `--icon name=sprite`). `--icons-out` lists them to export.
- A clipping frame with rounded corners gives its corner radius, less its border, to the children
  that touch those corners: a screen's clip is square.
- Layers named with a prefix become live nodes (`--name <id>=<name>` renames one for the run):
  `editor:<id>[:<language>]` is a `code_editor` whose font, line height, padding and colours come
  from the sample lines inside it; a text layer named `@<template>` shows bound values, each
  `{<bind>}` in the template becoming an argument (`@Ln {@editor.line}, Col {@editor.col}`).
  `list:<id>:<key>` repeats its first visible child for each entry in model.<key>.
- `--style <id>:<key>=<value>` adds a style property Figma has no field for.
- `--rects-out` writes, for each screen node in order, its rect in the frame (null for a run of a
  split text), to check a laid-out screen against the design.
"""
import argparse
import json
import math
import os
import re
import sys
import urllib.parse
import urllib.request
from collections import Counter

VECTORS = {"VECTOR", "BOOLEAN_OPERATION", "STAR", "POLYGON", "REGULAR_POLYGON", "LINE"}
CONTAINERS = {"FRAME", "COMPONENT", "COMPONENT_SET", "INSTANCE", "GROUP", "SECTION"}
LUA_KEYWORDS = {
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while", "continue",
}
LUA_BUILTINS = {
    "assert", "error", "ipairs", "next", "pairs", "pcall", "print", "rawget", "rawset", "require",
    "select", "setmetatable", "getmetatable", "tonumber", "tostring", "type", "unpack", "xpcall",
    "string", "table", "math", "os", "coroutine", "utf8", "bit32",
}
JUSTIFY = {"MIN": "start", "CENTER": "center", "MAX": "end", "SPACE_BETWEEN": "space_between"}
ALIGN = {"MIN": "start", "CENTER": "center", "MAX": "end", "BASELINE": "start"}


def whole(v):
    """A Figma length as a whole number of dp, halves rounded up."""
    return int(math.floor(v + 0.5))


def edges(values):
    """Four sides (or corners) in CSS order, as one number when they are all the same."""
    values = [whole(v) for v in values]
    return values[0] if len(set(values)) == 1 else " ".join(str(v) for v in values)


def slug(text, limit=40):
    s = re.sub(r"[^a-z0-9]+", "_", text.lower()).strip("_")
    return s[:limit].rstrip("_") or "text"


def solid(paints):
    """The first visible solid paint, or None."""
    for p in paints or []:
        if p.get("type") == "SOLID" and p.get("visible", True):
            return p
    return None


def colour(paint, opacity=1.0):
    c = paint["color"]
    a = c.get("a", 1) * paint.get("opacity", 1) * opacity
    rgb = "".join(f"{whole(c[k] * 255):02X}" for k in "rgb")
    return f"#{rgb}" if a >= 0.999 else f"#{whole(a * 255):02X}{rgb}"


def box(n):
    b = n["absoluteBoundingBox"]
    return b["x"], b["y"], b["width"], b["height"]


def runs(n):
    """A text node's runs: (text, style, fills) for each stretch of one style."""
    text = n.get("characters", "")
    base = dict(n.get("style", {}))
    table = n.get("styleOverrideTable", {})
    overrides = n.get("characterStyleOverrides", [])
    out = []
    for i, ch in enumerate(text):
        sid = overrides[i] if i < len(overrides) else 0
        if out and out[-1][0] == sid:
            out[-1][1].append(ch)
        else:
            out.append((sid, [ch]))
    result = []
    for sid, chars in out:
        over = table.get(str(sid), {}) if sid else {}
        style = {**base, **{k: v for k, v in over.items() if k != "fills"}}
        fills = over.get("fills", n.get("fills", []))
        result.append(("".join(chars), style, fills))
    # Neighbours that differ only in fields a label doesn't show draw as one.
    merged = []
    for text, style, fills in result:
        look = (style.get("fontFamily"), style.get("fontStyle"), style.get("fontSize"),
                json.dumps(solid(fills), sort_keys=True))
        if merged and merged[-1][3] == look:
            merged[-1][0] += text
        else:
            merged.append([text, style, fills, look])
    return [(t, s, f) for t, s, f, _ in merged]


def leaves(n):
    kids = n.get("children", [])
    if not kids:
        yield n
    for c in kids:
        yield from leaves(c)


class Converter:
    def __init__(self, namespace, lang_prefix, fonts, default_font, icons, icon_dir, names, styles):
        self.namespace = namespace
        self.lang_prefix = lang_prefix
        self.fonts = fonts
        self.default_font = default_font
        self.icon_sprites = icons
        self.icon_dir = icon_dir
        self.names = names
        self.styles = styles
        self.lang = {}
        self.icons = {}
        self.rects = []
        self.warnings = []
        self.origin = (0, 0)

    def warn(self, n, text):
        line = f"{n['id']} {self.name(n)!r}: {text}"
        if line not in self.warnings:
            self.warnings.append(line)

    def name(self, n):
        return self.names.get(n["id"], n.get("name", ""))

    def key(self, text):
        for k, v in self.lang.items():
            if v == text:
                return k
        base = f"{self.lang_prefix}.{slug(text)}"
        k, i = base, 2
        while k in self.lang:
            k, i = f"{base}_{i}", i + 1
        self.lang[k] = text
        return k

    def font(self, n, style):
        family, weight = style.get("fontFamily", ""), style.get("fontStyle", "")
        for k in (f"{family}/{weight}", family):
            if k in self.fonts:
                return self.fonts[k]
        if self.default_font:
            self.warn(n, f"no --font for {family}/{weight}; drawn in {self.default_font}")
            return self.default_font
        self.warn(n, f"no --font for {family}/{weight}; drawn in the vanilla font")
        return None

    def rect(self, n):
        x, y, w, h = box(n)
        return [round(x - self.origin[0], 3), round(y - self.origin[1], 3), w, h]

    # The frame.

    def convert(self, root):
        self.origin = box(root)[:2]
        node = self.node(root, None, None, None)
        return {"units": "dp", "root": node}

    def node(self, n, parent, parent_align, corners):
        if not n.get("visible", True):
            return None
        if n.get("layoutPositioning") == "ABSOLUTE":
            self.warn(n, "absolute position inside auto layout is not supported; left out")
            return None
        if n.get("opacity", 1) < 0.999:
            self.warn(n, "layer opacity is not supported; drawn opaque")
        kind = n["type"]
        name = self.name(n)
        index = len(self.rects)
        self.rects.append(self.rect(n))
        if kind == "TEXT":
            out = self.text(n, name)
        elif name.startswith("editor:"):
            out = self.editor(n, name)
        elif kind in CONTAINERS and name.startswith("list:"):
            out = self.container(n, name, corners)
        elif self.is_icon(n):
            out = self.icon(n, name)
        elif kind in CONTAINERS or kind in ("RECTANGLE", "ELLIPSE"):
            out = self.container(n, name, corners)
        else:
            self.warn(n, f"a {kind} is not supported; left out")
            self.rects.pop()
            return None
        if out is None:
            del self.rects[index:]
            return None
        self.size(n, parent, parent_align, out)
        for spec in self.styles.get(n["id"], []):
            k, _, v = spec.partition("=")
            out.setdefault("style", {})[k] = int(v) if v.isdigit() else v
        return out

    def size(self, n, parent, parent_align, out):
        """Width and height as Figma sizes the layer: fixed, fill (grow or stretch) or hug."""
        style = out.setdefault("style", {})
        x, y, w, h = box(n)
        if parent is None:
            style["width"], style["height"] = whole(w), whole(h)
            return
        across = parent.get("layoutMode") == "HORIZONTAL"
        text = n["type"] == "TEXT"
        grow_text = text and n.get("style", {}).get("textAutoResize") == "WIDTH_AND_HEIGHT"
        for axis, field, size in (("width", "layoutSizingHorizontal", w), ("height", "layoutSizingVertical", h)):
            along = (axis == "width") == across
            mode = n.get(field) or self.legacy_sizing(n, along)
            if mode == "FILL":
                if along:
                    style["grow"] = n.get("layoutGrow") or 1
                elif parent_align != "stretch":
                    self.warn(n, "fills across a parent whose other children don't; sized as drawn")
                    style[axis] = whole(size)
            elif mode == "FIXED" and not (text and (grow_text or (axis == "height" and n.get("style", {}).get("textAutoResize") == "HEIGHT"))):
                style[axis] = whole(size)
            elif mode == "HUG" and not along and parent_align == "stretch" and not text:
                # A stretched parent would stretch it: keep it the size it hugs to.
                style[axis] = whole(size)

    @staticmethod
    def legacy_sizing(n, along):
        if along:
            return "FILL" if n.get("layoutGrow") else "FIXED"
        return "FILL" if n.get("layoutAlign") == "STRETCH" else "FIXED"

    def container(self, n, name, corners):
        mode = n.get("layoutMode", "NONE")
        kids = [c for c in n.get("children", []) if c.get("visible", True)]
        listing = None
        if name.startswith("list:"):
            listing = re.fullmatch(r"list:([a-z0-9_]{1,32}):(?:model\.)?([a-z0-9_]{1,32}(?:\.[a-z0-9_]{1,32}){0,7})", name)
            if not listing or not kids:
                self.warn(n, "expected list:<id>:<model key> with a visible template; kept as a container")
                listing = None
        if mode == "HORIZONTAL":
            kind = "row"
        elif mode == "VERTICAL":
            kind = "column"
        else:
            kind = "row" if not kids else "column"
            if kids:
                self.warn(n, "no auto layout: its children are stacked in a column from its top left")
        style = {}
        fill = solid(n.get("fills"))
        if fill:
            style["fill"] = colour(fill)
        border = [0, 0, 0, 0]
        stroke = solid(n.get("strokes"))
        if stroke:
            if n.get("strokeAlign", "INSIDE") != "INSIDE":
                self.warn(n, f"a {n['strokeAlign'].lower()} stroke is drawn inside the box")
            weights = n.get("individualStrokeWeights")
            if weights:
                border = [weights.get(k, 0) for k in ("top", "right", "bottom", "left")]
            else:
                border = [n.get("strokeWeight", 1)] * 4
            style["border"] = colour(stroke)
            style["border_width"] = edges(border)
        radii = n.get("rectangleCornerRadii") or [n.get("cornerRadius", 0)] * 4
        if n["type"] == "ELLIPSE":
            x, y, w, h = box(n)
            radii = [math.ceil(min(w, h) / 2)] * 4
        if corners:
            radii = [r if r else c for r, c in zip(radii, corners)]
        if any(radii):
            style["radius"] = edges(radii)
        padding = [n.get(k, 0) for k in ("paddingTop", "paddingRight", "paddingBottom", "paddingLeft")]
        if stroke and not n.get("strokesIncludedInLayout"):
            # A screen's border takes room; Figma's stroke here doesn't.
            if any(p < b for p, b in zip(padding, border)):
                self.warn(n, "its stroke overlaps its children; they move in by the stroke's width")
            padding = [max(0, p - b) for p, b in zip(padding, border)]
        style["padding"] = edges(padding)
        style["gap"] = whole(n.get("itemSpacing", 0))
        justify = JUSTIFY.get(n.get("primaryAxisAlignItems", "MIN"), "start")
        if justify != "start":
            style["justify"] = justify
        stretched = [c for c in kids if self.fills_across(c, n)]
        align = ALIGN.get(n.get("counterAxisAlignItems", "MIN"), "start")
        if stretched:
            if align != "start" and len(stretched) < len(kids):
                self.warn(n, f"children aligned {align} beside stretched ones go to the start")
            align = "stretch"
        style["align"] = align
        if n.get("clipsContent") and self.overflows(n, kids):
            style["clip"] = True
        # Children in the rounded corners of a clipping frame take its radius, less its border.
        inner = None
        if n.get("clipsContent") and any(radii):
            tl, tr, br, bl = radii
            t, r, b, l = border
            inner = (max(0, tl - max(t, l)), max(0, tr - max(t, r)), max(0, br - max(b, r)), max(0, bl - max(b, l)))
        out = {"type": kind, "style": style}
        if listing:
            out.update(type="list", id=listing[1], bind="model." + listing[2])
            if kind == "row":
                style["direction"] = "row"
            kids = kids[:1]
        children = []
        x0, y0, w0, h0 = box(n)
        for c in kids:
            child_corners = None
            if inner and any(inner):
                cx, cy, cw, ch = box(c)
                left, top = cx <= x0 + border[3] + 0.5, cy <= y0 + border[0] + 0.5
                right = cx + cw >= x0 + w0 - border[1] - 0.5
                bottom = cy + ch >= y0 + h0 - border[2] - 0.5
                child_corners = [inner[0] if top and left else 0, inner[1] if top and right else 0,
                                 inner[2] if bottom and right else 0, inner[3] if bottom and left else 0]
                if not any(child_corners):
                    child_corners = None
            node = self.node(c, n, align, child_corners)
            if node is not None:
                children.append(node)
        if listing and not children:
            self.warn(n, "list template could not be converted; left out")
            return None
        if children:
            out["children"] = children
        return out

    def fills_across(self, c, parent):
        across = parent.get("layoutMode") == "HORIZONTAL"
        field = "layoutSizingVertical" if across else "layoutSizingHorizontal"
        return (c.get(field) or self.legacy_sizing(c, False)) == "FILL"

    @staticmethod
    def overflows(n, kids):
        x, y, w, h = box(n)
        for c in kids:
            cx, cy, cw, ch = box(c)
            if cx < x - 0.5 or cy < y - 0.5 or cx + cw > x + w + 0.5 or cy + ch > y + h + 0.5:
                return True
        return False

    # Icons.

    def is_icon(self, n):
        if n["type"] in VECTORS:
            return True
        if n["type"] not in CONTAINERS or not n.get("children"):
            return False
        if solid(n.get("fills")) or solid(n.get("strokes")) or n.get("layoutMode", "NONE") != "NONE":
            return False
        return all(leaf["type"] in VECTORS | {"ELLIPSE", "RECTANGLE"} for leaf in leaves(n)) and any(
            leaf["type"] in VECTORS for leaf in leaves(n))

    def icon(self, n, name):
        name_slug = slug(re.sub(r"\s*icon$", "", name, flags=re.I))
        sprite = self.icon_sprites.get(name_slug, f"{self.namespace}:{self.icon_dir}/{name_slug}")
        paint = None
        for leaf in leaves(n):
            paint = solid(leaf.get("strokes")) or solid(leaf.get("fills"))
            if paint:
                break
        x, y, w, h = box(n)
        entry = self.icons.setdefault(name_slug, {"node": n["id"], "sprite": sprite, "size": [whole(w), whole(h)]})
        if entry["size"] != [whole(w), whole(h)]:
            self.warn(n, f"icon {name_slug} is drawn at several sizes; export it at the largest")
        style = {"sprite": sprite}
        if paint:
            style["color"] = colour(paint)
        return {"type": "image", "style": style}

    # Text.

    def label(self, n, text, style, fills):
        out = {"type": "label", "text": self.key(text), "style": {}}
        font = self.font(n, style)
        if font:
            out["style"]["font"] = font
        out["style"]["size"] = whole(style.get("fontSize", 12))
        paint = solid(fills)
        if paint:
            out["style"]["color"] = colour(paint)
        if style.get("textAlignHorizontal", "LEFT") != "LEFT":
            self.warn(n, "text alignment inside its box is not supported; it starts at the left")
        return out

    def text(self, n, name):
        if name.startswith("@"):
            return self.bound_text(n, name[1:])
        parts = runs(n)
        if not parts or not "".join(t for t, _, _ in parts):
            return None
        if len(parts) == 1:
            return self.label(n, *parts[0])
        # One label per run, side by side as the text draws them.
        labels = []
        for text, style, fills in parts:
            labels.append(self.label(n, text, style, fills))
            self.rects.append(None)
        return {"type": "row", "style": {"padding": 0, "gap": 0, "align": "center"}, "children": labels}

    def bound_text(self, n, template):
        args = {}

        def arg(m):
            bind = m.group(1)
            base = slug(bind.rsplit(".", 1)[-1], 24)
            name, i = base, 2
            while name in args and args[name] != bind:
                name, i = f"{base}_{i}", i + 1
            args[name] = bind
            return "{" + name + "}"

        text = re.sub(r"\{([^{}]+)\}", arg, template)
        if not args:
            self.warn(n, "a text named with @ has no {bind} in its name; drawn as written")
        out = self.label(n, text, n.get("style", {}), n.get("fills", []))
        if args:
            out["args"] = args
        return out

    # The code editor.

    def editor(self, n, name):
        parts = name.split(":")
        node_id = parts[1] if len(parts) > 1 and parts[1] else "editor"
        language = parts[2] if len(parts) > 2 else "lua"
        style = {}
        fill = solid(n.get("fills"))
        if fill:
            style["fill"] = colour(fill)
        texts = [leaf for leaf in leaves(n) if leaf["type"] == "TEXT"]
        numbers = [t for t in texts if t.get("characters", "").strip().isdigit()]
        source = [t for t in texts if t not in numbers]
        votes = {k: Counter() for k in ("color", "keyword", "builtin", "function", "string", "number", "comment")}
        fonts = Counter()
        for t in source:
            line = t.get("characters", "")
            at = 0
            for text, tstyle, fills in runs(t):
                paint = solid(fills)
                start, at = at, at + len(text)
                if not paint or not text.strip():
                    continue
                fonts[(tstyle.get("fontFamily"), tstyle.get("fontStyle"), tstyle.get("fontSize"))] += len(text)
                votes[self.token(text, line[at:])][colour(paint)] += len(text)
        if fonts:
            (family, weight, size), _ = fonts.most_common(1)[0]
            font = self.font(n, {"fontFamily": family, "fontStyle": weight})
            if font:
                style["font"] = font
            style["size"] = whole(size)
        for kind, counter in votes.items():
            if counter:
                style[kind] = counter.most_common(1)[0][0]
        number_colours = Counter(colour(solid(t["fills"])) for t in numbers if solid(t.get("fills")))
        if number_colours:
            ranked = number_colours.most_common()
            style["line_number"] = ranked[0][0]
            if len(ranked) > 1:
                style["line_number_current"] = ranked[1][0]
        rows = [c for c in n.get("children", []) if c["type"] in CONTAINERS]
        heights = Counter(whole(box(c)[3]) for c in rows)
        if heights:
            style["line_height"] = heights.most_common(1)[0][0]
        lit = [solid(c.get("fills")) for c in rows if solid(c.get("fills"))]
        if lit:
            style["current_line"] = colour(lit[0])
        for leaf in leaves(n):
            if leaf["type"] == "RECTANGLE" and box(leaf)[2] <= 3 and solid(leaf.get("fills")):
                style["caret"] = colour(solid(leaf["fills"]))
                break
        padding = [n.get(k, 0) for k in ("paddingTop", "paddingRight", "paddingBottom", "paddingLeft")]
        style["padding"] = edges(padding)
        return {"type": "code_editor", "id": node_id, "language": language, "style": style}

    @staticmethod
    def token(text, after):
        """The kind of Lua token a run of sample text is, as its colour shows it."""
        word = text.strip()
        if word.startswith("--"):
            return "comment"
        if word[:1] in "\"'" or word.startswith("[["):
            return "string"
        if re.fullmatch(r"\d[\d.xXa-fA-F]*", word):
            return "number"
        if word in LUA_KEYWORDS:
            return "keyword"
        if re.fullmatch(r"[A-Za-z_]\w*", word):
            if word in LUA_BUILTINS:
                return "builtin"
            if after.lstrip().startswith(("(", "\"", "{")):
                return "function"
        return "color"


def find(node, node_id):
    if node.get("id") == node_id:
        return node
    for c in node.get("children", []):
        found = find(c, node_id)
        if found:
            return found
    return None


def load(args):
    if args.figma_file:
        token = os.environ.get("FIGMA_TOKEN")
        if not token:
            sys.exit("--figma-file needs FIGMA_TOKEN")
        url = (f"https://api.figma.com/v1/files/{urllib.parse.quote(args.figma_file)}/nodes"
               f"?ids={urllib.parse.quote(args.node)}")
        with urllib.request.urlopen(urllib.request.Request(url, headers={"X-Figma-Token": token})) as r:
            data = json.load(r)
    else:
        with open(args.input, encoding="utf-8") as f:
            data = json.load(f)
    if "nodes" in data:
        nodes = data["nodes"]
        entry = nodes.get(args.node) if args.node else next(iter(nodes.values()))
        if not entry:
            sys.exit(f"no node {args.node} in the input")
        return entry["document"]
    return find(data, args.node) if args.node else data


def pairs(values, what):
    out = {}
    for v in values or []:
        k, sep, val = v.partition("=")
        if not sep:
            sys.exit(f"{what} {v!r} is <name>=<value>")
        out[k] = val
    return out


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("input", nargs="?", help="Figma REST JSON of the frame (or use --figma-file)")
    p.add_argument("--figma-file", help="fetch the frame from this Figma file (needs FIGMA_TOKEN)")
    p.add_argument("--node", help="the frame's node id (default: the input's only node)")
    p.add_argument("--namespace", required=True, help="the mod's namespace, for icon sprites")
    p.add_argument("--lang-prefix", required=True, help="prefix of the translation keys written")
    p.add_argument("--out", required=True, help="the screen file to write")
    p.add_argument("--lang", help="a lang JSON to merge the keys into (keys under the prefix are replaced)")
    p.add_argument("--font", action="append", help="Figma 'Family/Style' or 'Family' = a font id")
    p.add_argument("--default-font", help="the font for families without --font")
    p.add_argument("--icon", action="append", help="icon name = sprite")
    p.add_argument("--icon-dir", default="icons", help="sprite folder for icons without --icon")
    p.add_argument("--name", action="append", help="node id = layer name to convert it under")
    p.add_argument("--style", action="append", help="node id:key=value, added to that node's style")
    p.add_argument("--icons-out", help="write the icons to export as JSON")
    p.add_argument("--rects-out", help="write each screen node's rect in the frame as JSON")
    args = p.parse_args(argv)
    if not args.input and not args.figma_file:
        p.error("give an input file or --figma-file")
    styles = {}
    for spec in args.style or []:
        # Node ids hold a colon themselves (`2:11:selection=#1F4A2C`).
        left, eq, value = spec.partition("=")
        node, sep, key = left.rpartition(":")
        if not eq or not sep or not node or not key:
            sys.exit(f"--style {spec!r} is <node id>:<key>=<value>")
        styles.setdefault(node, []).append(f"{key}={value}")
    root = load(args)
    if not root:
        sys.exit(f"no node {args.node} in the input")
    conv = Converter(args.namespace, args.lang_prefix, pairs(args.font, "--font"), args.default_font,
                     pairs(args.icon, "--icon"), args.icon_dir, pairs(args.name, "--name"), styles)
    screen = conv.convert(root)
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(screen, f, indent=1, ensure_ascii=False)
        f.write("\n")
    if args.lang:
        try:
            with open(args.lang, encoding="utf-8") as f:
                lang = json.load(f)
        except FileNotFoundError:
            lang = {}
        lang = {k: v for k, v in lang.items() if not k.startswith(args.lang_prefix + ".")}
        lang.update(conv.lang)
        with open(args.lang, "w", encoding="utf-8") as f:
            json.dump(lang, f, indent=2, ensure_ascii=False)
            f.write("\n")
    if args.icons_out:
        with open(args.icons_out, "w", encoding="utf-8") as f:
            json.dump(conv.icons, f, indent=1)
            f.write("\n")
    if args.rects_out:
        with open(args.rects_out, "w", encoding="utf-8") as f:
            json.dump(conv.rects, f)
            f.write("\n")
    for w in conv.warnings:
        print(f"warning: {w}", file=sys.stderr)
    print(f"{args.out}: {len(conv.rects)} nodes, {len(conv.lang)} texts, {len(conv.icons)} icons, "
          f"{len(conv.warnings)} warnings")
    return screen


if __name__ == "__main__":
    main()
