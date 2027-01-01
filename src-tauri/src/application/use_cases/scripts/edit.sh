# Edits one file. `what`, `path` and the rest are set in front of this.
umask 077
LC_ALL=C
export LC_ALL
PATH=$PATH:/usr/local/sbin:/usr/sbin:/sbin
hash() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum; else shasum -a 256; fi | cut -c1-64
}
# Mode, owner and group.
looks() { ls -ldn -- "$1" | awk '{ print $1, $3, $4 }'; }
# A link stays one. What it leads to is changed.
file=$(readlink -f -- "$path")
[ -n "$file" ] && [ -e "$file" ] || { echo gone; exit 0; }
[ "$what" = place ] || kept=${HOME:?}/.local/state/nex-remote/files/$(printf %s "$file" | hash)
case $what in
look)
  # Whether this account can write it is asked of the system, which also knows about lists of
  # rights and disks that are read only.
  [ "$(id -u)" = 0 ] || [ -w "$file" ] || echo root
  command -v nginx >/dev/null 2>&1 && echo nginx
  echo "file $file"
  ;;
prepare)
  mkdir -p -- "$kept" && : >"$kept/new.$turn" && : >"$kept/old.$turn" || { echo failed; exit 0; }
  # Left behind by a connection that dropped.
  find "$kept" -name '*.*' -type f -mmin +60 -exec rm -f {} \;
  ;;
place)
  # The account that signed in made this file, so it stays theirs when root writes it.
  cat -- "$file" >"$old" || { echo failed; exit 0; }
  if [ -n "$seen" ] && [ "$(hash <"$old")" != "$seen" ]; then
    echo moved
    exit 0
  fi
  [ -n "$new" ] || { echo saved; exit 0; }
  links=$(ls -ldn -- "$file" | awk '{ print $2 }')
  part=
  [ "$links" = 1 ] && part=$(mktemp "${file%/*}/.nex-XXXXXX" 2>/dev/null)
  if [ -n "$part" ]; then
    { cp -a -- "$file" "$part" 2>/dev/null || cp -p -- "$file" "$part" 2>/dev/null; } \
      && cat -- "$new" >"$part" \
      && [ "$(looks "$part")" = "$(looks "$file")" ] \
      && [ "$(hash <"$part")" = "$(hash <"$new")" ] \
      && mv -f -- "$part" "$file" \
      && { echo saved; exit 0; }
    rm -f -- "${part:?}"
  fi
  # It has other names, its folder is closed, or a new file would belong to someone else.
  if cat -- "$new" >"$file" && [ "$(hash <"$file")" = "$(hash <"$new")" ]; then
    echo saved
  else
    cat -- "$old" >"$file"
    echo failed
  fi
  ;;
finish)
  rm -f -- "${kept:?}/new.${turn:?}"
  mv -- "$kept/old.$turn" "$kept/$turn"
  ls -1 -- "$kept" | grep '^[0-9]*$' | sort -rn | tail -n +11 | while read -r name; do
    rm -f -- "${kept:?}/${name:?}"
  done
  ;;
forget)
  rm -f -- "${kept:?}/new.${turn:?}" "${kept:?}/old.${turn:?}"
  ;;
esac
[ "$what" = place ] || {
  echo "kept $kept"
  ls -1 -- "$kept" 2>/dev/null | grep '^[0-9]*$' | sort -rn | sed 's/^/copy /'
}
