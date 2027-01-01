# Experiments

## 1. Classifying visits as study, work or relax (Dec 29, 2026)

**Question:** can a small trained model label page visits better than the site rules?

**Result:** no improvement. The site rules stay in charge.

**Data:** 500 visits labeled by hand, 2 skipped. Training used 373; the 125 in the "random" group were the test set. The training visits lean on purpose toward mixed, unknown and relax sites, so they do not match normal browsing.

**Model:** logistic regression on the domain, page title and nearby activity (scikit-learn 1.10.0, `alpha=0.1`, balanced class weights). Settings were chosen by 5-fold cross-validation on the training visits: macro F1 0.814 ± 0.052.

| Method, on the test set | Accuracy | Macro F1 |
| --- | --- | --- |
| Always "work" | 58.4% | 0.246 |
| Site rules alone (no rule or music counts as wrong) | 67.2% | 0.762 |
| Site rules, else "work" | **81.6%** | **0.808** |
| Model | 75.2% | 0.728 |

| Model, by mode | Precision | Recall | Visits |
| --- | --- | --- | --- |
| Study | 71.0% | 57.9% | 38 |
| Work | 76.5% | 84.9% | 73 |
| Relax | 76.9% | 71.4% | 14 |

**What we learned**

- Study mistaken for work is 16 of the 31 mistakes. The site rule was already right in 13 of those.
- On the 21 visits without a study, work or relax rule, the model got 16 right; always guessing "work" gets 18.
- The model and the best baseline differ by 8 visits of 125, which could partly be chance.

**Next idea, tried in experiment 2:** keep the rules for clear sites and use the model only on mixed ones. The mistakes on this test set have been looked at, so a fair check needs about 100 newly labeled random visits.

**Run again:** not possible as it was. `training/train.py` now runs experiment 2, which trains on this test set too.

## 2. Site rules on clear sites, the model elsewhere (Dec 29, 2026)

**Question:** does the model help if it decides only where the site rules are weak?

**Result:** yes. Accuracy on new visits rose from 69% to 82%. Nothing in the app has changed yet.

**Method, fixed before seeing the results:** the site rule decides when it says study, work or relax. The model decides on four mixed sites (Google Search, Google Docs, Claude, Gemini) and on sites without such a rule.

**Data:** 100 new random visits (`random2`), all labeled by hand, were the test set. Training used the 498 usable visits from experiment 1, including its test set.

**Model:** as in experiment 1, with the site rule added as an input (`alpha=0.3`, no class weights). Cross-validation macro F1 on the training visits: 0.819 ± 0.012.

| Method, on the test set | Accuracy | Macro F1 |
| --- | --- | --- |
| Always "work" | 45.0% | 0.207 |
| Site rules alone (no rule or music counts as wrong) | 61.0% | 0.675 |
| Site rules, else "work" | 69.0% | 0.703 |
| **Rules on clear sites, else model** | **82.0%** | **0.839** |
| Model alone | 84.0% | 0.868 |

| Rules on clear sites, else model | Precision | Recall | Visits |
| --- | --- | --- | --- |
| Study | 83.7% | 80.0% | 45 |
| Work | 77.6% | 84.4% | 45 |
| Relax | 100.0% | 80.0% | 10 |

**What we learned**

- Against the rules with "work" as the fallback, the combination fixed 13 visits and broke none.
- The model decided 35 visits and got 29 right; the rules with the fallback got 16 of those.
- Model alone and the combination differ by 2 visits, too few to pick a winner. The combination is preferred because clear sites stay predictable.
- 12 of the 18 mistakes left are on clear sites, where the rule disagrees with the label.

**Limits**

- The everyday gain may be smaller. In cross-validation, on the 125 random visits from experiment 1, the combination got 83 to 84% against 82% for the rules.
- Some sites, such as coding practice and campus dining, got different labels in the two rounds. That may be right for each visit, but it limits how well any method can score.
- The first round took extra mixed, unknown and relax pages, so those are a little rarer in this test set than in normal browsing.
- This test set has now been looked at. Later changes need newly labeled visits.

