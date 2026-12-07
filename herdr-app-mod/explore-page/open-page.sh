#!/usr/bin/env bash
set -u
url=$1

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

open_url
