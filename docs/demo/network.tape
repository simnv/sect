Output docs/demo/network.gif
Set Shell "bash"
Set FontSize 18
Set Width 1200
Set Height 420
Set Padding 24
Set Theme "Catppuccin Mocha"
Set TypingSpeed 35ms
Hide
Type "export PS1='$ ' PATH=$PWD/target/release:$PATH TIMEFORMAT='%Rs' && cd docs/demo/data && clear"
Enter
Sleep 500ms
Show
Type "# Which interfaces are shut down?"
Enter
Sleep 300ms
Type "sect -p '^ shutdown' router.cfg"
Sleep 400ms
Enter
Sleep 3s
Hide
Type "clear"
Enter
Sleep 300ms
Show
Type "# The whole BGP block for one neighbor:"
Enter
Sleep 300ms
Type "sect -t 192.0.2.2 router.cfg"
Sleep 400ms
Enter
Sleep 3.5s
Hide
Type "clear"
Enter
Sleep 300ms
Show
