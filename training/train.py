"""Trains a model to tell study, work, relax and life visits apart. Run: .venv/bin/python training/train.py

Settings are chosen on the training visits only; the "random5" group is kept aside as the test set.
The model is saved in data/, because it holds words from page titles.
"""

import json
from pathlib import Path

import joblib
import pandas as pd
from sklearn.compose import ColumnTransformer
from sklearn.feature_extraction.text import TfidfVectorizer
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import accuracy_score, classification_report, confusion_matrix, f1_score
from sklearn.model_selection import GridSearchCV, StratifiedKFold, cross_val_predict
from sklearn.pipeline import Pipeline
from sklearn.preprocessing import OneHotEncoder

from pick_visits import LIFE, MIXED, STUDY_SUFFIXES

DATA = Path(__file__).parent.parent / "data"
MODES = ["study", "work", "relax", "life"]
GOAL = 0.9  # how often the model should be right when it answers


def load():
    visits = pd.DataFrame(json.loads((DATA / "visits.json").read_text()))
    labels = json.loads((DATA / "labels.json").read_text())
    visits["label"] = visits["id"].astype(str).map(labels)
    visits["title"] = visits["title"].fillna("")
    visits["rule"] = visits["rule"].fillna("none").mask(visits["domain"].isin(LIFE), "life")
    visits.loc[visits["domain"].str.endswith(STUDY_SUFFIXES), "rule"] = "study"
    visits["near"] = visits["before"].str.join(" \n ")  # not "after": the app cannot know what comes next
    visits = visits[visits["label"].isin(MODES)]  # drops skipped and unlabeled visits
    test = visits["group"] == "random5"
    return visits[~test], visits[test]


def features(*extra):
    return ColumnTransformer([
        ("domain", OneHotEncoder(handle_unknown="ignore"), ["domain"]),
        ("words", TfidfVectorizer(ngram_range=(1, 2), sublinear_tf=True), "title"),
        ("letters", TfidfVectorizer(analyzer="char_wb", ngram_range=(3, 5), sublinear_tf=True), "title"),
        *extra,
    ])


def train(visits):
    rule = ("rule", OneHotEncoder(handle_unknown="ignore"), ["rule"])
    near = ("near", TfidfVectorizer(sublinear_tf=True), "near")
    search = GridSearchCV(
        Pipeline([("features", features()), ("model", LogisticRegression(max_iter=5000))]),
        {
            "features": [features(), features(rule), features(near), features(rule, near)],
            "model__alpha": [0.1, 0.3, 1, 3],
            "model__class_weight": [None, "balanced"],
        },
        scoring="f1_macro",
        cv=StratifiedKFold(5, shuffle=True, random_state=0),
        n_jobs=4,
    )
    return search.fit(visits, visits["label"])


def clear(visits):
    """Sites where the rule decides. The model decides on mixed sites and on those without a rule."""
    return visits["rule"].isin(MODES) & ~visits["domain"].isin(MIXED)


def cutoff(model, visits):
    """The lowest confidence at which held-out answers on the model's own sites reach GOAL."""
    folds = StratifiedKFold(5, shuffle=True, random_state=1)
    odds = cross_val_predict(model, visits, visits["label"], cv=folds, method="predict_proba", n_jobs=4)
    own = (~clear(visits)).to_numpy()
    sure = odds.max(axis=1)[own]
    right = (model.classes_[odds.argmax(axis=1)] == visits["label"])[own].to_numpy()
    print("\nHeld-out training visits where the model decides:")
    for step in range(30, 100, 5):
        answered = sure >= step / 100
        if answered.sum() < 30:  # too few to trust
            break
        print(f"  sure >= {step}%: answers {answered.mean():.0%}, right {right[answered].mean():.1%}")
        if right[answered].mean() >= GOAL:
            return step / 100
    raise SystemExit(f"No cutoff reaches {GOAL:.0%}.")


def report(name, truth, guess):
    f1 = f1_score(truth, guess, labels=MODES, average="macro", zero_division=0)
    print(f"{name:32} accuracy {accuracy_score(truth, guess):.3f}   macro F1 {f1:.3f}")


def main():
    train_set, test_set = load()
    if test_set.empty:
        raise SystemExit("No random5 visits are labeled yet. Run: python3 training/label.py")
    assert not set(train_set["id"]) & set(test_set["id"])
    print("train", len(train_set), train_set["label"].value_counts().to_dict())
    print("test ", len(test_set), test_set["label"].value_counts().to_dict())

    search = train(train_set)
    results = pd.DataFrame(search.cv_results_)
    results["inputs"] = results["param_features"].map(lambda f: "+".join(n for n, *_ in f.transformers))
    print("\nBest cross-validation macro F1 for each set of inputs:")
    print(results.groupby("inputs")["mean_test_score"].max().round(3).to_string())
    best = results.loc[search.best_index_]
    print(f"chosen: {best['inputs']}, alpha={best['param_model__alpha']}, class_weight={best['param_model__class_weight']}, "
          f"F1 {best['mean_test_score']:.3f} +/- {best['std_test_score']:.3f}")

    truth, model = test_set["label"], search.predict(test_set)
    guess = test_set["rule"].where(clear(test_set), model)
    common = train_set["label"].mode()[0]
    print("\nTest set:")
    report(f"always '{common}'", truth, [common] * len(truth))
    report("site rules", truth, test_set["rule"])
    report(f"site rules, else '{common}'", truth, test_set["rule"].where(test_set["rule"].isin(MODES), common))
    report("model", truth, model)
    report("rules on clear sites, else model", truth, guess)
    print(f"The model decides {(~clear(test_set)).sum()} of these {len(test_set)} visits.")
    print("\nRules on clear sites, else model:\n" + classification_report(truth, guess, labels=MODES, digits=3, zero_division=0))
    print("Rows are your labels, columns are the guesses:")
    print(pd.DataFrame(confusion_matrix(truth, guess, labels=MODES), MODES, MODES))

    least = cutoff(search.best_estimator_, train_set)
    own = ~clear(test_set)
    answered = ~own | (search.predict_proba(test_set).max(axis=1) >= least)
    right = guess == truth
    print(f"\nTest set, model silent below {least:.0%}:")
    for name, part in (("model's sites", own), ("clear sites", ~own), ("all", own | ~own)):
        n = (answered & part).sum()
        print(f"  {name:14} answers {n} of {part.sum()}, right {(right & answered & part).sum()} ({right[answered & part].mean():.1%})")

    print("\nMistakes:")
    wrong = test_set.assign(guess=guess, by=clear(test_set).map({True: "rule", False: "model"}))
    for v in wrong[guess != truth].sort_values("by").itertuples():
        print(f"  {v.by:5} {v.label} -> {v.guess} (rule: {v.rule})  {v.domain}  {v.title[:70]}")

    joblib.dump(search.best_estimator_, DATA / "model.joblib")
    (DATA / "model.joblib").chmod(0o600)
    print("\nsaved data/model.joblib")


if __name__ == "__main__":
    main()