**Before it goes into the app:** decide what the sites with changing labels count as, and revisit requirement B-2 in `spec.md`, which says modes never ask a model.

**Run again:** not possible as it was. Since then the labels gained "life" and more sites count as mixed (see `labeling.md`).

## 3. More labels, a "life" label and better site lists (Dec 30, 2026)

**Question:** do 300 more training visits and a fourth label, life, make the combination from experiment 2 better?

**Result:** yes, modestly. On new visits the combination got 84.0%, against 66.5% for the site rules. Life is still the weak spot. Nothing in the app has changed yet.

**Data:** 1,100 visits labeled by hand with the rules in `labeling.md`, 2 skipped. 72 older visits were rechecked first and 67 changed. Training used 898; 200 new random visits (`random3`) were the test set.

**Model:** as in experiment 2 (`alpha=0.1`, balanced class weights). Cross-validation macro F1 on the training visits: 0.823 ± 0.021.

### The fair test

Scored once, before the test set's mistakes had been looked at.

| Method | Accuracy | Macro F1 |
| --- | --- | --- |
| Always "work" | 42.0% | 0.148 |
| Site rules alone (no rule or music counts as wrong) | 60.0% | 0.559 |
| Site rules, else "work" | 66.5% | 0.571 |
| **Rules on clear sites, else model** | **84.0%** | **0.794** |
| Model alone | 86.5% | 0.829 |

| Rules on clear sites, else model | Precision | Recall | Visits |
| --- | --- | --- | --- |
| Study | 85.5% | 95.6% | 68 |
| Work | 79.6% | 92.9% | 84 |
| Relax | 93.3% | 87.5% | 16 |
| Life | 100.0% | 34.4% | 32 |

- Against the rules with "work" as the fallback, the combination fixed 36 visits and broke 1.
- Trained on only the first 600 visits, the combination got 81.5% on this test, so the new training visits added 2.5 points.
- Study Pet's site rules cannot say life, so housing and dining menu pages came out as study.

### After fixing the site lists

LinkedIn and ChatGPT became mixed sites, and housing and dining menu sites got a life rule (`LIFE` in `training/pick_visits.py`). The model was then trained again.

| Combination | Test accuracy | Test macro F1 | Life recall | Cross-validation accuracy |
| --- | --- | --- | --- | --- |
| Old lists | 84.0% | 0.794 | 34.4% | 80.8 to 82.0% |
| New lists | 86.5% | 0.834 | 46.9% | 82.0 to 82.6% |

**The new test score is not a fair one:** the fixes came from this test's mistakes. Cross-validation on the training visits, over three shuffles, gained about 1 point, which is the safer estimate.

**What we learned**

- The fixes got 5 more test visits right and broke none.
- LinkedIn did not improve. All 8 life visits there are still called work, because training holds only 2 LinkedIn visits and both are work.
- 17 of the 27 mistakes left are life visits.

**Next:** label some LinkedIn visits for training, plus a new random test set. More bulk labeling is not worth much.

**Run again:** not possible as it was. `training/train.py` now tests on the next round (`random4`) and trains on this test set too.

## 4. LinkedIn examples, and answering only when sure (Dec 30, 2026)

**Questions:** do 30 LinkedIn visits fix LinkedIn? How accurate is the model if it stays silent when unsure?

**Result:** LinkedIn works on the few visits tested. The combination got 80% on new visits, against 63% for the site rules. Staying silent below 65% confidence raises that to 85% on the 81 visits it answers. Nothing in the app has changed yet.

**Data:** 1,230 visits labeled by hand, 2 skipped. Training used 1,128, including experiment 3's test set. 100 new random visits (`random4`) were the test set.

**Model:** as in experiment 3 (`alpha=1.0`, balanced class weights). Cross-validation macro F1 on the training visits: 0.842 ± 0.028.

