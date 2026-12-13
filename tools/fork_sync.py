#!/usr/bin/env python3
"""Keeps this fork's own choices alive across upstream syncs (docs/event-horizon/sync.md).

tools/fork_owned.txt is the one list:

    ours  <file>      a file the fork rewrote. A sync never takes upstream's version of it (`merge=ours`).
    prune <pattern>   a path the fork removed. A sync never brings it back. `*` stays in one folder, `**` crosses them.
    keep  <pattern>   a path allowed to name upstream's hosts: the README, and code or docs of a service that really
                      runs there (the launcher's update feed, the telemetry server). Each needs a `#` reason.

    python3 tools/fork_sync.py setup      write the `merge=ours` block of .gitattributes, set the merge driver
    python3 tools/fork_sync.py check      the block matches the list, and no pruned path is in the tree
    python3 tools/fork_sync.py resolve    after `git merge --no-commit`: drop pruned paths, keep our owned files
    python3 tools/fork_sync.py drift      upstream paths the fork lacks and the list does not name
    python3 tools/fork_sync.py links      relative Markdown links that point at nothing (`--fix` unlinks them)
    python3 tools/fork_sync.py refs       references to upstream's repositories, site and chat outside the README (`--fix` rewrites most)

Add a path to the list in the same change that rewrites or removes it.
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIST = ROOT / "tools" / "fork_owned.txt"
ATTRIBUTES = ROOT / ".gitattributes"
UPSTREAM_REF = "refs/sync/upstream-main"
BEGIN = "# BEGIN fork-owned files (written by tools/fork_sync.py setup from tools/fork_owned.txt)"
END = "# END fork-owned files"


def git(*args, check=True):
    done = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True)
    if check and done.returncode != 0:
        sys.exit(f"git {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout


def read_list(path=LIST):
    ours, prune = [], []
    for number, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        kind, _, value = line.partition(" ")
        value = value.strip()
        if kind == "keep":
            continue
        if kind not in ("ours", "prune") or not value:
            sys.exit(f"{path.name}:{number}: expected `ours <file>`, `prune <pattern>` or `keep <pattern> # why`, got {raw!r}")
        (ours if kind == "ours" else prune).append(value)
    return ours, prune


def read_keep(path=LIST):
    keep = []
    for number, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if line.startswith("keep "):
            pattern, hash_, why = line[5:].partition("#")
            if not hash_ or not why.strip() or not pattern.strip():
                sys.exit(f"{path.name}:{number}: `keep <pattern> # why` needs a reason after the #")
            keep.append(pattern.strip())
    return keep


def matcher(pattern):
    """A path pattern as a regex: `**` crosses folders, `*` and `?` stay inside one."""
    out, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**", i):
            out += ".*"
            i += 2
        elif pattern[i] == "*":
            out += "[^/]*"
            i += 1
        elif pattern[i] == "?":
            out += "[^/]"
            i += 1
        else:
            out += re.escape(pattern[i])
            i += 1
    return re.compile(out + r"\Z")


def pruned(paths, patterns):
    regexes = [matcher(p) for p in patterns]
    return [p for p in paths if any(r.match(p) for r in regexes)]


def tracked():
    return [p for p in git("ls-files").split("\n") if p]


def attribute_block(ours):
    return "\n".join([BEGIN, *(f"{path} merge=ours" for path in sorted(ours)), END]) + "\n"


def current_block(text):
    start, stop = text.find(BEGIN), text.find(END)
    if start < 0 or stop < 0:
        return None
    return text[start:stop + len(END)] + "\n"


def cmd_setup(_):
    ours, _ = read_list()
    text = ATTRIBUTES.read_text(encoding="utf-8")
    block = attribute_block(ours)
    existing = current_block(text)
    if existing is None:
        text = text.rstrip("\n") + "\n\n" + block
    else:
        text = text.replace(existing, block)
    ATTRIBUTES.write_text(text, encoding="utf-8")
    git("config", "merge.ours.driver", "true")
    print(f".gitattributes: {len(ours)} fork-owned files; merge.ours.driver set in this clone")
    return 0


def cmd_check(args):
    ours, prune = read_list()
    problems = []
    existing = current_block(ATTRIBUTES.read_text(encoding="utf-8"))
    if existing != attribute_block(ours):
        problems.append("the fork-owned block of .gitattributes is out of date: run `python3 tools/fork_sync.py setup`")
    for path in ours:
        if not (ROOT / path).exists():
            problems.append(f"`ours {path}` names a file that is not in the tree: remove it, or move it to `prune`")
    for path in pruned(tracked(), prune):
        problems.append(f"{path} is in the tree but matches a `prune` line (git rm it, or drop the line)")
    driver = git("config", "--get", "merge.ours.driver", check=False).strip()
    if args.require_driver and driver != "true":
        problems.append("merge.ours.driver is not set in this clone: run `python3 tools/fork_sync.py setup`")
    for problem in problems:
        print(problem)
    return 1 if problems else 0


def unmerged():
    return [p for p in git("diff", "--name-only", "--diff-filter=U").split("\n") if p]


def cmd_resolve(_):
    ours, prune = read_list()
    kept, dropped = [], []
    for path in unmerged():
        if pruned([path], prune):
            git("rm", "-rqf", "--ignore-unmatch", "--", path)
            dropped.append(path)
        elif path in ours:
            git("checkout", "--ours", "--", path)
            git("add", "--", path)
            kept.append(path)
    gone = pruned(tracked(), prune)
    for start in range(0, len(gone), 200):
        git("rm", "-rqf", "--ignore-unmatch", "--", *gone[start:start + 200])
    dropped += gone
    print(f"kept our version of {len(kept)} file(s); removed {len(dropped)} pruned path(s)")
    left = unmerged()
    for path in left:
        print(f"still conflicted, resolve by hand: {path}")
    return 1 if left else 0


def cmd_drift(_):
    _, prune = read_list()
    if git("rev-parse", "--verify", "--quiet", UPSTREAM_REF, check=False).strip() == "":
        print(f"{UPSTREAM_REF} is not fetched; see docs/event-horizon/sync.md, section 1")
        return 2
    upstream = [p for p in git("ls-tree", "-r", "--name-only", UPSTREAM_REF).split("\n") if p]
    have = set(tracked())
    missing = [p for p in upstream if p not in have]
    unlisted = [p for p in missing if not pruned([p], prune)]
    for path in unlisted:
        print(path)
    print(f"{len(unlisted)} upstream path(s) are missing here and not on the prune list ({len(missing)} missing in all)")
    return 1 if unlisted else 0


LINK = re.compile(r"(?<!!)\[([^\]\n]*)\]\(([^)\s#]+)(#[^)\s]*)?\)")
HREF = re.compile(r'href="(?![A-Za-z][A-Za-z0-9+.-]*:)([^"#]+)')


def target_exists(source, target):
    if re.match(r"[A-Za-z][A-Za-z0-9+.-]*:", target) or target.startswith("/"):
        return True
    return (ROOT / source).parent.joinpath(target).resolve().exists()


def cmd_links(args):
    dead = 0
    for source in tracked():
        if not source.endswith(".md") or not (ROOT / source).is_file():
            continue
        lines, fenced, changed = (ROOT / source).read_text(encoding="utf-8").split("\n"), False, False
        for i, line in enumerate(lines):
            if line.lstrip().startswith("```"):
                fenced = not fenced
            if fenced:
                continue

            def unlink(match):
                nonlocal dead, changed
                if target_exists(source, match.group(2)):
                    return match.group(0)
                dead += 1
                print(f"{source}: {match.group(2)}")
                if args.fix:
                    changed = True
                    return match.group(1)
                return match.group(0)

            lines[i] = LINK.sub(unlink, line)
            for href in HREF.findall(line):
                if not target_exists(source, href):
                    dead += 1
                    print(f"{source}: href {href} (not fixed: HTML)")
        if changed:
            (ROOT / source).write_text("\n".join(lines), encoding="utf-8")
    print(f"{dead} dead relative link(s)" + (" (links unlinked)" if args.fix and dead else ""))
    return 0 if dead == 0 or args.fix else 1


UP = r"(?:horizon-rust|horizonrust|playhorizon|discord\.gg/playhorizon)"
UPSTREAM = re.compile(UP)
# Rewrites that keep a line true without a link. In order; each applies to a whole line of prose.
REWRITES = [
    (re.compile(r"\[(#\d+)\]\(https?://github\.com/horizon-rust/([\w.-]+)/(?:issues|pull)/\d+\)"), r"upstream/\2\1"),
    (re.compile(r"\[([^\]]+)\]\(https?://[^)\s]*" + UP + r"[^)\s]*\)"), r"\1"),
    (re.compile(r"<https?://[^>\s]*" + UP + r"[^>\s]*>"), "upstream"),
    (re.compile(r"(?:https?://)?github\.com/horizon-rust/([\w.-]+)/(?:issues|pull)/(\d+)"), r"upstream/\1#\2"),
    (re.compile(r"https?://github\.com/horizon-rust/([\w.-]+)(?:/[^\s)>`'\"]*)?"), r"upstream/\1"),
    (re.compile(r"\bhorizon-rust/(horizon[\w.-]*)"), r"upstream/\1"),
]
PROSE = (".md", ".txt")


def prose_line(path, line):
    """A line a rewrite may touch: any line of a text document, a comment line of code."""
    if path.endswith(PROSE):
        return True
    stripped = line.lstrip()
    return path.endswith((".rs", ".toml", ".py", ".sh", ".yml", ".yaml", ".nix")) and stripped.startswith(("//", "#"))


def scan_refs(fix):
    keep = [matcher(p) for p in read_keep()]
    found = []
    for path in tracked():
        if any(k.match(path) for k in keep) or not (ROOT / path).is_file():
            continue
        try:
            lines = (ROOT / path).read_text(encoding="utf-8").split("\n")
        except UnicodeDecodeError:
            continue
        changed = False
        for i, line in enumerate(lines):
            if not UPSTREAM.search(line):
                continue
            if fix and prose_line(path, line):
                new = line
                for pattern, replacement in REWRITES:
                    new = pattern.sub(replacement, new)
                if new != line:
                    lines[i], changed, line = new, True, new
            if UPSTREAM.search(line):
                found.append(f"{path}:{i + 1}: {line.strip()[:120]}")
        if changed:
            (ROOT / path).write_text("\n".join(lines), encoding="utf-8")
    return found


def cmd_refs(args):
    found = scan_refs(args.fix)
    for line in found:
        print(line)
    print(f"{len(found)} reference(s) to upstream outside the README and the `keep` lines of tools/fork_owned.txt")
    return 1 if found else 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("setup").set_defaults(run=cmd_setup)
    check = commands.add_parser("check")
    check.add_argument("--require-driver", action="store_true")
    check.set_defaults(run=cmd_check)
    commands.add_parser("resolve").set_defaults(run=cmd_resolve)
    commands.add_parser("drift").set_defaults(run=cmd_drift)
    refs = commands.add_parser("refs")
    refs.add_argument("--fix", action="store_true")
    refs.set_defaults(run=cmd_refs)
    links = commands.add_parser("links")
    links.add_argument("--fix", action="store_true")
    links.set_defaults(run=cmd_links)
    args = parser.parse_args(argv)
    return args.run(args)


if __name__ == "__main__":
    sys.exit(main())
