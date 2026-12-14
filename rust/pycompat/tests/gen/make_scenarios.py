#!/usr/bin/env python3
"""Writes scenarios.json. `openssl_dependent=True` marks a scenario whose error text is
chosen by OpenSSL itself (which error it queues for a non-TLS reply or a clean EOF in
the handshake): the Rust test compares it exactly only when its OpenSSL major.minor equals
the one the fixture was recorded with, and otherwise checks the exception classes and the
shape of the message.

 (routes for the stub + the urlopen scenarios). Edit this file,
run it, then run gen.py to re-record the fixtures."""
import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))
B = "vllm:x 1\n"


def resp(line, body="", headers=(), cl=True):
    h = line + "\r\n"
    for k, v in headers:
        h += f"{k}: {v}\r\n"
    if cl:
        h += f"Content-Length: {len(body.encode('latin-1'))}\r\n"
    return h + "\r\n" + body


def send(*parts):
    return [{"send": p} for p in parts]


R = {
    "ok": send(resp("HTTP/1.1 200 OK", B)),
    "bsl": send("garbage\r\n\r\n"),
    "empty": [{"close": True}],
    "reason": send(resp("HTTP/1.1 500 Oops  ", "x")),
    "dspace": send(resp("HTTP/1.1  500 Oops", "x")),
    "latin": send(resp("HTTP/1.1 500 Fehl\xe4r", "x")),
    "utf8reason": send(resp("HTTP/1.1 500 Fehl\xc3\xa4r", "x")),
    "noreason": send("HTTP/1.1 503\r\nContent-Length: 0\r\n\r\n"),
    "status0": send(resp("HTTP/1.1 0500 Weird", "x")),
    "status99": send(resp("HTTP/1.1 99 Low", "x")),
    "status1000": send(resp("HTTP/1.1 1000 High", "x")),
    "status_ws": send(resp("HTTP/1.1 \t404\t Gone", "x")),
    "http2": send(resp("HTTP/2 200 OK", B)),
    "http10": send("HTTP/1.0 200 OK\r\n\r\n" + B),
    "icy": send(resp("ICY 200 OK", B)),
    "onlyversion": send("HTTP/1.1\r\n\r\n"),
    "cont": send("HTTP/1.1 100 Continue\r\n\r\n" + resp("HTTP/1.1 200 OK", B)),
    "cont2": send("HTTP/1.1 100 Continue\r\nX: y\r\n\r\nHTTP/1.1 100 Continue\r\n\r\n" + resp("HTTP/1.1 200 OK", B)),
    "contmany": send("HTTP/1.1 100 Continue\r\n\r\n" * 101 + resp("HTTP/1.1 200 OK", B)),
    "longstatus": send("HTTP/1.1 200 " + "x" * 70000 + "\r\n\r\n"),
    "longheader": send("HTTP/1.1 200 OK\r\nX: " + "y" * 70000 + "\r\n\r\n"),
    "manyheaders": send("HTTP/1.1 200 OK\r\n" + "".join(f"X-{i}: v\r\n" for i in range(101)) + "\r\n" + B),
    "headers100": send("HTTP/1.1 200 OK\r\n" + "".join(f"X-{i}: v\r\n" for i in range(99)) + f"Content-Length: {len(B)}\r\n\r\n" + B),
    "fold": send(f"HTTP/1.1 200 OK\r\nX-A: 1\r\n continued\r\nContent-Length: {len(B)}\r\n\r\n" + B),
    "dupcl": send(f"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: {len(B)}\r\n\r\n" + B),
    "clspace": send(f"HTTP/1.1 200 OK\r\nContent-Length:  {len(B)} \r\n\r\n" + B),
    "clplus": send(f"HTTP/1.1 200 OK\r\nContent-Length: +{len(B)}\r\n\r\n" + B),
    "clneg": send("HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n" + B),
    "clbad": send("HTTP/1.1 200 OK\r\nContent-Length: abc\r\n\r\n" + B),
    "clunderscore": send("HTTP/1.1 200 OK\r\nContent-Length: 0_3\r\n\r\n" + B),
    "clhuge": send("HTTP/1.1 200 OK\r\nContent-Length: 100000000000000000000000000000000000000000\r\n\r\n" + B),
    "short": send("HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nvllm"),
    "badheaderline": send(f"HTTP/1.1 200 OK\r\nnot a header\r\nContent-Length: 3\r\n\r\n" + B),
    "colonfirst": send(f"HTTP/1.1 200 OK\r\n: v\r\nContent-Length: 3\r\n\r\n" + B),
    "crheader": send(f"HTTP/1.1 200 OK\r\nX: a\rContent-Length: 3\r\n\r\n" + B),
    "lfonly": send(f"HTTP/1.1 200 OK\nContent-Length: {len(B)}\n\n" + B),
    "tespace": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked \r\n\r\n" + "9\r\n" + B + "\r\n0\r\n\r\n"),
    "teupper": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: CHUNKED\r\n\r\n" + "9\r\n" + B + "\r\n0\r\n\r\n"),
    "tegzip": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n" + "9\r\n" + B + "\r\n0\r\n\r\n"),
    "chunk": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n" + "4\r\nvllm\r\n5\r\n:x 1\n\r\n0\r\n\r\n"),
    "chunktrunc": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nvllm:\r\n20\r\nabc"),
    "chunkbadsize": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nvllm\r\nzz\r\nabc"),
    "chunkeof": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nvllm\r\n"),
    "chunknocrlf": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nvllmXY5\r\n:x 1\n\r\n0\r\n\r\n"),
    "chunk0x": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0x9\r\n" + B + "\r\n0\r\n\r\n"),
    "chunkws": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n 9 \r\n" + B + "\r\n0\r\n\r\n"),
    "chunkext": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9;name=val\r\n" + B + "\r\n0;x\r\n\r\n"),
    "chunkunderscore": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0_9\r\n" + B + "\r\n0\r\n\r\n"),
    "chunktrailers": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\n" + B + "\r\n0\r\nA: b\r\nC: d\r\n\r\n"),
    "chunkmanytrailers": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\n" + B + "\r\n0\r\n" + "T: x\r\n" * 101 + "\r\n"),
    "chunknotrailer": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\n" + B + "\r\n0\r\n"),
    "chunkneg": send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n-1\r\nabc\r\n"),
    "eofbody": send("HTTP/1.1 200 OK\r\n\r\n" + B),
    "hang": [{"sleep": 3}],
    "hangbody": [{"send": "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nvllm"}, {"sleep": 3}],
    "hangchunk": [{"send": "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nvllm\r\n"}, {"sleep": 3}],
    "e404chunkbad": send("HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n"),
    "e500": send(resp("HTTP/1.1 500 Internal Server Error", "boom")),
    "rel": send(resp("HTTP/1.1 302 Found", "", [("Location", "../ok/x?y=1")])),
    "redirspace": send(resp("HTTP/1.1 302 Found", "", [("Location", "/ok/a b")])),
    "redirlatin": send(resp("HTTP/1.1 302 Found", "", [("Location", "/ok/\xc3\xa9\xff")])),
    "redirftp": send(resp("HTTP/1.1 302 Found", "", [("Location", "ftp://127.0.0.1:{DEADPORT}/y")])),
    "redirftphost": send(resp("HTTP/1.1 302 Found", "", [("Location", "ftp://nohost.invalid/y")])),
    "redirftpnohost": send(resp("HTTP/1.1 302 Found", "", [("Location", "ftp:///y")])),
    "redirfile": send(resp("HTTP/1.1 302 Found", "", [("Location", "file:///etc/passwd")])),
    "redirdata": send(resp("HTTP/1.1 301 Moved", "", [("Location", "data:,hi")])),
    "redirnohost": send(resp("HTTP/1.1 302 Found", "", [("Location", "//127.0.0.1:{PORT}")])),
    "redirquery": send(resp("HTTP/1.1 302 Found", "", [("Location", "?q=1")])),
    "redirfrag": send(resp("HTTP/1.1 302 Found", "", [("Location", "/ok/z#frag")])),
    "redirparams": send(resp("HTTP/1.1 302 Found", "", [("Location", "/ok/p;a=b?c")])),
    "rediruri": send(resp("HTTP/1.1 302 Found", "", [("URI", "/ok/u")])),
    "redirnone": send(resp("HTTP/1.1 302 Found", "x")),
    "redir307": send(resp("HTTP/1.1 307 Temporary Redirect", "", [("Location", "/ok/t")])),
    "redir303": send(resp("HTTP/1.1 303 See Other", "", [("Location", "/ok/s")])),
    "redirhttps": send(resp("HTTP/1.1 302 Found", "", [("Location", "https://127.0.0.1:{SSPORT}/ok")])),
    "redirdots": send(resp("HTTP/1.1 302 Found", "", [("Location", "a/./b/../../../ok/.")])),
    "redirbadipv6": send(resp("HTTP/1.1 302 Found", "", [("Location", "http://[::1/x")])),
    "redirtrunc": send("HTTP/1.1 302 Found\r\nLocation: /ok/r\r\nContent-Length: 50\r\n\r\nab"),
    "cyc0": send(resp("HTTP/1.1 302 Found", "", [("Location", "/cyc1/m")])),
    "cyc1": send(resp("HTTP/1.1 302 Found", "", [("Location", "/cyc2/m")])),
    "cyc2": send(resp("HTTP/1.1 302 Found", "", [("Location", "/cyc0/m")])),
    "self": send(resp("HTTP/1.1 301 Moved", "", [("Location", "/self/m")])),
    "CONNECT:localhost": send("HTTP/1.1 200 Connection established\r\n\r\n") + [{"tls": "ca"}],
    "CONNECT:deny.test": send("HTTP/1.1 407 Proxy Authentication Required  \r\nX: y\r\n\r\n"),
    "CONNECT:::1": send("HTTP/1.1 403 Forbidden\r\n\r\n"),
    "CONNECT:other.test": send("HTTP/1.1 200 OK\r\n\r\n") + [{"tls": "ca"}],
    "CONNECT:bsl.test": send("nonsense\r\n\r\n"),
    "CONNECT:selfsigned.test": send("HTTP/1.1 200 OK\r\n\r\n") + [{"tls": "self"}],
}
for i in range(12):
    R[f"many{i}"] = send(resp("HTTP/1.1 302 Found", "", [("Location", f"/many{i + 1}/m")]))
