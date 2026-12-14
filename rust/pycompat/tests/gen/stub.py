"""Raw-socket stub for the urllib scenarios (the Rust test has the same server in Rust).

Routes come from scenarios.json ("routes": {segment: [action, ...]}). A request's route is
the first path segment of its target (absolute-form targets are reduced to their path);
CONNECT requests use the route "CONNECT:<host>". Actions: {"send": text} (latin-1 bytes),
{"sleep": seconds}, {"tls": "ca"|"self"} (wrap the connection server-side, then serve the
next request on it), {"close": true}. Every request head (plus body) is logged.

Ports: PORT plain, TLSPORT TLS with the CA-signed localhost cert, SSPORT TLS with the
self-signed cert, HANGPORT accepts and never answers, GARBAGEPORT
answers every connection with a plain HTTP line and closes, EOFPORT closes at once (unread data: reset),
READEOFPORT reads the first bytes then closes cleanly.
"""
import json
import os
import socket
import ssl
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def ctx(kind):
    c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    if kind == "ca":
        c.load_cert_chain(os.path.join(HERE, "certs", "server.pem"),
                          os.path.join(HERE, "certs", "server.key"))
    else:
        c.load_cert_chain(os.path.join(HERE, "certs", "self.pem"),
                          os.path.join(HERE, "certs", "self.key"))
    return c


class Stub:
    def __init__(self, routes, ports):
        self.routes = routes
        self.ports = ports
        self.log = []
        self.lock = threading.Lock()

    def fill(self, text):
        for k, v in self.ports.items():
            text = text.replace("{" + k + "}", str(v))
        return text

    def read_request(self, c):
        data = b""
        while b"\r\n\r\n" not in data:
            d = c.recv(65536)
            if not d:
                return data or None
            data += d
        head, _, rest = data.partition(b"\r\n\r\n")
        length = 0
        for line in head.split(b"\r\n")[1:]:
            k, _, v = line.partition(b":")
            if k.strip().lower() == b"content-length":
                length = int(v.strip())
        while len(rest) < length:
            d = c.recv(65536)
            if not d:
                break
            rest += d
        return head + b"\r\n\r\n" + rest

    def route(self, req):
        line = req.split(b"\r\n")[0].decode("latin-1")
        parts = line.split(" ")
        if parts[0] == "CONNECT":
            host = parts[1].rsplit(":", 1)[0] if len(parts) > 1 else ""
            return "CONNECT:" + host.strip("[]")
        target = parts[1] if len(parts) > 1 else "/"
        if "://" in target:
            rest = target.split("://", 1)[1]
            target = "/" + rest.split("/", 1)[1] if "/" in rest else "/"
        return target.lstrip("/").split("/")[0].split("?")[0]

    def handle(self, c):
        try:
            while True:
                req = self.read_request(c)
                if req is None:
                    return
                with self.lock:
                    self.log.append(req.decode("latin-1"))
                actions = self.routes.get(self.route(req), [{"send": "HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\nnf"}])
                again = False
                for a in actions:
                    if "send" in a:
                        c.sendall(self.fill(a["send"]).encode("latin-1"))
                    elif "sleep" in a:
                        time.sleep(a["sleep"])
                    elif "tls" in a:
                        c = ctx(a["tls"]).wrap_socket(c, server_side=True)
                        again = True
                    elif "close" in a:
                        return
                if not again:
                    return
        except Exception:
            pass
        finally:
            try:
                c.close()
            except Exception:
                pass

    def serve(self, sock, tls=None, hang=False, greet=None, readclose=False):
        while True:
            c, _ = sock.accept()
            if readclose:
                try:
                    c.recv(65536)
                finally:
                    c.close()
                continue
            if greet is not None:
                try:
                    c.sendall(greet)
                    time.sleep(0.2)
                finally:
                    c.close()
                continue
            if hang:
                threading.Thread(target=lambda c=c: (time.sleep(30), c.close()), daemon=True).start()
                continue
            if tls:
                def wrapped(c=c):
                    try:
                        c2 = ctx(tls).wrap_socket(c, server_side=True)
                    except Exception:
                        c.close()
                        return
                    self.handle(c2)
                threading.Thread(target=wrapped, daemon=True).start()
            else:
                threading.Thread(target=self.handle, args=(c,), daemon=True).start()


def listen():
    s = socket.socket()
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", 0))
    s.listen(64)
    return s


def start(routes):
    socks = {k: listen() for k in ("PORT", "TLSPORT", "SSPORT", "HANGPORT", "GARBAGEPORT", "EOFPORT", "READEOFPORT")}
    ports = {k: s.getsockname()[1] for k, s in socks.items()}
    # A port nobody listens on.
    tmp = listen()
    ports["DEADPORT"] = tmp.getsockname()[1]
    tmp.close()
    stub = Stub(routes, ports)
    for k, kw in (("PORT", {}), ("TLSPORT", {"tls": "ca"}), ("SSPORT", {"tls": "self"}),
                  ("HANGPORT", {"hang": True}),
                  ("GARBAGEPORT", {"greet": b"HTTP/1.1 400 Bad Request\r\n\r\n"}),
                  ("EOFPORT", {"greet": b""}), ("READEOFPORT", {"readclose": True})):
        threading.Thread(target=stub.serve, args=(socks[k],), kwargs=kw, daemon=True).start()
    return stub
