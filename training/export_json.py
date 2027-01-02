"""Writes data/model.joblib as data/model.json, which the app reads (src-tauri/src/classifier.rs).
Run after train.py: .venv/bin/python training/export_json.py

It also writes data/model-check.json: what scikit-learn answers for every labeled visit, for the unlabeled pages
beside them, and for made-up mixes of both. This proves that the app answers the same, in counts only:
  (cd src-tauri && cargo test -- --ignored same_answers)

Both files hold words from page titles, so they stay in data/, readable by their owner only.

model.json:
  version   of this format; the app refuses one it does not know
  made      the day model.joblib was trained
  cutoff    how sure the model must be to be believed; below it a page is "unknown"
  modes     the order of every list of weights
  bias      one number for each mode
  domains   site -> a weight for each mode
  words, letters, near   word, letters or earlier word -> [idf, then a weight for each mode]
  sites     the author's own mixed, life and study sites; each covers its subdomains
"""

import json
import random
from datetime import date

import joblib
import pandas as pd

from export_onnx import TRICKY
from pick_visits import OWN
from train import DATA, MODES, load

VERSION = 1
CUTOFF = 0.6  # chosen by train.py on the training visits (docs/experiments.md, 6 and 7)
MIXES = 20000


def short(numbers):
    return [float(f"{n:.9g}") for n in numbers]


def convert(model):
    columns, regression = model.named_steps["features"], model.named_steps["model"]
    steps = [(name, step) for name, step, _ in columns.transformers_ if name != "remainder"]
    # the app computes exactly these features; a model made in another way needs new code there too
    assert [name for name, _ in steps] == ["domain", "words", "letters", "near"], "other inputs"
    assert sorted(regression.classes_) == sorted(MODES) and len(regression.coef_) == len(MODES)
    settings = {"words": ("word", (1, 2)), "letters": ("char_wb", (3, 5)), "near": ("word", (1, 1))}
    out, at = {}, 0
    for name, step in steps:
        if name == "domain":
            names = list(step.categories_[0])
            out["domains"] = {n: short(regression.coef_[:, at + i]) for i, n in enumerate(names)}
        else:
            assert (step.analyzer, step.ngram_range) == settings[name] and step.sublinear_tf and step.lowercase
            assert step.norm == "l2" and step.token_pattern == r"(?u)\b\w\w+\b" and not (step.strip_accents or step.stop_words or step.binary)
            names = step.vocabulary_
            out[name] = {n: short([step.idf_[i], *regression.coef_[:, at + i]]) for n, i in names.items()}
        at += len(names)
    assert at == regression.coef_.shape[1]
    return out | {"bias": short(regression.intercept_), "modes": list(regression.classes_)}


def unlabeled(labeled):
    """The pages that were open around the labeled visits, as "title (site)", without the labeled ones and the apps."""
    seen = set(zip(labeled["domain"], labeled["title"]))
    pages = set()
    for name in labeled["before"].explode().dropna().tolist() + labeled["after"].explode().dropna().tolist():
        title, _, domain = name.removesuffix(")").rpartition(" (")
        if name.endswith(")") and "." in domain and " " not in domain and (domain, title) not in seen:
            pages.add((domain, title))
    return sorted(pages)


def to_check(labeled):
    random.seed(0)
    near = list(labeled["near"])
    pages = [(d, t, n) for d, t, n in zip(labeled["domain"], labeled["title"], near)]
    other = [(d, t, random.choice(near)) for d, t in unlabeled(labeled)]
    titles = [t for _, t, _ in pages + other]
    domains = [d for d, _, _ in pages + other] + ["never-seen.example"]
    # halves of titles too: words are cut in places where no real title ends
    half = lambda t: t[random.randint(0, len(t)):]
    mixes = [
        (random.choice(domains), half(random.choice(titles)) + " " + half(random.choice(titles)), half(random.choice(near)))
        for _ in range(MIXES)
    ]
    tricky = [(d, t, n) for d in ("github.com", "never-seen.example") for t in TRICKY for n in ("", t + " \n " + t)]
    return {"labeled": pages, "unlabeled": other, "mixes": mixes, "tricky": tricky}


def save(name, data):
    path = DATA / name
    temp = path.with_suffix(".tmp")
    temp.touch(mode=0o600)
    temp.chmod(0o600)
    temp.write_text(json.dumps(data, ensure_ascii=False, allow_nan=False, separators=(",", ":")))
    temp.replace(path)
    print(f"saved {path} ({path.stat().st_size / 1e6:.1f} MB)")


def main():
    model = joblib.load(DATA / "model.joblib")
    sites = {"mixed": OWN.get("mixed", []), "life": OWN.get("life", []), "study": [s.lstrip(".") for s in OWN.get("study_suffixes", [])]}
    made = date.fromtimestamp((DATA / "model.joblib").stat().st_mtime).isoformat()
    save("model.json", {"version": VERSION, "made": made, "cutoff": CUTOFF, **convert(model), "sites": sites})

    check = {}
    for group, pages in to_check(pd.concat(load())).items():
        frame = pd.DataFrame(pages, columns=["domain", "title", "near"]).assign(rule="none")
        check[group] = [[*page, odds] for page, odds in zip(pages, model.predict_proba(frame).tolist())]
        print(f"{group}: {len(pages)} pages to compare")
    save("model-check.json", {"modes": list(model.classes_), "pages": check})


if __name__ == "__main__":
    main()
