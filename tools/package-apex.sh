#!/usr/bin/env bash
set -euo pipefail

# Assemble and package the ready-to-copy slot.apex SD2 release tree + SHA256.
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${SLOT_APEX_VERSION:-v1.16.2}"
OUT_NAME="slot-apex-${VERSION}-h700"
OUT="${1:-$ROOT/dist-device/$OUT_NAME}"
ZIP_PATH="$ROOT/${OUT_NAME}.zip"
BIN="$ROOT/target-device/aarch64-unknown-linux-gnu/device/slot"

test -f "$BIN" || { echo "Missing device binary: $BIN" >&2; exit 1; }
for core in armgba_libretro.so mgba_libretro.so gpsp_libretro.so gambatte_libretro.so fsck.exfat; do
  test -f "$ROOT/vendor/$core" || { echo "Missing vendor artifact: $core" >&2; exit 1; }
done
test -f "$ROOT/web/dist/index.html" || { echo "Missing built Gamebit web UI: web/dist/index.html" >&2; exit 1; }
test -f "$ROOT/card/System/boot/default.slotvid" || { echo "Missing default boot video" >&2; exit 1; }

rm -rf "$OUT"
mkdir -p "$OUT/System/boot" "$OUT/System/web" "$OUT/System/licenses" "$OUT/Config"
for folder in Games Guides Labels Saves States Cheats; do
  for plat in GBA GBAV GB GBC; do
    mkdir -p "$OUT/$folder/$plat"
  done
done
for folder in BIOS Bezels Boot Music/BGM Overlays Patches/GBA Patches/GBC Patches/GB Screenshots Shaders Wallpapers; do
  mkdir -p "$OUT/$folder"
done

# Copy card template assets (scripts, bezels, READMEs, default boot video, wallpapers)
cp -a "$ROOT/card/System/." "$OUT/System/"
for d in Bezels Cheats Labels Overlays Wallpapers; do
  if [ -d "$ROOT/card/$d" ]; then
    cp -a "$ROOT/card/$d/." "$OUT/$d/"
  fi
done

# Ensure README.txt exists in checked folders
for d in Bezels Cheats Labels Wallpapers; do
  if [ ! -f "$OUT/$d/README.txt" ]; then
    echo "Place your custom $d files here." > "$OUT/$d/README.txt"
  fi
done

# Copy device binary + cores + fsck.exfat + built Gamebit SPA + optional Cheats.pack
cp "$BIN" "$OUT/System/slot"
chmod +x "$OUT/System/slot" "$OUT/System/"*.sh 2>/dev/null || true
cp "$ROOT/vendor/armgba_libretro.so" "$OUT/System/"
cp "$ROOT/vendor/mgba_libretro.so" "$OUT/System/"
cp "$ROOT/vendor/gpsp_libretro.so" "$OUT/System/"
cp "$ROOT/vendor/gambatte_libretro.so" "$OUT/System/"
cp "$ROOT/vendor/fsck.exfat" "$OUT/System/"
chmod +x "$OUT/System/fsck.exfat"
cp -a "$ROOT/web/dist/." "$OUT/System/web/"
if [ -f "$ROOT/vendor/Cheats.pack" ]; then
  cp "$ROOT/vendor/Cheats.pack" "$OUT/Cheats/Cheats.pack"
fi

# Copy licenses & GPL corresponding source archives/metadata/patches
if [ -d "$ROOT/licenses" ]; then
  cp -a "$ROOT/licenses/." "$OUT/System/licenses/"
fi
for f in \
  "$ROOT/vendor/exfatprogs-1.4.3.tar.gz" \
  "$ROOT/vendor/gpsp-src.tar.gz" "$ROOT/vendor/gpsp-src.meta" \
  "$ROOT/vendor/gambatte-src.tar.gz" "$ROOT/vendor/gambatte-src.meta" \
  "$ROOT/vendor/armgba-src.tar.gz" "$ROOT/vendor/armgba-src.meta" \
  "$ROOT/vendor/mgba_libretro.so.meta"; do
  [ -f "$f" ] && cp "$f" "$OUT/System/licenses/"
