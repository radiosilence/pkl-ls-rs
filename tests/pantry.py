"""Lists what this server and pkl-lsp find wrong with https://github.com/apple/pkl-pantry.

    python3 tests/pantry.py <pkl-pantry> [<command that runs pkl-lsp>]

It runs the release build. The code in Pantry works, so an error is a mistake of the server's
and a warning may be one. This needs `pkl` on the PATH and the network, as the projects are
synced first. pkl-lsp writes a `.pkl-lsp` folder into the clone.
"""

import collections
import re
import tempfile

from bench import PANTRY, SERVERS, Server

SEVERITIES = {1: "error", 2: "warning", 3: "information", 4: "hint"}


def problems(command, home):
    """Every problem, as its file, line, column, severity and message."""
    server = Server(command, home)
    server.sync()
    paths = [
        path
        for path in sorted(PANTRY.glob("**/*"))
        if path.is_file() and (path.suffix == ".pkl" or path.name == "PklProject")
    ]
    for path in paths:
        server.open(path)
        server.wait_for_problems(path)
    found = set()
    for path in paths:
        # A module's problems are published again when more is known, so the last count.
        for problem in server.latest[path.as_uri()]:
            start = problem["range"]["start"]
            found.add(
                (
                    str(path.relative_to(PANTRY)),
                    start["line"] + 1,
                    start["character"] + 1,
                    SEVERITIES[problem.get("severity", 1)],
                    problem["message"],
                )
            )
    server.stop()
    return found


def show(title, found):
    groups = collections.defaultdict(list)
    for file, line, column, severity, message in sorted(found):
        kind = re.sub(r"`[^`]*`+", "`…`", message.split("\n")[0])
        groups[severity, kind].append(f"{file}:{line}:{column} {message!r}")
    print(f"\n{title}: {len(found)}")
    for (severity, kind), places in sorted(groups.items(), key=lambda it: -len(it[1])):
        print(f"  {len(places)} × {severity}: {kind}")
        for place in places:
            print(f"      {place}")


with tempfile.TemporaryDirectory() as home:
    theirs, ours = (problems(command, home) for command in SERVERS.values())
show("Both", ours & theirs)
show("Only pkl-lsp", theirs - ours)
show("Only pkl-ls-rs", ours - theirs)
for name, found in (("pkl-lsp", theirs), ("pkl-ls-rs", ours)):
    counts = collections.Counter(severity for _, _, _, severity, _ in found)
    print(f"\n{name}: {len(found)} problems, {dict(counts)}")
