#!/usr/bin/env python3
"""Nothing in the tree is a real person's, project's or server's (CLAUDE.md § 4, ARCHITECTURE.md § Testing and CI).

PERSONAL_DENYLIST holds the words that must not be in any file or path: names, hostnames, addresses, ids, the
names of the author's own projects, one per line or separated by commas, compared without regard to case. The
list is a CI secret, so that it is never committed; a run without it (a pull request from a fork, a
contributor's machine) says so and passes. What is found is printed as file and line, never as the word.

A word may stand where it says where devbox comes from: in LICENSE, in the address of one of the repositories
devbox is made with (`<owner>/devbox`, `/moi`, `/standards`), in the Go module path, and in the address of its
installer (`get.<domain>/devbox/install.sh`).

    scripts/check-personal.py        # in the repository; exit 1 when a word is found
"""
import os
import re
import subprocess
import sys

OWN_FILES = {"LICENSE"}
REPOSITORIES = "(?:devbox|moi|standards)"


def own(word):
    """The places where `word` is devbox's own identity."""
    w = re.escape(word)
    name = rf"[A-Za-z0-9_.-]*{w}[A-Za-z0-9_.-]*"
    return re.compile(
        "|".join(
            [
                rf"(?:github\.com|ghcr\.io)[/:]{name}/{REPOSITORIES}\b",
                rf"\b{name}/{REPOSITORIES}\b",
                rf"\bget\.{name}/(?:devbox|moi)/install\.sh",
                rf"\bget\.{name}\b",
            ]
        ),
        re.IGNORECASE,
    )


def main():
    words = [w.strip() for w in re.split(r"[,\n]", os.environ.get("PERSONAL_DENYLIST", "")) if w.strip()]
    if not words:
        print("PERSONAL_DENYLIST is not set: names of a real person, project or server are not looked for in this run")
        return 0
    listed = subprocess.run(["git", "ls-files", "-z"], check=True, capture_output=True).stdout.decode()
    files = [f for f in listed.split("\0") if f]
    found = []
    for word in words:
        allowed, low = own(word), word.lower()
        for path in files:
            if low in path.lower():
                found.append(f"{path} (its path)")
            if path in OWN_FILES or not os.path.lexists(path):
                continue
            if os.path.islink(path):
                text = os.readlink(path)
            elif os.path.isfile(path):
                with open(path, "rb") as file:
                    text = file.read().decode("utf-8", "replace")
            else:
                continue
            if low not in text.lower():
                continue
            for number, line in enumerate(text.split("\n"), 1):
                if low in allowed.sub("", line).lower():
                    found.append(f"{path}:{number}")
    if found:
        print("✗ a word of PERSONAL_DENYLIST is in the tree (use an invented name; the word itself is not printed):")
        print("\n".join(sorted(set(found))))
        return 1
    print(f"PERSONAL_DENYLIST: none of its {len(words)} words is in the tree")
    return 0


if __name__ == "__main__":
    sys.exit(main())