| Method | Accuracy as first labeled | Accuracy after 3 corrections | Macro F1 after |
| --- | --- | --- | --- |
| Always "work" | 39% | 39% | 0.140 |
| Site rules, else "work" | 63% | 63% | 0.531 |
| **Rules on clear sites, else model** | **77%** | **80%** | **0.792** |
| Model alone | 80% | 83% | 0.812 |

**The corrections:** two shopping pages and a music player were labeled life, but `labeling.md` says relax. They were noticed because the model disagreed, which favors the model, so 77% is the stricter score. The trained model is the same either way, because all three are test visits.

| Rules on clear sites, else model (after corrections) | Precision | Recall | Visits |
| --- | --- | --- | --- |
| Study | 82.1% | 91.4% | 35 |
| Work | 72.7% | 82.1% | 39 |
| Relax | 100.0% | 90.0% | 10 |
| Life | 87.5% | 43.8% | 16 |

### Answering only when sure

The cutoff is the lowest confidence that made held-out training answers at least 90% right: 65%. It was chosen without the test set.

| Test set (after corrections) | Answered | Right |
| --- | --- | --- |
| Sites where the model decides | 21 of 40 | 19 (90.5%) |
| Clear sites, where the rule decides | 60 of 60 | 50 (83.3%) |
| All | 81 of 100 | 69 (85.2%) |

**What we learned**

- All 5 LinkedIn test visits were right; the model from experiment 3 got none. It mostly learned that LinkedIn means life: 36 of the 41 in training are, so job searching there will often be missed.
- When sure, the model is right about as often as planned (90%). Half of the 20 mistakes left come from the rules, mostly class and research pages.
- Life is still often called work.

**Limits**

- With 100 visits the margin is about ±8 points, and wider for the 21 confident answers.
- 15 more shopping pages are labeled life, 1 of them in the test set. Counting them all as relax and training again left the accuracy at 80%.

**Run again:** not possible as it was. The labels and site lists changed in experiment 5.

## 5. Labels made to follow the rules (Dec 30, 2026)

**Question:** does the model improve when every label follows `labeling.md`?

**Result:** yes, mostly because the labels are now consistent. In cross-validation the combination rose from about 84% to 88%. On the test set it got 85%, against 60% for Study Pet's site rules. Nothing in the app has changed yet.

**What changed**

- 15 shopping pages went from life to relax, then all 1,230 visits were checked against the rules and 79 more labels changed. 63 of those went from work to life.
- New rules: LinkedIn, campus dining and meetings are always life. A Google search is life unless it is about a class, a hackathon, coding practice, shopping or entertainment.
- LinkedIn and the dining sites moved to the fixed life list (`LIFE` in `training/pick_visits.py`), so the model no longer decides there.

**Model:** as before (`alpha=0.1`, balanced class weights), trained on 1,128 visits. Cross-validation macro F1: 0.893 ± 0.015, up from 0.842.

| Method, on `random4` | Accuracy | Macro F1 |
| --- | --- | --- |
| Always "work" | 34% | 0.127 |
| Study Pet's site rules, else "work" | 60% | 0.513 |
| The same with the fixed life list | 65% | 0.625 |
| **Rules and life list on clear sites, else model** | **85%** | **0.858** |
| Model alone | 89% | 0.887 |

| Rules and life list, else model | Precision | Recall | Visits |
| --- | --- | --- | --- |
| Study | 86.8% | 91.7% | 36 |
| Work | 80.0% | 82.4% | 34 |
| Relax | 100.0% | 90.9% | 11 |
| Life | 82.4% | 73.7% | 19 |

**Answering only when at least 65% sure:** 94 of 100 answered, 81 right (86.2%). On the model's own sites it answered 29 of 35 and got 25 right (86.2%), below the 91.3% seen in training.

**This is not a fair test.** The same 100 visits were scored in experiment 4, and 5 of their labels changed in the last check; the model got all 5 right. On the 95 that did not change, the combination got 84.2%.

**What we learned**

- Clear rules helped more than more data did. Life recall went from 44% to 74%.
- 9 of the 15 mistakes left come from the site rules: research program pages called study, and class projects on GitHub called work.
- Calling every LinkedIn page life means job searching there is never counted as work.

