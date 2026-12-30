"""Writes the license texts of every crate linked into the program: python licenses.py <output file> [target]"""
import json
import pathlib
import subprocess
import sys

TARGET = sys.argv[2] if len(sys.argv) > 2 else "x86_64-pc-windows-msvc"
FILES = ("license", "licence", "copying", "notice", "unlicense")
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""

command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET]
data = json.loads(subprocess.check_output(command, cwd=pathlib.Path(__file__).parent))
packages = {p["id"]: p for p in data["packages"]}
nodes = {n["id"]: n for n in data["resolve"]["nodes"]}

# Only what ends up in the exe: build and test dependencies are not distributed.
queue = [i for i, p in packages.items() if p["name"] == "rusted-ring-map"]
used = set()
while queue:
    node = queue.pop()
    if node not in used:
        used.add(node)
        deps = nodes[node]["deps"]
        queue += [d["pkg"] for d in deps if any(k["kind"] is None for k in d["dep_kinds"])]

apache = None
texts, bare = {}, []
for package in sorted((packages[i] for i in used), key=lambda p: (p["name"], p["version"])):
    if package["source"] is None:
        continue
    folder = pathlib.Path(package["manifest_path"]).parent
    found = [f for f in sorted(folder.iterdir()) if f.is_file() and f.name.lower().startswith(FILES)]
    for file in found:
        text = file.read_text(encoding="utf-8", errors="replace").strip().replace("\r\n", "\n")
        texts.setdefault(text, []).append(package)
        if apache is None and text.startswith("Apache License") and "END OF TERMS" in text:
            apache = text
    if not found:
        bare.append(package)

# Some crates forget to ship the file. Their manifest still names the license.
for package in bare:
    authors = ", ".join(a.split(" <")[0] for a in package["authors"]) or f"the {package['name']} authors"
    name = package["license"] or ""
    if "MIT" in name:
        text = f"MIT License\n\nCopyright (c) {authors}\n\n{MIT}"
    elif "Apache-2.0" in name and apache:
        text = apache
    else:
        sys.exit(f"no license text for {package['name']} {package['version']}: {name}")
    texts.setdefault(text, []).append(package)

out = ["Rusted Ring Map is built with the open source packages below. Each license applies to the packages listed above it."]
for text, owners in texts.items():
    names = "\n".join(f"{p['name']} {p['version']}  {p['repository'] or ''}".rstrip() for p in owners)
    out.append(f"{'=' * 80}\n{names}\n{'-' * 80}\n{text}")
pathlib.Path(sys.argv[1]).write_text("\n\n".join(out) + "\n", encoding="utf-8")
print(f"{len({p['id'] for o in texts.values() for p in o})} packages, {len(texts)} texts")
