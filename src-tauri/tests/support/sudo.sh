#!/bin/sh
# Stands in for sudo and su: the same account goes on, with another home.
if [ "$(basename "$0")" = su ]; then
  # The app asks how to keep the terminal.
  [ "$1" = --help ] && exec echo '--session-command'
  prompt='Password: '
else
  prompt='[sudo] password for dev: '
fi
dir=$(dirname "$0")/..
if [ "${NEX_TEST_SUDO:-}" != yes ]; then
  try=0
  while :; do
    printf '%s' "$prompt" >/dev/tty
    IFS= read -r answer </dev/tty
    echo >/dev/tty
    [ "$answer" = "$(cat "$dir/password")" ] && break
    try=$((try + 1))
    if [ "$try" = 3 ]; then
      echo 'sudo: 3 incorrect password attempts' >&2
      exit 1
    fi
    echo 'Sorry, try again.' >/dev/tty
  done
  echo in >>"$dir/switches"
fi
export NEX_TEST_SUDO=yes HOME="$dir"
case "$1 $2 $3 $4" in
"-H -u root --") shift 4 ;;
"su -s /bin/sh "*) ;;
"-s /bin/sh --session-command "*)
  # The user comes after the command.
  command=$4
  [ "$5" = root ] || exit 64
  shift 5
  set -- /bin/sh -c "$command" "$@"
  ;;
*) exit 64 ;;
esac
exec "$@"
