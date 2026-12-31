"""把 GitHub Release 中各平台 ZIP 的地址、SHA-256 和大小写入 plugin.json 的 main.binaries。

用法：python scripts/binaries.py <owner>/<repo> <tag>（需要已登录的 gh）
"""

import hashlib
import json
import pathlib
import subprocess
import sys
import tempfile

TARGETS = ["macos-arm64", "macos-x64", "linux-arm64", "linux-x64", "windows-arm64", "windows-x64"]
MANIFEST = pathlib.Path(__file__).parent.parent / "plugins" / "favorites" / "plugin.json"

repo, tag = sys.argv[1:]
with tempfile.TemporaryDirectory() as folder:
    subprocess.run(["gh", "release", "download", tag, "--repo", repo, "--dir", folder], check=True)
    binaries = {}
    for target in TARGETS:
        name = f"favorites-{target}.zip"
        data = (pathlib.Path(folder) / name).read_bytes()
        url = f"https://github.com/{repo}/releases/download/{tag}/{name}"
        binaries[target] = {"url": url, "sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}

manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
manifest["main"]["binaries"] = binaries
MANIFEST.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
