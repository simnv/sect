Output docs/demo/kubernetes.gif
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
