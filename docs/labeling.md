# Labeling rules

Dec 29, 2026. For labeling visits with `python3 training/label.py`. When a rule changes, recheck the older labels it affects.

**Label the purpose, not the site.** Ask: "what was I doing this for?"

| Label | Key | What counts |
| --- | --- | --- |
| Study | S | Anything for a class: homework, notes, exams, and class admin such as registration, grades, forms and professor reviews |
| Work | W | Jobs, applications, interview prep, hackathons, clubs, own projects, and learning outside class |
| Relax | R | Entertainment, social feeds, and all shopping except groceries |
| Life | L | Errands: banking, travel, housing, paperwork, groceries, everyday meals, LinkedIn, meetings, planning my week, account and billing pages of your own |
| Skip | K | Can't remember, or still unsure after 10 seconds |

In the app, Life is meant to be neutral: no streak credit and no nudge.

## When two labels fit

1. **Travel is life,** even to a hackathon. The hackathon's own pages and application are work.
2. **Research takes the purpose of the project.** A company page is work for an own project and study for a class. Campus dining pages are always life.
3. **Login, home and untitled pages** take the purpose of what was open just before or after.
4. **Shopping for something needed is still relax,** unless it is groceries.
5. **Billing for a tool used in a project** is work.

## Sites that come up often

| Site | Label |
| --- | --- |
| NeetCode, and the same kind of practice on Google or Claude | Work |
| An outside course: every page, and GitHub issues and projects opened for it | Study |
| Reddit | By the title: a class or professor is study, careers or projects are work, the feed or a hobby is relax |
| LinkedIn | Always life |
| Campus dining, including its menus | Always life |
| Google searches | About a class: study. Hackathons and coding practice: work. Shopping and entertainment: relax. Everything else: life |
| Meetings (Meet, Zoom, Webex) | Life |
| Google Calendar | Planning my week is life. A meeting is life. Opening it for one class is study, for one application is work |
| Campus pages | By purpose: courses and requirements are study, campus jobs are work, housing is life |

The app's own lists in `src-tauri/src/rules/labels.rs` follow these rules, for general sites only.

There is no "mixed" label. Mixed describes a site, not a visit. Mixed sites are listed in `MIXED` in `training/pick_visits.py` and, for private ones, in `data/sites.json`, and there the model decides instead of the site rule.
