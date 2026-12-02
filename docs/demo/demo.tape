Output docs/demo/demo.gif
Set Shell "bash"
Set FontSize 36
Set Width 2400
Set Height 1120
Set Padding 48
Set Theme "Catppuccin Mocha"
Set TypingSpeed 35ms
Hide
Type "unset NO_COLOR SECT_THEME COLORFGBG && export PS1='$ ' PATH=$PWD/target/release:$PATH TIMEFORMAT='%Rs' COLORTERM=truecolor && cd docs/demo/data && kubectl() { case $1 in get) cat kubectl/deploy.yaml;; describe) cat kubectl/describe.txt;; esac; } && clear"
Enter
Sleep 500ms
Show
Type "# The container that runs nginx, with all its settings:"
Enter
Sleep 300ms
Type "sect -p -V nginx k8s.yaml"
Sleep 400ms
Enter
Sleep 3.5s
Hide
Type "clear"
Enter
Sleep 300ms
Show
Type "# Straight from the cluster: the container that runs statsd:"
Enter
Sleep 300ms
Type "kubectl get deploy web -o yaml | sect -p -V statsd"
Sleep 400ms
Enter
Sleep 3.5s
Hide
Type "clear"
Enter
Sleep 300ms
Show
Type "# Only the conditions and events of a crashing pod:"
Enter
Sleep 300ms
Type "kubectl describe pod web-7d9f8c6b5-x2k4p | sect -e '^Conditions' -e '^Events'"
Sleep 400ms
Enter
Sleep 4s
Hide
Type "clear"
Enter
Sleep 300ms
Show
Type "# Only replicas and images, as JSON, with their paths:"
Enter
Sleep 300ms
Type "sect -o json -k '^(replicas|image)$' k8s.yaml"
Sleep 400ms
Enter
Sleep 4s
Hide
Type "clear"
Enter
Sleep 300ms
Show
Type "# Every container with a :latest image, in a whole directory:"
Enter
Sleep 300ms
Type "sect -r -p -V ':latest$' manifests"
Sleep 400ms
Enter
Sleep 4s
Hide
Type "clear"
Enter
Sleep 300ms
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
Type "# An error in a log, with its indented details:"
Enter
Sleep 300ms
Type "sect ERROR app.log"
Sleep 400ms
Enter
Sleep 3s
Hide
Type "clear"
Enter
Sleep 300ms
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
Hide
Type "cd /tmp/sect-demo && cat big.cfg big.json > /dev/null && sect -c x big.cfg > /dev/null && rg -c x big.cfg > /dev/null && clear"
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
Sleep 9s
Sleep 2s
