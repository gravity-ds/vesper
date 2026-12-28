#!/usr/bin/env bash
# Starts the Vesper dev stack with TWO clients sharing one Vite dev server:
#   A (main)  — `pnpm dev:mcp`, default data dir, free Vite/MCP ports
#   B (second)— same debug binary, data in .dev/client-b, separate free MCP port
#
# Usage:
#   pnpm dev:two               # or: bash scripts/dev-two-clients.sh
#   pnpm dev:two -- --reset-b  # wipe client B data (re-login in its window)
#
# Client B keeps its login between runs in .dev/client-b/data. On the very
# first run, sign in once in B's window (same Jellyfin server/user as A).
# Logs: .dev/client-a.log and .dev/client-b.log. Ctrl-C stops both clients.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 1

DEV_DIR="$ROOT/.dev"
LOG_A="$DEV_DIR/client-a.log"
LOG_B="$DEV_DIR/client-b.log"
B_DATA="$DEV_DIR/client-b/data"
B_CACHE="$DEV_DIR/client-b/cache"
MCP_A=""
MCP_B=""
VITE_PORT=""

RESET_B=0
for arg in "$@"; do
  case "$arg" in
    --reset-b) RESET_B=1 ;;
    -h|--help)
      sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
  esac
done

port_pid() {
  lsof -nP -iTCP:"$1" -sTCP:LISTEN -t 2>/dev/null | head -n 1
}

free_port() {
  node "$ROOT/scripts/free-port.mjs" "$1"
}

# Pick free ports so other projects' dev servers / clients do not collide.
VITE_PORT="$(free_port 5173)" || exit 1
MCP_A="$(free_port 9323)" || exit 1
MCP_B="$(free_port $((MCP_A + 1)))" || exit 1

if [ "$RESET_B" = 1 ]; then
  echo "Сбрасываю данные клиента B (.dev/client-b)…"
  rm -rf "$DEV_DIR/client-b"
fi
mkdir -p "$B_DATA" "$B_CACHE"

TARGET_DIR="$(cargo metadata --format-version 1 --no-deps 2>/dev/null | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{try{process.stdout.write(JSON.parse(s).target_directory)}catch(e){}})')"
if [ -z "$TARGET_DIR" ]; then
  TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/src-tauri/target}"
fi
VESPER_BIN="${VESPER_BIN:-$TARGET_DIR/debug/vesper}"

DEV_PID=""
B_PID=""
CLEANED=0

kill_tree() {
  pid="$1"
  sig="${2:-TERM}"
  [ -z "$pid" ] && return 0
  children="$(pgrep -P "$pid" 2>/dev/null || true)"
  for child in $children; do
    kill_tree "$child" "$sig"
  done
  kill -s "$sig" "$pid" 2>/dev/null || true
}

cleanup() {
  if [ "$CLEANED" = 1 ]; then return; fi
  CLEANED=1
  trap - INT TERM EXIT HUP
  if [ -n "$B_PID" ] || [ -n "$DEV_PID" ]; then
    echo
    echo "Останавливаю клиентов…"
    kill_tree "$B_PID" TERM
    kill_tree "$DEV_PID" TERM
    sleep 0.4
    kill_tree "$B_PID" KILL
    kill_tree "$DEV_PID" KILL
    wait 2>/dev/null || true
    echo "Готово."
  fi
}

wait_for_port() {
  port="$1"
  pid="$2"
  attempts="$3"
  label="$4"
  i=0
  while [ "$i" -lt "$attempts" ]; do
    if [ -n "$(port_pid "$port")" ]; then
      return 0
    fi
    if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null; then
      echo
      echo "$label завершился до старта. Хвост лога:"
      tail -n 25 "${5:-$LOG_A}" 2>/dev/null || true
      return 1
    fi
    sleep 0.5
    i=$((i + 1))
  done
  echo
  echo "Не дождались $label (порт :$port). Хвост лога:"
  tail -n 25 "${5:-$LOG_A}" 2>/dev/null || true
  return 1
}

trap cleanup INT TERM EXIT HUP

echo "Запускаю клиент A (pnpm dev:mcp, Vite :$VITE_PORT, MCP :$MCP_A)…"
echo "  лог: $LOG_A"
VITE_PORT="$VITE_PORT" VESPER_DEV_PORT="$VITE_PORT" VESPER_MCP_PORT="$MCP_A" \
  pnpm dev:mcp > "$LOG_A" 2>&1 &
DEV_PID=$!

wait_for_port "$MCP_A" "$DEV_PID" 480 "клиент A" "$LOG_A" || exit 1

if [ ! -x "$VESPER_BIN" ]; then
  echo "Не найден собранный бинарник: $VESPER_BIN"
  exit 1
fi

echo "Клиент A готов (MCP :$MCP_A). Запускаю клиент B (MCP :$MCP_B, данные $B_DATA)…"
echo "  лог: $LOG_B"
VESPER_DATA_DIR="$B_DATA" VESPER_CACHE_DIR="$B_CACHE" VESPER_MCP_PORT="$MCP_B" \
  "$VESPER_BIN" > "$LOG_B" 2>&1 &
B_PID=$!

wait_for_port "$MCP_B" "$B_PID" 120 "клиент B" "$LOG_B" || exit 1

echo
echo "Готово: два клиента Vesper в dev-режиме (общий Vite :$VITE_PORT)."
echo "  A — основной,       MCP :$MCP_A, PID $DEV_PID (vesper внутри дерева процессов)"
echo "  B — второй,         MCP :$MCP_B, PID $B_PID, данные .dev/client-b (логин сохраняется)"
echo "  Первый запуск B: войдите в его окне тем же сервером/пользователем."
echo "  Перенос из плеера: кнопка «трансляция» (cast) или удерживайте T → стеклянное колесо клиентов → клик."
echo "  Vite HMR обновляет оба окна; изменения Rust пересобирают A — для B перезапустите pnpm dev:two."
echo "  Ctrl-C — остановить обоих."
echo

while kill -0 "$DEV_PID" 2>/dev/null && kill -0 "$B_PID" 2>/dev/null; do
  sleep 1
done

if ! kill -0 "$B_PID" 2>/dev/null; then
  echo "Клиент B закрыт — останавливаю dev-стек."
else
  echo "Клиент A завершился — останавливаю клиент B."
fi
cleanup
