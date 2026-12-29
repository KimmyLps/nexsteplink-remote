printf "\033]133;D;%s\007\033]7;file://%s%s\007" "$?" "$HOSTNAME" "${PWD//\%/%25}"
