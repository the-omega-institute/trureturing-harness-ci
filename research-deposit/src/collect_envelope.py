"""Print the operator-facing conclusion of a deposited research lane."""
import json
import sys

with open(sys.argv[1], encoding="utf-8") as source:
    conclusion = json.load(source)["conclusion"]

print(
    "lane", conclusion.get("lane"), "branch", conclusion.get("branch"),
    "base", conclusion.get("base"), "pr", json.dumps(conclusion.get("pr"))[:200],
)
print(
    "lean", conclusion.get("full_lean_build_exit"), "scribe", conclusion.get("scribe_selftest_exit"),
    "mt", conclusion.get("merge_tree_conflict_count"), "gate", conclusion.get("gate_exits"),
    "door_closed", conclusion.get("door_closed"),
)
atoms = conclusion.get("atoms", [])
for atom in atoms:
    print(
        " ", atom.get("atom_id", "")[:28], atom.get("outcome"), atom.get("ejection_class") or "",
        (atom.get("gid") or "")[:110], "bind" if atom.get("bind_only") else "",
    )
    if atom.get("outcome") != "deposited":
        print("    ", (atom.get("mathlib_trail") or atom.get("notes") or "")[:240])
    matrix = atom.get("clause_matrix")
    check = atom.get("tautology_check")
    print(
        "     clause_matrix rows:", len(matrix) if isinstance(matrix, list) else matrix,
        "| tautology_check:", json.dumps(check)[:160] if check else None,
    )
print("routing_check:", json.dumps(conclusion.get("routing_check"), ensure_ascii=False)[:300])
print("ksd:", json.dumps([a.get("known_source_defects") for a in atoms], ensure_ascii=False)[:400])
