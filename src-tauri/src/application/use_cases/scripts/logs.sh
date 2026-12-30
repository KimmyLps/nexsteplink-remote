# Functions that follow a log. The first line says whether it can be read, what time it is on the
# server, and in which zone. Nothing here changes or deletes a log.
export LC_ALL=C PATH="$PATH:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:/snap/bin"

say() { echo "@@nex-log $1"; exit 0; }
ok() { echo "@@nex-log ok $(date +%s) $(date +%z) ${1:-0}"; }

# name, lines, since
service() {
  command -v journalctl >/dev/null || say program
  case $(journalctl --no-pager -n 1 -u "$1" 2>&1) in
  *'not seeing messages from other users'* | *'insufficient permissions'* | *'ermission denied'*) say denied ;;
  esac
  case $(systemctl show -p LoadState "$1" 2>/dev/null) in
  *not-found*) say missing ;;
  esac
  ok
  exec journalctl -q --no-pager -o short-unix -n "$2" --since "@$3" -f -u "$1" 2>/dev/null
}

# path, lines
file() {
  if ! [ -e "$1" ]; then
    case $(ls -d -- "$1" 2>&1) in *'ermission denied'*) say denied ;; esac
    say missing
  fi
  [ -d "$1" ] && say missing
  [ -r "$1" ] || say denied
  ok "$(stat -c %Y -- "$1" 2>/dev/null || stat -f %m -- "$1" 2>/dev/null)"
  tail -n 20 -- "$1" | sed 's/^/@@nex-last /'
  echo
  echo '@@nex-begin-log'
  exec tail -n "$2" -F -- "$1" 2>/dev/null
}

# name, lines, since
container() {
  command -v docker >/dev/null || say program
  if ! found=$(docker inspect --type container --format '{{.Id}}' "$1" 2>&1); then
    case $found in
    *'ermission denied'*) say denied ;;
    *'o such'* | *'not found'*) say missing ;;
    esac
    printf '%s\n' "$found" >&2
    exit 1
  fi
  ok
  exec docker logs -t --since "$3" --tail "$2" -f "$1" 2>&1
}
