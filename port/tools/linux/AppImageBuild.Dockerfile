# Builds the AppImage where .github/workflows/linux.yml does, on Ubuntu 22.04 (port/tools/linux/build-appimage runs it):
# port/tools/linux/bundle-appimage takes the desktop libraries from this system, and the binary needs no newer glibc.
FROM docker.io/library/node:24-trixie-slim AS node
FROM docker.io/oven/bun:1.4.5-debian AS bun
FROM docker.io/library/rust:1-trixie AS rust
FROM docker.io/library/ubuntu:22.04

# The workflow's packages, and what GitHub's runner image already has.
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      pkg-config clang libasound2-dev libfontconfig-dev libfreetype-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
      libxkbcommon-x11-dev libssl-dev libzstd-dev libdbus-1-dev libwebkit2gtk-4.1-dev libsecret-1-dev libkrb5-dev \
      libxkbfile-dev file squashfs-tools zsync patchelf glib-networking libglib2.0-bin gsettings-desktop-schemas zstd \
      build-essential ca-certificates cmake curl git jq patch python3 rsync unzip xz-utils \
    && rm -rf /var/lib/apt/lists/*

COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx
COPY --from=bun /usr/local/bin/bun /usr/local/bin/bun
# rustup and its proxies; the build installs the toolchain native/rust-toolchain.toml names.
COPY --from=rust /usr/local/cargo/bin /usr/local/rust-bin

RUN curl -fsSL -o /tmp/zig.tar.xz https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz \
    && echo "3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a  /tmp/zig.tar.xz" | sha256sum -c - \
    && tar xJf /tmp/zig.tar.xz -C /opt \
    && ln -s /opt/zig-x86_64-linux-0.17.1/zig /usr/local/bin/zig \
    && rm /tmp/zig.tar.xz

ENV PATH=/usr/local/rust-bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
