# Terminals that go on without a connection, in a tmux of the app's own. The user's tmux, its
# settings and its sessions are never touched.
PATH="$PATH:/usr/local/bin:/opt/homebrew/bin:/opt/local/bin"
unset TMUX TMUX_PANE
own() { tmux -u -L nex-remote "$@"; }

supported() {
  command -v tmux >/dev/null 2>&1 || { echo 'NEX none'; return 1; }
  version=$(tmux -V 2>/dev/null | sed 's/[^0-9]*//')
  case $version in
    0.* | 1.* | 2.[0-5] | 2.[0-5][!0-9]*) echo "NEX old $version"; return 1 ;;
  esac
}

# Whether the system ends what an account runs once it signs out.
ends_at_logout() {
  kills=$(busctl get-property org.freedesktop.login1 /org/freedesktop/login1 \
    org.freedesktop.login1.Manager KillUserProcesses 2>/dev/null)
  [ "$kills" = 'b true' ] || return 1
  [ "$(id -u)" != 0 ] || return 1
  [ ! -e "/var/lib/systemd/linger/$(id -un)" ]
}

installer() {
  as=; [ "$(id -u)" = 0 ] || as='sudo '
  for with in 'apt-get:apt install' 'dnf:dnf install' 'yum:yum install' 'apk:apk add' \
    'zypper:zypper install' 'pacman:pacman -S'; do
    command -v "${with%%:*}" >/dev/null 2>&1 && { echo "$as${with#*:} tmux"; return; }
  done
  command -v brew >/dev/null 2>&1 && echo 'brew install tmux'
}

check() {
  supported && echo "NEX ready $version"
  ends_at_logout && echo 'NEX ends'
  echo "NEX install $(installer)"
}

# The rest of the channel is tmux's control mode.
open() {
  supported || exit 0
  if own has-session -t "=$name" 2>/dev/null; then
    echo "NEX back $version"
  else
    own -f /dev/null start-server ';' set-option -g history-limit "$history" ';' \
      set-option -g default-terminal "$terminal" ';' set-option -g status off ';' \
      new-session -d -s "$name" -x "$columns" -y "$rows" \
      'exec env -u TMUX -u TMUX_PANE "$SHELL" -l' >/dev/null 2>&1 || { echo 'NEX failed'; exit 0; }
    if ends_at_logout; then echo "NEX brief $version"; else echo "NEX new $version"; fi
  fi
  exec tmux -u -L nex-remote -C attach-session -t "=$name" 2>/dev/null
}

# Sets `front` to what the terminal of the shell `$1` is busy with. Empty at the prompt.
find_front() {
  front=
  if [ -r "/proc/$1/stat" ]; then
    stat=$(cat "/proc/$1/stat" 2>/dev/null)
    set -- "$1" ${stat##*) }
    front=$7
  else
    front=$(ps -o tpgid= -p "$1" 2>/dev/null | tr -d ' ')
  fi
  [ "$front" != "$1" ] || front=
}

command_of() {
  if [ -r "/proc/$1/cmdline" ]; then tr '\000' ' ' <"/proc/$1/cmdline"; else ps -o args= -p "$1" 2>/dev/null; fi |
    tr -d '\000-\037' | cut -c1-400
}

seconds_of() {
  if [ -r "/proc/$1/stat" ]; then
    stat=$(cat "/proc/$1/stat" 2>/dev/null)
    set -- ${stat##*) }
    shift 19
    read -r up _ </proc/uptime
    echo $((${up%%.*} - $1 / $(getconf CLK_TCK 2>/dev/null || echo 100)))
  else
    # [[days-]hours:]minutes:seconds
    ps -o etime= -p "$1" 2>/dev/null |
      awk '{ n = split($1, p, /[-:]/); s = p[n] + 60 * p[n-1]; if (n > 2) s += 3600 * p[n-2]; if (n > 3) s += 86400 * p[n-3]; print s }'
  fi
}

list() {
  command -v tmux >/dev/null 2>&1 || exit 0
  own list-panes -a -F '#{session_name} #{session_attached} #{pane_pid} #{@nex}' 2>/dev/null |
    while read -r name attached pid label; do
      case $name in nex-*) ;; *) continue ;; esac
      find_front "$pid"
      echo "session ${name#nex-}"
      [ "$attached" = 0 ] || echo attached
      echo "label $label"
      echo "folder $(own display-message -p -t "=$name:" '#{pane_current_path}')"
      [ -n "$front" ] || continue
      echo "runs $(command_of "$front")"
      echo "seconds $(seconds_of "$front")"
    done
}

stop() { own kill-session -t "=$name" 2>/dev/null; }

# Work that the app doesn't know of is left alone.
stop_idle() {
  pid=$(own display-message -p -t "=$name:" '#{pane_pid}' 2>/dev/null) || return 0
  find_front "$pid"
  [ -n "$front" ] || stop
}

label() { own set-option -t "$name" @nex "$text" 2>/dev/null; }

