#!/usr/bin/env python3
"""CI check for the module schemas:
1. every protocol/v1/<module>.schema.json is valid JSON Schema 2020-12,
2. each one matches what gen_modules.py writes (edit the generator, not the JSON),
3. every examples/<module>.<Type>.json validates against that type.
Needs: pip install jsonschema
"""
import json
import pathlib
import sys

from jsonschema import Draft202012Validator

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import gen_modules  # noqa: E402

HERE = pathlib.Path(__file__).parent
bad = 0

for mid, schema in gen_modules.ALL.items():
    if "$id" in schema:
        print(f"{mid}: a bundle must not have a top-level $id")
        bad += 1
    for name, d in schema["$defs"].items():
        Draft202012Validator.check_schema(d)
        if d.get("$id") != f"urn:glassdeck:v1:{mid}:{name}" or "$ref" in json.dumps(d):
            print(f"{mid}.{name}: needs $id urn:glassdeck:v1:{mid}:{name} and no $ref")
            bad += 1
    path = HERE / f"{mid}.schema.json"
    if not path.exists() or json.loads(path.read_text()) != schema:
        print(f"{path.name} is out of date: run python3 protocol/v1/gen_modules.py")
        bad += 1

for ex in sorted((HERE / "examples").glob("*.json")):
    mid, typ = ex.stem.split(".", 1)
    schema = gen_modules.ALL.get(mid)
    if not schema or typ not in schema["$defs"]:
        print(f"{ex.name}: no type {typ} in {mid}")
        bad += 1
        continue
    v = Draft202012Validator(schema["$defs"][typ])
    errs = sorted(v.iter_errors(json.loads(ex.read_text())), key=lambda e: list(e.path))
    for e in errs[:5]:
        print(f"{ex.name}: {'/'.join(map(str, e.path)) or '(root)'}: {e.message}")
    bad += bool(errs)
    if not errs:
        print(f"{ex.name}: ok")

sys.exit(1 if bad else 0)
