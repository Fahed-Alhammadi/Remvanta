#!/usr/bin/env python3
"""Checks that relative links in the Markdown files point at files that exist."""
import pathlib
import re
import sys

root = pathlib.Path(".")
skip = {"node_modules", "target", ".git", "Keys"}
missing = []
for md in root.rglob("*.md"):
    if skip & set(md.parts) or md.name == "CLAUDE.md":
        continue
    for target in re.findall(r"\]\(([^)\s]+)\)", md.read_text(encoding="utf-8")):
        if re.match(r"^(https?:|mailto:|#)", target):
            continue
        path = (md.parent / target.split("#")[0]).resolve()
        if not path.exists():
            missing.append(f"{md}: {target}")
if missing:
    print("\n".join(missing))
    sys.exit(1)
print("links ok")
