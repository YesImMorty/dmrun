"""Exercise native hello and world.Topic routing over loopback TCP."""
from contextlib import ExitStack, closing
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import tempfile
import time
import unittest


ROOT = Path(__file__).resolve().parents[2]
BINARY = Path(os.environ.get("DMRUN_BIN", ROOT / "server/target/release/dmrun")).resolve()
HOST = "127.0.0.1"
TIMEOUT = 3
TOPIC = 0x83
HELLO = 1


def frame(kind, body):
    return struct.pack(">HH", kind, len(body)) + body


# Only the public 516 hello is needed to distinguish the native service.
NATIVE_REQUEST = frame(HELLO, struct.pack("<IIIHHIH", 516, 276, 123, 17, 1689, 0, 0x4000))


def request(kind, query=b""):
    if kind == HELLO:
        return NATIVE_REQUEST
    return frame(TOPIC, bytes(5) + b"?" + query + b"\0")


def connect(port):
    return socket.create_connection((HOST, port), timeout=TIMEOUT)


def http(port, path):
    with closing(HTTPConnection(HOST, port, timeout=TIMEOUT)) as conn:
        conn.request("GET", path)
        response = conn.getresponse()
        return response.status, response.read()


def room_source(name):
    return (
        f'/world/name = "{name}"\n'
        '/world/Topic(query, Addr, Master, Keys)\n'
        '    if(query == "arguments")\n'
        '        return "[query]|[args.len]|[Addr]|[isnull(Master)]|[isnull(Keys)]"\n'
        '    if(!istext(query))\n'
        '        return "nontext:isnull=[isnull(query)]"\n'
        '    return "echo:[query]"\n'
    )


class NativeTopicPorts(unittest.TestCase):
    def check_reply(self, sock, kind, expected_text=b""):
        with sock.makefile("rb") as reader:
            header = reader.read(4)
            self.assertEqual(len(header), 4, "closed before the response header")
            actual, size = struct.unpack(">HH", header)
            self.assertEqual(actual, kind)
            body = reader.read(size)
            self.assertEqual(len(body), size)
            if kind == TOPIC:
                self.assertEqual(body, b"\x06" + expected_text + b"\0")
            else:
                self.assertGreater(size, 0, "empty native hello reply")

    def check_ports(self, mode, web, native, topic):
        if mode != "shared":
            # Dedicated listeners must close on the other protocol.
            for port, wrong in [(native, request(TOPIC, b"wrong-port")), (topic, NATIVE_REQUEST)]:
                if port is not None:
                    with connect(port) as sock:
                        sock.sendall(wrong)
                        try:
                            self.assertEqual(sock.recv(1), b"")
                        except ConnectionResetError:
                            pass

        # Both signatures start with zero. Hold each after exactly that byte
        # until another whole exchange on every enabled service has finished.
        with ExitStack() as stack:
            services = [(port, kind) for port, kind in ((native, HELLO), (topic, TOPIC))
                        if port is not None]
            partial = []
            for port, kind in services:
                packet = request(kind, b"split")
                sock = stack.enter_context(connect(port))
                sock.sendall(packet[:1])
                partial.append((sock, kind, packet[1:]))

            for port, kind in services:
                with connect(port) as sock:
                    sock.sendall(request(kind, b"independent"))
                    self.check_reply(sock, kind, b"echo:independent")

            status, body = http(web, "/byond-topic?http")
            if topic is None:
                self.assertEqual(status, 404)
            else:
                self.assertEqual((status, body), (200, b"echo:http"))

            for sock, kind, remainder in reversed(partial):
                sock.sendall(remainder)
                self.check_reply(sock, kind, b"echo:split")

        if topic is not None:
            self.check_topic_semantics(topic)

    def check_topic_semantics(self, topic):
        with self.subTest(query="arguments"), connect(topic) as sock:
            sock.sendall(request(TOPIC, b"arguments"))
            self.check_reply(sock, TOPIC, b"arguments|4|127.0.0.1|1|1")
        with self.subTest(query="bare empty"), connect(topic) as sock:
            # Five prefix bytes and the string terminator, with no '?'.
            sock.sendall(frame(TOPIC, bytes(5) + b"\0"))
            self.check_reply(sock, TOPIC, b"echo:")

    def run_mode(self, mode):
        with tempfile.TemporaryDirectory(prefix="dmrun-byond-ports-") as directory:
            root = Path(directory)
            name = "Port fixture " + mode
            (root / "room.dme").write_text(room_source(name))
            with ExitStack() as reservations:
                def port():
                    sock = reservations.enter_context(socket.socket())
                    sock.bind((HOST, 0))
                    return sock.getsockname()[1]

                web = port()
                native = port() if mode != "topic-only" else None
                topic = None
                if mode == "shared":
                    topic = native
                elif mode != "native-only":
                    topic = port()
                args = [BINARY, "run", "room.dme", "--http", str(web)]
                if native is not None:
                    args.extend(["--byond-native", str(native)])
                if topic is not None:
                    args.extend(["--byond-topic", str(topic)])

            with (root / "server.log").open("w+") as log:
                server = subprocess.Popen(args, cwd=root, stdout=log, stderr=subprocess.STDOUT)
                try:
                    deadline = time.monotonic() + 10
                    while server.poll() is None and time.monotonic() < deadline:
                        try:
                            status, body = http(web, "/status")
                        except ConnectionRefusedError:
                            time.sleep(0.02)
                            continue
                        if status == 200 and json.loads(body)["name"] == name:
                            break
                        time.sleep(0.02)
                    else:
                        log.seek(0)
                        self.fail("room did not start:\n" + log.read())
                    self.check_ports(mode, web, native, topic)
                finally:
                    server.terminate()
                    try:
                        server.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        server.kill()
                        server.wait()

    def test_listener_modes(self):
        for mode in ("shared", "separate", "native-only", "topic-only"):
            with self.subTest(mode=mode):
                self.run_mode(mode)


if __name__ == "__main__":
    unittest.main()