**Next:** a new random test set, labeled with the final rules, before the model goes into the app.

**Run again:** not possible as it was. Three more sites then became mixed (two campus research sites and GitHub), and `training/train.py` now tests on the next round (`random5`).

## 6. A new test with the final rules (Dec 30, 2026)

**Question:** how good is the combination on new visits, once the rules and site lists are settled?

**Result:** 89% on 100 new random visits, against 57% for Study Pet's site rules. When the model answers only if at least 60% sure, 92% of the answers are right. Nothing in the app has changed yet.

**What changed before scoring**

- Two campus research sites and GitHub became mixed sites.
- Every page of one outside course provider is study, including GitHub issues and projects opened for its courses. This is a fixed rule.
- The 100 new labels were checked against `labeling.md` before the model was run. 12 of them were changed, and 15 older ones to match that rule.

**Model:** logistic regression on the domain, page title and nearby activity (`alpha=0.1`, no class weights), trained on 1,228 visits. The site rule is no longer an input. Cross-validation macro F1: 0.888 ± 0.011.

| Method, on `random5` | Accuracy | Macro F1 |
| --- | --- | --- |
| Always "study" | 40% | 0.143 |
| Study Pet's site rules, else "work" | 57% | 0.493 |
| **Rules and fixed lists on clear sites, else model** | **89%** | **0.891** |
| Model alone | 88% | 0.883 |

| Rules and fixed lists, else model | Precision | Recall | Visits |
| --- | --- | --- | --- |
| Study | 88.4% | 95.0% | 40 |
| Work | 85.2% | 82.1% | 28 |
| Relax | 100.0% | 86.7% | 15 |
| Life | 88.2% | 88.2% | 17 |

| Answering only when at least 60% sure | Answered | Right |
| --- | --- | --- |
| Sites where the model decides | 42 of 51 | 39 (92.9%) |
| Clear sites, where the rules decide | 49 of 49 | 45 (91.8%) |
| All | 91 of 100 | 84 (92.3%) |

**How far to trust it**

- A script error scored the model once before the label changes were saved: 82%. The changes had all been decided before that and none were added after, but it was not a single clean run.
- Against the labels as first entered, this model also gets 82%. On the 88 labels that never changed it gets 92%. So the 89% depends on the rules being followed.
- With 100 visits the margin is about ±6 points.

**What we learned**

- Against Study Pet's rules, the combination fixed 35 visits and broke 3.
- Life went from the weakest mode to 88% recall.
- 4 of the 11 mistakes left come from the site rules, 2 of them on Amazon order pages.

**Next:** use the combination in the app. That means adding a life mode to `spec.md` and changing requirement B-2, which says modes never ask a model.

**Run again:** put `visits["after"]` back into `near` in `training/train.py`. Experiment 7 took it out.

## 7. Using only what came before (Dec 30, 2026)

**Question:** how much accuracy is lost if the model cannot see what was opened after a page? The app has to decide while the page is open, so it will never know.

**Result:** about 1 point. This version is the one saved in `data/model.joblib`.

**Model:** as in experiment 6, trained on the same 1,228 visits, but nearby activity now means only the 10 minutes before (`alpha=0.1`, balanced class weights).

| Rules and fixed lists on clear sites, else model | Before and after | Before only |
| --- | --- | --- |
| Accuracy on `random5` | 89% | 89% |
| Macro F1 on `random5` | 0.891 | 0.887 |
| Answered when at least 60% sure | 91 of 100 | 93 of 100 |
| Right when at least 60% sure | 84 (92.3%) | 85 (91.4%) |
| Cross-validation accuracy, model only where rules are weak | 88.8 to 89.5% | 87.2 to 88.0% |

The cutoff, chosen again on training visits, stayed at 60%. `random5` was already scored in experiment 6, so this compares the two versions and is not a new fair test.

**Run again:** `.venv/bin/python training/train.py`
