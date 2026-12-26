"""Times this server against pkl-lsp on a clone of https://github.com/apple/pkl-pantry.

    cargo build --release
    python3 tests/bench.py <pkl-pantry> [<command that runs pkl-lsp>]

BENCHMARKS.md has the results and what they mean. This needs `pkl` on the PATH and the network,
as the projects are synced first. pkl-lsp writes a `.pkl-lsp` folder into the clone.
"""

import json
import os
import pathlib
import queue
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
PANTRY = pathlib.Path(sys.argv[1]).resolve()
SERVERS = {
    "pkl-lsp": shlex.split(sys.argv[2] if len(sys.argv) > 2 else "pkl-lsp"),
    "pkl-ls-rs": [str(ROOT / "target/release/pkl-ls-rs")],
}
# 1,100 lines, which is about as long as a module written by hand gets.
MODULE = PANTRY / "packages/com.github.actions/Workflow.pkl"
# pkl-lsp only syncs projects with a `pkl` that it is told of.
SETTINGS = {"pkl.cli.path": shutil.which("pkl")}
STARTS = 10
# A virtual machine compiles what runs often, so most is only measured after a while.
WARM_UP, REPEATS = 300, 100
OPEN = 200


class Server:
    def __init__(self, command, home):
        env = dict(os.environ, HOME=home, XDG_CACHE_HOME=home)
        self.begun = time.perf_counter()
        self.process = subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            env=env,
        )
        self.count = 0
        self.version = 1
        self.answers = queue.Queue()
        self.problems = queue.Queue()
        self.latest = {}
        self.failures = []
        threading.Thread(target=self.read, daemon=True).start()
        self.request(
            "initialize",
            {
                "processId": None,
                "rootUri": PANTRY.as_uri(),
                "workspaceFolders": [{"uri": PANTRY.as_uri(), "name": "pantry"}],
                "capabilities": {
                    "textDocument": {"publishDiagnostics": {"versionSupport": True}},
                    "workspace": {"configuration": True, "workspaceFolders": True},
                },
            },
        )
        self.started = (time.perf_counter() - self.begun) * 1000
        self.send({"method": "initialized", "params": {}})

    def read(self):
        output = self.process.stdout
        while True:
            length = 0
            while line := output.readline().strip():
                if line.lower().startswith(b"content-length"):
                    length = int(line.split(b":")[1])
            if not length:
                return
            message = json.loads(output.read(length))
            method = message.get("method")
            if method == "textDocument/publishDiagnostics":
                at, params = time.perf_counter(), message["params"]
                self.latest[params["uri"]] = params["diagnostics"]
                self.problems.put((at, params))
            elif method == "window/showMessage" and message["params"]["type"] == 1:
                self.failures.append(message["params"]["message"])
            elif method and "id" in message:
                items = (message.get("params") or {}).get("items", [])
                settings = [SETTINGS.get(item.get("section")) for item in items]
                self.send({"id": message["id"], "result": settings})
            elif "id" in message:
                self.answers.put(message)

    def send(self, message):
        body = json.dumps({"jsonrpc": "2.0", **message}).encode()
        self.process.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        self.process.stdin.flush()

    def request(self, method, params):
        self.count += 1
        self.send({"id": self.count, "method": method, "params": params})
        while True:
            answer = self.answers.get(timeout=120)
            if answer["id"] == self.count:
                return answer

    def sync(self):
        """Syncs the projects, which pkl-lsp cannot until it has read its settings."""
        for _ in range(10):
            self.failures.clear()
            answer = self.request("pkl/syncProjects", None)
            if "error" not in answer and not self.failures:
                return
            time.sleep(1)
        sys.exit(f"The projects were not synced: {self.failures or answer}")

    def open(self, path):
        document = {
            "uri": path.as_uri(),
            "languageId": "pkl",
            "version": 1,
            "text": path.read_text(),
        }
        self.send(
            {"method": "textDocument/didOpen", "params": {"textDocument": document}}
        )

    def wait_for_problems(self, path):
        while True:
            at, params = self.problems.get(timeout=120)
            if params["uri"] == path.as_uri():
                return at

    def edit(self, path, text):
        """The time from an edit until the problems of the new text are known."""
        self.version += 1
        while not self.problems.empty():
            self.problems.get()
        params = {
            "textDocument": {"uri": path.as_uri(), "version": self.version},
            "contentChanges": [{"text": text}],
        }
        begun = time.perf_counter()
        self.send({"method": "textDocument/didChange", "params": params})
        return (self.wait_for_problems(path) - begun) * 1000

    def time(self, method, params):
        begun = time.perf_counter()
        answer = self.request(method, params)
        taken = (time.perf_counter() - begun) * 1000
        assert answer.get("result"), f"{method} has no answer: {answer}"
        return taken

    def usage(self):
        """Memory in MB, and processor time in seconds."""
        fields = ["ps", "-o", "rss=,time=", "-p", str(self.process.pid)]
        output = subprocess.run(fields, capture_output=True, text=True, check=True)
        memory, processor = output.stdout.split()
        seconds = 0.0
        for part in processor.split(":"):
            seconds = seconds * 60 + float(part)
        return int(memory) / 1024, seconds

    def stop(self):
        self.process.kill()
        self.process.wait()


