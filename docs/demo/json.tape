Output docs/demo/json.gif
Set Shell "bash"
Set FontSize 18
Set Width 1200
Set Height 560
Set Padding 24
Set Theme "Catppuccin Mocha"
Set TypingSpeed 35ms
Hide
Type "export PS1='$ ' PATH=$PWD/target/release:$PATH TIMEFORMAT='%Rs' && cd docs/demo/data && clear"
Enter
Sleep 500ms
Show
Type "# Every stopped server, as it is in the file:"
Enter
Sleep 300ms
Type "sect -p -V '^stopped$' servers.json"
Sleep 400ms
Enter
Sleep 3.5s
Hide
Type "clear"
Enter
Sleep 300ms
Show
Type "# The same selection, as YAML:"
Enter
Sleep 300ms
Type "sect -p -V '^stopped$' -o yaml servers.json"
Sleep 400ms
Enter
Sleep 3.5s
Hide
Type "clear"
Enter
Sleep 300ms
Show
Type "# Complete log records with level error:"
Enter
Sleep 300ms
Type "sect -w -V '^error$' app.jsonl"
Sleep 400ms
Enter
Sleep 3.5s
Hide
Type "clear"
Enter
Sleep 300ms
Show
