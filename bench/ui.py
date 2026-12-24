#!/usr/bin/env python3
"""Runs the screen checks and the core-feature check. Usage: ui.py <test binary> <out folder>"""
import collections, glob, json, os, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor

sys.dont_write_bytecode = True
import fixtures

# These also compare every picture, painted only where it changed, with a whole one; at the scale given here.
COMPARED = {"core_features_work": "1", "many_tasks_stay_apart": "1", "messages_can_be_taken_back": "1.25", "lists_and_skills_work": "1.5", "moves_as_it_should": "1", "files_come_along": "1.25"}

def one(binary, out, test, case, limit):
    with tempfile.TemporaryDirectory(prefix="rusel-ui-") as d:
        lang = "en" if case >= 8 else "zh"
        fixtures.home(d + "/h", "code", lang)
        e = fixtures.env(d + "/h", lang)
        e.update(RUSEL_UI_OUT=out, RUSEL_UI_CASE=str(case))
        if test in COMPARED:
            e.setdefault("RUSEL_COMPARE", COMPARED[test])
        try:
            r = subprocess.run([binary, "--exact", "ui_check::" + test, "--nocapture"], env=e, capture_output=True, text=True, timeout=limit)
        except subprocess.TimeoutExpired:
            return "%s %s: more than %d s" % (test, case, limit)
        if "1 passed" not in r.stdout and r.returncode == 0:
            return "%s %s: no such check in this binary" % (test, case)
        why = [l for l in (r.stdout + r.stderr).splitlines() if l.strip()]
        i = next((k for k, l in enumerate(why) if "panicked at" in l), max(0, len(why) - 6))
        return None if r.returncode == 0 else "%s %s: %s" % (test, case, " | ".join(why[i:i + 3]))

def run(binary, out, limit=480):
    out = os.path.abspath(out)
    os.makedirs(out, exist_ok=True)
    for f in glob.glob(out + "/ui-*.json"):
        os.remove(f)
    jobs = [("core_features_work", 0), ("settings_work", 0), ("personas_and_lines_work", 0), ("language_works", 0), ("goes_in_without_signing_in", 0), ("own_settings_work", 0), ("lists_and_skills_work", 0), ("plugins_are_checked_first", 0), ("places_and_updates_work", 0), ("installs_and_leaves", 0), ("messages_can_be_taken_back", 0), ("long_messages_stay", 0), ("a_step_or_a_round_goes_back", 0), ("files_come_along", 0), ("accounts_work", 0), ("works_out_of_sight", 0), ("others_can_connect", 0), ("codes_without_a_folder", 0), ("usage_names_its_conversations", 0), ("many_tasks_stay_apart", 0), ("brings_chats_over", 0), ("keeps_as_long_as_told", 0), ("moves_as_it_should", 0)] + [("screens_meet_the_checklist", i) for i in range(12)]
    with ThreadPoolExecutor(max(1, min(4, os.cpu_count() or 1))) as p:
        failed = [x for x in p.map(lambda j: one(binary, out, *j, limit), jobs) if x]
    parts = [json.load(open(f)) for f in sorted(glob.glob(out + "/ui-*.json"))]
    problems = [x for p in parts for x in p["problems"]]
    return {"screens": sum(p["screens"] for p in parts), "problems": problems, "failed": failed,
            "kinds": dict(collections.Counter(x["kind"] for x in problems))}

if __name__ == "__main__":
    r = run(os.path.abspath(sys.argv[1]), sys.argv[2])
    json.dump(r, open(sys.argv[2] + "/ui.json", "w"), ensure_ascii=False, indent=1)
    print(r["screens"], "screens", r["kinds"], *r["failed"], sep="\n")
