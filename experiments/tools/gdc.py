"""Writes Godot's compiled script format (.gdc) directly, with an Ember line number on every token.

Input is a "lowered" file: what the future compiler would hand to Godot. Each line is

    <ember line>| <GDScript, indented with tabs>

A line without a number keeps the number of the line above. There is no Ember parser here: the lowering is
written by hand, only the file format and the engine's reaction to it are under test.
"""
import re
import struct
import sys

VERSION = 101  # GDScriptTokenizerBuffer::TOKENIZER_VERSION, Godot 4.5 to 4.8

# Same order as GDScriptTokenizer::Token::Type.
NAMES = """EMPTY ANNOTATION IDENTIFIER LITERAL < <= > >= == != and or not && || ! & | ~ ^ << >> + - * ** / % = += -= *= **= /= %=
<<= >>= &= |= ^= if elif else for while break continue pass return match when as assert await breakpoint class class_name const
enum extends func in is namespace preload self signal static super trait var void yield [ ] { } ( ) , ; . .. ... : $ -> _
NEWLINE INDENT DEDENT PI TAU INF NAN""".split()
TYPE = {name: i for i, name in enumerate(NAMES)}
WORDS = {n for n in NAMES if re.fullmatch(r"[a-z_]+|PI|TAU|INF|NAN", n)}
OPERATORS = sorted((n for n in NAMES if not re.fullmatch(r"\w+", n)), key=len, reverse=True)
SCAN = re.compile(
    r'(?P<space>\s+)|(?P<comment>#.*)|(?P<string>[&^]?"(?:\\.|[^"\\])*")|(?P<float>\d+\.\d+)|(?P<int>\d+)'
    r"|(?P<annotation>@\w+)|(?P<word>\w+)|(?P<op>" + "|".join(map(re.escape, OPERATORS)) + ")"
)


def padded(text):
    raw = text.encode()
    return struct.pack("<I", len(raw)) + raw + b"\0" * (-len(raw) % 4)


def node_path(text):
    path, *subnames = text.split(":")
    names = [n for n in path.split("/") if n]
    head = struct.pack("<III", len(names) | 0x80000000, len(subnames), 1 if path.startswith("/") else 0)
    return struct.pack("<I", 22) + head + b"".join(padded(n) for n in names + subnames)


def variant(value):
    """Godot's encode_variant for the literals a script can hold."""
    kind, v = value
    if kind == "nil":
        return struct.pack("<I", 0)
    if kind == "bool":
        return struct.pack("<II", 1, v)
    if kind == "int":
        return struct.pack("<Iq", 2 | 1 << 16, v)
    if kind == "float":
        return struct.pack("<Id", 3 | 1 << 16, v)
    if kind == "name":
        return struct.pack("<I", 21) + padded(v)
    if kind == "path":
        return node_path(v)
    return struct.pack("<I", 4) + padded(v)


def literal(kind, text):
    if kind == "int":
        return "int", int(text)
    if kind == "float":
        return "float", float(text)
    prefix = {"&": "name", "^": "path"}.get(text[0], "string")
    body = text[text.index('"') + 1 : -1]
    return prefix, body.replace('\\"', '"').replace("\\n", "\n").replace("\\\\", "\\")


def read_lowered(text):
    """[(ember line, column, code)]"""
    out, line = [], 1
    for raw in text.splitlines():
        found = re.match(r"\s*(\d*)\|( ?)(.*)", raw)
        if not found:
            continue
        line = int(found[1] or line)
        code = found[3]
        body = code.lstrip("\t")
        if body and not body.startswith("#"):
            out.append((line, 1 + 4 * (len(code) - len(body)), body))
    return out


def as_text(lowered):
    """The same code as plain GDScript, to compare with."""
    return "".join("\t" * ((col - 1) // 4) + code + "\n" for _, col, code in read_lowered(lowered))


def compile_tokens(lowered):
    identifiers, constants, starts, tokens = {}, {}, [], []

    def indexed(table, key):
        return table.setdefault(key, len(table))

    for line, column, code in read_lowered(lowered):
        if tokens:
            starts.append((len(tokens), line, column))
        position = 0
        while position < len(code):
            m = SCAN.match(code, position)
            if not m:
                raise SyntaxError(f"ember line {line}: {code[position:]!r}")
            position = m.end()
            kind, text = m.lastgroup, m[0]
            if kind in ("space", "comment"):
                continue
            index = 0
            if kind == "annotation":
                token, index = TYPE["ANNOTATION"], indexed(identifiers, text)
            elif text in ("true", "false", "null"):
                token, index = TYPE["LITERAL"], indexed(constants, ("nil", 0) if text == "null" else ("bool", int(text == "true")))
            elif kind == "op" or text in WORDS:
                token = TYPE[text]
            elif kind == "word":
                token, index = TYPE["IDENTIFIER"], indexed(identifiers, text)
            else:
                token, index = TYPE["LITERAL"], indexed(constants, literal(kind, text))
            if index or token in (TYPE["ANNOTATION"], TYPE["IDENTIFIER"], TYPE["LITERAL"]):
                tokens.append(struct.pack("<II", token | index << 8 | 0x80, line))
            else:
                tokens.append(struct.pack("<BI", token, line))

    body = struct.pack("<IIII", len(identifiers), len(constants), len(starts), len(tokens))
    for name in identifiers:
        body += struct.pack("<I", len(name)) + bytes(b ^ 0xB6 for b in name.encode("utf-32-le"))
    body += b"".join(variant(c) for c in constants)
    body += b"".join(struct.pack("<II", i, line) for i, line, _ in starts)
    body += b"".join(struct.pack("<II", i, column) for i, _, column in starts)
    body += b"".join(tokens)
    return b"GDSC" + struct.pack("<II", VERSION, 0) + body


if __name__ == "__main__":
    data = compile_tokens(open(sys.argv[1]).read())
    open(sys.argv[2], "wb").write(data)
