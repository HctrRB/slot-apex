#!/usr/bin/env bash
set -euo pipefail

# Cross-compile all 4 pinned aarch64 libretro cores (arqGBA, mGBA, gpSP, Gambatte)
# and static aarch64 fsck.exfat inside the x86_64 slot-apex-builder container.

MGBA_COMMIT="e31759b24e7a4e3899285ff720d7b573ac328ae7"
GPSP_COMMIT="7b2dd37394e2822110cacef321e9bb291a305b77"
GAMBATTE_COMMIT="77f2567d718b8973d02caa2daa8dce4953faf811"
ARMGBA_COMMIT="83fe07bcd8fed3c978d23203b5b4a927c7afb4d7"
ARQULATORS_COMMIT="bba251512a00b651696b77c15f46d54abb38c24c"
EXFATPROGS_VERSION="1.4.3"
EXFATPROGS_SHA256="4b5052cba6ff9f6dcb1c63eeeac328620472c5b0b3caf3d38e4ada50e75469d3"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TOOLCHAIN="$ROOT/docker/aarch64-toolchain.cmake"
VENDOR="$ROOT/vendor"
WORK="$ROOT/target-device/cores-work"
NPROC="$(getconf _NPROCESSORS_ONLN || echo 4)"

mkdir -p "$VENDOR" "$WORK"

sha256_file() {
  sha256sum "$1" | cut -d' ' -f1
}