R["many12"] = send(resp("HTTP/1.1 200 OK", B))

P = "http://127.0.0.1:{PORT}"
NOPROXY = {}
S = []


def sc(name, url, env=None, **kw):
    d = {"name": name, "url": url, "env": env or {}}
    d.update(kw)
    S.append(d)


for r in ["ok", "bsl", "empty", "reason", "dspace", "latin", "utf8reason", "noreason", "status0",
          "status99", "status1000", "status_ws", "http2", "http10", "icy", "onlyversion", "cont",
          "cont2", "contmany", "longstatus", "longheader", "manyheaders", "headers100", "fold",
          "dupcl", "clspace", "clplus", "clneg", "clbad", "clunderscore", "clhuge", "short",
          "badheaderline", "colonfirst", "crheader", "lfonly", "tespace", "teupper", "tegzip",
          "chunk", "chunktrunc", "chunkbadsize", "chunkeof", "chunknocrlf", "chunk0x", "chunkws",
          "chunkext", "chunkunderscore", "chunktrailers", "chunkmanytrailers", "chunknotrailer",
          "chunkneg", "eofbody", "e404chunkbad", "e500", "rel", "redirspace", "redirlatin",
          "redirftp", "redirftphost", "redirftpnohost", "redirfile", "redirdata", "redirnohost",
          "redirquery", "redirfrag", "redirparams", "rediruri", "redirnone", "redir307",
          "redir303", "redirhttps", "redirdots", "redirbadipv6", "redirtrunc", "cyc0", "self",
          "many0"]:
    sc(r, P + f"/{r}/metrics")

