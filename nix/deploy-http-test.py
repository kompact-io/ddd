"""Smoke-test the server inside the deployment VM."""

import base64
import hashlib
import os
import struct
import sys
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import cbor2

BASE = "http://127.0.0.1:3000"
SEED = b"committed before running out of space"


def request(path, body=None):
    headers = {"Origin": "https://pages.example"}
    if body is not None:
        headers["DDD-Expire-At"] = str(int(time.time()) + 3600)
    req = Request(BASE + path, headers=headers, data=body,
                  method="GET" if body is None else "PUT")
    try:
        with urlopen(req, timeout=10) as response:
            return response.status, response.headers, response.read()
    except HTTPError as error:
        return error.code, error.headers, error.read()


def blob_path(body):
    digest = base64.urlsafe_b64encode(hashlib.sha256(body).digest())
    return "/ddd/v1/b/" + digest.rstrip(b"=").decode()


manifest_path, mode = sys.argv[1:]
with open(manifest_path, "rb") as manifest:
    expected = cbor2.load(manifest)
status, headers, data = request("/info")
assert status == 200
assert headers.get_content_type() == "application/cbor"
assert headers["Cache-Control"] == "no-store"
assert headers["Access-Control-Allow-Origin"] == "*"
assert cbor2.loads(data) == expected
status, headers, data = request("/ddd/v1/")
assert status == 200
assert headers["Access-Control-Allow-Origin"] == "*"
caps = (4096, 7200, 3600) if mode == "configured" else (32768, 2592000, 2592000)
assert struct.unpack(">QQQ", data) == caps

if mode == "seed":
    assert request(blob_path(SEED), SEED)[0] == 204
elif mode == "fill":
    # All data goes to the dedicated 48 MiB guest filesystem.
    for _ in range(2048):
        blob = os.urandom(32768)
        status, _, data = request(blob_path(blob), blob)
        if status != 204:
            print(f"full-volume write returned {status}: {data!r}")
            assert status >= 500
            assert b"No space left on device" in data
            assert request(blob_path(blob))[0] == 404
            break
    else:
        raise AssertionError("storage budget did not exhaust")
elif mode == "recover":
    blob = os.urandom(32768)
    assert request(blob_path(blob), blob)[0] == 204
    assert request(blob_path(blob))[2] == blob
else:
    assert mode in ("read", "configured")

status, _, data = request(blob_path(SEED))
assert status == 200 and data == SEED
