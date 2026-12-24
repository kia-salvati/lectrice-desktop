#!/bin/sh
# Lies in the AppImage under the names of the system's programs that Lectrice starts, and comes before them in PATH. The AppImage's start
# program sends every program to the AppImage's own, older libraries, and those of a newer system don't run with them (ffmpeg, a browser).
# This takes the AppImage's folders out of the variables and starts the system's program of the same name.
set -f
IFS=:
# APPDIR can name the same folder by another way, through a link.
content="${0%/usr/bin/*}"
for variable in PATH LD_LIBRARY_PATH XDG_DATA_DIRS PYTHONHOME PYTHONPATH PERLLIB QT_PLUGIN_PATH GSETTINGS_SCHEMA_DIR GI_TYPELIB_PATH \
  GIO_MODULE_DIR GDK_PIXBUF_MODULE_FILE GTK_PATH GTK_DATA_PREFIX GTK_EXE_PREFIX GTK_IM_MODULE_FILE GST_PLUGIN_PATH_1_0 \
  GST_PLUGIN_SCANNER_1_0 GST_PLUGIN_SYSTEM_PATH GST_PLUGIN_SYSTEM_PATH_1_0 GST_PTP_HELPER_1_0; do
  eval "value=\${$variable-}"
  kept=
  for entry in $value; do
    case "$entry" in "" | "$content" | "$content"/* | "${APPDIR:-$content}"/*) ;; *) kept="$kept${kept:+:}$entry" ;; esac
  done
  if [ -n "$kept" ]; then export "$variable=$kept"; else unset "$variable"; fi
done
# The start script sets this one for every program, whatever the user has.
unset GTK_THEME APPDIR APPIMAGE ARGV0 OWD
exec env "${0##*/}" "$@"