sc("hang", P + "/hang/metrics", timeout=0.4)
sc("hangbody", P + "/hangbody/metrics", timeout=0.4)
sc("hangchunk", P + "/hangchunk/metrics", timeout=0.4)
sc("refused", "http://127.0.0.1:{DEADPORT}/metrics")
sc("post-ok", P + "/ok/v1/chat/completions", data='{"a": 1}')
sc("post-redir302", P + "/rel/x", data='{"a": 1}')
sc("post-redir307", P + "/redir307/x", data='{"a": 1}')
sc("post-redir303", P + "/redir303/x", data='{"a": 1}')
sc("post-e500", P + "/e500/x", data='{"a": 1}')
sc("plus-port", "http://127.0.0.1:+{PORT}/ok/x")
sc("empty-port", "http://127.0.0.1:/ok/x")
sc("nonnumeric-port", "http://127.0.0.1:8a/ok/x")
sc("big-port", "http://127.0.0.1:70000/ok/x")
sc("neg-port", "http://127.0.0.1:-1/ok/x")
sc("arabic-port", "http://127.0.0.1:٣/ok/x")
sc("nonascii-path", P + "/ok/é")
sc("space-path", P + "/ok/a b")
sc("ctl-path", P + "/ok/a\x01b")
sc("nohost", "http:///ok")
sc("userinfo", "http://u:p@127.0.0.1:{PORT}/ok/x")
sc("quoted-host", "http://127.0.0.%31:{PORT}/ok/x")
sc("ipv6-refused", "http://[::1]:{DEADPORT}/ok/x")
sc("frag", P + "/ok/x#frag")
sc("query", P + "/ok/x?a=b")
sc("unknown-host", "http://nohost.invalid/ok/x")
sc("latin1-host-direct", "http://l\u00e4ne.invalid/ok/x")
sc("nonlatin1-host-direct", "http://\uff48.invalid/ok/x")
sc("trailing-dot-host", "http://127.0.0.1.:{PORT}/ok/x")
# proxies
PX = {"http_proxy": P}
sc("proxy-ok", "http://lane.test:8000/ok/metrics", PX)
sc("proxy-upper", "http://lane.test:8000/ok/metrics", {"HTTP_PROXY": P})
sc("proxy-both", "http://lane.test:8000/ok/metrics", {"HTTP_PROXY": "http://127.0.0.1:{DEADPORT}", "http_proxy": P})
sc("proxy-empty-lower", "http://lane.test:8000/ok/metrics", {"HTTP_PROXY": P, "http_proxy": ""})
sc("proxy-auth", "http://lane.test:8000/ok/metrics", {"http_proxy": "http://us%40r:p%3Aw@127.0.0.1:{PORT}"})
sc("proxy-auth-nopass", "http://lane.test:8000/ok/metrics", {"http_proxy": "http://user@127.0.0.1:{PORT}"})
sc("proxy-auth-utf8", "http://lane.test:8000/ok/metrics", {"http_proxy": "http://ü:é@127.0.0.1:{PORT}"})
sc("proxy-noscheme", "http://lane.test:8000/ok/metrics", {"http_proxy": "127.0.0.1:{PORT}"})
sc("proxy-path", "http://lane.test:8000/ok/metrics", {"http_proxy": P + "/some/path"})
sc("proxy-noauthority", "http://lane.test:8000/ok/metrics", {"http_proxy": "http:/x"})
sc("proxy-socks", "http://lane.test:8000/ok/metrics", {"http_proxy": "socks5://127.0.0.1:1080"})
sc("proxy-ftp-type", "http://lane.test:8000/ok/metrics", {"http_proxy": "ftp://127.0.0.1:{DEADPORT}"})
sc("proxy-file-type", "http://lane.test:8000/ok/metrics", {"http_proxy": "file://localhost/x"})
sc("proxy-https-type", "http://lane.test:8000/ok/metrics", {"http_proxy": "https://localhost:{TLSPORT}", "SSL_CERT_FILE": "{CERTS}/ca.pem"})
sc("proxy-refused", "http://lane.test:8000/ok/metrics", {"http_proxy": "http://127.0.0.1:{DEADPORT}"})
sc("proxy-noproxy-star", "http://127.0.0.1:{PORT}/ok/x", {"http_proxy": "http://127.0.0.1:{DEADPORT}", "no_proxy": "*"})
sc("proxy-noproxy-match", "http://127.0.0.1:{PORT}/ok/x", {"http_proxy": "http://127.0.0.1:{DEADPORT}", "no_proxy": "example.com, .0.0.1"})
sc("proxy-noproxy-port", "http://127.0.0.1:{PORT}/ok/x", {"http_proxy": "http://127.0.0.1:{DEADPORT}", "NO_PROXY": "127.0.0.1:{PORT}"})
sc("proxy-noproxy-nomatch", "http://lane.test:8000/ok/x", {"http_proxy": P, "no_proxy": "test"})
sc("proxy-cgi", "http://127.0.0.1:{PORT}/ok/x", {"HTTP_PROXY": "http://127.0.0.1:{DEADPORT}", "REQUEST_METHOD": "GET"})
sc("proxy-nonascii-path", "http://lane.test:8000/ok/é", PX)
sc("proxy-latin1-host", "http://läne.test:8000/ok/x", PX)
sc("proxy-nonlatin1-host", "http://ｈ.test:8000/ok/x", PX)
sc("proxy-quoted-host", "http://lane%2Etest:8000/ok/x", PX)
sc("proxy-ipv6-host", "http://[fe80::1%25eth0]:8000/ok/x", PX)
sc("proxy-ctl-host", "http://lane\x7f.test:8000/ok/x", PX)
sc("proxy-redirect", "http://lane.test:8000/rel/x", PX)
sc("proxy-redirect-auth", "http://lane.test:8000/rel/x", {"http_proxy": "http://u:p@127.0.0.1:{PORT}"})
sc("proxy-post", "http://lane.test:8000/ok/v1/chat/completions", PX, data='{"m": "x"}')
sc("proxy-post-auth", "http://lane.test:8000/ok/v1/chat/completions", {"http_proxy": "http://u:p@127.0.0.1:{PORT}"}, data='{"m": "x"}')
sc("proxy-unknown-scheme-env", "http://lane.test:8000/ok/x", {"foo_proxy": "http://x", "http_proxy": P})
# https
CA = {"SSL_CERT_FILE": "{CERTS}/ca.pem"}
sc("https-ok", "https://localhost:{TLSPORT}/ok/metrics", CA)
sc("https-untrusted", "https://localhost:{TLSPORT}/ok/metrics")
sc("https-selfsigned", "https://localhost:{SSPORT}/ok/metrics", CA)
sc("https-ip-mismatch", "https://127.0.0.1:{TLSPORT}/ok/metrics", CA)
sc("https-name-mismatch", "https://other.test/ok/metrics", dict(CA, https_proxy=P))
sc("https-plain-server", "https://127.0.0.1:{PORT}/ok/metrics", CA, nolog=True)
sc("https-hang", "https://127.0.0.1:{HANGPORT}/ok/metrics", CA, timeout=0.4)
sc("https-garbage", "https://127.0.0.1:{GARBAGEPORT}/ok/metrics", CA, openssl_dependent=True)
sc("https-eof", "https://127.0.0.1:{EOFPORT}/ok/metrics", CA)
sc("http-eof", "http://127.0.0.1:{EOFPORT}/ok/metrics")
sc("https-readeof", "https://127.0.0.1:{READEOFPORT}/ok/metrics", CA, openssl_dependent=True)
sc("http-readeof", "http://127.0.0.1:{READEOFPORT}/ok/metrics")
sc("https-hangbody", "https://localhost:{TLSPORT}/hangbody/metrics", CA, timeout=0.4)
sc("https-hangstatus", "https://localhost:{TLSPORT}/hang/metrics", CA, timeout=0.4)
sc("https-short", "https://localhost:{TLSPORT}/short/metrics", CA)
sc("https-refused", "https://127.0.0.1:{DEADPORT}/ok/metrics", CA)
sc("https-chunk", "https://localhost:{TLSPORT}/chunk/metrics", CA)
sc("https-redirect", "https://localhost:{TLSPORT}/rel/x", CA)
sc("https-post", "https://localhost:{TLSPORT}/ok/v1/chat/completions", CA, data='{"a": 1}')
sc("https-connect", "https://localhost:8443/ok/metrics", dict(CA, https_proxy=P))
sc("https-connect-auth", "https://localhost:8443/ok/metrics", dict(CA, https_proxy="http://u:p@127.0.0.1:{PORT}"))
sc("https-connect-ipv6", "https://[::1]:8443/ok/metrics", dict(CA, https_proxy=P))
sc("https-connect-default-port", "https://localhost/ok/metrics", dict(CA, https_proxy=P))
sc("https-connect-refused", "https://localhost:8443/ok/metrics", dict(CA, https_proxy="http://127.0.0.1:{DEADPORT}"))
sc("https-connect-https-proxy", "https://localhost:8443/ok/metrics", dict(CA, https_proxy="https://127.0.0.1:{PORT}"))
sc("https-only-http-proxy", "https://localhost:{TLSPORT}/ok/metrics", dict(CA, http_proxy="http://127.0.0.1:{DEADPORT}"))

sc("https-connect-407", "https://deny.test/ok/metrics", dict(CA, https_proxy=P))
sc("https-connect-bsl", "https://bsl.test/ok/metrics", dict(CA, https_proxy=P))
sc("https-connect-selfsigned", "https://selfsigned.test/ok/metrics", dict(CA, https_proxy=P))

with open(os.path.join(HERE, "scenarios.json"), "w") as f:
    json.dump({"routes": R, "scenarios": S}, f, indent=1, ensure_ascii=True)
    f.write("\n")
print(len(S), "scenarios")
