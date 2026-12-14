# The one place Alpymist is built.
#
# Everything comes from signed Alpine packages but Rust, whose latest stable
# release Alpine's stable branch does not follow: ci/build-packages.sh has
# rustup, itself Alpine's package, fetch the version rust-toolchain.toml names
# (ADR 0005's addendum of 2026-12-14).
FROM alpine:3.24

# abuild: Alpine package building. mkinitfs/xorriso/squashfs: ISO assembly.
RUN apk add --no-cache \
      alpine-sdk build-base apk-tools alpine-conf busybox fakeroot \
      xorriso squashfs-tools mtools dosfstools grub-efi \
      rustup \
      git bash doas \
 && adduser -D -G abuild builder \
 && echo 'permit nopass :abuild' > /etc/doas.d/abuild.conf

USER builder
# rustc and cargo as rustup's, which find or fetch the version asked for.
RUN rustup-init -y --default-toolchain none --no-modify-path
ENV PATH="/home/builder/.cargo/bin:$PATH"
WORKDIR /src
