"""A stand-in for the future `ember lsp` program: a few regular expressions behind the standard language server protocol.

Only the connection is under test, not the answers. It shows whole-project errors by checking every .ember file under the
root, not just the open one.
"""
import json
import pathlib
import re
import sys
from urllib.parse import unquote

WORDS = "class state go after every await when tween cooldown stays check find override void int float string bool if else return enter exit".split()
KINDS = ["keyword", "type", "function", "number", "comment", "string"]
SCAN = re.compile(r"(?P<comment>//.*)|(?P<string>\$?\"[^\"]*\")|(?P<number>\d+(?:\.\d+)?(?:s|deg)?\b)|(?P<word>\w+)")
docs, root = {}, None


def send(message):
    body = json.dumps({"jsonrpc": "2.0", **message}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()


def path_of(uri):
    return pathlib.Path(unquote(uri.removeprefix("file://")))


def texts():
    found = {p: p.read_text() for p in root.rglob("*.ember")}
    found.update({path_of(u): t for u, t in docs.items()})
    return found


def place(path, text, start, end):
    line = text.count("\n", 0, start)
    left = text.rfind("\n", 0, start) + 1
    return {"uri": path.as_uri(), "range": {"start": {"line": line, "character": start - left}, "end": {"line": line, "character": end - left}}}


def check():
    files = texts()
    functions = {m[1] for t in files.values() for m in re.finditer(r"\bvoid (\w+)\(", t)}
    for path, text in files.items():
        problems = [
            {**place(path, text, m.start(1), m.end(1)), "severity": 1, "code": "unknown-function", "message": f"There is no function {m[1]}()."}
            for m in re.finditer(r"^\s+(\w+)\(\);", text, re.M)
            if m[1] not in functions
        ]
        for p in problems:
            p.pop("uri")
        send({"method": "textDocument/publishDiagnostics", "params": {"uri": path.as_uri(), "diagnostics": problems}})


def tokens(text):
    data, last_line, last_col = [], 0, 0
    for number, line in enumerate(text.split("\n")):
        for m in SCAN.finditer(line):
            kind = m.lastgroup
            if kind == "word":
                kind = "keyword" if m[0] in WORDS else "type" if m[0][0].isupper() else "function" if line[m.end() :].startswith("(") else None
            if kind:
                data += [number - last_line, m.start() - (last_col if number == last_line else 0), len(m[0]), KINDS.index(kind), 0]
                last_line, last_col = number, m.start()
    return {"data": data}


def answer(method, params):
    uri = params.get("textDocument", {}).get("uri")
    text = docs.get(uri, "")
    if method == "initialize":
        global root
        root = path_of(params["rootUri"])
        legend = {"tokenTypes": KINDS, "tokenModifiers": []}
        return {"capabilities": {"semanticTokensProvider": {"legend": legend, "full": True}, "textDocumentSync": 1}}
    if method.endswith("semanticTokens/full"):
        return tokens(text)
    lines = text.split("\n")
    line = lines[params["position"]["line"]] if "position" in params else ""
    column = params.get("position", {}).get("character", 0)
    word = next((m[0] for m in re.finditer(r"\w+", line) if m.start() <= column <= m.end()), "")
    if method.endswith("completion"):
        if re.search(r"\bgo \w*$", line[:column]):
            return [{"label": s, "detail": "state", "kind": 7} for s in re.findall(r"\bstate (\w+)", text)]
        return [{"label": w, "kind": 14} for w in WORDS]
    if method.endswith("hover"):
        return {"contents": {"kind": "markdown", "value": "`after 5s` delays the line. Code below runs straight away."}} if word == "after" else None
    if method.endswith("definition"):
        return [place(p, t, m.start(1), m.end(1)) for p, t in texts().items() for m in re.finditer(rf"\b(?:void|state) ({word})\b", t)]
    return None


stdin = sys.stdin.buffer
while header := stdin.readline():
    length = int(header.split(b":")[1])
    stdin.readline()
    message = json.loads(stdin.read(length))
    method, params = message.get("method", ""), message.get("params") or {}
    if method == "textDocument/didOpen":
        docs[params["textDocument"]["uri"]] = params["textDocument"]["text"]
        check()
    elif method == "textDocument/didChange":
        docs[params["textDocument"]["uri"]] = params["contentChanges"][-1]["text"]
        check()
    elif "id" in message and method:
        send({"id": message["id"], "result": answer(method, params)})
