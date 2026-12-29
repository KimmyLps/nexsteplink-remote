# Prints the git branch of the folder `f`, which is set before this, and the account's login shell.
# Reads git's own files. Running git there could run programs that the repository names.
export LC_ALL=C
printf '@@shell %s\n' "$SHELL"
case $f in
  "~") f=$HOME ;;
  "~/"*) f=$HOME/${f#"~/"} ;;
  /*) ;;
  *)
    # Some prompts show only the folder's name. The terminals of this connection share its parent.
    name=$f f=
    for process in $(cat "/proc/$PPID/task/$PPID/children" 2>/dev/null); do
      folder=$(readlink "/proc/$process/cwd") && [ "${folder##*/}" = "$name" ] && f=$folder
    done
    ;;
esac
[ -n "$f" ] || exit 0
f=${f%/}
while [ ! -e "$f/.git" ]; do
  [ -n "$f" ] || exit 0
  f=${f%/*}
done
git=$f/.git
if [ -f "$git" ]; then
  read -r line <"$git"
  git=${line#gitdir: }
  case $git in /*) ;; *) git=$f/$git ;; esac
fi
[ -f "$git/HEAD" ] || exit 0
read -r head <"$git/HEAD"
printf '@@head %s\n' "$head"