build_gpsp() {
  echo "=== Building gpSP ($GPSP_COMMIT) for aarch64 ==="
  local tar="$VENDOR/gpsp-src.tar.gz"
  local src="$WORK/gpsp-$GPSP_COMMIT"
  if [ ! -f "$tar" ]; then
    curl -fsSL -o "$tar" "https://github.com/libretro/gpsp/archive/$GPSP_COMMIT.tar.gz"
  fi
  rm -rf "$src"
  tar -xzf "$tar" -C "$WORK"
  for p in "$ROOT"/cores/gpsp/*.patch; do
    patch -p1 --batch --forward -d "$src" < "$p"
  done
  CC=aarch64-linux-gnu-gcc CXX=aarch64-linux-gnu-g++ AR=aarch64-linux-gnu-ar \
    CFLAGS="-mcpu=cortex-a53" \
    make -C "$src" platform=arm64 CC=aarch64-linux-gnu-gcc CXX=aarch64-linux-gnu-g++ \
      GIT_VERSION="\"${GPSP_COMMIT:0:7}\"" -j"$NPROC"
  cp "$src/gpsp_libretro.so" "$VENDOR/gpsp_libretro.so"
  echo "$GPSP_COMMIT" > "$VENDOR/gpsp-src.sha"
  sh "$ROOT/cores/gpsp/build.sh" stamp "$GPSP_COMMIT" > "$VENDOR/gpsp_libretro.so.meta"
  cp "$VENDOR/gpsp_libretro.so.meta" "$VENDOR/gpsp-src.meta"
  file "$VENDOR/gpsp_libretro.so"
}

build_gambatte() {
  echo "=== Building Gambatte ($GAMBATTE_COMMIT) for aarch64 ==="
  local tar="$VENDOR/gambatte-src.tar.gz"
  local src="$WORK/gambatte-libretro-$GAMBATTE_COMMIT"
  if [ ! -f "$tar" ]; then
    curl -fsSL -o "$tar" "https://github.com/libretro/gambatte-libretro/archive/$GAMBATTE_COMMIT.tar.gz"
  fi
  rm -rf "$src"
  tar -xzf "$tar" -C "$WORK"
  echo "--- Gambatte retro_cheat_set check ---"
  grep -n -A 12 "retro_cheat_set" "$src"/libgambatte/libretro/libretro.cpp 2>/dev/null || \
    grep -rn -A 8 "retro_cheat_set" "$src" | head -n 25 || true
  for p in "$ROOT"/cores/gambatte/*.patch; do
    patch -p1 --batch --forward -d "$src" < "$p"
  done
  CFLAGS="-mcpu=cortex-a53" CXXFLAGS="-mcpu=cortex-a53" \
    CC=aarch64-linux-gnu-gcc CXX=aarch64-linux-gnu-g++ AR=aarch64-linux-gnu-ar \
    make -C "$src" platform=unix \
    CC=aarch64-linux-gnu-gcc CXX=aarch64-linux-gnu-g++ AR=aarch64-linux-gnu-ar \
    GIT_VERSION=" ${GAMBATTE_COMMIT:0:7}" -j"$NPROC"
  cp "$src/gambatte_libretro.so" "$VENDOR/gambatte_libretro.so"
  echo "$GAMBATTE_COMMIT" > "$VENDOR/gambatte-src.sha"
  sh "$ROOT/cores/gambatte/build.sh" stamp "$GAMBATTE_COMMIT" > "$VENDOR/gambatte_libretro.so.meta"
  cp "$VENDOR/gambatte_libretro.so.meta" "$VENDOR/gambatte-src.meta"
  file "$VENDOR/gambatte_libretro.so"
}

build_mgba() {
  echo "=== Building mGBA ($MGBA_COMMIT) for aarch64 ==="
  local src="$WORK/mgba"
  local obj="$WORK/mgba-build"
  mkdir -p "$src"
  [ -d "$src/.git" ] || git init -q "$src"
  git -C "$src" cat-file -e "$MGBA_COMMIT^{commit}" 2>/dev/null || \
    git -C "$src" fetch -q --depth 1 https://github.com/libretro/mgba "$MGBA_COMMIT"
  git -C "$src" checkout -q --force --detach "$MGBA_COMMIT"
  git -C "$src" clean -q -fdx
  for p in "$ROOT"/cores/mgba/*.patch; do
    git -C "$src" apply "$p"
  done
  rm -rf "$obj"
  cmake -S "$src" -B "$obj" \
    -DCMAKE_TOOLCHAIN_FILE="$TOOLCHAIN" \
    -DLIBMGBA_ONLY=ON -DBUILD_LIBRETRO=ON -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_C_FLAGS="-mcpu=cortex-a53" >/dev/null
  cmake --build "$obj" --target mgba_libretro --parallel "$NPROC" >/dev/null
  cp "$obj/mgba_libretro.so" "$VENDOR/mgba_libretro.so"
  sh "$ROOT/cores/mgba/build.sh" stamp "$MGBA_COMMIT" > "$VENDOR/mgba_libretro.so.meta"
  file "$VENDOR/mgba_libretro.so"
}

build_armgba() {
  echo "=== Building arqGBA / armGBA ($ARMGBA_COMMIT) for aarch64 ==="
  local tar="$VENDOR/armgba-src.tar.gz"
  local src="$WORK/arqGBA-$ARMGBA_COMMIT"
  local obj="$WORK/armgba-build"
  if [ ! -f "$tar" ]; then
    local stage="$WORK/armgba-stage"
    rm -rf "$stage"
    mkdir -p "$stage"
    curl -fsSL "https://github.com/Arqulation/arqGBA/archive/$ARMGBA_COMMIT.tar.gz" | tar -xz -C "$stage"
    rm -rf "$stage/arqGBA-$ARMGBA_COMMIT/arqulators"
    mkdir -p "$stage/arqGBA-$ARMGBA_COMMIT/arqulators"
    curl -fsSL "https://github.com/Arqulation/Arqulators/archive/$ARQULATORS_COMMIT.tar.gz" \
      | tar -xz --strip-components=1 -C "$stage/arqGBA-$ARMGBA_COMMIT/arqulators"
    tar -cf - -C "$stage" "arqGBA-$ARMGBA_COMMIT" | gzip -n > "$tar"
    rm -rf "$stage"
  fi
  rm -rf "$src" "$obj"
  tar -xzf "$tar" -C "$WORK"
  for p in "$ROOT"/cores/armgba/*.patch; do
    patch -p1 --batch --forward -d "$src" < "$p"
  done
  cmake -S "$src" -B "$obj" \
    -DCMAKE_TOOLCHAIN_FILE="$TOOLCHAIN" \
    -DCMAKE_BUILD_TYPE=Release \
    -DARQULATORS_STATIC_ZLIB=ON \
    -DCMAKE_C_FLAGS="-mcpu=cortex-a53" -DCMAKE_CXX_FLAGS="-mcpu=cortex-a53"
  cmake --build "$obj" --target arq_gba_libretro -j"$NPROC"
  cp "$obj/arq_gba_libretro.so" "$VENDOR/armgba_libretro.so"
  echo "$ARMGBA_COMMIT" > "$VENDOR/armgba-src.sha"
  sh "$ROOT/cores/armgba/build.sh" stamp "$ARMGBA_COMMIT" "$ARQULATORS_COMMIT" > "$VENDOR/armgba_libretro.so.meta"
  cp "$VENDOR/armgba_libretro.so.meta" "$VENDOR/armgba-src.meta"
  file "$VENDOR/armgba_libretro.so"
}

build_fsck_exfat() {
  echo "=== Building static aarch64 fsck.exfat ($EXFATPROGS_VERSION) ==="
  local tar="$VENDOR/exfatprogs-$EXFATPROGS_VERSION.tar.gz"
  local src="$WORK/exfatprogs-$EXFATPROGS_VERSION"
  if [ ! -f "$tar" ]; then
    curl -fsSL -o "$tar" "https://github.com/exfatprogs/exfatprogs/releases/download/$EXFATPROGS_VERSION/exfatprogs-$EXFATPROGS_VERSION.tar.gz"
  fi
  echo "$EXFATPROGS_SHA256  $tar" | sha256sum -c -
  rm -rf "$src"
  tar -xzf "$tar" -C "$WORK"
  (
    cd "$src"
    if [ ! -f configure ]; then ./autogen.sh; fi
    ./configure --quiet --host=aarch64-linux-gnu CC=aarch64-linux-gnu-gcc
    make -s -j"$NPROC" -C lib
    make -s -j"$NPROC" -C fsck LDFLAGS=-all-static
    aarch64-linux-gnu-strip fsck/fsck.exfat
    cp fsck/fsck.exfat "$VENDOR/fsck.exfat"
  )
  file "$VENDOR/fsck.exfat"
}

target="${1:-all}"
case "$target" in
  gpsp) build_gpsp ;;
  gambatte) build_gambatte ;;
  mgba) build_mgba ;;
  armgba) build_armgba ;;
  fsck) build_fsck_exfat ;;
  all)
    build_gpsp
    build_gambatte
    build_mgba
    build_armgba
    build_fsck_exfat
    ;;
  *) echo "usage: $0 [all|gpsp|gambatte|mgba|armgba|fsck]" >&2; exit 2 ;;
esac
