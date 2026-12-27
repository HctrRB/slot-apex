FROM rust:1-bullseye

ENV DEBIAN_FRONTEND=noninteractive

# Debian Bullseye archive + security workaround (matches rust:1-bullseye installed libudev1 version)
RUN set -eu; \
    if [ -f /etc/apt/sources.list ]; then \
      sed -i '/bullseye-security/d' /etc/apt/sources.list; \
    fi; \
    apt-get -o Acquire::Check-Valid-Until=false update && \
    apt-get install -y --no-install-recommends --allow-downgrades \
      gcc-aarch64-linux-gnu \
      g++-aarch64-linux-gnu \
      binutils-aarch64-linux-gnu \
      libc6-dev-arm64-cross \
      libstdc++-10-dev-arm64-cross \
      make \
      pkg-config \
      zip \
      unzip \
      file \
      git \
      curl \
      ca-certificates \
      python3 \
      python3-pip \
      patch \
      autoconf \
      automake \
      libtool \
      libasound2-dev \
      libgl1-mesa-dev \
      libx11-dev \
      libxi-dev \
      libxcursor-dev \
      libxrandr-dev \
      libxinerama-dev \
      libudev1=247.3-7+deb11u5 \
      libudev-dev \
      && rm -rf /var/lib/apt/lists/*

# Install modern CMake (Bullseye's apt cmake is older than some core/crate needs)
RUN set -eu; \
    CMAKE_VER=3.28.6; \
    curl -fsSL "https://github.com/Kitware/CMake/releases/download/v${CMAKE_VER}/cmake-${CMAKE_VER}-linux-x86_64.tar.gz" \
      | tar -xz -C /opt && \
    ln -sf "/opt/cmake-${CMAKE_VER}-linux-x86_64/bin/cmake" /usr/local/bin/cmake && \
    ln -sf "/opt/cmake-${CMAKE_VER}-linux-x86_64/bin/ctest" /usr/local/bin/ctest

# Ensure Rust 1.96 (matches rust-toolchain.toml) + aarch64 target + components
RUN set -eu; \
    rustup toolchain install 1.96 --profile minimal --component rustfmt,clippy || \
      (rustup update stable && rustup component add rustfmt clippy); \
    rustup default 1.96 || rustup default stable; \
    rustup target add aarch64-unknown-linux-gnu

# Install Bun for building Gamebit web UI
RUN set -eu; \
    curl -fsSL --retry 5 --retry-all-errors https://bun.sh/install | BUN_INSTALL=/usr/local bash -s "bun-v1.2.6"

# Install Pillow & numpy for default boot video generator script
RUN python3 -m pip install --no-cache-dir pillow lz4 || true

# Cross-compilation environment variables for Cargo & cc crate
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
    CXX_aarch64_unknown_linux_gnu=aarch64-linux-gnu-g++ \
    AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar

WORKDIR /src
CMD ["bash"]
