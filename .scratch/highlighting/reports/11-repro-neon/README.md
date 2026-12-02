# Historical reproducers

`m2-typeahead-and-stdin.py` case 2 waits for a terminal query before it sends EOF.
Sect no longer sends queries. See spec 9.3.

Keep this script as evidence for the original review. Do not use this case as a release check.
