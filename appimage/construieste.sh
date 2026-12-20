#!/bin/sh
# Construiește Aton-<versiune>-x86_64.AppImage în appimage/, într-un container Ubuntu 26.04 (podman).
#
# Nevoie: podman și runtime-ul AppImage, pus de mână în appimage/unelte/runtime-x86_64
#   (https://github.com/AppImage/type2-runtime/releases, fișierul runtime-x86_64).
# Folosire, din rădăcina proiectului: sh appimage/construieste.sh
set -eu

cd "$(dirname "$0")/.."
ROOT=$PWD
A=$ROOT/appimage
VER=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
RUNTIME=$A/unelte/runtime-x86_64

# Pe btrfs, podman nu poate folosi overlay: imaginile stau, cu driverul btrfs, lângă cele ale lui Lanruj
# (aceeași imagine cu unelte pentru amândouă; PODMAN_ROOT alege alt loc).
# Funcție, nu variabilă: calea proiectului poate conține spații.
P() { podman --storage-driver=btrfs --root="${PODMAN_ROOT:-$ROOT/../Lanruj/appimage/.podman/root}" --runroot="${XDG_RUNTIME_DIR:-/tmp}/lanruj-podman" "$@"; }
IMG=localhost/lanruj-appimage:ubuntu-26.04-zsync

# Imaginea cu uneltele se face o singură dată. (Fără „podman build”: are nevoie de overlay.)
if ! P image exists $IMG; then
    P rm -f aton-pregatire >/dev/null 2>&1 || true
    P run --name aton-pregatire -v "$A:/a:ro" docker.io/library/ubuntu:26.04 sh /a/pregateste.sh
    P commit -q --change 'ENV PATH=/usr/lib/rust-1.97/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin' aton-pregatire $IMG >/dev/null
    P rm aton-pregatire >/dev/null
fi
mkdir -p "$A/build" "$A/.cargo" "$A/.target"
P run --rm \
    -v "$ROOT:/src:ro" -v "$A/build:/out" -v "$A/.cargo:/root/.cargo" -v "$A/.target:/work/target" \
    $IMG sh /src/appimage/in-container.sh

[ -f "$RUNTIME" ] || { echo "Arhiva e gata, dar lipsește $RUNTIME (vezi începutul scriptului)."; exit 1; }
OUT=$A/Aton-$VER-x86_64.AppImage
cat "$RUNTIME" "$A/build/Aton.squashfs" > "$OUT"
chmod +x "$OUT"

# Pentru Gear Lever și AppImageUpdate: unde se caută versiunea nouă (în locul lăsat de runtime) și fișierul .zsync,
# cu care se descarcă doar ce s-a schimbat. Amândouă fișierele se urcă la Releases.
OFF=$(readelf -S -W "$OUT" 2>/dev/null | sed 's/^ *\[ *[0-9]*\] *//' | awk '$1 == ".upd_info" { print $4 }')
printf '%s' "gh-releases-zsync|ThinkRoot99|Aton|latest|Aton-*-x86_64.AppImage.zsync" |
    dd of="$OUT" bs=1 seek=$((0x$OFF)) conv=notrunc status=none
NAME=$(basename "$OUT")
P run --rm -v "$A:/a" -w /a $IMG zsyncmake -u "$NAME" -o "$NAME.zsync" "$NAME"
echo "Gata: $OUT ($(du -h "$OUT" | cut -f1))"
