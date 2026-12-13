"""Unit tests for tools/figma_screen.py: Figma REST nodes in, a declared screen out."""
import unittest

from tools import figma_screen as fs

GREEN = {"r": 0.392, "g": 0.961, "b": 0.561, "a": 1}
GREY = {"r": 0.565, "g": 0.565, "b": 0.565, "a": 1}
WHITE = {"r": 0.902, "g": 0.902, "b": 0.902, "a": 1}
BLACK = {"r": 0, "g": 0, "b": 0, "a": 1}


def solid(c, visible=True):
    p = {"type": "SOLID", "color": c}
    if not visible:
        p["visible"] = False
    return [p]


def frame(id, name, x, y, w, h, children=(), **props):
    return {"id": id, "name": name, "type": "FRAME",
            "absoluteBoundingBox": {"x": x, "y": y, "width": w, "height": h},
            "children": list(children), **props}


def text(id, x, y, w, h, chars, colour, size=12, **props):
    return {"id": id, "name": chars, "type": "TEXT", "characters": chars,
            "absoluteBoundingBox": {"x": x, "y": y, "width": w, "height": h},
            "style": {"fontFamily": "IBM Plex Mono", "fontStyle": "Regular", "fontSize": size,
                      "textAutoResize": "WIDTH_AND_HEIGHT"},
            "fills": solid(colour), "layoutSizingHorizontal": "HUG", "layoutSizingVertical": "HUG", **props}


def coloured(id, x, y, w, h, parts, size=13):
    """A text node whose runs are (text, colour) pairs, as Figma's style overrides store them."""
    chars = "".join(t for t, _ in parts)
    table, overrides = {}, []
    for t, c in parts:
        sid = next((k for k, v in table.items() if v["fills"] == solid(c)), None)
        if sid is None:
            sid = str(len(table) + 1)
            table[sid] = {"fills": solid(c)}
        overrides += [int(sid)] * len(t)
    return text(id, x, y, w, h, chars, parts[0][1], size, characterStyleOverrides=overrides,
                styleOverrideTable=table)


def icon(id, name, x, y, size, colour):
    return frame(id, name, x, y, size, size, fills=solid(BLACK, visible=False), clipsContent=True, children=[
        {"id": id + "v", "name": "Vector", "type": "VECTOR", "strokes": solid(colour),
         "absoluteBoundingBox": {"x": x + 2, "y": y + 2, "width": size - 4, "height": size - 4}}])


def convert(root, **opts):
    conv = fs.Converter("m", "m.t", {"IBM Plex Mono": "m:mono"}, None, {}, "icons",
                        opts.get("names", {}), opts.get("styles", {}))
    return conv, conv.convert(root)


