"""The shared offline YAML parser and repository root the CI-tooling tests import."""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
# Use the same offline parser as the repository guard, not a runner package.
sys.path.insert(0, str(ROOT / "tools/ci/vendor/pyyaml-6.0.3.zip"))
import unittest  # noqa: E402
import yaml  # noqa: E402


class SharedHelperTests(unittest.TestCase):
    def test_the_offline_yaml_parser_loads(self):
        self.assertEqual(yaml.safe_load("a: [1, 2]"), {"a": [1, 2]})


if __name__ == "__main__":
    unittest.main()
