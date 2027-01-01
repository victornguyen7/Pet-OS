"""Copies 500 past page visits from Study Pet into data/visits.json, to be labeled by hand.

Reads Study Pet's database, never writes to it. Run: python3 training/pick_visits.py
Once there are visits, a run adds the groups in MORE after them, one time.
"""

import json
import random
import re
import sqlite3
from collections import Counter
from pathlib import Path

DB = Path.home() / "Library/Application Support/com.hiennguyen.pet/pet.db"
RULES = Path.home() / "Pet/src-tauri/src/rules/labels.rs"  # the built-in site lists
OUT = Path(__file__).parent.parent / "data/visits.json"

# The author's own sites (campus, housing, bank) are private, so they are in data/sites.json, not here:
# {"mixed": [site], "life": [site], "study_suffixes": [".site"], "errand": "pattern for pages likely to be life"}
SITES = OUT.with_name("sites.json")
OWN = json.loads(SITES.read_text()) if SITES.exists() else {}
MIXED = {
    "claude.ai", "docs.google.com", "www.google.com", "gemini.google.com",
    "www.reddit.com", "calendar.google.com", "chatgpt.com", "github.com",
} | set(OWN.get("mixed", []))  # the model decides here, not the site rule
# always life (see docs/labeling.md): Study Pet has no life mode, so its rules cannot say this
LIFE = {"www.linkedin.com"} | set(OWN.get("life", []))
STUDY_SUFFIXES = tuple(OWN.get("study_suffixes", []))  # always study, though Study Pet says otherwise
SIZES = {"random": 125, "mixed": 175, "unknown": 125, "relax": 75}  # random is the test set
# round 3 was {"random3": 200, "errand3": 60, "mixed3": 140, "unknown3": 100}
# round 4 was {"random4": 100, "linkedin4": 30}
MORE = {"random5": 100}  # round 5, a test set only
# pages likely to be life, which is rare; the label is still decided by hand
ERRAND = re.compile(OWN.get("errand", r"\bbank|\brent\b|airlines?\b|grocer"), re.I)
MIN_SECS = 5
NEAR_SECS = 600  # what was open this long before or after is shown as a reminder
HALF_LIFE = 30 * 86400  # a visit this much older is half as likely: recent ones are easier to remember


def site_rules(conn):
    source = RULES.read_text()
    rules = {}
    for mode in ("study", "work", "relax", "music"):
        block = re.search(rf"const {mode.upper()}: &\[&str\] = &\[(.*?)\];", source, re.S)[1]
        rules |= dict.fromkeys(re.findall(r'"([^"]+)"', block), mode)
    learned = dict(conn.execute("SELECT key, mode FROM app_rule WHERE mode IS NOT NULL"))

    def rule(domain):
        site = domain.lower()
        if site in learned:
            return learned[site]
        while site:
            if site in rules:
                return rules[site]
            site = site.partition(".")[2]
        return None

    return rule


def spread(visits, size, newest):
    """Takes turns between sites, so one busy site cannot fill the group."""
    visits = sorted(visits, key=lambda v: random.random() ** 2 ** ((newest - v["start"]) / HALF_LIFE), reverse=True)
    turn = Counter()
    ranked = []
    for i, v in enumerate(visits):
        ranked.append((turn[v["domain"]], i, v))
        turn[v["domain"]] += 1
    return [v for _, _, v in sorted(ranked, key=lambda r: r[:2])[:size]]


def main():
    old = json.loads(OUT.read_text()) if OUT.exists() else []
    if any(v["group"] in MORE for v in old):
        raise SystemExit(f"{OUT} already has these groups. Your labels belong to it, so it was left alone.")
    random.seed(500)
    conn = sqlite3.connect(f"{DB.as_uri()}?mode=ro", uri=True)
    rule = site_rules(conn)
    secs = "unixepoch(started_at), unixepoch(ended_at)"
    pages = [
        {"id": i, "start": a, "end": b, "domain": d, "title": t, "rule": rule(d)}
        for i, a, b, d, t in conn.execute(
            f"SELECT id, {secs}, domain, title FROM activity_span WHERE unixepoch(ended_at) - unixepoch(started_at) > ? ORDER BY started_at",
            [MIN_SECS],
        )
    ]
    apps = [
        (a, b, name)
        for a, b, name in conn.execute(f"SELECT {secs}, app FROM app_span WHERE app != 'Google Chrome'")
        if b - a > MIN_SECS
    ]
    timeline = sorted(apps + [(p["start"], p["end"], f"{p['title']} ({p['domain']})") for p in pages])

    left = {(p["domain"], p["title"]): p for p in pages}  # the latest visit to each page
    for v in old:
        left.pop((v["domain"], v["title"]), None)
    newest = pages[-1]["start"]
    wanted = {
        "random": lambda v: True,
        "linkedin": lambda v: v["domain"] == "www.linkedin.com",
        "errand": lambda v: ERRAND.search(f"{v['domain']} {v['title']}"),
        "mixed": lambda v: v["domain"] in MIXED,
        "unknown": lambda v: v["rule"] is None,
        "relax": lambda v: v["rule"] == "relax",
    }
    picked = []
    for group, size in (MORE if old else SIZES).items():
        pool = [v for v in left.values() if wanted[group.rstrip("0123456789")](v)]
        for v in random.sample(pool, size) if group.startswith("random") else spread(pool, size, newest):
            del left[v["domain"], v["title"]]
            picked.append(v | {"group": group})
    for v in picked:
        me = f"{v['title']} ({v['domain']})"
        before = [n for a, b, n in timeline if v["start"] - NEAR_SECS <= a < v["start"] and n != me]
        after = [n for a, b, n in timeline if v["end"] <= a <= v["end"] + NEAR_SECS and n != me]
        v["before"] = list(dict.fromkeys(reversed(before)))[:3][::-1]
        v["after"] = list(dict.fromkeys(after))[:3]
    random.shuffle(picked)  # so stopping halfway still leaves some of every group

    every = old + picked  # the old ones stay first and unchanged, because the labels point to them
    assert len({(v["domain"], v["title"]) for v in every}) == len({v["id"] for v in every}) == len(every)
    OUT.parent.mkdir(exist_ok=True)
    temp = OUT.with_suffix(".tmp")
    temp.write_text(json.dumps(every, ensure_ascii=False, indent=1))
    temp.chmod(0o600)
    temp.replace(OUT)  # whole or not at all
    print(len(picked), "visits:", dict(Counter(v["group"] for v in picked)))


if __name__ == "__main__":
    main()
