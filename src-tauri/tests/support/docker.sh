#!/bin/sh
# Stands in for Docker. An image is a file that holds the code it was made from.
store=$(dirname "$0")/../images
file() { printf '%s/%s/%s' "$store" "$1" "$(printf '%s' "$2" | tr '/:' '__')"; }
mkdir -p "$store/local" "$store/registry"
case "$1 $2" in
"build -t")
  echo "building $3"
  cp app.txt "$(file local "$3")"
  ;;
"push "*)
  cp "$(file local "$2")" "$(file registry "$2")" && echo "pushed $2"
  ;;
"manifest inspect")
  for image; do :; done
  [ -e "$store/registry-is-down" ] && echo 'connection refused' >&2 && exit 1
  [ -e "$(file registry "$image")" ] && exit
  echo 'manifest unknown' >&2
  exit 1
  ;;
"buildx version") ;;
"buildx imagetools")
  if [ "$3" = create ]; then
    cp "$(file registry "$6")" "$(file registry "$5")"
  else
    echo 'not found' >&2
    exit 1
  fi
  ;;
"image ls") printf '2.0.1\t2026-12-29 10:00:00 +0700 +07\n<none>\t2026-12-28\n' ;;
*) exit 64 ;;
esac