done
if [ -f "$ROOT/vendor/gpsp-src.sha" ]; then
  sha="$(cat "$ROOT/vendor/gpsp-src.sha")"
  cp "$ROOT/vendor/gpsp-src.tar.gz" "$OUT/System/licenses/gpsp-${sha}.tar.gz"
  cp "$ROOT/vendor/gpsp-src.meta" "$OUT/System/licenses/gpsp-${sha}.meta"
fi
if [ -f "$ROOT/vendor/gambatte-src.sha" ]; then
  sha="$(cat "$ROOT/vendor/gambatte-src.sha")"
  cp "$ROOT/vendor/gambatte-src.tar.gz" "$OUT/System/licenses/gambatte-${sha}.tar.gz"
  cp "$ROOT/vendor/gambatte-src.meta" "$OUT/System/licenses/gambatte-${sha}.meta"
fi
if [ -f "$ROOT/vendor/armgba-src.sha" ]; then
  sha="$(cat "$ROOT/vendor/armgba-src.sha")"
  cp "$ROOT/vendor/armgba-src.tar.gz" "$OUT/System/licenses/armgba-${sha}.tar.gz"
  cp "$ROOT/vendor/armgba-src.meta" "$OUT/System/licenses/armgba-${sha}.meta"
fi
if [ -f "$ROOT/vendor/mgba_libretro.so.meta" ]; then
  commit="$(sed -n 's/^commit=//p' "$ROOT/vendor/mgba_libretro.so.meta")"
  [ -n "$commit" ] && cp "$ROOT/vendor/mgba_libretro.so.meta" "$OUT/System/licenses/mgba-${commit}.meta"
fi
for core in armgba gambatte gpsp mgba; do
  for p in "$ROOT"/cores/"$core"/*.patch; do
    [ -f "$p" ] && cp "$p" "$OUT/System/licenses/${core}-$(basename "$p")"
  done
done

# Config examples (never ship live credentials or slot.state)
cat > "$OUT/Config/retroachievements.toml.example" << 'EOF'
# Rename to retroachievements.toml and enter your RetroAchievements credentials.
# Or configure securely via Gamebit -> slot.apex Center -> RetroAchievements!
enabled = true
username = "your-ra-username"
token = "your-emulator-login-token"
badges = true
EOF

cat > "$OUT/Config/apex.state.example" << 'EOF'
# Rename to apex.state to customize defaults, or configure via Gamebit!
boot_video_mode=always
boot_video_file=default
boot_video_volume=match
refresh_mode=120hz
bfi_120hz=0
calibration_profile=neutral
custom_shader=
sgb_palettes=1
mono_mode=auto
speaker_eq=clarity
volume_boost=0db
bgm_enabled=0
bgm_volume=45
bgm_shuffle=1
menu_haptics=1
rumble_level=medium
power_profile=balanced
hardware_sleep=1
sleep_timeout_min=30
quiet_unused_usb=1
idle_throttle=1
rewind_buffer_mb=32
rewind_speed=1
language=en
clean_titles=1
cart_wear=0
show_hidden=0
bluetooth_enabled=0
show_hud=0
led_mode=normal
auto_save_sram=1
soft_patch=1
run_ahead=0
auto_dim_sec=60
rtc_offset_hours=0
tilt_buttons=0
EOF

# Docs at top level of zip
cp "$ROOT/README.md" "$ROOT/INSTALL_RGSP.md" "$ROOT/FORK_AUDIT.md" "$OUT/"

# Verify card tree against upstream check script
sh "$ROOT/tools/check-card-tree.sh" "$OUT"
file "$OUT/System/armgba_libretro.so" | grep -q aarch64
test -f "$OUT/System/boot/default.slotvid"
test -f "$OUT/System/slotbt.sh"
test -f "$OUT/System/web/index.html"

# Create release ZIP + SHA256
rm -f "$ZIP_PATH" "$ZIP_PATH.sha256"
(cd "$(dirname "$OUT")" && zip -qry "$ZIP_PATH" "$(basename "$OUT")")
(cd "$ROOT" && sha256sum "$(basename "$ZIP_PATH")" > "${ZIP_PATH}.sha256")
ls -lh "$ZIP_PATH" "${ZIP_PATH}.sha256"
cat "${ZIP_PATH}.sha256"
