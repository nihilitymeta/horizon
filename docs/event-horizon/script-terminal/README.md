# Script terminal comparison · EVE-99

11 December 2026 · [Figma frame 2:2](https://www.figma.com/design/2dYgZLW5MdqgnBzGiK8W04/script-terminal?node-id=2-2) · engine base `2da4a66a65` plus local heads `ee8e0987` (EVE-83 / #158) and `05731f4a` (EVE-90 / #159) · wetware-circuits-test `9b65e4f815` · Podman, Xvfb, Vulkan llvmpipe, 1× UI scale. The Figma plugin did not expose a revision ID or a REST export. The reference PNG has SHA-256 `82a71062ab1da065ae8899bcc6e93700dd8fa1aed7a5b6a195c3c3ce76c9240e`. This folder is a snapshot: the scratch fixture mod, wetware assets and `rects.json` are not in the repo, so the comparison cannot be rerun from this tree alone.

## Original conversion

![Figma](reference.png)
![Engine](original.png)

Follow the [conversion guide](../figma-to-screen.md) with the wetware IBM Plex Mono fonts and no layer overrides. See the [converter warnings](warnings) (plain text, no extension). Run the fixture as an enabled folder mod in a disposable game with the players power granted. Use `horizon-ctl screen-open horizon_parasite_mod:raw` at 880 × 466 and compare `screen-inspect` with the converter's `--rects-out` file in preorder (that file was not committed here; only [differences.json](differences.json) remains). The screen definition is unchanged from the converter. The expanded and collapsed chevron sprite names map to the wetware down and right PNGs.

**113 of 120** comparable rectangles match within 2 dp on every component. Another 49 nodes are split text runs without individual reference rectangles. See [the recorded differences](differences.json) for the seven exceptions.

| Area | Expected and observed | Explanation |
|---|---|---|
| Folder text and spacing | scripts is 36 × 9 instead of 40 × 15. lib is 11 × 9 instead of 14 × 15. Their add buttons and icons shift left by 4 and 3 dp. | Assets. The two warnings identify missing Inter Semi Bold. The mod ships IBM Plex Mono. Map or supply the folder font. |
| Code line 6 | 332 instead of 328 dp wide | Measured converter drift: highlighted text is split into separately measured runs (each width rounded up), so a 4 dp gap is past the 2 dp match tolerance. No overlap observed. |
| Borders and icons | Sidebar and editor dividers align. The bottom green edge is absent in the game. Fine icon strokes look heavier. | The last row ends at y=467 in the design coordinates, outside the 466 dp frame (likely a frame-height / border-inset mismatch). The game uses raster sprites in place of Figma vectors. |
| Smaller viewport | At 720 × 400 the root stays 880 × 466 at (−80, −33), cropping tabs, sidebar and footer. | Fixed dimensions in the converted root. A responsive version needs flexible sizing. This test used a separate launch. |

![Smaller viewport](small.png)

## Interactions

The wetware branch contains static mock and editor screens. Its Lua script names a third screen that is absent. To isolate the UI, the scratch mod uses the branch assets and model shape with in-memory files. No circuit gameplay or disk persistence was tested. The temporary mod registered `/terminal_test` to open the screen. The original frame has no live prefixes. The second conversion uses file sidebar 2:152, open tabs 2:9 and script buffer 2:11 as live nodes. The scratch fixture binds the templates to `model.files` and `model.tabs`, with `model.editor.text` and `model.editor.document` for the buffer. The status bar, path and tab decoration are static mock elements. Read dirty from the inspector, not the mock Saved label.

![List retest](nested.png)
![Collapsed tree and scroll](collapsed.png)

- [EVE-83](https://linear.app/eventhorizonlua/issue/EVE-83) — click scripts to collapse and expand. The chevron switches and the children leave layout. The nested retest adds a helpers folder whose arrow sits 20 dp farther right. The fixture supplies closed and file flags. The real Lua model needs equivalent flags. A file row and the second tab switched documents. Four wheel steps moved the editor 264 dp while the header and footer remained fixed.
- [EVE-90](https://linear.app/eventhorizonlua/issue/EVE-90) — edit door_control.lua and press Ctrl+S. The fixture refuses it and the inspector stays dirty. Switching away and back restores the original. On interact.lua, an accepted edit stays dirty until reopening loads the edited text clean. Type 1, 2 and 3 with Ctrl+S after each in under a second. The editor shows 123 and dirty=true. Reopening shows 12. The three queued payloads were 15, 16 and 17 bytes. Unsaved edits can still be lost when switching documents.
- [EVE-86](https://linear.app/eventhorizonlua/issue/EVE-86) — the Lua conversion boundary test accepts 32,767 bytes and rejects 32,768. The protocol test validates multipart saves with a 256 KiB limit. These are component checks. Large documents were not exercised in the running UI.

The engine built and passed the client test compilation check, 223 package tests, 47 declared screen tests and three converter tests. The full renderer suite had one unrelated failure in graphics_ui::hdr_tests::look_is_the_packs_and_greyed_while_a_pack_runs, expecting Look: Horizon instead of Look: Event Horizon. Cargo placed native packages under fast/build on this machine. A local symlink made them available under fast beside the executable.
