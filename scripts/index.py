"""Writes the launcher's index entry of a release (`genmc-index.json`) and its SHA256SUMS.

python3 scripts/index.py target/horizon-mod/genmc_replay.hmod v1.1.0
"""

import datetime
import hashlib
import json
import pathlib
import sys
import tomllib
import zipfile

REPO = "https://github.com/GenMC-tr/genmc-replay-mod"
GAME = "26.4.1"

package = pathlib.Path(sys.argv[1])
tag = sys.argv[2]
data = package.read_bytes()
with zipfile.ZipFile(package) as z:
    manifest = tomllib.loads(z.read("horizon-mod.toml").decode())
    uses = json.loads(z.read("uses.json")) if "uses.json" in z.namelist() else {}
if tag != "v" + manifest["version"]:
    sys.exit(f"the tag {tag} isn't the manifest's version {manifest['version']}")

digest = hashlib.sha256(data).hexdigest()
changes = pathlib.Path("CHANGELOG.md").read_text(encoding="utf-8")
entry = {
    "id": manifest["id"],
    "kind": "mod",
    "name": manifest["name"],
    "summary": manifest["description"],
    "description": pathlib.Path("README.md").read_text(encoding="utf-8")[:9000],
    "authors": manifest["authors"],
    "license": manifest["license"],
    "source": REPO,
    "categories": ["utility"],
    "tags": ["replay", "video", "camera"],
    "versions": [
        {
            "version": manifest["version"],
            "published": datetime.date.today().isoformat(),
            "changelog": changes.split("\n## ")[1].partition("\n")[2].strip(),
            "api": manifest["api"],
            "side": manifest["side"],
            "capabilities": manifest["capabilities"],
            "game": GAME,
            "wasm": {"sdk": uses["made_for"]} if uses.get("made_for") else {},
            "file": {
                "name": package.name,
                "url": f"{REPO}/releases/download/{tag}/{package.name}",
                "size": len(data),
                "sha256": digest,
            },
        }
    ],
}
index = {"schema": 1, "generated": entry["versions"][0]["published"], "projects": [entry]}
text = json.dumps(index, ensure_ascii=False, indent=2) + "\n"
pathlib.Path("genmc-index.json").write_text(text, encoding="utf-8")
sums = f"{digest}  {package.name}\n{hashlib.sha256(text.encode()).hexdigest()}  genmc-index.json\n"
pathlib.Path("SHA256SUMS").write_text(sums)
