#!/usr/bin/env python3
"""Write the Preview Manager updater manifest (latest.json) with a Windows and a Linux entry.

Usage: merge_preview_manifest.py <version> <owner/repo> <tag> <windows installer> <linux AppImage> <out.json> [notes]
Each file needs its .sig next to it. URLs point at the GitHub release <tag> of <owner/repo>, by file name.
"""
import datetime, json, os, sys, urllib.parse

version, repo, tag, windows, linux, out = sys.argv[1:7]
notes = sys.argv[7] if len(sys.argv) > 7 and sys.argv[7] else f"CSM Modules Preview {version}"


def entry(path: str) -> dict:
    name = os.path.basename(path)
    if " " in name:
        raise SystemExit(f"{name}: release asset names must not contain spaces (GitHub would rename them)")
    with open(path + ".sig", encoding="utf-8") as f:
        signature = f.read().strip()
    return {"signature": signature, "url": f"https://github.com/{repo}/releases/download/{tag}/{urllib.parse.quote(name)}"}


manifest = {
    "version": version,
    "notes": notes,
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": {"windows-x86_64": entry(windows), "linux-x86_64": entry(linux)},
}
with open(out, "w", encoding="utf-8", newline="\n") as f:
    json.dump(manifest, f, indent=2)
    f.write("\n")
print(json.dumps({k: v["url"] for k, v in manifest["platforms"].items()}, indent=2))
