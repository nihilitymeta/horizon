"""Allow legacy sibling helper imports while discovering test modules as tests.*."""
from pathlib import Path
import sys

# Keep tools and normal packages ahead of bare sibling names.
sys.path.append(str(Path(__file__).resolve().parent))
