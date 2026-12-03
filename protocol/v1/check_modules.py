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
from referencing import Registry, Resource

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import gen_modules  # noqa: E402

HERE = pathlib.Path(__file__).parent
bad = 0

registry = Registry()
for mid, schema in gen_modules.ALL.items():
    Draft202012Validator.check_schema(schema)
    path = HERE / f"{mid}.schema.json"
    if not path.exists() or json.loads(path.read_text()) != schema:
        print(f"{path.name} is out of date: run python3 protocol/v1/gen_modules.py")
        bad += 1
    registry = registry.with_resource(schema["$id"], Resource.from_contents(schema))

for ex in sorted((HERE / "examples").glob("*.json")):
    mid, typ = ex.stem.split(".", 1)
    schema = gen_modules.ALL.get(mid)
    if not schema or typ not in schema["$defs"]:
        print(f"{ex.name}: no type {typ} in {mid}")
        bad += 1
        continue
    v = Draft202012Validator({"$ref": f"{schema['$id']}#/$defs/{typ}"}, registry=registry)
    errs = sorted(v.iter_errors(json.loads(ex.read_text())), key=lambda e: list(e.path))
    for e in errs[:5]:
        print(f"{ex.name}: {'/'.join(map(str, e.path)) or '(root)'}: {e.message}")
    bad += bool(errs)
    if not errs:
        print(f"{ex.name}: ok")

sys.exit(1 if bad else 0)
