"""One loopback test upstream for a real gateway and the Windows Edge pixel probe."""
import argparse
import gzip
import json
from pathlib import Path
import secrets
import socket
import struct
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent


def crc(data):
    """BYOND content ID of this fixture's static DMI and synthetic gzip bundle."""
    state = 0xffffffff
    for byte in data:
        state ^= byte << 24
        for _ in range(8):
            state = ((state << 1) ^ (0xaf if state >> 31 else 0)) & 0xffffffff
    return state


def pack(fmt, *values):
    return struct.pack("<" + fmt, *values)


def encode(body, word):
    # Codec for the two local test peers only.
    checksum = 0
    out = bytearray()
    for byte in body:
        out.append((byte + checksum + (word >> (checksum % 32))) & 255)
        checksum = (checksum + byte) & 255
    return out + bytes([checksum])


class Game:
    def __init__(self, sock, marker):
        self.sock = sock
        self.reader = sock.makefile("rb")
        kind, hello = self.read(first=True)
        assert kind == 1 and len(hello) == 22
        major, minor, seed = struct.unpack_from("<3I", hello)
        assert major == 516
        self.word = (seed + (minor << 16) + major) & 0xffffffff
        self.send(1, pack("II3BII", 516, 1689, 1, 1, 1, (-0x71bd632f) & 0xffffffff, 0))
        # The private gateway process receives this one-time local marker.
        # Compare the expected encoding directly. No stock auth is involved.
        assert self.read() == (26, encode(marker, self.word))

    def read(self, first=False):
        if not first and len(self.reader.read(2)) != 2:
            raise EOFError
        header = self.reader.read(4)
        if len(header) != 4:
            raise EOFError
        kind, size = struct.unpack(">HH", header)
        assert size <= 4096
        body = self.reader.read(size)
        assert len(body) == size
        return kind, body

    def send(self, kind, body):
        data = encode(body, self.word)
        self.sock.sendall(struct.pack(">HH", kind, len(data)) + data)

    def expect(self, kind, body):
        while True:
            received, data = self.read()
            if received in (11, 13, 22, 25, 216):
                continue
            if received == kind and data == encode(body, self.word):
                return
            raise ValueError(f"fixture expected game message {kind}, received type {received}")

    def ready(self):
        self.expect(105, b"\x0e")
        self.expect(183, b"")

    def transfer(self, slot, offer, chunk, *, preload=False):
        request = pack("I", slot)
        # One-slot preloads repeat the slot to select the bulk archive path.
        self.expect(60, request * 2 if preload else request)
        self.send(159, offer)
        self.expect(159, offer[:8] + pack("BI", 0, 1))
        self.send(159, chunk)
        print(f"Delivered fixture slot {slot}", flush=True)


def scene(game):
    # Geometry, tile runs and the centered wearer come from the published
    # equipment fixture. Only the base icon, hand definitions and parent
    # overlay links below are needed for this five-stage scene.
    rows = [(int(kind), bytes.fromhex(body)) for kind, body in
            (line.split() for line in (HERE.parents[1] / "reverse-equipment/516.1689.frames").read_text().splitlines())]
    wearer = bytearray(rows[1][1])
    floor = bytearray(rows[5][1])
    struct.pack_into("<I", wearer, 12, 1)
    struct.pack_into("<I", floor, 10, 1)
    game.send(113, pack("IB", 1, 0))
    game.send(17, pack("H", 32) + b"nexthand\0\0Commands\0" + bytes([0, 2, 0, 0]))
    for kind, body in (rows[4], (38, floor), rows[6], (38, wearer), rows[2], rows[13]):
        game.send(kind, body)
    hands = {}
    for item in json.loads((HERE / "type159.json").read_text()):
        parts = hands.setdefault(item["slot"], [])
        assert len(parts) == item["part"]
        parts.append(bytes.fromhex(item["body"]))
    for stage, app in enumerate([4, 7, None, 4], start=1):
        game.expect(2, pack("BBHBIB", 2, 0, 32, 2, 1, 0))
        if stage in (1, 2):
            slot = stage + 1
            offer, chunk = hands[slot]
            game.send(14, offer[:4] + b"\x0c")
            # Synthetic unnamed image. Its app ID and slot are the observed
            # live pair. The fixture DMI produced by DDMI has an empty state.
            child = (pack("I2xI3xHH", app, slot, 32, 32) + bytes(4) +
                     bytes([2, 4, 0, 0, 0, 0, 0, 1, 255, 255, 0, 0]) +
                     pack("HHHfBB", 0, 0, 0, -1, 0, 0))
            game.send(38, child)
        parent = wearer if app is None else wearer[:-10] + pack("HI", 1, app) + wearer[-8:]
        game.send(38, parent)
        if stage in (1, 2):
            game.transfer(slot, offer, chunk)
        print(f"Fixture stage {stage}", flush=True)


def run(binary):
    # Only the browser side is exposed to the test guest. The fake upstream
    # binds an ephemeral loopback port and accepts just the gateway we launch.
    with tempfile.TemporaryDirectory() as temp, socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        listener.settimeout(120)
        marker = secrets.token_hex(24).encode()
        path = Path(temp) / "local-test-marker"
        path.write_bytes(marker)
        cmd = [binary, "bridge", f"byond://127.0.0.1:{listener.getsockname()[1]}",
               "--auth", path, "--bind", "192.168.77.1", "--http", "8080", "--ws", "8080"]
        process = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            sock, _ = listener.accept()
            with sock:
                sock.settimeout(60)
                game = Game(sock, marker)
                source = (HERE.parents[1] / "equipment.dmi").read_bytes()
                name = b"equipment.dmi\0"
                record = (pack("IBBIIII", 17 + len(name) + len(source), 1, 3, crc(source), 0, 0, len(source))
                          + name + source)
                packed = gzip.compress(record, mtime=0)
                tid = crc(packed)
                game.send(14, pack("IBIB", 0xcc56f120, 0, crc(source), 3))
                game.send(205, b"")
                game.transfer(1, pack("4IBI", tid, 0xffffffff, 0, 2, 1, len(record)) +
                              b"\x0aresources\0##action=load_rsc\0\x01" + pack("I", len(packed)),
                              pack("5I", tid, 0xffffffff, 1, 2, 0) + packed, preload=True)
                game.ready()
                scene(game)
                try:
                    while game.read()[0] != 30:
                        pass
                except EOFError:
                    pass
        finally:
            process.terminate()
            process.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("gateway", type=Path)
    run(parser.parse_args().gateway.resolve())
