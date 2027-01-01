"""Converts data/model.joblib to data/model.onnx and checks both give the same answers.
Run after train.py: .venv/bin/python training/export_onnx.py

The app gives the model four texts for each page: domain, title, near (titles seen before, as in train.py)
and letters (see pad). The app itself applies the site rules and the confidence cutoff.
"""

import copy

import joblib
import numpy as np
import onnxruntime
import pandas as pd
from onnx import helper
from skl2onnx import to_onnx
from skl2onnx.common.data_types import StringTensorType

from train import DATA, load

INPUTS = ["domain", "title", "near", "letters"]
WORD = r"[\p{L}\p{N}_]{2,}"  # scikit-learn's default word; ONNX's own default knows only a-z
TRICKY = ["", " ", "a", "a b c", "Café Déjà Vu", "Học máy tiếng Việt", "機械学習 の 講義", "🎧 lo-fi 🎧 beats", "tabs\tand\nlines  x",
          "HIST 200: HW-3 (due 11/5)", "it's C++ & C#", "ÉCOLE ÜBER", "½ price x² ٣٤", "unseenword zzzqqq", "a" * 3000]


def pad(title):
    """A space on both sides of each word. ONNX has no "char_wb", but plain letter runs over this text give
    the same counts: a run across two words holds a double space, which the model never learned."""
    return "".join(f" {word} " for word in title.lower().split())


def convert(model):
    model = copy.deepcopy(model)
    columns = model.named_steps["features"]
    letters = columns.named_transformers_["letters"]
    assert letters.analyzer == "char_wb" and letters.ngram_range[0] == 3  # pad() is exact only from 3 letters up
    letters.analyzer = "char"
    columns.transformers_ = [
        (name, step, "letters" if name == "letters" else names)
        for name, step, names in columns.transformers_ if name != "remainder"
    ]
    columns.feature_names_in_ = np.array(INPUTS, dtype=object)
    columns.n_features_in_ = len(INPUTS)
    options = {id(model): {"zipmap": False}}
    for name in ("words", "near"):
        if name in columns.named_transformers_:
            options[id(columns.named_transformers_[name])] = {"tokenexp": WORD}
    return fix(to_onnx(model, initial_types=[(name, StringTensorType([None, 1])) for name in INPUTS], options=options))


def fix(converted):
    """Corrects two faults of skl2onnx 1.21. main() stops if a later version makes this wrong."""
    nodes = converted.graph.node
    makers = {node.output[0]: node for node in nodes}
    for node in list(nodes):
        if node.op_type == "Tokenizer":  # it pads short titles with "#", which reads as the letters "###"
            next(a for a in node.attribute if a.name == "pad_value").s = b"<pad>"
        if node.op_type == "Log":  # sublinear_tf is 1 + log(count), but it writes log(1 + count)
            add = makers[node.input[0]]
            assert add.op_type == "Add"
            add.op_type = "Max"  # so a count of 0 gives log(1) = 0
            count, ones = add.input
            total, log, seen = node.output[0], node.output[0] + "_log", node.output[0] + "_seen"
            node.output[0] = log
            place = list(nodes).index(node) + 1
            nodes.insert(place, helper.make_node("Min", [count, ones], [seen]))
            nodes.insert(place + 1, helper.make_node("Add", [log, seen], [total]))
    return converted


def answers(session, visits):
    visits = visits.assign(letters=visits["title"].map(pad))
    return session.run(None, {name: visits[[name]].to_numpy(dtype=object) for name in INPUTS})


def main():
    model = joblib.load(DATA / "model.joblib")
    data = convert(model).SerializeToString()
    session = onnxruntime.InferenceSession(data)
    tricky = pd.DataFrame([{"domain": d, "title": t, "near": n, "rule": "none"}
                           for d in ("github.com", "never-seen.example") for t in TRICKY for n in ("", t + " \n " + t)])
    for name, visits in {"labeled visits": pd.concat(load()), "tricky titles": tricky}.items():
        labels, odds = answers(session, visits)
        gap = np.abs(odds - model.predict_proba(visits)).max(axis=1)
        same = labels == model.predict(visits)
        print(f"{name}: {same.sum()} of {len(visits)} same answer, largest confidence gap {gap.max():.6%}")
        if not same.all() or gap.max() > 1e-4:
            print(visits.assign(gap=gap)[gap > 1e-4][["title", "near", "gap"]].head(20).to_string())
            raise SystemExit("The ONNX model differs, so nothing was saved.")
    path = DATA / "model.onnx"
    path.touch(mode=0o600)
    path.write_bytes(data)
    print(f"saved {path} ({len(data) / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
