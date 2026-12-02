Output docs/demo/speed.gif
Set Shell "bash"
Set FontSize 18
Set Width 1200
Set Height 420
Set Padding 24
Set Theme "Catppuccin Mocha"
Set TypingSpeed 35ms
Hide
Type "export PS1='$ ' PATH=$PWD/target/release:$PATH TIMEFORMAT='%Rs' && cd /tmp/sect-demo && clear"
Enter
Sleep 500ms
Show
Hide
Type "cat big.cfg big.json > /dev/null && sect -c x big.cfg > /dev/null && rg -c x big.cfg > /dev/null && clear"
Enter
Sleep 8s
Show
Type "du -hL big.cfg big.json"
Sleep 300ms
Enter
Sleep 1.5s
Type "time sect -c 'router bgp 65042' big.cfg"
Sleep 300ms
Enter
Sleep 2s
Type "time rg -c 'router bgp 65042' big.cfg"
Sleep 300ms
Enter
Sleep 2s
Type "time sect -p -V needle big.json > /dev/null"
Sleep 300ms
Enter
Sleep 2.5s
Type `time jq -c '.[] | select(.note | test("needle"))' big.json > /dev/null`
Sleep 300ms
Enter
Sleep 7s
Sleep 2s
