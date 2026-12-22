"""The editor's side of Godot's remote debugger, just enough to set breakpoints, step and read variables."""
import socket
import struct
import subprocess


def pad(raw):
    return raw + b"\0" * (-len(raw) % 4)


def encode(v):
    if isinstance(v, bool):
        return struct.pack("<II", 1, v)
    if isinstance(v, int):
        return struct.pack("<Iq", 2 | 1 << 16, v)
    if isinstance(v, str):
        return struct.pack("<II", 4, len(v.encode())) + pad(v.encode())
    return struct.pack("<II", 28, len(v)) + b"".join(map(encode, v))


def decode(b, at=0):
    head, = struct.unpack_from("<I", b, at)
    kind, wide = head & 0xFF, head >> 16 & 1
    at += 4
    if kind == 0:
        return None, at
    if kind == 1:
        return bool(struct.unpack_from("<I", b, at)[0]), at + 4
    if kind == 2:
        return struct.unpack_from("<q" if wide else "<i", b, at)[0], at + (8 if wide else 4)
    if kind == 3:
        return struct.unpack_from("<d" if wide else "<f", b, at)[0], at + (8 if wide else 4)
    if kind in (4, 21):
        n, = struct.unpack_from("<I", b, at)
        return b[at + 4 : at + 4 + n].decode(), at + 4 + n + (-n % 4)
    if kind == 24:  # object, sent as its id
        return f"<object {struct.unpack_from('<Q', b, at)[0]}>", at + 8
    if kind == 25:  # Callable: Godot sends the type only
        return "<Callable>", at
    if kind == 30:  # a list of whole numbers
        n, = struct.unpack_from("<I", b, at)
        return list(struct.unpack_from(f"<{n}i", b, at + 4)), at + 4 + 4 * n
    if kind in (27, 34):  # Dictionary, a list of texts
        for wide in (head >> 16 & 3, head >> 18 & 3) if kind == 27 else ():
            if wide:  # the type of the keys or the values, a number or a name
                at = decode(b"\4\0\0\0" + b[at:])[1] + at - 4 if wide & 2 else at + 4
        n, = struct.unpack_from("<I", b, at)
        at, out = at + 4, []
        for _ in range(n & 0x7FFFFFFF):
            if kind == 34:
                size, = struct.unpack_from("<I", b, at)
                v, at = b[at + 4 : at + 4 + size].rstrip(b"\0").decode(), at + 4 + size + -size % 4
            else:
                key, at = decode(b, at)
                v, at = decode(b, at)
                v = (key, v)
            out.append(v)
        return out if kind == 34 else dict(out), at
    if kind == 28:
        if head >> 16 & 3:  # a typed list: first the type, a number or a name
            at = decode(b"\4\0\0\0" + b[at:])[1] + at - 4 if head >> 16 & 2 else at + 4
        n, = struct.unpack_from("<I", b, at)
        at, out = at + 4, []
        for _ in range(n & 0x7FFFFFFF):
            v, at = decode(b, at)
            out.append(v)
        return out, at
    raise ValueError(f"variant type {kind}")


class Game:
    def __init__(self, godot, project, breakpoints=(), args=()):
        server = socket.create_server(("127.0.0.1", 0))
        server.settimeout(30)
        port = server.getsockname()[1]
        spots = ",".join(f"{path}:{line}" for path, line in breakpoints)
        command = [godot, "--headless", "--path", str(project), "--remote-debug", f"tcp://127.0.0.1:{port}", *args]
        if spots:
            command += ["--breakpoints", spots]
        self.process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        self.socket = server.accept()[0]
        self.socket.settimeout(30)
        self.thread = 1
        self.output = []

    def read(self, n):
        out = b""
        while len(out) < n:
            part = self.socket.recv(n - len(out))
            if not part:
                raise EOFError
            out += part
        return out

    def send(self, message, *data):
        raw = encode([message, self.thread, list(data)])
        self.socket.sendall(struct.pack("<I", len(raw)) + raw)

    def wait(self, wanted):
        """The data of the next `wanted` message, or None when the game ends first."""
        try:
            while True:
                size, = struct.unpack("<I", self.read(4))
                try:
                    message, thread, data = decode(self.read(size))[0]
                except ValueError as unknown:
                    print("can't read a message:", unknown)
                    continue
                if message == "output":
                    self.output += data[0] if isinstance(data[0], list) else data
                if message == wanted:
                    self.thread = thread
                    return data
        except (EOFError, ConnectionResetError):
            return None

    def stop(self):
        """Waits for the next stop: (reason, stack, variables of the top function)."""
        found = self.wait("debug_enter")
        if not found:
            return None
        self.send("get_stack_dump")
        dump = self.wait("stack_dump")[1:]
        stack = [f"{dump[i]}:{dump[i + 1]} {dump[i + 2]}" for i in range(0, len(dump), 3)]
        self.send("get_stack_frame_vars", 0)
        count = self.wait("stack_frame_vars")[0]
        variables = [self.wait("stack_frame_var") for _ in range(count)]
        return found[1], stack, {v[0]: v[3] for v in variables if v[1] in (0, 1)}
