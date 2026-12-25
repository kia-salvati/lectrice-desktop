#!/usr/bin/env bash
# Starts a Lectrice program on a virtual display with a home folder and session bus of its own, gives it an invented PDF,
# and waits for the book in its library. That needs the window, the page, the core, the PDF worker and PDFium to work together.
# Usage: scripts/smoke-test.sh <lectrice program or AppImage> [more arguments for it]
# With MUST_LOG set, Lectrice's log must have that text, too.
# With VOICE set (a folder of scripts/fetch-voice.sh) the book is also played, a while after it was opened, over a sound server with a
# silent loudspeaker, and the voice must come soon after the key. Needs pulseaudio, its tools and xdotool.
# With VIRTUAL_DISPLAY set (a DISPLAY or the full path of a Wayland socket) that one is used instead of starting Xvfb.
set -euo pipefail

APP_ID=app.lectrice.desktop
BOOK_WAIT_SECONDS=90
STEADY_SECONDS=5
# The web engine's GStreamer before 1.24 stays silent after Play for as long as a clip had waited in the page.
WAIT_BEFORE_PLAY_SECONDS=5
VOICE_WITHIN_MS=1000
LISTEN_SECONDS=30
SOUND_RATE=8000
# Of 32767. The silent loudspeaker plays exact zeros until the voice begins.
SOUND_LEVEL=300
WORKER_IN_USE="PDFs are read in the worker program"
VOICE_PROGRAM_IN_USE="Voice program ready"
SENTENCE="The lighthouse keeper counted eleven boats before the evening rain."

program="$(realpath "$1")"
shift
home="$(mktemp -d)"
# Each program gets a process group of its own (setsid), so that what it started ends with it.
groups=()
finish() {
  for group in "${groups[@]}"; do kill -- "-$group" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$home"
}
trap finish EXIT

# A one-page PDF with a correct cross-reference table.
write_pdf() {
  local file="$1" text="BT /F1 12 Tf 72 700 Td ($SENTENCE) Tj ET" offsets=() start number=0 object
  printf '%%PDF-1.4\n' >"$file"
  for object in \
    "<< /Type /Catalog /Pages 2 0 R >>" \
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>" \
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>" \
    "<< /Length ${#text} >>"$'\n'"stream"$'\n'"$text"$'\n'"endstream" \
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"; do
    number=$((number + 1))
    offsets+=("$(stat -c %s "$file")")
    printf '%d 0 obj\n%s\nendobj\n' "$number" "$object" >>"$file"
  done
  start="$(stat -c %s "$file")"
  printf 'xref\n0 %d\n0000000000 65535 f \n' $((number + 1)) >>"$file"
  printf '%010d 00000 n \n' "${offsets[@]}" >>"$file"
  printf 'trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n' $((number + 1)) "$start" >>"$file"
}

