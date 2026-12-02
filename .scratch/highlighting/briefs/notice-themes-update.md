Two changes on main (53977a0) affect your branch. Merge or rebase main into your branch before you finish, and apply both:

1. Licence notices: do not edit THIRD-PARTY-NOTICES by hand. Add one file per source under `third-party/NAME.txt`: the first line is the title (source repo / file (what you took) / URL, all on one line), the other lines are the licence text with its copyright line. Then run `python3 scripts/generate-third-party-notices.py` and check with `--check` (CI runs the check). See `third-party/pygments-ios.txt` and `third-party/network_tech.txt` for examples.

2. Themes and color depth (issue 02) are merged. A test that compares exact theme escapes (`Theme::DARK.style(...)`) must run sect with `COLORTERM=truecolor` and without `COLORFGBG` and `SECT_THEME` (see `run()` in tests/highlighting.rs), else the colors map to 16 colors.

Run cargo test -j 4, clippy -D warnings, fmt --check and the notices check after the merge, and say in your report that you did.
