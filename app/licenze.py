"""Raccoglie in THIRD-PARTY-LICENSES.txt le licenze dei componenti di altri che finiscono nell'app."""
import json, pathlib, subprocess

root = pathlib.Path(__file__).resolve().parent.parent
targets = ["aarch64-apple-darwin", "x86_64-pc-windows-msvc"]
packages = {}
for target in targets:
    out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target,
                          "--manifest-path", str(root / "app/src-tauri/Cargo.toml")], check=True, capture_output=True, text=True)
    data = json.loads(out.stdout)
    used = {n["id"] for n in data["resolve"]["nodes"]}
    packages |= {p["id"]: p for p in data["packages"] if p["id"] in used and p["source"]}

texts, without = {}, []
for p in sorted(packages.values(), key=lambda p: (p["name"], p["version"])):
    name = f'{p["name"]} {p["version"]} ({p["license"] or "see text"})'
    folder = pathlib.Path(p["manifest_path"]).parent
    files = [f for f in sorted(folder.iterdir()) if f.is_file() and f.suffix not in (".rs", ".toml", ".html")
             and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT"))]
    for f in files:
        texts.setdefault(f.read_text(errors="replace").strip(), []).append(name)
    if not files:
        without.append(f'{name}: {p["repository"] or ""}  {", ".join(p["authors"])}')
texts.setdefault((root / "app/ui/fonts/LICENSE-geist.txt").read_text().strip(), []).append("Geist font (OFL-1.1)")

line = "=" * 78
parts = ["ghswitch includes the components below. Each one remains under its own license."]
parts += ["\n".join([line, *dict.fromkeys(names), line, "", text]) for text, names in texts.items() if text]
if without:
    parts.append("\n".join([line, "Components published without a license file; the license is the one in brackets", line, "", *without]))
(root / "THIRD-PARTY-LICENSES.txt").write_text("\n\n".join(parts) + "\n")
print(len(packages), "componenti,", len(without), "senza file di licenza")
