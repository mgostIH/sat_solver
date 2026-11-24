#!/usr/bin/env bash
# One ordered queue for multi-process runs on the shared machine.
#
#   scripts/queue.sh add PRIORITY NAME COMMAND...   enqueue (1 gate, 2 screen, 3 diagnosis)
#   scripts/queue.sh run                            work through the queue, then exit
#   scripts/queue.sh list                           pending, running and finished jobs
#
# Jobs run one at a time in (priority, enqueue time) order, each holding
# /tmp/sat-machine.lock for its whole duration, so a gate is never kept waiting behind
# screens that happened to ask for the lock first (2026-11-24: a 13-minute screen took
# 80 minutes and a gate verdict came two hours late that way). Keep each job to about
# 20 minutes (one copy of one set); enqueue the copies of a run as separate jobs.
# Only one runner works at a time; `run` exits at once if another runner holds the queue.
# The runner prints one line per finished job, "done NAME HH:MM exit N", for notification.
# A job left in running/ by a killed runner is started again by the next runner.
# SAT_QUEUE and SAT_MACHINE_LOCK override the queue directory and the lock (for tests).
set -euo pipefail

QUEUE="${SAT_QUEUE:-/tmp/sat-queue}"
MACHINE_LOCK="${SAT_MACHINE_LOCK:-/tmp/sat-machine.lock}"
mkdir -p "$QUEUE/pending" "$QUEUE/running" "$QUEUE/done" "$QUEUE/logs"

usage() {
  sed -n '2,6p' "$0" >&2
  exit 2
}

case "${1:-}" in
  add)
    (($# >= 4)) || usage
    priority="$2"
    name="$3"
    shift 3
    [[ "$priority" =~ ^[1-9]$ ]] || { echo "priority must be 1-9" >&2; exit 2; }
    [[ "$name" =~ ^[A-Za-z0-9._-]+$ ]] || { echo "name must match [A-Za-z0-9._-]+" >&2; exit 2; }
    job="$QUEUE/pending/$priority-$(date +%s%N)-$name.job"
    {
      printf 'cd %q\n' "$PWD"
      printf '%q ' "$@"
      printf '\n'
    } > "$job.tmp"
    mv "$job.tmp" "$job"
    echo "queued $(basename "$job")"
    ;;
  run)
    exec 8> "$QUEUE/runner.lock"
    if ! /usr/bin/flock -n 8; then
      echo "another runner is working through $QUEUE"
      exit 0
    fi
    # A job left in running/ belongs to a runner that was killed; it starts again.
    find "$QUEUE/running" -name '*.job' -exec mv -t "$QUEUE/pending" {} +
    while true; do
      next="$(find "$QUEUE/pending" -name '*.job' -printf '%f\n' | sort | head -n 1)"
      [[ -n "$next" ]] || break
      name="${next#*-*-}"
      name="${name%.job}"
      mv "$QUEUE/pending/$next" "$QUEUE/running/$next"
      status=0
      /usr/bin/flock "$MACHINE_LOCK" bash "$QUEUE/running/$next" > "$QUEUE/logs/$name.log" 2>&1 || status=$?
      mv "$QUEUE/running/$next" "$QUEUE/done/$next"
      echo "done $name $(date +%H:%M) exit $status"
    done
    ;;
  list)
    echo "pending:"
    find "$QUEUE/pending" -name '*.job' -printf '  %f\n' | sort
    echo "running:"
    find "$QUEUE/running" -name '*.job' -printf '  %f\n'
    echo "done:"
    find "$QUEUE/done" -name '*.job' -printf '  %f\n' | sort | tail -n 20
    ;;
  *)
    usage
    ;;
esac
