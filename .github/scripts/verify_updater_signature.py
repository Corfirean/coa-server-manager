#!/usr/bin/env python3
"""Verify a Tauri updater signature (.sig) against the updater pubkey in tauri.conf.json.

Tauri stores both as base64 of a minisign text file. Checks the file signature (prehashed "ED" = BLAKE2b-512, or legacy
"Ed") and the global signature over the trusted comment, and that the key ids match.
Usage: verify_updater_signature.py <tauri.conf.json> <file> [<file> ...]   (each <file> needs <file>.sig next to it)
"""
import base64, hashlib, json, sys
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from cryptography.exceptions import InvalidSignature


def minisign_lines(b64: str) -> list[str]:
    return base64.b64decode(b64.strip()).decode("utf-8").splitlines()


def verify(conf_path: str, path: str) -> None:
    pub = base64.b64decode(minisign_lines(json.load(open(conf_path, encoding="utf-8"))["plugins"]["updater"]["pubkey"])[1])
    if len(pub) != 42 or pub[:2] != b"Ed":
        raise SystemExit("unexpected pubkey format")
    key_id, key = pub[2:10], Ed25519PublicKey.from_public_bytes(pub[10:])
    lines = minisign_lines(open(path + ".sig", encoding="utf-8").read())
    sig = base64.b64decode(lines[1])
    trusted = lines[2].removeprefix("trusted comment: ")
    global_sig = base64.b64decode(lines[3])
    alg, sig_key_id, signature = sig[:2], sig[2:10], sig[10:]
    if sig_key_id != key_id:
        raise SystemExit(f"{path}: signed with key {sig_key_id[::-1].hex().upper()}, expected {key_id[::-1].hex().upper()}")
    data = open(path, "rb").read()
    message = hashlib.blake2b(data, digest_size=64).digest() if alg == b"ED" else data
    try:
        key.verify(signature, message)
        key.verify(global_sig, signature + trusted.encode("utf-8"))
    except InvalidSignature:
        raise SystemExit(f"{path}: signature does NOT verify against the updater pubkey")
    print(f"OK {path} (key {key_id[::-1].hex().upper()}, {trusted})")


if __name__ == "__main__":
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    for f in sys.argv[2:]:
        verify(sys.argv[1], f)