class FigmaScreenTest(unittest.TestCase):
    def test_tree_and_tabs_keep_only_the_template(self):
        for key, mode in [("files", "VERTICAL"), ("tabs", "HORIZONTAL")]:
            sample = text("a", 0, 0, 30, 14, "first", WHITE)
            extra = text("b", 0, 14, 30, 14, "extra", WHITE)
            conv, screen = convert(frame("f", "list:entry:" + key, 0, 0, 60, 30,
                                         [sample, extra], layoutMode=mode))
            node = screen["root"]
            self.assertEqual((node["type"], node["id"], node["bind"]), ("list", "entry", "model." + key))
            self.assertEqual(node["style"].get("direction", "column"), "row" if key == "tabs" else "column")
            self.assertEqual(len(node["children"]), 1)
            self.assertEqual(len(conv.rects), 2)
            self.assertNotIn("extra", conv.lang.values())

    def test_list_uses_first_visible_child_and_warns_on_a_bad_name(self):
        hidden = text("a", 0, 0, 30, 14, "hidden", WHITE, visible=False)
        shown = text("b", 0, 14, 30, 14, "shown", WHITE)
        extra = text("c", 0, 28, 30, 14, "extra", WHITE)
        conv, screen = convert(frame("f", "list:entry:files", 0, 0, 60, 42,
                                     [hidden, shown, extra], layoutMode="VERTICAL"))
        node = screen["root"]
        self.assertEqual((node["type"], node["id"], node["bind"]), ("list", "entry", "model.files"))
        self.assertEqual(len(node["children"]), 1)
        self.assertIn("shown", conv.lang.values())
        self.assertNotIn("hidden", conv.lang.values())
        self.assertNotIn("extra", conv.lang.values())

        bad_root = frame("g", "list:Bad Name", 0, 0, 60, 30,
                         [text("t", 0, 0, 30, 14, "row", WHITE)], layoutMode="VERTICAL")
        bad_conv, bad_screen = convert(bad_root)
        self.assertTrue(any("expected list:<id>:<model key>" in w for w in bad_conv.warnings))
        self.assertEqual(bad_screen["root"]["type"], "column")

    def test_auto_layout_frame_becomes_flex_nodes_with_its_looks(self):
        # A rounded, stroked, clipping column 200 wide: a stretched header row in its top corners,
        # holding an icon and a two-colour text, then a fixed-size panel.
        header = frame("h", "Header", 1, 1, 198, 30, layoutMode="HORIZONTAL", itemSpacing=6,
                       paddingLeft=8, counterAxisAlignItems="CENTER", fills=solid(WHITE),
                       layoutAlign="STRETCH", layoutSizingHorizontal="FILL", children=[
                           icon("i", "Add icon", 9, 8, 16, GREEN),
                           coloured("t", 31, 8, 60, 16, [("local", GREEN), (" x", WHITE)]),
                       ])
        body = frame("b", "Body", 1, 31, 50, 20, layoutGrow=1, layoutSizingVertical="FILL")
        root = frame("r", "Panel", 0, 0, 200, 100, [header, body], layoutMode="VERTICAL",
                     fills=solid(BLACK), strokes=solid(GREEN), strokeWeight=1, strokeAlign="INSIDE",
                     strokesIncludedInLayout=True, cornerRadius=12, clipsContent=True)
        conv, screen = convert(root)
        self.assertEqual(screen["units"], "dp")
        top = screen["root"]
        self.assertEqual(top["type"], "column")
        self.assertEqual(top["style"], {"fill": "#000000", "border": "#64F58F", "border_width": 1,
                                        "radius": 12, "padding": 0, "gap": 0, "align": "stretch",
                                        "width": 200, "height": 100})
        head, panel = top["children"]
        # The header fills across (stretched by its parent), keeps its height, and takes the
        # frame's corner radius less its border in the corners it touches.
        self.assertEqual(head["type"], "row")
        self.assertEqual(head["style"], {"fill": "#E6E6E6", "radius": "11 11 0 0", "padding": "0 0 0 8",
                                         "gap": 6, "align": "center", "height": 30})
        self.assertEqual(head["children"][0], {"type": "image", "style": {
            "sprite": "m:icons/add", "color": "#64F58F", "width": 16, "height": 16}})
        runs = head["children"][1]
        self.assertEqual([c["text"] for c in runs["children"]], ["m.t.local", "m.t.x"])
        self.assertEqual(conv.lang, {"m.t.local": "local", "m.t.x": " x"})
        self.assertEqual(runs["children"][1]["style"], {"font": "m:mono", "size": 13, "color": "#E6E6E6"})
        # A child that grows along the column and keeps its own width.
        self.assertEqual(panel["style"]["grow"], 1)
        self.assertEqual(panel["style"]["width"], 50)
        self.assertNotIn("height", panel["style"])
        # One rect per screen node, in order; the runs of a split text have none.
        self.assertEqual(conv.rects, [[0, 0, 200, 100], [1, 1, 198, 30], [9, 8, 16, 16],
                                      [31, 8, 60, 16], None, None, [1, 31, 50, 20]])
        self.assertEqual(conv.icons, {"add": {"node": "i", "sprite": "m:icons/add", "size": [16, 16]}})
        self.assertEqual(conv.warnings, [])

    def test_prefixed_layers_become_an_editor_and_bound_text(self):
        def line(n, y, parts, current=False):
            row = frame(f"l{n}", f"Line {n}", 0, y, 400, 22, layoutMode="HORIZONTAL",
                        counterAxisAlignItems="CENTER", layoutAlign="STRETCH", children=[
                            frame(f"g{n}", "Gutter", 0, y, 40, 22, layoutMode="HORIZONTAL", children=[
                                text(f"n{n}", 20, y + 3, 8, 16, str(n), GREEN if current else GREY)]),
                            coloured(f"s{n}", 40, y + 2, 200, 17, parts)])
            if current:
                row["fills"] = solid({"r": 0.078, "g": 0.078, "b": 0.078, "a": 1})
            return row

        lines = frame("buf", "Script buffer", 0, 0, 400, 200, layoutMode="VERTICAL", paddingTop=10,
                      fills=solid(BLACK), layoutGrow=1, layoutAlign="STRETCH", children=[
                          line(1, 10, [("-- open", GREY)]),
                          line(2, 32, [("local", GREEN), (" d = w:", WHITE), ("find", {"r": 0.647, "g": 0.851, "b": 0.706, "a": 1}),
                                       ("(", WHITE), ('"a"', {"r": 0.788, "g": 0.929, "b": 0.722, "a": 1}), (")", WHITE)]),
                          line(3, 54, [("end", GREEN)], current=True),
                          line(4, 76, [("return", GREEN)]),
                      ])
        status = text("st", 0, 200, 80, 14, "Ln 3, Col 4", GREY, 11)
        root = frame("r", "Terminal", 0, 0, 400, 214, [lines, status], layoutMode="VERTICAL")
        conv, screen = convert(root, names={"buf": "editor:buffer", "st": "@Ln {@editor.line}, Col {@editor.col}"})
        editor, label = screen["root"]["children"]
        self.assertEqual(editor, {"type": "code_editor", "id": "buffer", "language": "lua", "style": {
            "fill": "#000000", "font": "m:mono", "size": 13, "color": "#E6E6E6", "keyword": "#64F58F",
            "function": "#A5D9B4", "string": "#C9EDB8", "comment": "#909090", "line_number": "#909090",
            "line_number_current": "#64F58F", "line_height": 22, "current_line": "#141414",
            "padding": "10 0 0 0", "grow": 1}})
        self.assertEqual(label["args"], {"line": "@editor.line", "col": "@editor.col"})
        self.assertEqual(conv.lang[label["text"]], "Ln {line}, Col {col}")
        # The sample lines inside the editor are not screen nodes.
        self.assertEqual(len(conv.rects), 3)


if __name__ == "__main__":
    unittest.main()
