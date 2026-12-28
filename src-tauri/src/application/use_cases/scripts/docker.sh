# Functions that ask Docker for what `domain/containers.rs` reads.
export LC_ALL=C PATH="$PATH:/usr/local/bin:/usr/bin:/snap/bin"

# Prints a command's output after a marker that says whether it worked.
answer() {
  if output=$("$@" 2>&1); then echo @@ok; else echo @@failed; fi
  printf '%s\n' "$output"
}

overview() {
  command -v docker >/dev/null || { echo @@missing; return; }
  # Asked again on failure, because warnings on the error stream would mix with the version.
  if ! version=$(docker version --format '{{.Server.Version}}' 2>/dev/null); then
    echo @@failed; docker version --format '{{.Server.Version}}' 2>&1; return
  fi
  echo @@version; printf '%s\n' "$version"
  # Only the names of environment variables: the values often hold passwords.
  echo @@containers
  # `.ID`, not `.Id`: the latter makes Docker fall back to raw data, where a missing `Health` fails.
  ids=$(docker ps -aq --no-trunc) && [ -n "$ids" ] && docker inspect --type container --format '{"id":{{json .ID}},"name":{{json .Name}},"image":{{json .Config.Image}},"imageId":{{json .Image}},"state":{{json .State.Status}},"health":{{if .State.Health}}{{json .State.Health.Status}}{{else}}null{{end}},"exitCode":{{json .State.ExitCode}},"outOfMemory":{{json .State.OOMKilled}},"createdAt":{{json .Created}},"startedAt":{{json .State.StartedAt}},"finishedAt":{{json .State.FinishedAt}},"restartCount":{{json .RestartCount}},"restartPolicy":{{json .HostConfig.RestartPolicy.Name}},"ports":{{json .NetworkSettings.Ports}},"mounts":{{json .Mounts}},"networks":{{json .NetworkSettings.Networks}},"environment":[{{range $i, $e := .Config.Env}}{{if $i}},{{end}}{{json (index (split $e "=") 0)}}{{end}}],"composeProject":{{json (index .Config.Labels "com.docker.compose.project")}},"composeService":{{json (index .Config.Labels "com.docker.compose.service")}},"composeFiles":{{json (index .Config.Labels "com.docker.compose.project.config_files")}}}' $ids 2>/dev/null
  echo @@listed; printf '%s\n' "$ids"
  echo @@images
  ids=$(docker images -q --no-trunc | sort -u) && [ -n "$ids" ] && docker image inspect --format '{"id":{{json .ID}},"tags":{{json .RepoTags}},"size":{{json .Size}},"createdAt":{{json .Created}}}' $ids 2>/dev/null
  echo @@volumes
  ids=$(docker volume ls -q) && [ -n "$ids" ] && docker volume inspect --format '{"name":{{json .Name}},"driver":{{json .Driver}},"mountpoint":{{json .Mountpoint}},"createdAt":{{json .CreatedAt}}}' $ids 2>/dev/null
  echo @@networks
  ids=$(docker network ls -q --no-trunc) && [ -n "$ids" ] && docker network inspect --format '{"id":{{json .ID}},"name":{{json .Name}},"driver":{{json .Driver}},"scope":{{json .Scope}},"internal":{{json .Internal}},"subnets":{{json .IPAM.Config}}}' $ids 2>/dev/null
}

stats() { answer docker stats --no-stream --no-trunc --format '{{json .}}'; }

disk_use() {
  answer docker system df --format '{{json .}}'
  echo @@volumes; docker system df -v --format '{{json .Volumes}}' 2>/dev/null
}

logs() { answer docker logs --timestamps --tail "$2" "$1"; }

control() { answer docker "$1" "$2"; }
