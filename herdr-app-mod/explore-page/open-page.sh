#!/usr/bin/env bash
# Bash, for its /dev/tcp.
set -u
url=$1
shift

answers() {
  (exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null
}

# herdr-app's exec waits for the script's streams to close. macOS has no setsid.
start_forward() {
  local script='
    record=$1 app=$2
    shift 2
    echo $$ >"$record.new" && mv -f "$record.new" "$record"
    "$@" </dev/null >/dev/null 2>"$record.log" &
    ssh=$!
    while kill -0 "$ssh" 2>/dev/null && kill -0 "$app" 2>/dev/null; do sleep 1; done
    kill "$ssh" 2>/dev/null
    [ "$(cat "$record" 2>/dev/null)" = "$$" ] && rm -f "$record"'
  if command -v setsid >/dev/null; then
    setsid bash -c "$script" bash "$@" </dev/null >/dev/null 2>&1 &
  else
    bash -c "$script" bash "$@" </dev/null >/dev/null 2>&1 &
  fi
}

forward() {
  local machine=$1 port=$2 forwards record watcher tries
  shift 2
  forwards="${XDG_RUNTIME_DIR:-$HOME/.cache}/herdr-progressive-reviewer/forwards"
  if ! mkdir -p "$forwards" || ! chmod 700 "$forwards"; then
    echo "cannot write $forwards" >&2
    return 1
  fi
  record="$forwards/${machine//[^A-Za-z0-9._-]/_}-$port"
  watcher=$(cat "$record" 2>/dev/null)
  # The OS may have given the watcher's process ID to another process.
  if [ -n "$watcher" ] && ps -o args= -p "$watcher" 2>/dev/null | grep -qF -- "$record" && answers "$port"; then
    return 0
  fi
  if answers "$port"; then
    echo "port $port is in use on this computer" >&2
    return 1
  fi
  rm -f "$record" "$record.log"
  start_forward "$record" "$PPID" "$@"
  tries=0
  while [ ! -s "$record" ] && [ "$tries" -lt 50 ]; do
    sleep 0.1
    tries=$((tries + 1))
  done
  watcher=$(cat "$record" 2>/dev/null)
  if [ -z "$watcher" ]; then
    echo "the ssh forward of port $port did not start" >&2
    return 1
  fi
  tries=0
  until answers "$port"; do
    if ! kill -0 "$watcher" 2>/dev/null || [ "$tries" -ge 100 ]; then
      echo "the ssh forward of port $port did not start: $(tail -n 3 "$record.log" 2>/dev/null | tr '\n' ' ')" >&2
      return 1
    fi
    sleep 0.1
    tries=$((tries + 1))
  done
}

# A browser may stay in the foreground: one still running after 3 s has opened the page.
open_url() {
  local -a cmd=()
  if [ -n "${BROWSER:-}" ]; then
    read -r -a cmd <<<"$BROWSER"
  fi
  if [ -z "${cmd[0]:-}" ]; then
    if [ "$(uname -s)" = Darwin ]; then
      cmd=(open)
    else
      cmd=(xdg-open)
    fi
  fi
  if ! command -v "${cmd[0]}" >/dev/null 2>&1; then
    printf '%s did not start: not found\n' "${cmd[0]##*/}" >&2
    return 127
  fi
  local log browser tries status
  log=$(mktemp)
  "${cmd[@]}" "$url" </dev/null >/dev/null 2>"$log" &
  browser=$!
  tries=0
  while kill -0 "$browser" 2>/dev/null; do
    if [ "$tries" -ge 30 ]; then
      rm -f "$log"
      return 0
    fi
    sleep 0.1
    tries=$((tries + 1))
  done
  wait "$browser"
  status=$?
  if [ "$status" -ne 0 ]; then
    if [ -s "$log" ]; then
      cat "$log" >&2
    else
      printf '%s failed (exit %d)\n' "${cmd[0]##*/}" "$status" >&2
    fi
  fi
  rm -f "$log"
  return "$status"
}

if [ $# -gt 0 ]; then
  forward "$@" || exit 1
fi
open_url
