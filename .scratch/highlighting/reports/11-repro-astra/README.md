# Historical reproducers

- `pty_check.py` expects a terminal query. Sect no longer sends queries. See spec 9.3.
- `check.py` expects a reset on every output line. Spec 3 permits no reset when the line ends inside an input escape.

Keep these scripts as evidence for the original review. Do not use them as release checks.