export HOME="$home" TMPDIR="$home/tmp" XDG_DATA_HOME="$home/data" XDG_CACHE_HOME="$home/cache" XDG_CONFIG_HOME="$home/config" XDG_STATE_HOME="$home/state"
export XDG_RUNTIME_DIR="$home/run"
mkdir -p "$TMPDIR" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$XDG_CONFIG_HOME" "$XDG_STATE_HOME"
mkdir -m 700 "$XDG_RUNTIME_DIR"
unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
case "${VIRTUAL_DISPLAY:-}" in
  /*) export WAYLAND_DISPLAY="$VIRTUAL_DISPLAY" ;;
  ?*) export DISPLAY="$VIRTUAL_DISPLAY" ;;
  *)
    mkfifo "$home/display"
    setsid Xvfb -displayfd 3 -screen 0 1280x900x24 -nolisten tcp 3>"$home/display" 2>"$home/xvfb.log" &
    groups+=($!)
    read -r -t 20 display <"$home/display" || { echo "Xvfb didn't start:" >&2; cat "$home/xvfb.log" >&2; exit 1; }
    export DISPLAY=":$display"
    ;;
esac

if [ -n "${VOICE:-}" ]; then
  mkdir -p "$XDG_DATA_HOME/$APP_ID"
  cp -r "$VOICE" "$XDG_DATA_HOME/$APP_ID/models"
  export PULSE_SERVER="unix:$XDG_RUNTIME_DIR/pulse/native"
  setsid pulseaudio -n --exit-idle-time=-1 -L module-native-protocol-unix -L "module-null-sink sink_name=silent" >"$home/sound-server.log" 2>&1 &
  groups+=($!)
  for ((try = 0; try < 50; try++)); do
    if pactl info >/dev/null 2>&1; then break; fi
    sleep 0.2
  done
  pactl info >/dev/null || { echo "The sound server didn't start:" >&2; cat "$home/sound-server.log" >&2; exit 1; }
  setsid parec -d silent.monitor --rate="$SOUND_RATE" --channels=1 --format=s16le --latency-msec=20 >"$home/sound.raw" &
  groups+=($!)
fi

# A bus that starts no services: the test must not depend on a desktop's, nor leave any running.
cat >"$home/bus.conf" <<'CONF'
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
CONF
write_pdf "$home/smoke.pdf"
# No FUSE in a container; the AppImage unpacks itself instead.
APPIMAGE_EXTRACT_AND_RUN=1 setsid dbus-run-session --config-file="$home/bus.conf" -- "$program" "$@" "$home/smoke.pdf" >"$home/output.log" 2>&1 &
app=$!
groups+=("$app")

fail() {
  echo "FAILED: $1" >&2
  echo "--- output" >&2
  tail -n 60 "$home/output.log" >&2
  echo "--- log" >&2
  find "$XDG_DATA_HOME/$APP_ID/logs" -type f -exec tail -n 60 {} + >&2 || true
  exit 1
}

library="$XDG_DATA_HOME/$APP_ID/library"
for ((second = 0; second < BOOK_WAIT_SECONDS; second++)); do
  kill -0 "$app" 2>/dev/null || fail "Lectrice ended before the book was in the library"
  if grep -rqsF "$SENTENCE" --include='*.json' "$library"; then break; fi
  sleep 1
done
grep -rqsF "$SENTENCE" --include='*.json' "$library" || fail "the book isn't in the library after $BOOK_WAIT_SECONDS s"
sleep "$STEADY_SECONDS"
kill -0 "$app" 2>/dev/null || fail "Lectrice ended after the book was added"
# Without its worker beside it, the app would load PDFium itself.
grep -rqsF "$WORKER_IN_USE" "$XDG_DATA_HOME/$APP_ID/logs" || fail "the PDF worker wasn't used"
if [ -n "${VOICE:-}" ]; then
  is_voiced() { grep -rqsF "speech received from worker" "$XDG_DATA_HOME/$APP_ID/logs"; }
  for ((second = 0; second < BOOK_WAIT_SECONDS; second++)); do
    if is_voiced; then break; fi
    sleep 1
  done
  is_voiced || fail "there is no sound for the first sentence after $BOOK_WAIT_SECONDS s"
  grep -rqsF "$VOICE_PROGRAM_IN_USE" "$XDG_DATA_HOME/$APP_ID/logs" || fail "the voice program wasn't used"
  sleep "$WAIT_BEFORE_PLAY_SECONDS"
  played_at="$(stat -c %s "$home/sound.raw")"
  # Nothing manages the windows here, so nobody else gives this one the keyboard.
  xdotool search --onlyvisible --name '^Lectrice$' windowfocus --sync key space || fail "Lectrice's window wasn't found"
  silent_ms=""
  for ((second = 0; second < LISTEN_SECONDS && ${#silent_ms} == 0; second++)); do
    sleep 1
    silent_ms="$(tail -c "+$((played_at + 1))" "$home/sound.raw" | od -An -v -t d2 -w2 |
      awk -v level="$SOUND_LEVEL" -v rate="$SOUND_RATE" '!at && ($1 > level || $1 < -level) { at = NR } END { if (at) print int(at * 1000 / rate) }')"
  done
  [ -n "$silent_ms" ] || fail "nothing was heard within $LISTEN_SECONDS s after Play"
  [ "$silent_ms" -le "$VOICE_WITHIN_MS" ] || fail "the voice came $silent_ms ms after Play, $VOICE_WITHIN_MS ms are allowed"
  echo "OK: the voice came $silent_ms ms after Play"
fi
[ -z "${MUST_LOG:-}" ] || grep -rqsF "$MUST_LOG" "$XDG_DATA_HOME/$APP_ID/logs" || fail "the log doesn't say: $MUST_LOG"
echo "OK: the page and the PDF worker brought the book into the library after about $second s"