def position(text, before, after):
    """Where some text that is followed by other text ends."""
    offset = text.index(before + after) + len(before)
    line_start = text.rfind("\n", 0, offset) + 1
    return {"line": text.count("\n", 0, offset), "character": offset - line_start}


def measure(command, home):
    # Both keep what they learn of the projects, so every start after this has it.
    server = Server(command, home)
    server.sync()
    server.stop()

    result = {}
    starts, firsts = [], []
    for _ in range(STARTS):
        server = Server(command, home)
        starts.append(server.started)
        server.open(MODULE)
        firsts.append((server.wait_for_problems(MODULE) - server.begun) * 1000)
        server.stop()
    result["Starting, ms"] = starts
    result["Starting and checking a module, ms"] = firsts

    server = Server(command, home)
    text = MODULE.read_text()
    server.open(MODULE)
    server.wait_for_problems(MODULE)
    result["Memory with that module open, MB"] = [server.usage()[0]]
    edits = [text + "\n" * (1 + index % 2) for index in range(WARM_UP + REPEATS)]
    times = [server.edit(MODULE, edited) for edited in edits]
    result["Checking it after the first edit, ms"] = times[:1]
    result["Checking it after an edit, ms"] = times[WARM_UP:]
    options = {"options": {"tabSize": 2, "insertSpaces": True}}
    # A member of what is known only from the types of two calls.
    caret = {"position": position(text, "keyjob.", "value.needs is")}
    requests = [
        ("Hover, ms", "hover", caret),
        ("Definition, ms", "definition", caret),
        ("Completion, ms", "completion", caret),
        ("Formatting, ms", "formatting", options),
    ]
    for name, method, params in requests:
        if method == "formatting":
            # There has to be something to change.
            server.edit(MODULE, text.replace(" = ", "  =  "))
        params = {"textDocument": {"uri": MODULE.as_uri()}, **params}
        method = f"textDocument/{method}"
        times = [server.time(method, params) for _ in range(WARM_UP + REPEATS)]
        result[name] = times[WARM_UP:]
    others = sorted((PANTRY / "packages").glob("**/*.pkl"))
    others = [path for path in others if path != MODULE][: OPEN - 1]
    # One by one, as pkl-lsp can stop answering when they come all at once.
    for path in others:
        server.open(path)
        server.wait_for_problems(path)
    memory, processor = server.usage()
    result[f"Memory with {OPEN} modules open, MB"] = [memory]
    result["Processor time for all of the above, s"] = [processor]
    server.stop()
    return result


def show(values):
    middle = statistics.median(values)
    text = f"{middle:.1f}" if middle < 100 else f"{middle:.0f}"
    if len(values) > 1:
        low, *_, high = statistics.quantiles(values, n=20)
        text += f" ({low:.1f}–{high:.1f})"
    return text


def main():
    print("load average", *(f"{load:.1f}" for load in os.getloadavg()))
    results = {}
    for name, command in SERVERS.items():
        with tempfile.TemporaryDirectory() as home:
            results[name] = measure(command, home)
    print(f"| | {' | '.join(results)} |")
    print("| --- |" + " ---: |" * len(results))
    for key in results["pkl-ls-rs"]:
        print(f"| {key} | {' | '.join(show(it[key]) for it in results.values())} |")
    print("load average", *(f"{load:.1f}" for load in os.getloadavg()))


if __name__ == "__main__":
    main()
