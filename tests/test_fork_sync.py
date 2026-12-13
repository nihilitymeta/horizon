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

    def test_no_relative_markdown_link_points_at_nothing(self):
        code, text = run("links")
        self.assertEqual(code, 0, text)


if __name__ == "__main__":
    unittest.main()
