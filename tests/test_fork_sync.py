"""tools/fork_sync.py: the fork's owned and pruned paths stay recorded, and nothing in the tree points at a pruned page."""

import contextlib
import io
import unittest

from tools import fork_sync


def run(*argv):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = fork_sync.main(list(argv))
    return code, out.getvalue()


class PatternTests(unittest.TestCase):
    def test_double_star_crosses_folders_and_single_star_does_not(self):
        match = lambda pattern, path: bool(fork_sync.pruned([path], [pattern]))
        self.assertTrue(match("docs/design/**", "docs/design/mod-api/x.md"))
        self.assertTrue(match("docs/*.md", "docs/a.md"))
        self.assertFalse(match("docs/*.md", "docs/design/a.md"))
        self.assertFalse(match("docs/modding/src/**", "docs/modding/examples/src/lib.rs"))

    def test_the_attribute_block_lists_each_owned_file_once_sorted(self):
        block = fork_sync.attribute_block(["b.md", "a.md"])
        self.assertEqual(block.splitlines()[1:3], ["a.md merge=ours", "b.md merge=ours"])
        self.assertEqual(fork_sync.current_block("x\n" + block + "y\n"), block)


class TreeTests(unittest.TestCase):
    def test_the_list_matches_gitattributes_and_the_tree(self):
        code, text = run("check")
        self.assertEqual(code, 0, text)

    def test_only_the_readme_and_the_listed_files_name_upstream(self):
        code, text = run("refs")
        self.assertEqual(code, 0, text + "\nrewrite it, or `keep <path> # why` in tools/fork_owned.txt")

    def test_a_keep_line_needs_a_reason(self):
        import tempfile
        from pathlib import Path
        with tempfile.TemporaryDirectory() as folder:
            bad = Path(folder, "list.txt")
            bad.write_text("keep docs/x.md\n")
            with self.assertRaises(SystemExit):
                fork_sync.read_keep(bad)

    def test_the_rewrites_turn_links_and_issue_numbers_into_text(self):
        def rewrite(line):
            for pattern, replacement in fork_sync.REWRITES:
                line = pattern.sub(replacement, line)
            return line
        self.assertEqual(rewrite("see [the page](https://github.com/horizon-rust/horizon/wiki) now"), "see the page now")
        self.assertEqual(rewrite("fixed in [#12](https://github.com/horizon-rust/horizon/pull/12)"), "fixed in upstream/horizon#12")
        self.assertEqual(rewrite("(horizon-rust/horizon-mods#7)"), "(upstream/horizon-mods#7)")

    def test_no_relative_markdown_link_points_at_nothing(self):
        code, text = run("links")
        self.assertEqual(code, 0, text)


if __name__ == "__main__":
    unittest.main()
