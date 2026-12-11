import json, sys
d = json.load(sys.stdin)
print(f"  income: {d['fpl_percent']}% of the 2026 federal poverty guideline")
for f in d["first_door"][:1]:
    print(f"  first door: {f['program']} opens {f['opens']}: {', '.join(f['programs'])}")
for u in d["unlocked"]:
    print(f"  unlocked path: {' -> '.join(u['path'])}")
ok = d["checker"]["pass"]
print(f"  checker: {'pass' if ok else 'FAIL'}")
sys.exit(0 if ok else 1)
