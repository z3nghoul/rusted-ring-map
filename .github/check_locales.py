"""Compares every translation with English and prints what a translator has to fix."""
import json
import pathlib
import re
import sys

FOLDER = pathlib.Path(__file__).parent.parent / "locales"
PARTS = re.compile(r"\{[^{}]*\}")
problems = []


def pairs(items):
    keys = [key for key, _ in items]
    for key in {k for k in keys if keys.count(k) > 1}:
        problems.append(f"{path.name}: the key {key} appears twice")
    return dict(items)


files = {}
for path in sorted(FOLDER.glob("*.json")):
    try:
        files[path.name] = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=pairs)
    except (json.JSONDecodeError, UnicodeDecodeError) as error:
        problems.append(f"{path.name}: the file cannot be read, {error}")

english = files["en.json"]
for name, texts in files.items():
    problems += [f"{name}: {key} is missing" for key in english.keys() - texts.keys()]
    problems += [f"{name}: {key} is not a known key" for key in texts.keys() - english.keys()]
    for key in english.keys() & texts.keys():
        text = texts[key]
        if not isinstance(text, str) or not text.strip():
            problems.append(f"{name}: {key} is empty")
        elif text != "@game" and set(PARTS.findall(text)) != set(PARTS.findall(english[key])):
            wanted = " ".join(sorted(set(PARTS.findall(english[key])))) or "nothing in braces"
            problems.append(f"{name}: {key} must contain {wanted}")

print("\n".join(sorted(problems)) or f"{len(files)} languages, {len(english)} texts each: all good")
sys.exit(bool(problems))
