# The built-in steps of a release. What git or a registry asks on the terminal, the app shows.

engine() {
  for one in docker podman; do
    if command -v "$one" >/dev/null 2>&1; then
      echo "$one"
      return
    fi
  done
  echo 'Neither docker nor podman was found on this server.' >&2
  exit 127
}

has_commit() { git cat-file -e "$1^{commit}" 2>/dev/null; }

# pull BRANCH. Stops with 90 when files have changes that nobody committed.
pull() {
  git rev-parse --is-inside-work-tree >/dev/null || exit 1
  changed=$(git status --porcelain --untracked-files=no) || exit 1
  if [ -n "$changed" ]; then
    printf '%s\n' "$changed"
    exit 90
  fi
  if [ "$(git symbolic-ref --quiet --short HEAD)" != "$1" ]; then
    git fetch origin "$1" || exit 1
    if git show-ref --quiet --verify "refs/heads/$1"; then
      git checkout "$1" -- || exit 1
    else
      git checkout -b "$1" FETCH_HEAD || exit 1
    fi
    # Pulling now would ask for the same sign-in again.
    git merge --ff-only FETCH_HEAD
    return
  fi
  git pull --ff-only origin "$1"
}

head() { git rev-parse HEAD; }

# code RELEASED BEFORE: what the folder holds, and the commits since the first one it knows.
code() {
  printf 'commit\t%s\n' "$(git rev-parse HEAD)"
  printf 'short\t%s\n' "$(git rev-parse --short HEAD)"
  printf 'tag\t%s\n' "$(git describe --tags --abbrev=0 2>/dev/null)"
  for since in "$1" "$2"; do
    if has_commit "$since"; then
      git log -n 20 --format='new%x09%h%x09%s' "$since..HEAD"
      return
    fi
  done
}

# compare COMMIT BRANCH: whether the folder holds the same files as that commit.
compare() {
  has_commit "$1" || git fetch --quiet --no-tags origin "$2" 2>/dev/null
  if ! has_commit "$1"; then
    echo unknown
  elif git diff --quiet "$1" HEAD --; then
    echo same
  else
    echo different
    git log -n 10 --format='ahead%x09%h%x09%s' "$1..HEAD"
    git log -n 10 --format='behind%x09%h%x09%s' "HEAD..$1"
  fi
}

# check IMAGE: succeeds when the registry has it, and otherwise prints why not.
check() {
  tool=$(engine) || exit 127
  if [ "$tool" = docker ]; then
    docker manifest inspect "$1" 2>&1 >/dev/null && return
    docker manifest inspect --insecure "$1" 2>&1 >/dev/null && return
    docker buildx imagetools inspect "$1" 2>&1 >/dev/null
  else
    if command -v skopeo >/dev/null 2>&1; then
      skopeo inspect --raw "docker://$1" 2>&1 >/dev/null
    else
      podman manifest inspect "docker://$1" 2>&1 >/dev/null
    fi
  fi
}

images() {
  tool=$(engine) || exit 127
  "$tool" image ls --format '{{.Tag}}	{{.CreatedAt}}' "$1"
}

push() {
  tool=$(engine) || exit 127
  "$tool" push "$1"
}

# copy FROM TO. The registry can do it by itself, without the image coming through here.
copy() {
  tool=$(engine) || exit 127
  if [ "$tool" = docker ] && docker buildx version >/dev/null 2>&1; then
    docker buildx imagetools create -t "$2" "$1" && return
  fi
  "$tool" image inspect "$1" >/dev/null 2>&1 || "$tool" pull "$1" || exit 1
  "$tool" tag "$1" "$2" && "$tool" push "$2"
}

# login [REGISTRY]. Docker Hub has no name.
login() {
  tool=$(engine) || exit 127
  "$tool" login "$@"
}
