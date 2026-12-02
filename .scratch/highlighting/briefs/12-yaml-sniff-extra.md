Two more detection gaps of the same kind, in the same task (probed on main with `printf ... | sect -o json zzz`):

1. YAML that starts with comment lines (or blank lines) before its `---` mark (licence headers, `# Source:` lines) is text today. Skip blank and `#` comment lines before the `---` / `%YAML` check.
2. XML that starts with a comment (`<!-- generated -->` and then the root element) is text today. An XML declaration and a DOCTYPE first already work. Skip leading XML comments and processing instructions (bounded by the 16 KiB window) before the root-tag check.

Add both to the must-detect corpus, with negative cases (a shell script or Markdown file that starts with `#` lines; HTML fragments and Markdown with an HTML comment at the top must stay text, or document why not). Update product spec 6 for both. Report them in the same worker_done.
